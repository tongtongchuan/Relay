use std::collections::HashMap;

use rusqlite::params;

use super::{Store, json_column};
use crate::core::errors::CoreResult;
use crate::core::history::{ResolvedRequest, TurnBoundary};

impl Store {
    // RPC IDs are local to a connection and can be reused. Each resolution
    // has its own row, ordered by insertion even within the same millisecond.
    pub(crate) fn record_resolution(
        &self,
        thread_id: &str,
        turn_id: &str,
        resolution: ResolvedRequest,
    ) -> CoreResult<()> {
        self.conn.lock().execute(
            "INSERT INTO resolved_requests(thread_id,turn_id,resolution_json) VALUES (?1,?2,?3)",
            params![thread_id, turn_id, serde_json::to_string(&resolution)?],
        )?;
        Ok(())
    }

    // Only decorate existing Codex turns. Never append cached rows to a
    // live list, which can also include resolutions that failed to persist.
    pub(crate) fn restore_resolutions(&self, thread_id: &str, turns: &mut [TurnBoundary]) {
        let mut missing: HashMap<_, _> = turns
            .iter_mut()
            .filter(|turn| turn.resolved.is_empty())
            .map(|turn| (turn.id.as_str(), &mut turn.resolved))
            .collect();
        if missing.is_empty() {
            return;
        }
        let conn = self.conn.lock();
        let result = conn
            .prepare_cached(
                "SELECT turn_id,resolution_json FROM resolved_requests WHERE thread_id=?1 ORDER BY id",
            )
            .and_then(|mut stmt| {
                let mut rows = stmt.query([thread_id])?;
                while let Some(row) = rows.next()? {
                    let id: String = row.get(0)?;
                    if let Some(list) = missing.get_mut(id.as_str())
                        && let Ok(resolution) = json_column(row, 1)
                    {
                        list.push(resolution);
                    }
                }
                Ok(())
            });
        if result.is_err() {
            // A partial list would look complete on retry. Only these
            // initially empty lists were touched by the failed read.
            for list in missing.values_mut() {
                list.clear();
            }
            log::warn!("Could not restore request history");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::protocol::Turn;
    use crate::core::history::{RequestCategory, RequestOutcome};
    use crate::core::model::{ConversationTarget, ProjectAddResult, Session, ThreadOptions};

    #[test]
    fn resolutions_are_ordered_scoped_and_deleted_with_sessions() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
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
        for thread_id in ["a", "b"] {
            store
                .insert_session(&Session::new(
                    thread_id.into(),
                    &location,
                    ThreadOptions::default(),
                    1,
                ))
                .unwrap();
        }
        let accepted = ResolvedRequest {
            category: RequestCategory::Command,
            outcome: RequestOutcome::Accepted,
        };
        let declined = ResolvedRequest {
            outcome: RequestOutcome::Declined,
            ..accepted
        };
        store.record_resolution("a", "one", accepted).unwrap();
        store.conn.lock().execute(
            "INSERT INTO resolved_requests(thread_id,turn_id,resolution_json) VALUES ('a','one','invalid')",
            [],
        ).unwrap();
        store.record_resolution("a", "one", accepted).unwrap();
        store.record_resolution("a", "one", declined).unwrap();
        store.record_resolution("a", "absent", declined).unwrap();
        store.record_resolution("b", "one", declined).unwrap();

        let history = |thread: &str| {
            let mut turns = ["one", "two"].map(|id| {
                TurnBoundary::from(&Turn {
                    id: id.into(),
                    ..Turn::default()
                })
            });
            store.restore_resolutions(thread, &mut turns);
            store.restore_resolutions(thread, &mut turns);
            assert!(turns[1].resolved.is_empty());
            turns[0].resolved.clone()
        };
        assert_eq!(history("a"), [accepted, accepted, declined]);
        store.conn.lock().execute(
            "INSERT INTO resolved_requests(thread_id,turn_id,resolution_json) VALUES ('a',x'FF','{}')",
            [],
        ).unwrap();
        assert!(history("a").is_empty());
        store
            .conn
            .lock()
            .execute(
                "DELETE FROM resolved_requests WHERE thread_id='a' AND turn_id=x'FF'",
                [],
            )
            .unwrap();
        assert_eq!(history("a"), [accepted, accepted, declined]);
        store.delete_session("a").unwrap();
        assert!(history("a").is_empty());
        assert_eq!(history("b"), [declined]);
        assert!(store.record_resolution("a", "one", accepted).is_err());
    }
}
