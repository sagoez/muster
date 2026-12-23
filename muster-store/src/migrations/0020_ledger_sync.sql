-- The tracker each project's ledger is sent to. The token is never stored,
-- only the command that prints it. Paused holds why nothing is sent until
-- the user resumes it.
CREATE TABLE trackers (
    project_id    INTEGER PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    kind          TEXT NOT NULL,
    team          TEXT NOT NULL,
    token_command TEXT NOT NULL,
    paused        TEXT
);

-- The issue each linked todo's thread is sent to, by the key it was linked
-- with. The tracker's own id and the URL are NULL until it is looked up.
CREATE TABLE issue_links (
    project_id INTEGER NOT NULL REFERENCES trackers(project_id) ON DELETE CASCADE,
    todo_id    TEXT    NOT NULL,
    issue      TEXT    NOT NULL,
    issue_id   TEXT,
    url        TEXT,
    PRIMARY KEY (project_id, todo_id),
    FOREIGN KEY (project_id, todo_id) REFERENCES todos(project_id, id) ON DELETE CASCADE,
    CHECK ((issue_id IS NULL) = (url IS NULL))
);

-- One row per ledger entry and issue it is sent to. A row that was sent, or
-- tried and may have arrived, refused since or not, outlives its link, so linking the todo to the
-- same issue again never sends it twice; it goes with its entry. The comment
-- id is made before the first try, so a send whose answer was lost is looked
-- up rather than repeated. issue_id is the tracker's own id of the issue it
-- was sent to, which finds it again under another key; failure is why the
-- last try did not go through.
CREATE TABLE ledger_deliveries (
    entry_id INTEGER NOT NULL REFERENCES ledger(id) ON DELETE CASCADE,
    issue    TEXT    NOT NULL,
    comment  TEXT    NOT NULL UNIQUE,
    state    TEXT    NOT NULL CHECK (state IN ('waiting', 'sent', 'refused')),
    issue_id TEXT,
    failure  TEXT,
    tries    INTEGER NOT NULL DEFAULT 0,
    due_at   INTEGER NOT NULL,
    PRIMARY KEY (entry_id, issue),
    CHECK ((state = 'sent') = (issue_id IS NOT NULL)),
    CHECK (state != 'refused' OR failure IS NOT NULL)
);
CREATE INDEX ledger_deliveries_waiting ON ledger_deliveries (entry_id) WHERE state = 'waiting';
