-- Whether a message is for its recipient alone or a copy of a broadcast to
-- every agent of a project.
ALTER TABLE messages ADD COLUMN audience TEXT NOT NULL DEFAULT 'one'
    CHECK (audience IN ('one', 'project'));
