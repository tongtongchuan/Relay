use rusqlite::{Row, params};

use super::{Store, decode_attachments, encode_attachments, json_column, optional_json};
use crate::core::errors::CoreResult;
use crate::core::model::{
    Attachment, ConversationTarget, QueueContext, QueuePause, QueuedMessage, ReferenceSnapshot,
};

fn queue_from_row(row: &Row<'_>) -> rusqlite::Result<(QueuedMessage, String)> {
    let attachments_json: String = row.get(3)?;
    let pause = optional_json(row, 8)?;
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
            held_for_images: pause == Some(QueuePause::Images),
            pause,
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

    pub(crate) fn discard_queues(&self) -> CoreResult<()> {
        self.conn.lock().execute("DELETE FROM queue_items", [])?;
        Ok(())
    }

    pub(crate) fn has_queued_messages(&self) -> CoreResult<bool> {
        Ok(self
            .conn
            .lock()
            .prepare("SELECT 1 FROM queue_items WHERE accepted=0")?
            .exists([])?)
    }

    pub(crate) fn pause_queue(&self, thread_id: &str, pause: &QueuePause) -> CoreResult<()> {
        self.conn.lock().execute(
            "UPDATE queue_items SET pause_json=?2 WHERE thread_id=?1 AND accepted=0",
            params![thread_id, serde_json::to_string(pause)?],
        )?;
        Ok(())
    }

    pub(crate) fn resume_queue(
        &self,
        thread_id: &str,
        confirmed: Option<&QueueContext>,
    ) -> CoreResult<()> {
        // Confirmations are bound to the exact warning we showed. A further
        // directory or policy change requires a fresh user decision.
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if let Some(context) = confirmed {
            let warning = QueuePause::Configuration {
                context: context.clone(),
            };
            tx.execute(
                "UPDATE queue_items SET context_json=?2 WHERE thread_id=?1 AND pause_json=?3",
                params![
                    thread_id,
                    serde_json::to_string(context)?,
                    serde_json::to_string(&warning)?
                ],
            )?;
        }
        tx.execute(
            "UPDATE queue_items SET pause_json=NULL WHERE thread_id=?1 AND accepted=0",
            [thread_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn queue_context(&self, item_id: i64) -> CoreResult<Option<QueueContext>> {
        Ok(self.conn.lock().query_row(
            "SELECT context_json FROM queue_items WHERE id=?1",
            [item_id],
            |row| optional_json(row, 0),
        )?)
    }

    pub fn list_queue(&self, thread_id: &str) -> CoreResult<Vec<QueuedMessage>> {
        self.cleanup_queue(thread_id);
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, text, attachments_json, created_at, order_index, claim_id IS NOT NULL, references_json, pause_json \
             FROM queue_items WHERE thread_id = ?1 AND accepted = 0 ORDER BY order_index ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![thread_id], queue_from_row)?;
        let mut queue = Vec::new();
        for row in rows {
            let (mut item, json) = row?;
            item.attachments = decode_attachments(&json)?;
            item.held_for_images &= !item.attachments.is_empty();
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
        let location = self.resolve_target(&ConversationTarget::session(thread_id))?;
        let preset = self.visible_session(thread_id)?.options.approval_preset;
        let context = location.map(|location| QueueContext {
            cwd: location.cwd,
            roots: location.available_roots,
            approval_preset: preset,
        });
        let context = context.as_ref().map(serde_json::to_string).transpose()?;
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let next_order: i64 = tx.query_row(
            "SELECT COALESCE(MAX(order_index), -1) + 1 FROM queue_items WHERE thread_id = ?1",
            params![thread_id],
            |row| row.get(0),
        )?;
        tx.execute(
            "INSERT INTO queue_items (thread_id, text, attachments_json, created_at, order_index, references_json, context_json, pause_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7,
              (SELECT pause_json FROM queue_items WHERE thread_id=?1 AND accepted=0 ORDER BY order_index,id LIMIT 1))",
            params![thread_id, text, json, now, next_order, serde_json::to_string(references)?,context],
        )?;
        let id = tx.last_insert_rowid();
        let pause = tx.query_row(
            "SELECT pause_json FROM queue_items WHERE id=?1",
            [id],
            |row| optional_json(row, 0),
        )?;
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
            held_for_images: !attachments.is_empty() && pause == Some(QueuePause::Images),
            pause,
        })
    }

    pub fn remove_queue_item(&self, thread_id: &str, id: i64) -> CoreResult<bool> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let changed = tx.execute(
            "DELETE FROM queue_items WHERE thread_id = ?1 AND id = ?2 AND accepted=0",
            params![thread_id, id],
        )?;
        if changed > 0 {
            tx.execute(
                "DELETE FROM delivery_receipts WHERE thread_id=?1 AND queue_id=?2",
                params![thread_id, id],
            )?;
        }
        tx.commit()?;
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
