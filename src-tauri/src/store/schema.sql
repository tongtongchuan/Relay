CREATE TABLE projects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    display_name TEXT NOT NULL CHECK (trim(display_name) <> ''),
    added_at INTEGER NOT NULL,
    sort_order INTEGER NOT NULL,
    removed_at INTEGER,
    folder_revision INTEGER NOT NULL DEFAULT 1 CHECK (folder_revision > 0),
    primary_folder_id TEXT NOT NULL,
    FOREIGN KEY (id, primary_folder_id) REFERENCES project_folders(project_id, id)
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE project_folders (
    id TEXT PRIMARY KEY NOT NULL,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path TEXT NOT NULL CHECK (path <> ''),
    UNIQUE (project_id, id),
    UNIQUE (project_id, path)
);

CREATE TABLE directories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE CHECK (path <> ''),
    source TEXT NOT NULL CHECK (source IN ('relay', 'user'))
);

CREATE TABLE sessions (
    thread_id TEXT PRIMARY KEY NOT NULL CHECK (trim(thread_id) <> ''),
    project_id INTEGER REFERENCES projects(id),
    directory_id INTEGER REFERENCES directories(id),
    forked_from TEXT,
    fork_position_json TEXT,
    created_at INTEGER NOT NULL,
    archived_at INTEGER,
    codex_archive_pending INTEGER NOT NULL DEFAULT 0,
    missing INTEGER NOT NULL DEFAULT 0,
    model_override TEXT,
    thinking_override TEXT,
    approval_preset TEXT NOT NULL DEFAULT 'readOnly',
    plan_mode INTEGER NOT NULL DEFAULT 0,
    last_opened_at INTEGER,
    last_sent_at INTEGER,
    pin_order INTEGER,
    reading_state_json TEXT,
    CHECK ((project_id IS NULL) <> (directory_id IS NULL)),
    CHECK (fork_position_json IS NULL OR forked_from IS NOT NULL)
);

CREATE INDEX idx_sessions_project ON sessions(project_id, last_sent_at);
CREATE INDEX idx_sessions_directory ON sessions(directory_id);
CREATE INDEX idx_sessions_archived ON sessions(archived_at);

CREATE VIEW visible_sessions AS
    SELECT s.* FROM sessions s
    LEFT JOIN projects p ON p.id = s.project_id
    WHERE s.directory_id IS NOT NULL OR (p.id IS NOT NULL AND p.removed_at IS NULL);

-- Two NULL keys identify the single unallocated independent draft. REPLACE
-- assigns a fresh revision even after a previous draft has been cleared.
CREATE TABLE drafts (
    revision INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER UNIQUE REFERENCES projects(id) ON DELETE CASCADE,
    thread_id TEXT UNIQUE REFERENCES sessions(thread_id) ON DELETE CASCADE,
    input_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    CHECK (project_id IS NULL OR thread_id IS NULL)
);
CREATE UNIQUE INDEX idx_independent_draft ON drafts((1))
    WHERE project_id IS NULL AND thread_id IS NULL;

CREATE TABLE queue_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id TEXT NOT NULL REFERENCES sessions(thread_id) ON DELETE CASCADE,
    text TEXT NOT NULL,
    attachments_json TEXT NOT NULL DEFAULT '[]',
    references_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL,
    order_index INTEGER NOT NULL,
    claim_id TEXT,
    accepted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_queue_thread_order ON queue_items(thread_id, order_index, id);

CREATE TABLE settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
