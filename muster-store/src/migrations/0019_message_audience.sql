-- Whether a message is for its recipient alone or a copy of a broadcast to
-- the agents of the project it was sent from.
ALTER TABLE messages ADD COLUMN audience TEXT NOT NULL DEFAULT 'one'
    CHECK (audience IN ('one', 'project'));
