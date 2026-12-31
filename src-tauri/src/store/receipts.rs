use rusqlite::{OptionalExtension, Row, params};

use super::{Store, json_column};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{ConversationTarget, DeliveryReceipt, DraftInput, SubmissionId};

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
        if self
            .conn
            .lock()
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
        tx.execute("INSERT INTO delivery_receipts(client_id,thread_id,revision,queue_id) VALUES (?1,?2,?3,?4)",
            params![receipt.client_id, receipt.thread_id, receipt.revision, receipt.queue_id])?;
        tx.commit()?;
        Ok(())
    }

    // Acknowledge and consume only the original revision. An explicit cancel
    // also retires the submission ID, without claiming the task was sent.
    pub(crate) fn finish_delivery(
        &self,
        receipt: &DeliveryReceipt,
        consume: bool,
        delivered: bool,
    ) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if tx.execute(
            "DELETE FROM delivery_receipts WHERE client_id=?1",
            [&receipt.client_id],
        )? != 1
        {
            return Err(CoreError::invalid_request("Delivery already resolved"));
        }
        if receipt.queue_id.is_some() {
            tx.execute(
                "UPDATE queue_items SET accepted=?2, claim_id=NULL WHERE claim_id=?1",
                params![receipt.client_id, consume],
            )?;
        }
        if let Some(revision) = receipt.revision {
            let changed = tx.execute(
                "UPDATE independent_starts SET phase=?3 WHERE thread_id=?1 AND phase='uncertain'
                 AND (submission_id=?4 OR submission_id IN (
                     SELECT json_extract(input_json,'$.submissionId') FROM drafts WHERE revision=?2
                     UNION SELECT json_extract(input_json,'$.submissionId') FROM held_drafts WHERE revision=?2
                 ))",
                 params![receipt.thread_id, revision, if consume { "accepted" } else { "created" }, receipt.client_id],
            )?;
            if changed > 0 && delivered {
                Self::record_send(&tx, &receipt.thread_id, super::now_ms())?;
            }
            if consume {
                Self::consume_revision(&tx, revision)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
