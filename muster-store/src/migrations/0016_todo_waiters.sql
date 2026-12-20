-- The agents waiting on a todo, each told once when it can be claimed or is
-- gone, then forgotten. A wait goes with its todo, or once not asked again
-- for the message retention.
CREATE TABLE todo_waiters (
    project_id INTEGER NOT NULL,
    todo_id    TEXT    NOT NULL,
    agent      TEXT    NOT NULL REFERENCES agents(name) ON DELETE CASCADE,
    since      INTEGER NOT NULL,
    PRIMARY KEY (project_id, todo_id, agent),
    FOREIGN KEY (project_id, todo_id) REFERENCES todos(project_id, id) ON DELETE CASCADE
);
CREATE INDEX todo_waiters_by_agent ON todo_waiters (agent);

-- What a message is: mail a sender wrote, or a notice muster wrote for an
-- agent waiting on a todo. Every message before this is mail.
ALTER TABLE messages ADD COLUMN kind TEXT NOT NULL DEFAULT 'mail'
    CHECK (kind IN ('mail', 'todo-ready', 'todo-gone'));
