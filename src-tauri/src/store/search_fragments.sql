CREATE TABLE search_fragments (
    id INTEGER PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES search_threads(thread_id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    turn_id TEXT NOT NULL,
    item_id TEXT NOT NULL,
    attachment_index INTEGER,
    display TEXT NOT NULL,
    folded TEXT NOT NULL,
    UNIQUE(thread_id, ordinal)
);

CREATE VIRTUAL TABLE search_fts USING fts5(
    folded, content='search_fragments', content_rowid='id', tokenize='trigram case_sensitive 1'
);
CREATE TRIGGER search_insert AFTER INSERT ON search_fragments BEGIN
    INSERT INTO search_fts(rowid, folded) VALUES (new.id, new.folded);
END;
CREATE TRIGGER search_delete AFTER DELETE ON search_fragments BEGIN
    INSERT INTO search_fts(search_fts, rowid, folded) VALUES ('delete', old.id, old.folded);
END;
CREATE TRIGGER search_replace AFTER UPDATE OF folded ON search_fragments WHEN old.folded<>new.folded BEGIN
    INSERT INTO search_fts(search_fts, rowid, folded) VALUES ('delete', old.id, old.folded);
    INSERT INTO search_fts(rowid, folded) VALUES (new.id, new.folded);
END;
