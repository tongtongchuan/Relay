use rusqlite::{OptionalExtension, params};

use super::{Store, json_column};
use crate::core::errors::{CoreError, CoreResult};
use crate::core::model::{ConversationTarget, Draft, DraftInput, FirstDelivery};

fn keys(target: &ConversationTarget) -> (Option<i64>, Option<&str>) {
    match target {
        ConversationTarget::NewIndependent => (None, None),
        ConversationTarget::NewProject { project_id } => (Some(*project_id), None),
        ConversationTarget::Session { thread_id } => (None, Some(thread_id)),
    }
}

// Replacing and clearing the editor must both retain the payload referenced by
// a pending delivery. An explicit hold during submission may have won the race.
fn hold_pending(tx: &rusqlite::Transaction<'_>, target: &ConversationTarget) -> CoreResult<()> {
    tx.execute(
        "INSERT INTO held_drafts(revision,project_id,thread_id,input_json,updated_at)
         SELECT revision,project_id,thread_id,input_json,updated_at FROM drafts
         WHERE project_id IS ?1 AND thread_id IS ?2
           AND revision IN (SELECT revision FROM delivery_receipts)
         ON CONFLICT(revision) DO NOTHING",
        keys(target),
    )?;
    Ok(())
}

impl Store {
    // The sidebar only needs keys, never the text or attachment snapshots.
    pub fn draft_targets(&self) -> CoreResult<Vec<ConversationTarget>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT project_id, thread_id FROM (
                 SELECT project_id, thread_id FROM drafts
                 UNION SELECT project_id, thread_id FROM held_drafts
             ) WHERE (project_id IS NULL OR project_id IN (SELECT id FROM projects WHERE removed_at IS NULL))
               AND (thread_id IS NULL OR thread_id IN (SELECT thread_id FROM visible_sessions WHERE missing=0))"
        )?;
        Ok(stmt
            .query_map([], |row| {
                Ok(
                    match (
                        row.get::<_, Option<i64>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                    ) {
                        (Some(project_id), _) => ConversationTarget::NewProject { project_id },
                        (_, Some(thread_id)) => ConversationTarget::Session { thread_id },
                        _ => ConversationTarget::NewIndependent,
                    },
                )
            })?
            .collect::<Result<_, _>>()?)
    }

    // Copy only the still-current revision. If acknowledgement wins this race
    // there is nothing to preserve. Otherwise it consumes both copies.
    pub fn hold_draft(&self, target: &ConversationTarget, revision: i64) -> CoreResult<()> {
        let (project, thread) = keys(target);
        self.conn.lock().execute(
            "INSERT INTO held_drafts(revision,project_id,thread_id,input_json,updated_at)
             SELECT revision,project_id,thread_id,input_json,updated_at FROM drafts
             WHERE project_id IS ?1 AND thread_id IS ?2 AND revision=?3
             ON CONFLICT(revision) DO NOTHING",
            params![project, thread, revision],
        )?;
        Ok(())
    }

    // Recovery copies never occupy the active editor or reuse a delivery
    // identity. Negative keys cannot collide with positive draft revisions.
    pub(crate) fn recover_inputs(
        &self,
        target: &ConversationTarget,
        inputs: impl Iterator<Item = DraftInput>,
    ) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (project, thread) = keys(target);
        let mut revision: i64 = tx.query_row(
            "SELECT MIN(0, COALESCE(MIN(revision), 0)) FROM held_drafts",
            [],
            |row| row.get(0),
        )?;
        for mut input in inputs {
            input.submission_id = None;
            input.options = Default::default();
            revision -= 1;
            tx.execute(
                "INSERT INTO held_drafts(revision,project_id,thread_id,input_json,updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    revision,
                    project,
                    thread,
                    serde_json::to_string(&input)?,
                    crate::codex::mapping::now_ms()
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn held_drafts(&self, target: &ConversationTarget) -> CoreResult<Vec<Draft>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT h.revision, h.input_json, h.updated_at, r.client_id FROM held_drafts h
             LEFT JOIN delivery_receipts r ON r.revision=h.revision
             WHERE h.project_id IS ?1 AND h.thread_id IS ?2 ORDER BY h.revision DESC",
        )?;
        Ok(stmt
            .query_map(keys(target), |row| {
                Ok(Draft {
                    recovery: None,
                    held_receipt_id: row.get(3)?,
                    target: target.clone(),
                    revision: row.get(0)?,
                    input: json_column(row, 1)?,
                    updated_at: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    pub fn discard_held_draft(&self, target: &ConversationTarget, revision: i64) -> CoreResult<()> {
        let (project, thread) = keys(target);
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_unsent_in(&tx, revision)?;
        tx.execute(
            "DELETE FROM held_drafts WHERE project_id IS ?1 AND thread_id IS ?2 AND revision=?3",
            params![project, thread, revision],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_draft(&self, target: &ConversationTarget) -> CoreResult<Option<Draft>> {
        let conn = self.conn.lock();
        let mut draft = conn.query_row(
            "SELECT revision, input_json, updated_at FROM drafts WHERE project_id IS ?1 AND thread_id IS ?2",
            keys(target),
            |row| Ok(Draft {
                recovery: None,
                held_receipt_id: None,
                target: target.clone(),
                revision: row.get(0)?,
                input: json_column(row, 1)?,
                updated_at: row.get(2)?,
            }),
        ).optional()?;
        if *target == ConversationTarget::NewIndependent
            && let Some(value) = &mut draft
            && let Some(id) = value.input.submission_id
            && let Some(start) = Self::first_start_in(&conn, id)?
        {
            value.recovery = Some(start.recovery());
        }
        Ok(draft)
    }

    pub fn save_draft(
        &self,
        target: &ConversationTarget,
        mut input: DraftInput,
        now: i64,
    ) -> CoreResult<Draft> {
        let (project, thread) = keys(target);
        if thread.is_some() && !input.options.is_default() {
            return Err(CoreError::invalid_request(
                "Existing conversations own their thread options",
            ));
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut recovery = None;
        if let Some(id) = input.submission_id {
            if *target != ConversationTarget::NewIndependent {
                return Err(CoreError::invalid_request("Invalid draft submission"));
            }
            recovery = Self::first_start_in(&tx, id)?.map(|start| start.recovery());
            let phase = recovery.as_ref().map(|receipt| receipt.phase);
            if phase == Some(FirstDelivery::Accepted) {
                return Err(CoreError::new(
                    crate::core::errors::codes::ALREADY_SENT,
                    "The first message has already been sent",
                ));
            }
            if phase == Some(FirstDelivery::Allocated) && input.options.approval_preset.is_none() {
                // A text edit may have been queued before the empty thread was
                // detached. Null still inherits the pinned preset. An explicit
                // change, including AppDefault, supersedes it.
                input.options.approval_preset = tx
                    .query_row(
                        "SELECT json_quote(json_extract(input_json,'$.options.approvalPreset'))
                     FROM drafts WHERE project_id IS NULL AND thread_id IS NULL
                       AND json_extract(input_json,'$.submissionId')=?1",
                        [id.to_string()],
                        |row| json_column(row, 0),
                    )
                    .optional()?
                    .flatten();
            }
        }
        // Caret and settings changes cannot create a fresh sendable copy of
        // a message whose delivery is still unknown. Keep a displaced draft
        // available for an explicit retry without copying it into the receipt.
        let pending: Option<(i64, DraftInput)> = tx
            .query_row(
                "SELECT d.revision, d.input_json FROM drafts d
             JOIN delivery_receipts r ON d.revision=r.revision
             WHERE d.project_id IS ?1 AND d.thread_id IS ?2
               AND NOT EXISTS (SELECT 1 FROM held_drafts h WHERE h.revision=d.revision)",
                params![project, thread],
                |row| Ok((row.get(0)?, json_column(row, 1)?)),
            )
            .optional()?;
        if let Some((revision, previous)) = pending {
            if previous.submission_id == input.submission_id
                && previous.text.trim() == input.text.trim()
                && previous.attachments == input.attachments
                && previous.references == input.references
            {
                // A caret or options edit cannot change the submitted command.
                input.start_goal = previous.start_goal;
                tx.execute(
                    "UPDATE drafts SET input_json=?2,updated_at=?3 WHERE revision=?1",
                    params![revision, serde_json::to_string(&input)?, now],
                )?;
                tx.commit()?;
                return Ok(Draft {
                    recovery,
                    held_receipt_id: None,
                    target: target.clone(),
                    revision,
                    input,
                    updated_at: now,
                });
            }
            hold_pending(&tx, target)?;
        }
        let revision = tx.query_row(
            "INSERT OR REPLACE INTO drafts (project_id, thread_id, input_json, updated_at)
             VALUES (?1, ?2, ?3, ?4) RETURNING revision",
            params![project, thread, serde_json::to_string(&input)?, now],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(Draft {
            recovery,
            held_receipt_id: None,
            target: target.clone(),
            revision,
            input,
            updated_at: now,
        })
    }

    pub(super) fn consume_revision(
        tx: &rusqlite::Transaction<'_>,
        revision: i64,
    ) -> CoreResult<()> {
        // Revisions are globally unique, including after a clear and re-save.
        tx.execute("DELETE FROM drafts WHERE revision=?1", [revision])?;
        tx.execute("DELETE FROM held_drafts WHERE revision=?1", [revision])?;
        Ok(())
    }

    pub(crate) fn clear_submitted_draft(&self, draft: &Draft) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        Self::consume_revision(&tx, draft.revision)?;
        tx.commit()?;
        Ok(())
    }

    pub fn clear_draft(&self, target: &ConversationTarget) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        hold_pending(&tx, target)?;
        tx.execute(
            "DELETE FROM drafts WHERE project_id IS ?1 AND thread_id IS ?2",
            keys(target),
        )?;
        tx.commit()?;
        Ok(())
    }
}
