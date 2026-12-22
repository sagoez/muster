-- What agents recorded about their work in a project, so another agent
-- takes it up by reading it. The id orders every entry and is never reused
-- once one is pruned, so a read resumes after one. The todo is the thread
-- the entry belongs to; it is no key, as an entry outlives its todo. The
-- entries are pruned on the next write past their retention, unless their
-- todo is in progress under a live claim, and past the per-project cap.
CREATE TABLE ledger (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    agent      TEXT    NOT NULL,
    todo_id    TEXT,
    kind       TEXT    NOT NULL,
    detail     TEXT    NOT NULL,
    at         INTEGER NOT NULL
);
CREATE INDEX ledger_by_project ON ledger (project_id, id);
CREATE INDEX ledger_by_todo ON ledger (project_id, todo_id, id);
