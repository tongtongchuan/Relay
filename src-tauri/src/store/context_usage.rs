use rusqlite::{OptionalExtension, params};

use super::Store;
use crate::core::errors::CoreResult;
use crate::core::model::{ContextSource, ContextUsage, TurnUsage};

impl Store {
    pub(crate) fn context_usage(&self, thread_id: &str) -> CoreResult<Option<TurnUsage>> {
        Ok(self
            .conn
            .lock()
            .query_row(
                "SELECT turn_id, used, capacity FROM context_usage WHERE thread_id=?1",
                [thread_id],
                |row| {
                    Ok(TurnUsage {
                        turn_id: row.get(0)?,
                        usage: ContextUsage {
                            used: row.get(1)?,
                            capacity: row.get(2)?,
                            source: ContextSource::Historical,
                        },
                    })
                },
            )
            .optional()?)
    }

    pub(crate) fn set_context_usage(
        &self,
        thread_id: &str,
        reading: Option<&TurnUsage>,
    ) -> CoreResult<()> {
        let conn = self.conn.lock();
        if let Some(reading) = reading {
            conn.execute(
                "INSERT OR REPLACE INTO context_usage(thread_id, turn_id, used, capacity)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    thread_id,
                    reading.turn_id,
                    reading.usage.used,
                    reading.usage.capacity
                ],
            )?;
        } else {
            conn.execute("DELETE FROM context_usage WHERE thread_id=?1", [thread_id])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{ConversationTarget, ProjectAddResult, Session, ThreadOptions};
    use crate::store::home::Selection;

    #[test]
    fn usage_is_local_to_the_registered_session_and_codex_home() {
        let data = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let project_dir = tempfile::tempdir().unwrap();
        let open = |home: &tempfile::TempDir| {
            Store::open_desktop(data.path(), Selection::Choose(home.path().into())).unwrap()
        };
        let store = open(&first);
        let ProjectAddResult::Added { project } = store
            .add_project(project_dir.path().to_str().unwrap(), None, None, 1)
            .unwrap()
        else {
            panic!("new project")
        };
        let location = store
            .resolve_target(&ConversationTarget::project(project.id))
            .unwrap()
            .unwrap();
        let session = Session::new("thread".into(), &location, ThreadOptions::default(), 2);
        let reading = TurnUsage {
            turn_id: "turn".into(),
            usage: ContextUsage {
                used: 123,
                capacity: None,
                source: ContextSource::Live,
            },
        };
        store.insert_session(&session).unwrap();
        store.set_context_usage("thread", Some(&reading)).unwrap();
        drop(store);
        assert!(open(&second).context_usage("thread").unwrap().is_none());
        let store = open(&first);
        let saved = store.context_usage("thread").unwrap().unwrap();
        assert_eq!(
            saved.usage,
            ContextUsage {
                source: ContextSource::Historical,
                ..reading.usage
            }
        );
        store.delete_session("thread").unwrap();
        assert!(store.context_usage("thread").unwrap().is_none());
        assert!(store.set_context_usage("thread", Some(&reading)).is_err());
    }
}
