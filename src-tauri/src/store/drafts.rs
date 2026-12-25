use rusqlite::{OptionalExtension, params};

use super::{Store, json_column};
use crate::core::errors::{CoreError, CoreResult};
use crate::core::model::{ConversationTarget, Draft, DraftInput};

fn keys(target: &ConversationTarget) -> (Option<i64>, Option<&str>) {
    match target {
        ConversationTarget::NewIndependent => (None, None),
        ConversationTarget::NewProject { project_id } => (Some(*project_id), None),
        ConversationTarget::Session { thread_id } => (None, Some(thread_id)),
    }
}

impl Store {
    pub fn get_draft(&self, target: &ConversationTarget) -> CoreResult<Option<Draft>> {
        let mut draft = self.conn.lock().query_row(
            "SELECT revision, input_json, updated_at FROM drafts WHERE project_id IS ?1 AND thread_id IS ?2",
            keys(target),
            |row| Ok(Draft {
                recovery: None,
                recovery_thread_id: None,
                target: target.clone(),
                revision: row.get(0)?,
                input: json_column(row, 1)?,
                updated_at: row.get(2)?,
            }),
        ).optional()?;
        if *target == ConversationTarget::NewIndependent
            && let Some(value) = &mut draft
            && let Some(id) = &value.input.submission_id
            && let Some(start) = self.first_start(id)?
        {
            value.recovery = Some(start.phase);
            value.recovery_thread_id = start.thread_id;
        }
        Ok(draft)
    }

    pub fn save_draft(
        &self,
        target: &ConversationTarget,
        input: DraftInput,
        now: i64,
    ) -> CoreResult<Draft> {
        let (project, thread) = keys(target);
        if thread.is_some() && !input.options.is_default() {
            return Err(CoreError::invalid_request(
                "Existing conversations own their thread options",
            ));
        }
        let start = input
            .submission_id
            .as_deref()
            .map(|id| self.first_start(id))
            .transpose()?
            .flatten();
        let conn = self.conn.lock();
        if let Some(id) = &input.submission_id {
            if *target != ConversationTarget::NewIndependent || uuid::Uuid::parse_str(id).is_err() {
                return Err(CoreError::invalid_request("Invalid draft submission"));
            }
            if conn
                .prepare(
                    "SELECT 1 FROM independent_starts WHERE submission_id=?1 AND phase='accepted'",
                )?
                .exists([id])?
            {
                return Err(CoreError::new(
                    crate::core::errors::codes::ALREADY_SENT,
                    "The first message has already been sent",
                ));
            }
        }
        let revision = conn.query_row(
            "INSERT OR REPLACE INTO drafts (project_id, thread_id, input_json, updated_at)
             VALUES (?1, ?2, ?3, ?4) RETURNING revision",
            params![project, thread, serde_json::to_string(&input)?, now],
            |row| row.get(0),
        )?;
        Ok(Draft {
            recovery: start.as_ref().map(|start| start.phase),
            recovery_thread_id: start.and_then(|start| start.thread_id),
            target: target.clone(),
            revision,
            input,
            updated_at: now,
        })
    }

    pub(crate) fn clear_submitted_draft(&self, draft: &Draft) -> CoreResult<()> {
        let (project, thread) = keys(&draft.target);
        self.conn.lock().execute(
            "DELETE FROM drafts WHERE project_id IS ?1 AND thread_id IS ?2 AND revision = ?3",
            params![project, thread, draft.revision],
        )?;
        Ok(())
    }

    pub fn clear_draft(&self, target: &ConversationTarget) -> CoreResult<()> {
        self.conn.lock().execute(
            "DELETE FROM drafts WHERE project_id IS ?1 AND thread_id IS ?2",
            keys(target),
        )?;
        Ok(())
    }
}
