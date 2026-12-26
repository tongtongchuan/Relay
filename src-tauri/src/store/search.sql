-- A ticket identifies one read of one registration. A remove/restore cycle
-- invalidates a reader even if the Codex ID and project ID are reused.
CREATE TABLE search_threads (
    thread_id TEXT PRIMARY KEY REFERENCES sessions(thread_id) ON DELETE CASCADE,
    ticket BLOB NOT NULL DEFAULT (randomblob(16)),
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','ready','failed')),
    title TEXT NOT NULL DEFAULT '',
    updated_at INTEGER
);

CREATE TRIGGER search_register AFTER INSERT ON sessions WHEN new.missing=0 BEGIN
    INSERT INTO search_threads(thread_id)
        SELECT thread_id FROM visible_sessions WHERE thread_id=new.thread_id;
END;
CREATE TRIGGER search_availability AFTER UPDATE OF missing ON sessions WHEN old.missing<>new.missing BEGIN
    DELETE FROM search_threads WHERE thread_id=new.thread_id;
    INSERT INTO search_threads(thread_id)
        SELECT thread_id FROM visible_sessions WHERE thread_id=new.thread_id AND missing=0;
END;
CREATE TRIGGER search_project AFTER UPDATE OF removed_at ON projects WHEN old.removed_at IS NOT new.removed_at BEGIN
    DELETE FROM search_threads WHERE thread_id IN (SELECT thread_id FROM sessions WHERE project_id=new.id);
    INSERT INTO search_threads(thread_id)
        SELECT thread_id FROM visible_sessions WHERE project_id=new.id AND missing=0;
END;

INSERT INTO search_threads(thread_id) SELECT thread_id FROM visible_sessions WHERE missing=0;

-- If paging crossed an archive boundary, retry against the new state.
-- Completed cuts remain valid and visibility always follows the catalog.
CREATE TRIGGER search_archive AFTER UPDATE OF archived_at ON sessions WHEN old.archived_at IS NOT new.archived_at BEGIN
    UPDATE search_threads SET state='pending', ticket=randomblob(16)
        WHERE thread_id=new.thread_id AND state<>'ready';
END;
