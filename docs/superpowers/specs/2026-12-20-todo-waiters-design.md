# Todo waiters: tell a waiting agent when its todo is unblocked

## Intent

Todos depend on other todos. When an agent finishes the last blocker, the
dependent todo becomes claimable, but nobody is told, so an agent waiting
for it sits idle unless the finishing agent remembers to message it. An
agent registers as waiting on a todo; when it becomes claimable, muster
messages the registered agents, and only those.

## Goals

- Notify once per registration, when the todo becomes claimable.
- Same behaviour whether the todo is finished through MCP or the CLI.
- No lost wakeup: a registration on a todo already claimable is answered
  at once.
- A failed notification never undoes or fails the todo write.
- The message names the ready todo and does not claim it.

## Non-goals and anti-goals

- No broadcast to every agent in a project: it wakes unrelated agents.
- No CLI command to register; the human is not a mailbox agent.
- Lease lapses are not todo writes: their waiters are told at the next
  todo change in the project. An import is one, and tells its waiters.
- Not fixing `todo_claim` by id ignoring dependencies (pre-existing).

## Approaches

1. **Notify inside the todo write's transaction (chosen).** The update or
   delete stores the notices as messages in the same `BEGIN IMMEDIATE`
   transaction, inside a savepoint; flags and wakes run after commit.
   Nothing lost, nothing sent twice, and a failing notice rolls back only
   its savepoint.
2. Notify after commit in the application layer: simpler, but a crash
   between commit and send loses the notice for good.
3. Hooks poll waited todos: no message stored, but an idle agent runs no
   hooks, so a wake is needed anyway.

## Design

### Tool

`todo_wait {id, project?, cancel?}`, MCP only.

- Registers the calling agent (its bare `AgentId`) as waiting on `id`.
  Idempotent; at most `TODO_WAITS_MAX` (32) registrations per agent.
- Runs in one write transaction, serialized with todo writes. A todo
  already claimable is answered `{ready: true, todo}` and nothing is
  stored. A done todo is refused. A missing todo is refused as
  `todo_update` refuses one.
- `cancel=true` removes the registration. An unknown id, waited on or
  cancelled, is refused, and so is a wait on a todo the caller holds.
- Registering records the agent as seen (the `agents` row the waiter
  references).

### Schema: `0016_todo_waiters.sql`

```sql
CREATE TABLE todo_waiters (
    project_id INTEGER NOT NULL,
    todo_id    TEXT    NOT NULL,
    agent      TEXT    NOT NULL REFERENCES agents(name) ON DELETE CASCADE,
    since      INTEGER NOT NULL,
    PRIMARY KEY (project_id, todo_id, agent),
    FOREIGN KEY (project_id, todo_id) REFERENCES todos(project_id, id) ON DELETE CASCADE
);
ALTER TABLE messages ADD COLUMN kind TEXT NOT NULL DEFAULT 'mail'
    CHECK (kind IN ('mail', 'todo-ready', 'todo-gone'));
```

### When it fires

After `update_todo` or `delete_todo` writes, in the same transaction and
inside a savepoint, the store reads the project's todos and its waiters,
and the domain decides which waited todos are now claimable
(`Todo::is_claimable`). For each, one `todo-ready` message per waiter is
stored and those registrations deleted. Deleting a waited todo itself
stores a `todo-gone` notice for each of its waiters before the row goes.
A savepoint failure rolls back the notices only, keeps the registrations
(the next todo write in the project retries), and the todo write commits.

The write answers what it notified; the application (`MailRoom`) raises
each recipient's flag and wakes it after commit, best effort.

### The message

- Sender: whoever made the write (agent label or the human).
- Body, muster's fixed words around the todo's id: it is ready, after a
  change by whom, claim it with `todo_claim`, another waiter may take it
  first. Never the title, which any agent can write.
- Kind `todo-ready` / `todo-gone`: the inbox letter shows these as
  muster's own notices outside the peer-mail framing, so `mail-trust` does
  not gate them: they answer the agent's own registration and carry no
  request from another agent.

### Edge cases

| Case | Behaviour |
|---|---|
| Blocker deleted | It no longer blocks, so it can fire. |
| Waited todo deleted | `todo-gone` notice to each waiter. |
| Finished blocker reopened | Registrations already used stay used; before then nothing fires. |
| Waiting agent gone | Message waits its retention; a wait lapses once not asked again for the retention, and keeps its agent until then. |
| Inbox full | Notices skip `MAIL_WAITING_MAX`: each answers a wait the agent asked for itself. |
| Several waiters | Each gets its own message and wake; the first claim wins. |
| Waiter claims, takes or finishes the todo | Its own wait ends. |

### CLI

`muster todo status` and `muster todo rm` are given the mail flags and
waker, and announce what the store notified, as the MCP tools do.

## Testing and checks

Domain (readiness with two dependencies), store (fires once, atomic,
savepoint failure keeps the update, deletion), application (announce
raises and wakes), MCP (`todo_wait` then two `todo_update` calls), CLI
(`todo status done` notifies). `just fmt`, `just lint`, `just lint-crates`
and, by agreement, `just test` locally against scratch state. Docs:
`docs/reference.md`, the skill, tool descriptions.

## Left to the builder

Names of the domain types and the port method signatures, the exact
notice wording, and where the ready computation lives in `muster-domain`.
