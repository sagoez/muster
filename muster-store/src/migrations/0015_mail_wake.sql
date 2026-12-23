-- How agents treat requests in the mail other agents send them: as
-- information that waits for the user, or as a teammate's. Seeded
-- explicitly to information, the default every database starts with.
ALTER TABLE settings ADD COLUMN mail_trust TEXT NOT NULL DEFAULT 'information'
    CHECK (mail_trust IN ('information', 'peer'));
UPDATE settings SET mail_trust = 'information' WHERE id = 1;

-- The terminal workspace pane the agent's current session runs in, as its
-- session start saw it, null outside one: where a send wakes it when it
-- sits idle.
ALTER TABLE agents ADD COLUMN pane TEXT;
-- The herdr server that pane belongs to, as the path of its socket: a pane
-- id only names a pane within one server.
ALTER TABLE agents ADD COLUMN pane_server TEXT;
-- The send that claimed the wake of the agent's unread mail, by its
-- message's id, and when, both null while none stands: a batch of unread
-- mail wakes its agent once, and a claim its sender never gave up lapses.
ALTER TABLE agents ADD COLUMN wake_claim INTEGER;
ALTER TABLE agents ADD COLUMN wake_claimed_at INTEGER;
