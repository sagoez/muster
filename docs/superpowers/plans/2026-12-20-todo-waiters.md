# Todo Waiters Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An agent registers as waiting on a todo; when that todo becomes claimable, muster messages each registered agent once and wakes it.

**Architecture:** A `todo_waiters` table; `update_todo` and `delete_todo` store the notices as messages in their own write transaction, inside a savepoint, and return them; `MailRoom::announce` raises flags and wakes after commit. A new MCP tool `todo_wait` registers in one write transaction that answers a todo already claimable at once.

**Tech Stack:** Rust workspace, rusqlite, rmcp, clap, strum, typed-builder, getset.

**Spec:** `docs/superpowers/specs/2026-12-20-todo-waiters-design.md`

The review rounds after this plan changed some of its signatures and details: the notice pass is `noticed` around `notify_waiters` and `notify`, it does not prune, and waits lapse on their own. The spec and `docs/reference.md` hold the behaviour as built.

## Global Constraints

- `AGENTS.md` rules apply: no magic values, strum kebab-case enums with per-variant data as strum props, `TypedBuilder` + `Getters` on data structs, private fields, doc comment on every fn with `# Errors`, no em dashes, no dead code, more than three params or a bool flag becomes a struct or enum.
- Migration `muster-store/src/migrations/0016_todo_waiters.sql`, registered in `muster-store/src/sqlite_store.rs`'s migration list; shipped migrations untouched.
- `TODO_WAITS_MAX = 32` registrations per agent.
- Message kinds: `mail`, `todo-ready`, `todo-gone`.
- Notices skip `MAIL_WAITING_MAX`; still subject to `prune` and `MESSAGES_KEPT_MAX`.
- A notice failure never fails the todo write; flags and wakes after commit are best effort.
- Local checks: `just fmt`, `just lint`, `just lint-crates`, `just test` (agreed with the user). Never touch `~/.local/state/muster`.

## Review Focus

1. A todo with two blockers: finishing the first notifies no one, finishing the second notifies once; finishing an unrelated todo afterwards notifies nothing more.
2. A waiter registers in the same moment the last blocker finishes: it gets either `ready: true` from `todo_wait` or exactly one notice, never neither.
3. The waiting agent's inbox holds `MAIL_WAITING_MAX` unread messages: the notice is still stored and the todo update succeeds.
4. The notice insert fails (simulated by a broken `messages` table): the todo update commits, the registration stays.
5. A todo is released back to pending by its holder after its deps were done: its waiters are notified then.

---

### Task 1: Domain types and the readiness rule

**Files:**
- Create: `muster-domain/src/coordination/todos/todo_wait.rs` (`TodoWait`), `todo_waits.rs` (`TODO_WAITS_MAX`, `WaitAction`), `written.rs` (`Written<T>`)
- Create: `muster-domain/src/coordination/mail/message_kind.rs` (`MessageKind`), `notice.rs` (`Notice`)
- Modify: `muster-domain/src/coordination/todos/todo.rs` (add `ready_among`), `todos/mod.rs`, `mail/mod.rs`, `mail/message.rs` (add `kind`)
- Modify: every `Message::builder()` call site to set `.kind(MessageKind::Mail)` (store, client test, web test, mail_letter tests, `FakeMailbox`)

**Interfaces:**
- Produces:
  - `pub enum MessageKind { Mail, TodoReady, TodoGone }`, strum `Display`/`EnumString`/`EnumIter`, kebab-case.
  - `Message` gains `kind: MessageKind` (getter).
  - `pub struct Notice { recipient: AgentId, sent: Sent }` (TypedBuilder, Getters).
  - `pub struct Written<T> { outcome: T, notices: Vec<Notice> }` (TypedBuilder, Getters); `Written::quiet(outcome: T) -> Self` with no notices.
  - `pub enum WaitAction { Register, Cancel }`.
  - `pub enum TodoWait { Waiting(Todo), Ready(Todo), Done(Todo), Cancelled { was_waiting: bool }, Full, Missing }`.
  - `pub fn ready_among<'a>(todos: &'a [Todo], waited: &'a HashSet<TodoId>, now: EpochSeconds) -> impl Iterator<Item = &'a Todo>`: the waited todos `claimable` yields.

- [ ] **Step 1: Failing tests in `todo.rs`**: `ready_among_waits_for_the_last_of_two_blockers` (todo C deps [A, B]; A done, B pending → C not yielded; B done → C yielded); `ready_among_skips_todos_no_one_waits_on`; `ready_among_counts_a_deleted_blocker_as_done` (deps [A, gone]; A done → yielded); `ready_among_skips_a_todo_held_by_another` (deps done, in-progress with live claim → not yielded). In `message_kind.rs`: kinds round-trip as `mail`, `todo-ready`, `todo-gone`.
- [ ] **Step 2: Run** `cargo test -p muster-domain ready_among` → FAIL (not defined).
- [ ] **Step 3: Implement** the types above; `ready_among` filters `claimable(todos, now)` by `waited.contains`.
- [ ] **Step 4: Run** `cargo test -p muster-domain` → PASS; `cargo check --workspace --all-targets` → clean after call sites gain `.kind(MessageKind::Mail)`.
- [ ] **Step 5: Commit** `feat(domain): todo waits, notices and message kinds`.

### Task 2: Ports, migration and store

**Files:**
- Create: `muster-store/src/migrations/0016_todo_waiters.sql` (the spec's SQL, comments in the style of 0014/0015)
- Create: `muster-store/src/coordination/waiter_rows.rs` (registration, the notice pass)
- Modify: `muster-store/src/sqlite_store.rs` (migration list), `coordination/mod.rs`, `coordination/coordination_rows.rs` (`update_todo`, `delete_todo`, new `wait_for_todo`), `coordination/mail_rows.rs` (select and insert `kind`; extract `store_message`)
- Modify: `muster-domain/src/port/state/coordination_store.rs`, `muster-workspace/src/cli/coordination/memory_coordination.rs`, `muster-workspace/src/cli/mcp/context/session_context.rs` (test call site)

**Interfaces:**
- Consumes: Task 1 types.
- Produces (port `CoordinationStore`):
  - `fn update_todo(&self, project, me: &Author, id, change) -> Result<Written<TodoUpdate>, ConfigError>`
  - `fn delete_todo(&self, project, me: &Author, id) -> Result<Written<bool>, ConfigError>` (gains `me`, the notices' sender)
  - `fn wait_for_todo(&self, project, agent: &AgentId, id: &TodoId, action: WaitAction) -> Result<TodoWait, ConfigError>`
- Internal (`mail_rows.rs`): `pub(super) fn store_message(conn: &Connection, row: &MessageRow<'_>) -> Result<Sent, ConfigError>` doing `see`, insert, `seen_address`, `claim_wake`; `MessageRow` a TypedBuilder struct of sender, recipient, project_id, body, kind, now. `Mailbox::send` keeps `prune` and `ensure_room` and then calls it.
- Internal (`waiter_rows.rs`): `pub(super) fn notify_waiters(conn, project_id, by: &Author, gone: Option<&Todo>) -> Vec<Notice>` runs `SAVEPOINT todo_notices`; on any error `ROLLBACK TO` + `RELEASE` and returns no notices; otherwise `RELEASE`. It prunes, then for `gone` (a todo about to be deleted) sends `todo-gone` to its waiters; then reads todos and waited ids, takes `ready_among`, sends `todo-ready` to each waiter and deletes those rows.
- Notice bodies: one strum enum `NoticeWords` with the fixed text; body names the todo id, its title quoted, and `by`; `todo-ready` ends "claim it with todo_claim; another waiter may take it first", `todo-gone` "it was deleted; stop waiting for it". Trim to `MESSAGE_BODY_MAX_BYTES` by shortening the title.

- [ ] **Step 1: Failing store tests in `waiter_rows.rs`**:
  - `the_last_of_two_blockers_notifies_once` (agent waits on C deps [A, B]; done A → 0 notices; done B → 1 notice to the agent with kind `todo-ready`, body contains C's id; done an unrelated todo → 0).
  - `a_todo_already_claimable_answers_ready_and_stores_nothing` (`wait_for_todo` → `Ready`; then done the blocker's sibling → 0 notices).
  - `registering_twice_waits_once` and `past_the_most_waits_is_full` (`TODO_WAITS_MAX + 1`th → `Full`).
  - `a_done_todo_is_refused` (`Done`), `a_missing_todo_is_missing`, `cancel_removes_the_wait`.
  - `a_full_inbox_still_gets_the_notice` (fill `MAIL_WAITING_MAX` via `Mailbox::send`; finish blocker → 1 notice).
  - `a_failed_notice_keeps_the_update_and_the_wait` (`DROP TABLE messages` on the raw connection via the test support handle; finish → `Updated`, status stored `done`, 0 notices, registration row still present).
  - `deleting_the_last_blocker_notifies` and `deleting_the_waited_todo_says_it_is_gone` (kind `todo-gone`, waiter rows gone).
  - `releasing_a_ready_todo_notifies_its_waiters` (deps done, held by X; waiter registers → `Waiting`; X updates to pending → 1 notice).
  - `several_waiters_each_get_one`.
  - `a_wait_racing_the_last_blocker_is_told_once` (two stores on one database file, as `concurrent_claims_take_distinct_todos` does; one thread finishes the blocker while another registers, 50 rounds; each round the waiter gets exactly one of `Ready` or a notice).
  - Migration test: a database at version 15 opens to 16 with `kind = 'mail'` on existing messages.
- [ ] **Step 2: Run** `cargo test -p muster-store waiter` → FAIL.
- [ ] **Step 3: Implement** the migration, the port changes and `waiter_rows.rs`; `update_todo` calls `notify_waiters(.., None)` only for `TodoUpdate::Updated`; `delete_todo` reads the todo, calls `notify_waiters(.., Some(&todo))` before the `DELETE` for the `todo-gone` part and the ready pass after it (split into two fns if clearer: `notify_gone`, `notify_ready`, each in its own savepoint). `wait_for_todo` runs in `self.write`: `find_todo`; `Missing`/`Done`; `is_claimable` against the project's todos → `Ready`; count the agent's rows → `Full`; `see` then `INSERT OR IGNORE` → `Waiting`.
- [ ] **Step 4: Run** `cargo test -p muster-store` → PASS; `cargo check --workspace --all-targets` → clean after callers move to `.outcome()`.
- [ ] **Step 5: Commit** `feat(store): register todo waiters and notify them with the write`.

### Task 3: Announce, MCP tool and inbox letter

**Files:**
- Modify: `muster-application/src/mail_room.rs` (`announce`; `send` reuses its per-recipient step)
- Create: `muster-mcp/src/coordination/todos/todo_wait_arg.rs`, `wait_view.rs`
- Modify: `muster-mcp/src/coordination/coordination_tools.rs` (`todo_wait`; `todo_update`, `todo_delete` announce), `runtime/tool_name.rs` (`TodoWait`), `runtime/arg_field.rs` (`Cancel`), `runtime/placeholder.rs` (`TodoWaitsMax`), tool descriptions and their snapshots
- Modify: `muster-workspace/src/cli/mcp/inbox/mail_letter.rs` (notices rendered as muster's own lines before the fenced mail block)

**Interfaces:**
- Consumes: Task 2 port.
- Produces: `MailRoom::announce(&self, notices: &[Notice], waker: &dyn MailWaker)`: for each notice lower `sent.forgotten()`, raise the recipient's flag when seen, wake when `claims_wake`. `send` calls the same private `deliver(&self, recipient: &AgentId, sent: &Sent, waker)`.
- `TodoWaitArg { project: Option<String>, id: String, cancel: Option<bool> }`.
- `WaitView`: `{waiting: bool, ready: bool, todo?}`; `Full` → `ToolError` naming `TODO_WAITS_MAX`; `Done` and `Missing` → tool errors like `todo_update`'s.
- `todo_wait` description: "Ask muster to message you when a todo you cannot start yet becomes claimable: its dependencies done and no one holding it. Takes id, and cancel=true to stop waiting. Returns {waiting, ready, todo}; ready is true when it is claimable now, and nothing is stored. The message arrives once, like mail; it does not claim the todo, so claim it with todo_claim, as another waiter may take it first. At most <todo-waits-max> waits per agent." `todo_update` and `todo_delete` descriptions add "Agents waiting on a todo this makes claimable are told."
- Letter: notices go in a `MailLetter::Notices` section of muster's own words, each line `- todo <id> "<title>" is ready ...`, title escaped through `Rendering::Quoted`, outside the trust framing; only mail-kind messages go in the fenced block, which is omitted when there are none.

- [ ] **Step 1: Failing tests**: `mail_room.rs` `announce_raises_and_wakes_each_notice` (two notices, one claiming wake → flags raised for both, one wake); `coordination_tools.rs` `a_waiter_is_told_when_the_last_of_two_blockers_is_done` (agent B `todo_wait` C → waiting; agent A `todo_update` A then B done; B's mailbox holds one `todo-ready` naming C, and `RecordingWaker` saw one wake) and `todo_wait_on_a_claimable_todo_answers_ready`; `mail_letter.rs` `a_notice_shows_as_muster_words_outside_the_mail_block` (letter under `Information` holds the notice line, no fence when only notices, and contains neither `Information` nor `Peer` text).
- [ ] **Step 2: Run** `cargo test -p muster-application -p muster-mcp -p muster-workspace waiter notice announce` → FAIL.
- [ ] **Step 3: Implement** as above; MCP tools call `deps.mail_room().announce(written.notices(), deps.mail_waker().as_ref())` after the store call.
- [ ] **Step 4: Run** the same → PASS; update the tool-list snapshots by hand, reading each changed line.
- [ ] **Step 5: Commit** `feat(mcp): todo_wait and notices for waiting agents`.

### Task 4: CLI path

**Files:**
- Modify: `muster-workspace/src/cli/coordination/todo.rs` (`TodoRun` replaces `todo(...)`), `cli/dispatch.rs`

**Interfaces:**
- Produces: `pub struct TodoRun<'a> { command: Option<TodoCommand>, limit: PageSize, cursor: Option<&'a str>, state: &'a dyn LocalState, flags: &'a dyn MailFlags, waker: &'a dyn MailWaker, project: &'a ProjectRoot }` (TypedBuilder, CopyGetters as `MessageRun`), `fn run(self) -> Result<Answer, CliError>`; status and rm announce through `MailRoom`. Dispatch builds it inside `with_root` with `invocation.ports().mail_flags()` and `mail_waker`.

- [ ] **Step 1: Failing tests in `todo.rs`**: `finishing_the_last_blocker_from_the_cli_tells_the_waiter` (real store; agent waits on C deps [A, B]; `todo status A done` → no message; `todo status B done` → one `todo-ready` from `human`, flag raised in `FakeMailFlags`, one wake in `RecordingWaker`); `removing_the_last_blocker_from_the_cli_tells_the_waiter`.
- [ ] **Step 2: Run** `cargo test -p muster-workspace cli::coordination::todo` → FAIL.
- [ ] **Step 3: Implement** `TodoRun`; existing tests move to it.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(cli): todo status and rm tell waiting agents`.

### Task 5: Docs and checks

**Files:**
- Modify: `docs/reference.md` (coordination section: waiting on a todo, the notice, its kinds, edge-case table; tool list adds `todo_wait`), `plugin/skills/muster/SKILL.md` (Locks or todos: "Blocked on a todo? `todo_wait` it instead of polling"; on-demand tool list), `AGENTS.md` only if its schema notes name tables.

- [ ] **Step 1: Write the docs** from the spec's edge-case table.
- [ ] **Step 2: Run** `just fmt && just lint && just lint-crates && just test` → all pass; keep the output.
- [ ] **Step 3: Commit** `docs: waiting on a todo`.
- [ ] **Step 4: Review gate** (AGENTS.md): four adversarial reviewers in parallel, then `/code-review`; fix and re-run checks until no Critical or Important finding.
