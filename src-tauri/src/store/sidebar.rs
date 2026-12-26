use rusqlite::{Connection, params};

use super::{Store, now_ms};
use crate::core::errors::{CoreError, CoreResult};
use crate::core::model::{SessionScope, SidebarChange};

// Resolve both ends against the current visible order inside the transaction.
// A stale drop must never re-pin an archived thread or reveal a removed project.
fn move_to<T: PartialEq>(ids: &mut Vec<T>, from: &T, to: &T) -> CoreResult<()> {
    let position = |id: &T| {
        ids.iter()
            .position(|v| v == id)
            .ok_or_else(|| CoreError::invalid_request("Sidebar item is no longer available"))
    };
    let (start, end) = (position(from)?, position(to)?);
    let id = ids.remove(start);
    ids.insert(end, id);
    Ok(())
}

impl Store {
    pub(super) fn record_send(conn: &Connection, id: &str, at: i64) -> CoreResult<()> {
        if conn.execute(
            "UPDATE sessions SET last_sent_at=?2 WHERE thread_id=?1",
            params![id, at],
        )? != 1
        {
            return Err(CoreError::not_found("Thread", id));
        }
        Ok(())
    }

    pub(crate) fn touch_session_sent(&self, id: &str) -> CoreResult<()> {
        Self::record_send(&self.conn.lock(), id, now_ms())
    }

    pub(crate) fn change_sidebar(&self, change: &SidebarChange) -> CoreResult<Vec<SessionScope>> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut scopes = Vec::new();
        match change {
            SidebarChange::Pin { thread_id, pinned } => {
                let project_id: Option<i64> = tx
                    .query_row(
                        "UPDATE sessions SET pin_order=CASE WHEN ?2 THEN
                       COALESCE(pin_order, (SELECT COALESCE(MAX(pin_order), 0)+1 FROM sessions)) END
                     WHERE thread_id=?1 AND archived_at IS NULL AND missing=0
                       AND thread_id IN (SELECT thread_id FROM visible_sessions)
                     RETURNING project_id",
                        params![thread_id, pinned],
                        |row| row.get(0),
                    )
                    .map_err(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => {
                            CoreError::not_found("Active thread", thread_id)
                        }
                        other => other.into(),
                    })?;
                scopes.push(scope(project_id));
            }
            SidebarChange::MovePin {
                thread_id,
                target_id,
            } => {
                let pins = tx
                    .prepare(
                        "SELECT thread_id, project_id, pin_order FROM visible_sessions
                     WHERE archived_at IS NULL AND pin_order IS NOT NULL
                     ORDER BY pin_order DESC, thread_id",
                    )?
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<i64>>(1)?,
                            row.get::<_, i64>(2)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                let mut ids = pins.iter().map(|(id, ..)| id.clone()).collect();
                move_to(&mut ids, thread_id, target_id)?;
                let mut update =
                    tx.prepare("UPDATE sessions SET pin_order=?2 WHERE thread_id=?1")?;
                for ((previous, owner, rank), id) in pins.into_iter().zip(ids) {
                    if previous != id {
                        update.execute(params![id, rank])?;
                        let changed = scope(owner);
                        if !scopes.contains(&changed) {
                            scopes.push(changed);
                        }
                    }
                }
            }
            SidebarChange::MoveProject {
                project_id,
                target_id,
            } => {
                let mut ids = tx
                    .prepare("SELECT id FROM projects WHERE removed_at IS NULL ORDER BY sort_order DESC, id DESC")?
                    .query_map([], |row| row.get::<_, i64>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                move_to(&mut ids, project_id, target_id)?;
                let mut update = tx.prepare("UPDATE projects SET sort_order=?2 WHERE id=?1")?;
                for (rank, id) in ids.into_iter().rev().enumerate() {
                    update.execute(params![id, rank as i64 + 1])?;
                }
            }
        }
        tx.commit()?;
        Ok(scopes)
    }
}

fn scope(owner: Option<i64>) -> SessionScope {
    match owner {
        Some(project_id) => SessionScope::Project { project_id },
        None => SessionScope::Independent,
    }
}
