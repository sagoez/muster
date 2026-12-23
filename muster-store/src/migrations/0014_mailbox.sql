-- The messages agents and the human send agents, addressed machine-wide by
-- the recipient's agent id. The id orders every message and is never
-- reused once a message is pruned, so a delivery or a listing resumes after
-- one. A message past its retention is pruned on the next send.
CREATE TABLE messages (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    sender     TEXT    NOT NULL,
    recipient  TEXT    NOT NULL,
    project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL,
    body       TEXT    NOT NULL,
    sent_at    INTEGER NOT NULL
);
CREATE INDEX messages_by_recipient ON messages (recipient, id);
CREATE INDEX messages_by_age ON messages (sent_at);

-- The agents the mailbox has seen, which another can address, and how far
-- each was delivered: every message to it up to delivered_up_to reached its
-- hooks. A new agent starts before every message, so mail sent before its
-- session started still reaches it. session_started_at is when the agent
-- now under the name started its session, as its SessionStart hook says,
-- null until one does: a name such as a herdr pane's passes to the next
-- agent there, so mail sent before it shows as possibly meant for another.
CREATE TABLE agents (
    name               TEXT    PRIMARY KEY,
    project_id         INTEGER REFERENCES projects(id) ON DELETE SET NULL,
    seen_at            INTEGER NOT NULL,
    delivered_up_to    INTEGER NOT NULL DEFAULT 0,
    session_started_at INTEGER
);
CREATE INDEX agents_by_seen ON agents (seen_at);
