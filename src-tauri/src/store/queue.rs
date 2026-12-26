use rusqlite::{Connection, Row, params};
use uuid::Uuid;

use super::{Store, decode_attachments, encode_attachments, json_column};
use crate::core::errors::CoreResult;
use crate::core::model::{Attachment, DraftInput, QueuedMessage, ReferenceSnapshot};
use crate::core::references;

pub(crate) struct QueueBatch {
    claim_id: String,
    pub input: DraftInput,
}

// Build each question with its own snapshots before joining questions.
// The same assembly validates a prospective queue and the final claim.
fn merged_input(conn: &Connection, thread_id: &str, claim: Option<&str>) -> CoreResult<DraftInput> {
    let mut input = DraftInput::default();
    let mut stmt = conn.prepare(
        "SELECT text, attachments_json, references_json FROM queue_items
         WHERE thread_id=?1 AND claim_id IS ?2 AND accepted=0 ORDER BY order_index, id",
    )?;
    let mut rows = stmt.query(params![thread_id, claim])?;
    while let Some(row) = rows.next()? {
        let text: String = row.get(0)?;
        let references: Vec<ReferenceSnapshot> = json_column(row, 2)?;
        let body = references::compose(&text, &references)?;
        if !body.trim().is_empty() {
            if !input.text.is_empty() {
                input.text.push_str("\n\n");
            }
            input.text.push_str(&body);
        }
        input.references.extend(references);
        input
            .attachments
            .extend(decode_attachments(&row.get::<_, String>(1)?)?);
    }
    references::check_length(&input.text, &input.attachments)?;
    Ok(input)
}

fn queue_from_row(row: &Row<'_>) -> rusqlite::Result<(QueuedMessage, String)> {
    let attachments_json: String = row.get(3)?;
    Ok((
        QueuedMessage {
            id: row.get(0)?,
            thread_id: row.get(1)?,
            text: row.get(2)?,
            attachments: Vec::new(),
            created_at: row.get(4)?,
            order_index: row.get(5)?,
            delivery_uncertain: row.get(6)?,
            references: json_column(row, 7)?,
            held_for_images: false,
        },
        attachments_json,
    ))
}

impl Store {
    // Cleanup is independent of acknowledgement. A failed DELETE cannot make
    // accepted work eligible again, including after a restart.
    fn cleanup_queue(&self, thread_id: &str) {
        if let Err(error) = self.conn.lock().execute(
            "DELETE FROM queue_items WHERE thread_id = ?1 AND accepted = 1",
            [thread_id],
        ) {
            log::warn!("Could not clean up delivered messages: {error}");
        }
    }

    /// Claims everything that waits, except the messages in `held`.
    pub(crate) fn claim_queue(
        &self,
        thread_id: &str,
        held: &[i64],
    ) -> CoreResult<Option<QueueBatch>> {
        self.cleanup_queue(thread_id);
        let claim_id = Uuid::new_v4().to_string();
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let count = tx.execute(
            "UPDATE queue_items SET claim_id = ?2
             WHERE thread_id = ?1 AND claim_id IS NULL AND accepted = 0
             AND id NOT IN (SELECT value FROM json_each(?3))",
            params![thread_id, claim_id, serde_json::to_string(held)?],
        )?;
        if count == 0 {
            return Ok(None);
        }
        let input = merged_input(&tx, thread_id, Some(&claim_id))?;
        tx.commit()?;
        Ok(Some(QueueBatch { claim_id, input }))
    }

    pub(crate) fn acknowledge_queue(&self, batch: QueueBatch) -> CoreResult<()> {
        self.conn.lock().execute(
            "UPDATE queue_items SET accepted = 1 WHERE claim_id = ?1",
            [batch.claim_id],
        )?;
        Ok(())
    }

    pub(crate) fn release_queue(&self, batch: QueueBatch) -> CoreResult<()> {
        self.conn.lock().execute(
            "UPDATE queue_items SET claim_id = NULL WHERE claim_id = ?1 AND accepted = 0",
            [batch.claim_id],
        )?;
        Ok(())
    }

    pub fn list_queue(&self, thread_id: &str) -> CoreResult<Vec<QueuedMessage>> {
        self.cleanup_queue(thread_id);
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, text, attachments_json, created_at, order_index, claim_id IS NOT NULL, references_json \
             FROM queue_items WHERE thread_id = ?1 AND accepted = 0 ORDER BY order_index ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![thread_id], queue_from_row)?;
        let mut queue = Vec::new();
        for row in rows {
            let (mut item, json) = row?;
            item.attachments = decode_attachments(&json)?;
            queue.push(item);
        }
        Ok(queue)
    }

    pub fn enqueue_message(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
        references: &[ReferenceSnapshot],
        now: i64,
    ) -> CoreResult<QueuedMessage> {
        self.enqueue_draft(thread_id, text, attachments, references, now, None)
    }

    pub(crate) fn enqueue_draft(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
        references: &[ReferenceSnapshot],
        now: i64,
        revision: Option<i64>,
    ) -> CoreResult<QueuedMessage> {
        let json = encode_attachments(attachments)?;
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let next_order: i64 = tx.query_row(
            "SELECT COALESCE(MAX(order_index), -1) + 1 FROM queue_items WHERE thread_id = ?1",
            params![thread_id],
            |row| row.get(0),
        )?;
        tx.execute(
            "INSERT INTO queue_items (thread_id, text, attachments_json, created_at, order_index, references_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![thread_id, text, json, now, next_order, serde_json::to_string(references)?],
        )?;
        let id = tx.last_insert_rowid();
        if next_order > 0 && revision.is_some() {
            // Roll back an over-limit merge before consuming the draft.
            // Uncertain claims are never part of the next automatic batch.
            merged_input(&tx, thread_id, None)?;
        }
        Self::record_send(&tx, thread_id, now)?;
        if let Some(revision) = revision {
            // The queue entry and consumption of this specific draft are indivisible.
            // A later edit is a separate revision and must survive.
            Self::consume_revision(&tx, revision)?;
        }
        tx.commit()?;
        Ok(QueuedMessage {
            id,
            thread_id: thread_id.to_string(),
            text: text.to_string(),
            attachments: attachments.to_vec(),
            created_at: now,
            order_index: next_order,
            delivery_uncertain: false,
            references: references.to_vec(),
            held_for_images: false,
        })
    }

    pub fn remove_queue_item(&self, thread_id: &str, id: i64) -> CoreResult<bool> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "DELETE FROM queue_items WHERE thread_id = ?1 AND id = ?2",
            params![thread_id, id],
        )?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{
        ConversationTarget, DraftInput, ProjectAddResult, Session, ThreadOptions,
    };

    #[test]
    fn enqueue_and_draft_consumption_commit_together_across_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("queue.db");
        let store = Store::open(&path).unwrap();
        let ProjectAddResult::Added { project } = store
            .add_project(root.path().to_str().unwrap(), None, None, 1)
            .unwrap()
        else {
            panic!("expected a project")
        };
        let location = store
            .resolve_target(&ConversationTarget::project(project.id))
            .unwrap()
            .unwrap();
        store
            .insert_session(&Session::new(
                "one".into(),
                &location,
                ThreadOptions::default(),
                1,
            ))
            .unwrap();
        let target = ConversationTarget::session("one");
        let input = DraftInput {
            text: "queued".into(),
            ..Default::default()
        };
        let draft = store.save_draft(&target, input, 1).unwrap();
        store.hold_draft(&target, draft.revision).unwrap();

        store.conn.lock().execute_batch(
            "CREATE TEMP TRIGGER fail_clear BEFORE DELETE ON drafts BEGIN SELECT RAISE(ABORT, 'failed clear'); END;"
        ).unwrap();
        assert!(
            store
                .enqueue_draft("one", "queued", &[], &[], 2, Some(draft.revision))
                .is_err()
        );
        drop(store);
        let store = Store::open(&path).unwrap();
        assert!(store.list_queue("one").unwrap().is_empty());
        assert_eq!(store.visible_session("one").unwrap().last_sent_at, None);
        assert_eq!(store.get_draft(&target).unwrap().as_ref(), Some(&draft));
        assert_eq!(store.held_drafts(&target).unwrap(), vec![draft.clone()]);
        let item = store
            .enqueue_draft("one", "queued", &[], &[], 2, Some(draft.revision))
            .unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        assert!(store.get_draft(&target).unwrap().is_none());
        assert!(store.held_drafts(&target).unwrap().is_empty());
        assert_eq!(store.list_queue("one").unwrap(), vec![item]);
    }
}
