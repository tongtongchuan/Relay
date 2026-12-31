use rusqlite::{OptionalExtension, Row, params};

use super::{Store, json_column};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{ConversationTarget, DeliveryReceipt, DraftInput, SubmissionId};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeliveryResolution {
    Delivered,
    Cancelled,
    /// Release the claim without consuming the draft or queue item.
    Released,
}

fn row(r: &Row<'_>) -> rusqlite::Result<DeliveryReceipt> {
    Ok(DeliveryReceipt {
        client_id: r.get(0)?,
        thread_id: r.get(1)?,
        revision: r.get(2)?,
        queue_id: r.get(3)?,
    })
}

impl Store {
    pub(crate) fn receipts(&self, target: &ConversationTarget) -> CoreResult<Vec<DeliveryReceipt>> {
        let (project, thread) = match target {
            ConversationTarget::NewIndependent => (None, None),
            ConversationTarget::NewProject { project_id } => (Some(*project_id), None),
            ConversationTarget::Session { thread_id } => (None, Some(thread_id)),
        };
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT client_id, thread_id, revision, queue_id FROM delivery_receipts
             WHERE thread_id = ?2 OR (?2 IS NULL AND revision IN (
                 SELECT revision FROM drafts WHERE project_id IS ?1 AND thread_id IS NULL
                 UNION SELECT revision FROM held_drafts WHERE project_id IS ?1 AND thread_id IS NULL
             )) ORDER BY rowid",
        )?;
        Ok(stmt
            .query_map(params![project, thread], row)?
            .collect::<Result<_, _>>()?)
    }

    pub(crate) fn receipt(&self, id: &str) -> CoreResult<DeliveryReceipt> {
        self.conn.lock().query_row(
            "SELECT client_id, thread_id, revision, queue_id FROM delivery_receipts WHERE client_id=?1",
            [id], row,
        ).optional()?.ok_or_else(|| CoreError::invalid_request("Delivery already resolved"))
    }

    pub(crate) fn receipt_draft(&self, revision: i64) -> CoreResult<DraftInput> {
        Ok(self.conn.lock().query_row(
            "SELECT input_json FROM drafts WHERE revision=?1
             UNION SELECT input_json FROM held_drafts WHERE revision=?1",
            [revision],
            |r| json_column(r, 0),
        )?)
    }

    pub(crate) fn check_unsent(&self, revision: i64) -> CoreResult<()> {
        Self::check_unsent_in(&self.conn.lock(), revision)
    }

    pub(super) fn check_unsent_in(conn: &rusqlite::Connection, revision: i64) -> CoreResult<()> {
        if conn
            .prepare("SELECT 1 FROM delivery_receipts WHERE revision=?1")?
            .exists([revision])?
        {
            return Err(CoreError::new(
                codes::DELIVERY_UNCERTAIN,
                "Check the previous delivery before retrying",
            ));
        }
        Ok(())
    }

    // A durable barrier, created just before the write to Codex. Store no
    // second copy of user content, even for an unacknowledged queue claim.
    pub(crate) fn begin_delivery(
        &self,
        receipt: &DeliveryReceipt,
        first: Option<SubmissionId>,
        retry: Option<&str>,
        attempted_at: i64,
    ) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if let Some(id) = retry
            && tx.execute(
                "DELETE FROM delivery_receipts WHERE client_id=?1 AND thread_id=?2 AND revision=?3",
                params![id, receipt.thread_id, receipt.revision],
            )? != 1
        {
            return Err(CoreError::invalid_request("Delivery already resolved"));
        }
        if let Some(id) = receipt.queue_id
            && tx.execute(
                "UPDATE queue_items SET claim_id=?1 WHERE id=?2 AND thread_id=?3
                 AND claim_id IS NULL AND pause_json IS NULL AND accepted=0
                 AND id=(SELECT id FROM queue_items WHERE thread_id=?3 AND accepted=0 ORDER BY order_index,id LIMIT 1)",
                params![receipt.client_id, id, receipt.thread_id],
            )? != 1 {
            return Err(CoreError::invalid_request("Queue changed before delivery"));
        }
        if let Some(id) = first
            && tx.execute(
                "UPDATE independent_starts SET phase='uncertain'
                  WHERE submission_id=?1 AND thread_id=?2 AND phase='created'",
                params![id.to_string(), receipt.thread_id],
            )? != 1
        {
            return Err(CoreError::invalid_request("First submission changed"));
        }
        tx.execute(
            "INSERT INTO delivery_receipts(client_id,thread_id,revision,queue_id,attempted_at)
             VALUES (?1,?2,?3,?4,?5)",
            params![
                receipt.client_id,
                receipt.thread_id,
                receipt.revision,
                receipt.queue_id,
                attempted_at
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    // Acknowledge and consume only the original revision. An explicit cancel
    // also retires the submission ID, without claiming the task was sent.
    pub(crate) fn finish_delivery(
        &self,
        receipt: &DeliveryReceipt,
        resolution: DeliveryResolution,
    ) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let attempted_at = tx
            .query_row(
                "DELETE FROM delivery_receipts WHERE client_id=?1 RETURNING attempted_at",
                [&receipt.client_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| CoreError::invalid_request("Delivery already resolved"))?;
        let consume = resolution != DeliveryResolution::Released;
        if receipt.queue_id.is_some() {
            tx.execute(
                "UPDATE queue_items SET accepted=?2, claim_id=NULL WHERE claim_id=?1",
                params![receipt.client_id, consume],
            )?;
        } else if resolution == DeliveryResolution::Delivered {
            // Queues record their send time on enqueue. All other deliveries
            // use the attempt time, even if acknowledged by history much later.
            Self::record_send(&tx, &receipt.thread_id, attempted_at)?;
        }
        if let Some(revision) = receipt.revision {
            tx.execute(
                "UPDATE independent_starts SET phase=?3 WHERE thread_id=?1 AND phase='uncertain'
                 AND (submission_id=?4 OR submission_id IN (
                     SELECT json_extract(input_json,'$.submissionId') FROM drafts WHERE revision=?2
                     UNION SELECT json_extract(input_json,'$.submissionId') FROM held_drafts WHERE revision=?2
                 ))",
                 params![receipt.thread_id, revision, if consume { "accepted" } else { "created" }, receipt.client_id],
            )?;
            if consume {
                Self::consume_revision(&tx, revision)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_confirmations_preserve_send_order_with_and_without_a_draft() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .lock()
            .execute_batch(
                "INSERT INTO directories(id,path,source) VALUES (1,'sample','user');
             INSERT INTO sessions(thread_id,directory_id,created_at) VALUES ('thread',1,1);",
            )
            .unwrap();
        let target = ConversationTarget::session("thread");
        let input = DraftInput {
            text: "first".into(),
            ..Default::default()
        };
        let draft = store.save_draft(&target, input, 2).unwrap();
        let begin = |at, revision| {
            let receipt = DeliveryReceipt {
                thread_id: "thread".into(),
                client_id: uuid::Uuid::new_v4().to_string(),
                revision,
                queue_id: None,
            };
            store.begin_delivery(&receipt, None, None, at).unwrap();
            receipt
        };
        let sent = || store.visible_session("thread").unwrap().last_sent_at;
        let turn = begin(10, Some(draft.revision));
        let earlier = begin(20, None);
        let steer = begin(30, None);
        assert_eq!(sent(), None);
        for (receipt, expected) in [(turn, 10), (steer, 30), (earlier, 30)] {
            store
                .finish_delivery(&receipt, DeliveryResolution::Delivered)
                .unwrap();
            assert_eq!(sent(), Some(expected));
        }
        assert!(store.get_draft(&target).unwrap().is_none());
    }
}
