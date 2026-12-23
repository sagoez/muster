-- The processes one starts after, in the order they were listed. A target is
-- held by name: every write checks the stack's start order, and a process
-- others start after cannot be removed while they name it.
CREATE TABLE process_after (
    process_id INTEGER NOT NULL REFERENCES processes(id) ON DELETE CASCADE,
    position   INTEGER NOT NULL CHECK (position >= 0),
    target     TEXT NOT NULL,
    PRIMARY KEY (process_id, position)
) WITHOUT ROWID;
