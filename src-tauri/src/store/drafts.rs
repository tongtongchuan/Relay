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
        self.conn.lock().query_row(
            "SELECT revision, input_json, updated_at FROM drafts WHERE project_id IS ?1 AND thread_id IS ?2",
            keys(target),
            |row| Ok(Draft {
                target: target.clone(),
                revision: row.get(0)?,
                input: json_column(row, 1)?,
                updated_at: row.get(2)?,
            }),
        ).optional().map_err(Into::into)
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
        let revision = self.conn.lock().query_row(
            "INSERT OR REPLACE INTO drafts (project_id, thread_id, input_json, updated_at)
             VALUES (?1, ?2, ?3, ?4) RETURNING revision",
            params![project, thread, serde_json::to_string(&input)?, now],
            |row| row.get(0),
        )?;
        Ok(Draft {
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
