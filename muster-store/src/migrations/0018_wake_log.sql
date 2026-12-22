-- How each wake of an agent's mail went: who it was for, how far it got and
-- which try it was. Only the newest are kept, pruned as one is written.
CREATE TABLE wake_log (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    at        INTEGER NOT NULL,
    recipient TEXT    NOT NULL,
    outcome   TEXT    NOT NULL,
    reason    TEXT,
    attempt   TEXT    NOT NULL
);
