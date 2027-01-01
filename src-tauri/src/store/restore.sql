CREATE TABLE resolved_requests (
    id INTEGER PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES sessions(thread_id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL,
    resolution_json TEXT NOT NULL
);
CREATE INDEX idx_resolved_thread ON resolved_requests(thread_id);

-- A user can release a fork's inherited Goal before sending a message.
CREATE TABLE fork_goal_activations (
    thread_id TEXT PRIMARY KEY NOT NULL REFERENCES sessions(thread_id) ON DELETE CASCADE
);

CREATE TABLE context_usage (
    thread_id TEXT PRIMARY KEY REFERENCES sessions(thread_id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL,
    used INTEGER NOT NULL CHECK (used >= 0),
    capacity INTEGER CHECK (capacity > 0)
);
