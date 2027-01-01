use rusqlite::{Connection, params};

use super::{Store, delete_setting, set_setting};
use crate::core::errors::CoreResult;
use crate::core::model::{DraftInput, Session};

// A lost response or failed registration can leave a Codex fork sharing
// the directory without a Relay session row. Set a durable keep-files flag
// before dispatch. Only its owner may remove it. A later successful fork
// cannot vouch for an earlier one with an unknown outcome.
pub(crate) struct ForkProtection(Option<String>);

pub(super) fn must_keep_files(conn: &Connection, id: i64) -> CoreResult<bool> {
    Ok(conn
        .prepare("SELECT 1 FROM settings WHERE key GLOB 'keep_fork_directory.*' AND value=?1")?
        .exists([id.to_string()])?)
}

impl ForkProtection {
    fn release(self, conn: &Connection) -> CoreResult<()> {
        if let Some(key) = self.0 {
            delete_setting(conn, &key)?;
        }
        Ok(())
    }
}

impl Store {
    // Inherited turns don't count as input. A real send already leaves a
    // record, so only forks edited before their first input need a marker.
    pub(crate) fn fork_awaits_input(&self, session: &Session) -> bool {
        if session.forked_from.is_none() || session.last_sent_at.is_some() {
            return false;
        }
        self.conn
            .lock()
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM fork_goal_activations WHERE thread_id=?1)",
                [&session.thread_id],
                |row| row.get(0),
            )
            .unwrap_or_else(|error| {
                log::warn!("Could not check fork Goal activation: {error}");
                true
            })
    }

    pub(crate) fn record_fork_goal_activation(&self, thread_id: &str) -> CoreResult<()> {
        self.conn.lock().execute(
            "INSERT INTO fork_goal_activations(thread_id) VALUES (?1) ON CONFLICT DO NOTHING",
            [thread_id],
        )?;
        Ok(())
    }

    pub(crate) fn protect_fork(&self, source: &Session) -> CoreResult<ForkProtection> {
        let Some(id) = source.directory_id else {
            return Ok(ForkProtection(None));
        };
        let key = format!("keep_fork_directory.{}", uuid::Uuid::new_v4());
        set_setting(&self.conn.lock(), &key, &id.to_string())?;
        Ok(ForkProtection(Some(key)))
    }

    pub(crate) fn fork_rejected(&self, protection: ForkProtection) -> CoreResult<()> {
        protection.release(&self.conn.lock())
    }

    // Publish the new session and any carried input together, before the
    // sidebar or an open can observe a blank editor.
    pub(crate) fn insert_fork(
        &self,
        session: &Session,
        input: Option<&DraftInput>,
        protection: ForkProtection,
    ) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        Self::insert_session_in(&tx, session)?;
        if let Some(input) = input {
            tx.execute(
                "INSERT INTO drafts (thread_id, input_json, updated_at) VALUES (?1, ?2, ?3)",
                params![
                    session.thread_id,
                    serde_json::to_string(input)?,
                    session.created_at
                ],
            )?;
        }
        protection.release(&tx)?;
        tx.commit()?;
        Ok(())
    }
}
