# AGENTS.md - muster

> Single source of truth for how we build this repo. `CLAUDE.md` is a symlink to
> this file. These rules are self-contained: do not defer to, inherit from, or
> sync with any AGENTS.md / CLAUDE.md from other repositories.

## Project Overview

**muster** - the supervisor and control plane behind your terminal. A headless
per-user service runs each project's dev processes (servers, workers, watchers)
under their own holder processes, keeps their logs and screens, and restarts
them by policy. One SQLite database, `muster.db` in the state directory, holds
every project's stack, the machine's settings, the shared coordination state
(notes, todos, key-value, locks, the agents' mail), a short log of the stack edits agents
made, and how each process last ended. A project is a folder, registered by
the first process added to it, or with no process by `muster projects add`
(or the MCP tool `project_register`). Users and agents drive muster through
the CLI and an MCP server; `muster attach` shows a
process in the user's own terminal, and `muster view` shows every project's
processes on a read-only page served on loopback. A prompt hook (`muster
shell-init`) in the user's shell reports which project each shell is in:
entering one starts its autostart processes, and a project no shell has been
in for the `idle-stop` time is stopped. A process may declare the TCP
ports it listens on, which a launch checks are free. muster draws no panes, and
agents and interactive terminals live in herdr.

> Architecture and the database schema are agreed in discussion before
> implementation. This file governs *how* we write the code, not *what* it does.

## Compatibility (pre-1.0)

Until muster reaches v1.0.0, breaking changes are allowed. Holder records, the
export file and the service protocol need no backward-compat shim: do not add
serde defaults, version bumps, or fallbacks purely to keep an old file readable.
Ignore code-review findings whose only concern is backward compatibility with
pre-1.0 on-disk files.

The database is the exception: it is the only copy of the user's stack, so it
migrates forward. Its schema version is `PRAGMA user_version`, and each schema
change is a new numbered SQL file under `muster-store/src/migrations/`. A
shipped migration is never edited.

## Architecture: Ports and Adapters (hexagonal)

The code is organized as a hexagon. The domain is pure and knows nothing about
sockets, tokio, PTYs, terminals or YAML. Everything concrete is an adapter that
plugs into a port.

**Crates.** The hexagon is a Cargo workspace, and crate boundaries enforce it.
Every crate and its folder share one `muster-` name at the repo root; the bare
names are taken on crates.io, and the binary keeps the published name
`muster-workspace`.

```
muster-workspace     `muster` binary: CLI, composition root, the adapters only it wires
     |
muster-mcp -> muster-client      the MCP server; the drivers' shared client
muster-web -> muster-client      `muster view`, the loopback page
muster-service   muster-holder   the two processes muster runs
     |                |
muster-protocol                  what service, holders and clients exchange
     |
muster-terminal  muster-store  muster-herdr  muster-tracker  muster-application
     |
muster-os                        unix helpers
muster-domain                    pure model and ports
```

The diagram shows layers, not every edge. Exactly (`cargo tree -p <crate> -e
normal --depth 1`): os, terminal and application use domain; store, herdr
and tracker use domain and os; protocol uses domain, os and terminal; holder and client
use domain, os, protocol and terminal; service uses those and application;
mcp uses those, application and client; web uses domain, os, protocol and
client; `muster-workspace` uses all thirteen.

| Crate | Holds | Why it is a crate |
|---|---|---|
| `muster-domain` | entities, value objects, ports, crate-wide constants | Its dependencies must stay out: no I/O, no async, no framework types. Cargo only enforces that across a crate boundary. |
| `muster-application` | `StackEditor`, `StackSync`, `Workspace`, `ProcessLifecycle`, `MailRoom` | Use cases reach the world only through ports; as a crate it cannot import an adapter. |
| `muster-os` | private state and socket dirs, process groups and signals, detached spawns, bounded reads, sanitizing, clocks | Shared by every crate but domain, application and terminal, and keeps rustix, signal-hook and directories out of the domain. |
| `muster-terminal` | VT emulator, keyboard tracker, `BoundedParser`, log rendering | alacritty_terminal stays out of domain, os, application, store, herdr and web. Every other crate above protocol renders a log or a screen, so it links it. |
| `muster-store` | `SqliteStore`, migrations | Bundled SQLite is linked only where state is stored; the holder and the service cannot reach it. |
| `muster-protocol` | wire DTOs, framed IPC, service requests and responses, holder messages, records, dirs, the process log format | The contract between three processes; both ends of every socket and file compile against one crate. |
| `muster-holder` | the holder process, `PortablePtyRunner` | It runs on its own (`muster __holder`) and outlives the service; it cannot reach the service, the store or MCP. |
| `muster-service` | `ServiceRuntime`, supervisors, launching and adopting holders | It runs on its own (`muster __service`) and reads state only through ports; no SQLite, clap or tokio. |
| `muster-client` | the service client, process use cases, reports, views, `ClientError` | Shared by the drivers, which never import each other. |
| `muster-mcp` | the MCP server | tokio, rmcp and schemars stay inside it. |
| `muster-web` | `muster view`: the floor model, the live hub and its pollers, its HTTP server, gate and token, routes, the embedded page | httparse and the embedded front end stay inside it. |
| `muster-herdr` | `HerdrWorkspace`, `HerdrMailWaker` | An outside system's adapter that knows only domain ports; stands alone. |
| `muster-tracker` | `PublicTrackers`, the `Trackers` over Linear's GraphQL API and Jira Cloud's REST API, which share one HTTP client; `ShellToken`, which runs a token command | The TLS stack stays inside it, and it knows only domain ports. |
| `muster-workspace` | `main.rs`, the CLI, export/import, stack detection, the shell hook, the agent markers, notifier, the mail notice, metrics, listening ports, git worktrees | It ships. |

**Crate or module?** Default to a module. A new crate needs one of: its
dependencies must stay out of the rest; it stands alone; it runs or ships on
its own. "It is a layer" is not a reason; layers are folders. Add a row above
saying which.

What each part does:

- **`muster-domain`** - the core. Entities, value objects, and **ports**
  (traits the core needs the outside world to fulfil, e.g. `ProcessRunner`,
  `StackStore`, `Notifier`). `LocalState` is the state a driver reads and
  writes, as one handle: projects, stacks, settings, coordination, the
  agents' mail, the ledger with the tracker it is sent to, and the edit log
  (`ProjectStore`, `StackStore`, `SettingsStore`, `CoordinationStore`,
  `Mailbox`, `Ledger`, `TrackerStore`, `StackEditLog`).
  `RunHistory`, `RaisedEdits`,
  `PendingIdleStops` and `DeliveryQueue` stay out of it: only the service writes them. Only
  `StackStore` registers a project (`add_process`, `import`, `register`); a
  coordination write never does. The domain has no I/O, no framework types
  and no `async`, and is fully unit-testable in isolation.
- **`muster-application`** - use-cases that orchestrate the domain through
  ports (`StackEditor`, `StackSync`, `Workspace`, `ProcessLifecycle`,
  `MailRoom`).
- **Driving adapters** - the CLI (`muster-workspace/src/cli`: clap commands,
  `attach`) and the MCP server (`muster-mcp`). Both edit stored state through
  `StackEditor` and drive the service through `muster-client`, which holds
  the service client, the process use cases, their reports and views, and
  `ClientError`; each driver maps that error to its own surface and neither
  imports the other. Each takes its state, the service and what tells the
  service of a stored change as ports (`LocalState`, `ServiceAccess`,
  `StateChangeNotifier`) from the composition root, so a test injects fakes
  and never reaches the user's real database or socket. The CLI also takes
  the `ShellRegistry` port, for the shell records and notes its hidden
  `__shell-report` command keeps, and the `AgentMarkers` port, for the
  marker each MCP server leaves for its agent (`agents/` beside the
  service socket), through which
  the agent's hooks name it from its session and read back the name its
  server writes as (`cli/mcp/hook_agent.rs`), and the `MailFlags` port, the
  flag each send raises for its recipient (`mail/` beside the service
  socket) so a mail hook opens the database only when mail waits, and the
  `MailImages` port, muster's own copies of the images messages carry
  (`mail-images/` in the state directory), each named on its message's
  last line.
  `muster mcp add|remove` is
  a passthrough to the agent's own plugin commands, with no port between
  (`cli/mcp/registration`): they install or uninstall the plugin in
  `plugin/`, listed by the repository's own marketplace
  (`.claude-plugin/marketplace.json`, pinned to the `release` branch), which
  both Claude Code and Codex read. muster edits no agent config file. The
  plugin brings the MCP server, the `muster` skill (`skills/muster`), a
  SessionStart hook running `muster mcp context`, which prints the
  project's notes, open todos and held locks and the other registered
  projects, reading the database read-only and writing only the agent's
  marker (`cli/mcp/context`), and nothing on any failure, and a PreToolUse
  hook running the hidden `muster mcp guard` (`cli/mcp/guard`), which
  reads and names the same way and refuses edits and tree-changing git until the
  agent holds an in-progress todo and, for git, the checkout's lock, and
  sends a fact about the work bound for Claude Code's own memory to a
  muster note, the memory every agent shares; both quote shared text
  through `cli/mcp/quoted`. SessionStart, PostToolUse, UserPromptSubmit
  and Stop also run the hidden `muster mcp inbox` (`cli/mcp/inbox`), which
  shows the agent its mail, fenced, and marks it delivered only once
  printed. The guard and the inbox share their stdin, watchdog and output
  plumbing in `cli/mcp/hook_run.rs`. The third driver,
  `muster view` (`muster-web`), only reads: the CLI hands its launch to
  `CliPorts::serve_view`, and the composition root builds its `ViewDeps`
  (a read-only state opener over the database file it watches,
  `ServiceAccess`, a `ManifestReader`, the holder dirs and the floor `-p`
  names) and runs it. It asks the service only through `ask_if_running`
  and `ask_waiting_if_running`, so it never starts the service. One hub
  thread owns the `Floor`, a pure model that turns each reading into the
  page's numbered messages, and sends them to every open stream; pollers on
  threads of their own feed it: the projects every 5 s and the notes and
  ledgers, with the newest mail between agents, every 2 s through the read-only opener, which opens the database again when its
  file is replaced, when no stack reads or when one fails beyond its own
  rows, the status every second or at once after an event, each answer
  stamped with the newest event it reflects, the events long-polled up to
  30 s, and the running logs' stats every second. Pins come only from
  events: each pins its face once, by its sequence, as it is heard, unless
  it is at or before the cursor of the answer that made the last baseline;
  one heard while a baseline is due pins when that baseline arrives, if it
  is after its cursor. A start pins ok only when its event says the run
  armed no readiness check. Status readings only place faces and float
  ports and restarts. The projects poller resolves a stack's icons from
  its manifests only when the stack changed. Every other poller parks
  while no page streams, waiting on the hub-owned `watched` flag; the
  first page to connect then finds the floor rested, loading with every
  face unconfirmed, and gets a snapshot of fresh readings once the
  pollers it woke report. Each stack reads
  apart, so one that does not read is its own unreadable floor keeping its
  last processes; while the service is absent, starting, of another
  version or not answering, every process keeps its room and mark, drawn
  unconfirmed, as its child runs on under its holder.
  It serves from its own small HTTP server, started before the first
  reads: std `TcpListener` on `127.0.0.1`, an acceptor thread, one thread
  per connection, `httparse` for the request head, and a gate that admits
  only GET, the loopback host, its own origin and paths under
  `/v/<token>/`. Below that path it serves the shell, the versioned assets,
  the SSE stream at `events` and the log tail at
  `api/log?project=<p>&name=<n>`. It sets no cookie (a loopback cookie
  reaches every port, the dev servers muster runs included). It opens the
  browser with `$BROWSER` alone when it is set, else the first of
  `xdg-open`, `wslview`, `sensible-browser` and `x-www-browser` that works
  (`open` on macOS), in a process group of its own, at `/open/<code>`, a
  one-time code held only in memory, minted afresh for each opener tried
  just before it starts so only the newest is good, good for 10 seconds
  and used up only by a request that names it, which redirects to
  `/v/<token>/`, so the token never reaches a process's arguments.
- **`muster-service`** - the per-user service: one runtime loop owning a
  supervisor per loaded project, and the notices. It speaks the service
  protocol of `muster-protocol`. It reads the database through read-only
  ports (`StackReader`, `SettingsReader`, `StackEditLog`); writers tell it
  what changed. What it writes, through `RunHistory`, `RaisedEdits` and
  `PendingIdleStops` from a thread of its own, is how each process last
  ended, which agent edits it raised and when each project's last shell
  left; through `Mailbox` and `MailWaker`, the `WakeRetrier` thread reads
  whether mail still waits, tries the wake of an agent that was mid-turn
  again and logs the retry that ends the wait (`wake_log`, newest 500), and
  on start resumes the retries that log shows unfinished; through
  `DeliveryQueue`, `Trackers` and `TokenSource`, the `LedgerSender` thread
  posts what waits in `ledger_deliveries` as comments on the issues todos are
  linked to, looking for a comment whose answer was lost before it posts it
  again, and pauses a project whose token is rejected twice or may not
  comment, telling the user through `PauseNotice`; through `ShellRegistry` it
  deletes the record and notes of each shell that has ended. Shell occupancy
  lives in the loop (`Occupancy`, in `muster-domain/src/occupancy`); a
  `ShellSweeper` thread checks that reported shells are alive, deletes the
  files of the ended ones and posts them back as an event, and the loop starts
  an entered project and stops an idle one. Its `holder_client` launches and
  adopts holders and drives each through a `HolderHandle`.
- **`muster-holder`** - the detached process that owns one child's PTY,
  emulator and log, and outlives the service. It spawns its child through
  the `ProcessRunner` the composition root hands it; `PortablePtyRunner`
  (portable-pty) is that runner.
- **The shell hook** (`muster-workspace/src/shell`) - the hook each shell
  loads (`HookShell::script`, over the scripts in `shell/scripts`) and
  `ShellFiles`, the shell records and pending notes kept under `shells/` in
  the state directory, behind the `ShellRegistry` port.
  `muster __shell-report` is the hidden command the hook runs.
- **Driven adapters** - `muster-tracker` (`Trackers` over Linear's and Jira Cloud's APIs and
  `TokenSource` over the shell), `muster-store` (one `SqliteStore` implements
  every store port; its schema holds the `process_ports` table of declared
  ports, the `process_after` table of each process's start order and the
  `idle_stop_*` columns of `settings` and `projects`), `muster-terminal` (the
  VT emulator, keyboard tracker and log line renderer), `muster-herdr` (the
  `TerminalWorkspace` and `MailWaker` ports over the herdr CLI, each call
  bounded and its child killed and reaped), and in `muster-workspace`:
  `exchange` (the export file), `detect` (stack detection for `muster init`),
  `agents` (`AgentMarkerFiles` behind `AgentMarkers`: one marker per running
  agent in `agents/` of the runtime folder; `MailFlagFiles` behind
  `MailFlags`: one flag per agent with mail in `mail/` of it; `MailImageFiles`
  behind `MailImages`: the images messages carry, in `mail-images/` of the
  state directory; all three folders checked owner-only through `muster-os`'s
  `PrivateSubdir`), notifier, the pause notice (`DesktopPauseNotice`), the
  mail notice (`DesktopMailNotice`, the `MailNotice` herdr falls back to),
  metrics, listening ports.
- **`muster-workspace/src/main.rs`** - the composition root. The only place
  that knows every concrete adapter; it constructs them, wires them to
  ports, and runs. It hands the CLI its ports through `CliPorts`, builds the
  MCP server's deps when the CLI asks to serve one and hands them to
  `muster-mcp`'s `run_stdio`, which builds the async runtime, and hands a
  holder `PortablePtyRunner`. It builds the herdr workspace from the
  environment once per CLI call and once per MCP server. No adapter builds
  another adapter's concrete type.

**Dependency rule (strict):** dependencies point down the diagram.
`muster-domain` depends on no workspace crate. A port is a trait in
`muster-domain`; an adapter is an `impl` of it in another crate.
Framework/library types never cross into the domain. Each internal crate is
declared once in `[workspace.dependencies]` with an exact `=` version pin,
every third-party version lives there too, and each crate lists only what it
uses with `{ workspace = true }`.

Some seams are traits outside the domain instead, in the crate that owns the
call: `ServiceAccess`, `SettleWatch` (client); `HolderPool`, `HolderAdopter`,
`ProjectPorts`, `FollowedStream` (service); `HolderLauncher` (protocol,
implemented by the holder's `ExecHolderLauncher` and the test launchers);
`ManifestReader` (web, implemented by the binary's `ManifestFiles`, which
reads the real manifests a process's icon is picked from); `CliPorts`
(binary). Each abstracts one adapter's call into another, or what
the composition root hands an adapter, and carries adapter types (service
requests, holder records, clap launches), so it has no place in the domain.
A seam the core itself needs, with only domain types in its signature, is a
domain port.

```
Cargo.toml             # virtual workspace root: members, [workspace.package], [workspace.dependencies]
muster-domain/src/
  lib.rs, constants.rs   # the domain's modules; crate-wide named constants (app identity, ...)
  process/             # Process, ProcessState, ProcessIcon; policy/ (restart, stop), ready_check/ (readiness checks, log patterns)
  config/              # definition/ (Stack, ProcessSpec), edit/ (ProcessDraft, ProcessChange, StackEdit), import/, ports/, settings/ (setting keys), stored/
  coordination/        # todos/, claims/, locks/, entries/ (notes, key-value entries), identity/ (authors, sessions, agent processes and their markers' errors), mail/ (AgentId-addressed messages, bodies, deliveries, agents seen), tracking/ (what sends the ledger to a tracker: connection/, issue/, delivery/), testing/ (`testing`: FakeAgentMarkers, FakeMailbox, FakeMailFlags, FakeMailImages, RecordingWaker, RecordingRetry, RecordingNotice)
  occupancy/           # which shell is in which project: Occupancy; shells/ (ShellRecord), projects/
  pty/                 # SpawnRequest, PtySize, process output and exit outcomes
  terminal_workspace/  # SplitDirection, PaneFocus, PaneCommand, PaneRequest, OpenedPane, PaneLeft, WorkspaceProbe, WorkspaceError, ...: what a pane beside the caller needs
  port/                # the traits: running/ (ProcessRunner), state/ (StackStore, LocalState, ...), tracking/ (TrackerStore, DeliveryQueue, IssueTracker, Trackers, TokenSource), records/ (RunHistory, ShellRegistry, AgentMarkers, ...), sampling/, user/ (Notifier, TerminalWorkspace, MailWaker, MailNotice, PauseNotice, WakeRetry)
  text/                # ValueList, ListForm, Mark: values listed in a sentence, never joined by hand
  value/               # validated newtypes: naming/ (ProcessName, ...), definition/ (EnvName, ...), terminal/, log/, time/, ids/ (ProjectRoot, Pid, ...)
  project.rs, settings.rs, color_scheme.rs, notification.rs
muster-application/src/  # StackEditor, StackSync, Workspace, ProcessLifecycle, MailRoom
muster-os/src/         # clock, sanitize; process/ (child groups, bounded helper calls, spawns, signals), files/ (private_dir, no_state_dir, bounded reads)
  testing/             # `testing`: the poll, scratch dirs and FIFOs every test shares
muster-terminal/src/   # parser/ (the bounded vte parser), emulation/ (the VT emulator), snapshot/, keys/ (keyboard tracker), log/ and drawing/ (log line renderer)
muster-store/src/      # SqliteStore; its row modules in state/, coordination/ and history/
  migrations/          # the numbered schema migrations
muster-tracker/src/    # Trackers via Linear's GraphQL API (linear/) and Jira Cloud's REST API (jira/) over one HTTP client (http.rs), TokenSource via a shell command
muster-herdr/src/      # TerminalWorkspace and MailWaker via the herdr CLI; the code that runs the herdr binary
muster-protocol/src/
  wire/                # the DTOs domain values travel as: encoding/ (WireForm, the serde with-modules), coordination/ (the export file's entries), process/, project/, shell/
  ipc.rs               # framed requests over Unix sockets
  key.rs               # the short fnv1a keys that name the service socket, the holder sockets' folder and the log folders
  workspace_request.rs # the MCP-to-service requests the service protocol lacks
  service/             # the service protocol: request/ (requests, responses, the socket endpoint), status/, batch/, ports/, wait/, events/ (events, notices)
  holder/              # the holder protocol: socket/, launch/ (records, dirs), log/ (the process log format: file/, read/, filter/)
muster-holder/src/     # the launcher; serve/ (the holder loop), clients/, child/, fixture/ (`testing`)
  pty/                 # ProcessRunner via portable-pty
muster-service/src/    # the per-user service
  event_loop/          # the runtime loop, its events and deps
  instance/, events/, notice/, wait/, wake/ (retries the wake of an agent mid-turn when mail arrived), tracking/ (sends ledgers to their trackers), readiness/, output/, recording/, shells/, sampling/
  supervisor/          # one supervisor per loaded project: adopt/, launch/, run/, stack/, wait/, log_read/, screen/, usage/, testing/
  holder_client/       # the service's side of its holders: connection/, launch/, pool/
muster-client/src/     # what both drivers share: connect/ (ServiceAccess, the client), startup/, lifecycle/ (process use cases), wait/, logs/, project/ (resolving -p, and the command words a pasted command names a project and a process with), OpenedState (what opening the state read-only found), and each feature's views
muster-mcp/src/        # driving: the MCP server over stdio: runtime/, caller/ (who a connection writes as, and the agent it serves), result/, and one folder per tool family (process/, stack/, coordination/, mail/, ledger/, tracking/, config/, open/)
muster-web/
  src/                 # driving: `muster view`; ViewDeps, ViewServer, RunningView, ManifestReader and the browser launch at the top
    http/              # access/ (the gate, its token and one-time code), connection/ (the server, request heads), reply/ (whole and streamed answers, StreamOut, the SSE frames, statuses, and the test clients' reply_head)
    routes/            # the site behind the gate: routes, the shell, embedded assets, the event stream, log/ (the log tail)
    live/              # the hub thread that owns the floor, the pages' streams, and poll/ (the pollers that feed it)
    icon/              # each process's and project's icon, each note author's mark
    floor/             # the pure floor model, crate-private: reading/ (what it is told, and the health of its sources), view/ (rooms, faces, next steps, notes, ledgers, mail), message/ (the numbered messages)
  assets/              # the page's shell and front end, embedded in the binary
  page-tests/          # dev only: Playwright tests of the page against a fake stream
muster-workspace/
  src/
    main.rs            # composition root: CliPorts, the MCP server, the view, service and holder entry points
    lib.rs             # the library the binary and integration tests link
    error.rs           # MusterError (transparent aggregate of every crate's errors)
    cli/               # driving: dispatch/ parses the command line (parsing.rs), and its Dispatcher routes each command (route.rs), through its methods in one file per concern, to its folder (stack/, control/, status/, logs/, session/ for attach, coordination/, tracker/, project/, hook/, mcp/ (registration/, the plugin passthrough; context/, the session hook's output; session_start/, the input it reads; inbox/, the mail hook's answer; guard/, the tool hook's answer: the call as the agent sent it and what it writes in hook/, the shell commands it reads in shell/, Claude Code's memory files in memory/, the call judged against the database and the refusals at the top; quoted.rs, the quoting both share; hook_agent.rs, who a hook works for; hook_run.rs, the stdin, watchdog and output the guard and the inbox share; hook_event.rs, the events they answer; hook_session.rs, the session id every hook is handed), view/, ...)
    exchange/          # the `muster export` / `muster import` file
    shell/             # the hook scripts `muster shell-init` prints, the shell records and notes
    agents/            # AgentMarkers via one marker file per running agent, naming it; MailFlags via one flag file per agent with mail; MailImages via one copy per image sent
    detect/            # stack detection for `muster init`
    process_tree/      # walks up (ProcessTable, Ancestor) and down (ProcessTree) the running processes
    worktrees/         # `Worktrees` via the git binary (GitWorktrees)
    listening.rs, mail_notice.rs, manifest_files.rs, metrics.rs, notifier.rs, pause_notice.rs, port_occupants.rs, sleeper.rs (cfg(test): the child every process test watches)
  tests/
    exec/              # one integration test crate running the built binary
      main.rs          # declares the suites and their fixtures
      cli.rs, holder.rs, service.rs, herdr.rs, shell_hook.rs, view.rs  # the suites
      common/          # what they share: the Scratch, entries and waits, herdr/ (the herdr stand-in), process/ (launchers, process lookups), session/ (PTY, shell, MCP and view sessions)
.claude-plugin/marketplace.json  # the repository as the marketplace Claude Code and Codex install muster's plugin from
plugin/                # that plugin: .claude-plugin/plugin.json, .mcp.json (the server), hooks/hooks.json (the session and tool hooks), skills/muster/SKILL.md (the skill)
```

## Dependencies and libraries

- **Do not reinvent the wheel.** If a crate does the job, use it instead of
  hand-rolling (PTY handling, VT parsing, newtype validation, backoff, arg
  parsing, atomic writes, ...).
- **Prefer maintained crates.** A crate that is quiet but feature-complete and
  stable is fine; a crate that is genuinely stale relative to the ecosystem is
  not. Use judgement, and prefer the actively-maintained option when choosing.
- **Roll your own only when it genuinely fits** - the logic is small and
  domain-specific, or no maintained crate covers it well. A thin, tested module
  beats a heavy or abandoned dependency.
- Keep framework crates out of `domain`; they belong to adapters.

Chosen libraries (extend deliberately, same rules apply):

| Concern | Crate |
|---|---|
| Raw mode, size and polling on a given terminal fd; rlimits, sessions, process signals; non-blocking opens | `rustix` |
| What rustix lacks: `strsignal` text and signal dispositions in tests | `libc` |
| Unix signals | `signal-hook` |
| Event loops | std threads + `crossbeam-channel` |
| PTY | `portable-pty` |
| VT parse + embed | `alacritty_terminal` |
| Validated newtypes | `nutype` |
| Byte sizes | `bytesize` |
| Arg parsing and completions | `clap` + `clap_complete` |
| CLI styling | `anstream` + `anstyle` |
| Interactive CLI frames, spinners and prompts | `cliclack` (themed through `console`), called only by the CLI's presenter (`muster-workspace/src/cli`); `Spinners` only holds the spinner line the presenter starts |
| MCP server and its tool schemas | `rmcp` on `tokio`, `schemars` |
| Desktop notifications | `notify-rust` |
| Process usage | `sysinfo` |
| Listening sockets of a process tree, and who holds a port | `listeners` |
| Readiness and wait HTTP probes; the tracker's API, over `rustls` in `muster-tracker` alone | `ureq` |
| `muster view`'s request heads, on its own std `TcpListener` server (no async runtime, no HTTP framework) | `httparse` |
| Opening the view in the default browser | std `Command` over a non-empty `$BROWSER` alone (its failure is reported), and only when it is unset or empty `xdg-open`, `wslview`, `sensible-browser` and `x-www-browser` (`open` on macOS) until one works, in a process group of its own, which no crate offers |
| The basic authorization Jira takes | `base64` |
| Reading when a Jira comment was created | `chrono` |
| Decoding the view's log query values, exactly once | `percent-encoding` |
| The view's page | Preact, htm and @preact/signals, vendored as ES modules under `muster-web/assets` with each licence beside it, embedded in the binary; no build step, no bundler, no Node at install |
| The view's page tests (dev only, `muster-web/page-tests`) | `@playwright/test` on Node through mise |
| The view's demo recording (dev only, `docs/view-demo`) | Playwright to drive the page (`record/`), Remotion with React to edit the video (`edit/`), a soundtrack mixed by its own code from the same edit (`edit/src/sound`, no audio library) out of a music track and a typewriter recording the user provides in `out/` and never commits, ffmpeg to fit the MP4 under GitHub's upload limit; Node through mise |
| Log and wait patterns | `regex` |
| Shell words of a command line | `shlex` |
| Platform state and config directories | `directories` |
| Service version comparison | `semver` |
| Todo and holder ids, and the session context's fence | `uuid` |
| Display width and text normalization, and the general categories the session context escapes | `unicode-width`, `unicode-normalization`, `unicode-properties` |
| State: projects, stacks, settings, coordination, the edit log | `rusqlite` |
| Export file and wire (de)serialize | `serde` + `serde_yaml_ng`, `serde_json` |
| Durations | `humantime` + `humantime-serde` |
| Atomic file writes | `atomic-write-file`; agent markers, which need no fsync, through `tempfile` |
| Errors | `thiserror` |
| Builders / getters | `typed-builder` + `getset` |
| Enum ergonomics | `strum` |
| Snapshot tests | `insta` |

## No magic values

- **Never write a bare meaningful literal.** Every meaningful string or number
  becomes a named `const`, an enum variant, or a config value. This includes
  durations, sizes, limits, keybindings, glyphs, labels, titles, colors, section
  names, and file paths.
- **Co-locate constants near use.** Module-specific constants live in that
  module; only genuinely crate-wide constants (app identity, etc.) live in
  `constants.rs`. Do not build one giant global dumping ground.
- Trivially-obvious, non-domain literals (`0`, `1`, an index step, empty string)
  are fine; the rule targets values that carry meaning.

## Code Style

### OOP organizes, FP computes
The code reads like good Scala: types organize it, functions compute.
Spaghetti code, stringly lists and tangled functions are bugs, not taste.

- **Organize with types.** A value type owns the behaviour that belongs to
  it as methods. Data that travels together is a struct built with a fluent
  `TypedBuilder`, never a run of positional arguments.
- **Every function is total, deterministic and free of side effects**, as
  far as its job allows. This is practical, not an effect system: no effect
  types, no monad stacks, no wrapping I/O in an abstraction only to call it
  pure. A function whose job is a side effect does it plainly; the rule is
  that effects stay visible and at the edges, and everything around them is
  plain values and functions.
  - *Total*: it answers every input with a value or a `Result`. No panics,
    and no `unreachable` arm standing for a state the types allow: make the
    bad state unrepresentable with a newtype or an enum.
  - *Deterministic*: the same inputs give the same output. The clock, the
    environment, randomness, the filesystem and processes are passed in
    through a port or an argument, never reached for from inside.
  - *Free of side effects*: I/O lives in adapters at the edge of the hexagon,
    and the core only computes values. A function that does I/O does that
    and little else, and its name and signature say so.
- **Expression-oriented.** Build values with iterator, `Option` and `Result`
  combinators and exhaustive `match`. Mutation is local and short-lived;
  prefer returning a new value to threading `&mut` flags through a loop.

### One typed source of truth
- **What is named once is named in one place.** A `strum` enum, or the type
  itself, is the source. Lists, help text, tool descriptions and tests are
  derived from it through `EnumIter`, `EnumProperty` and `EnumMessage`.
- **Never a hand-kept list mirroring something defined elsewhere**: no
  `[&str; N]` of tool, command, column or field names, no hand-counted array
  length, no parallel tables that must stay in step. A test enumerates the
  variants; it never restates them.
- **No string matching on a closed set.** If code compares a string against
  known values, those values are an enum.
- **Fragments that combine into text are one enum, never loose consts.**
  Separators, marks, joiners and keywords a module glues together (`", "`,
  `" or "`, a backtick, `":"`, `" = "`, `" AND "`) form a small grammar: one
  enum whose variants carry the pieces as strum props and a method that
  writes them (`ListForm`, `Mark`, `ColumnForm`, `SqlList`). "No magic values"
  names one literal; it never turns such a set into a row of `const`s.

### Shapes
- **More than three parameters, or two of one type in a row, is a struct**
  built with `TypedBuilder`.
- **No boolean-flag parameters.** Two behaviours are two functions or an
  enum argument (`AttachMode::ReadOnly`, not `read_only: bool`); a call site
  never reads `f(x, true, false)`.
- **No anonymous tuples across a function boundary.** Name the result
  (`OutputPosition { cursor, run_start }`, not `(OutputCursor,
  Option<OutputCursor>)`); a caller never writes `.0`.
- **No closures bound to locals** (`let f = |..| ..; f(x)`, or an
  immediately invoked `(|| ..)()`). Use a named function, a method or an
  associated constructor. A closure is for passing inline to a combinator.
- **Short functions.** A function that runs past about 40 lines, or nests
  past three levels, has steps; name each one as a method.
- **The same shape twice is a helper.** Never paste a block; extract it
  the second time it appears.
- **Tests follow the same rules.** Fixtures are named functions and builders
  shared through each crate's testing module, never closures in a test or
  copies across modules.

### Comments and Documentation
- **No trivial comments.** No obvious or redundant comments (e.g. `// set x`,
  `// return the result`). Comment the non-obvious *why*, never the *what*.
- **Doc-comment every function.** Every `pub` or internal function gets a `///`
  describing purpose, parameters, and return. Add `# Errors` for fallible fns.
- **Keep doc comments succinct** - a line or two by default; add length only when
  the complexity earns it.
- **Never use em dashes (-) in any file.** Use a plain hyphen. Applies to code,
  comments, docs, and commit messages.

### No dead code (hard rule)
- **Never leave stranded dead code.** Remove unused functions, methods, consts,
  fields, enum variants, imports, and modules the moment they stop being used.
  Never comment code out or keep it "just in case" - deleting is free and git
  remembers.
- Code orphaned by a refactor goes in the same change: if you rename or replace
  something, delete the old version immediately, not later.
- `pub` items in the library crate do not trip `dead_code`, so when you remove a
  consumer, check whether what it used is now unused and remove that too.

### Imports
- **Use normal `use` imports, never inline qualified paths** like
  `std::io::Error`. A crate-level function called through its crate
  (`serde_json::to_string`) is fine.

### Unsafe and the OS
- Reach the OS through `rustix` wherever it covers the call. A direct `libc`
  call is only for what rustix lacks, and every `unsafe` block carries a
  `// SAFETY:` comment saying why it holds.
- Formatting owns import order. `just fmt` runs nightly rustfmt with
  `group_imports = "StdExternalCrate"` and `imports_granularity = "Crate"`:
  imports are grouped std -> external -> crate, merged per crate root, and sorted
  within each group. Do not reorder by hand; run the formatter.

### Enums over dangling strings
Prefer enums over raw string literals for any fixed set of domain values compared
or matched (process state, restart policy, process action, error kind, ...). Give them
`Display`/`FromStr` via `strum` or a manual impl. Never stringly-typed.

### Enum derivations
Use `strum` derives and iterator traits for enum display, parsing, and variant
enumeration whenever they express the behavior. Do not hand-maintain option
arrays or `match` implementations for those mechanical conversions.

**Per-variant data is a `strum` attribute.** A label, title, binary name or
any other fixed value a variant carries is written on the variant
(`#[strum(message = "...")]`, `detailed_message`, `props(key = "...")`) and
read through `EnumMessage` or `EnumProperty`. Never a hand-written method
whose `match` maps each variant to a constant.

**Enum case is always kebab-case.** Whichever of `strum` or `serde` an enum
uses, its case attribute is kebab-case: `#[strum(serialize_all =
"kebab-case")]`, `#[serde(rename_all = "kebab-case")]`. Never `lowercase`,
`snake_case` or any other casing. The only exception is a name a program
outside muster fixes, spelled on each variant with `#[strum(serialize =
"...")]`: `muster_mcp::ToolName`, MCP tool names agents call in snake_case,
muster-mcp's `ArgField`, the snake_case argument names agents pass them,
muster-tracker's `LinearErrorType`, the types Linear gives its errors, and
`InternalProjectType`, the types Jira gives its projects, the
guard's `HookTool`, the tool names agents send its hook, the hooks'
`HookEvent`, the hook event names agents send them, and the store's column
enums (`ProcessColumn`, `SettingsColumn`), the column names a shipped
migration fixed. A statement on those tables names its columns through the
enum, and one that writes a whole row binds each value by its column's name
(`RowValues` from a `RowSource` whose `match` covers every column), never by
its place in a list.

### Newtypes over primitives (via `nutype`)
Wrap meaningful primitives in validated newtypes rather than passing bare
`String`/`u64`. Use `nutype` for sanitization + validation instead of
hand-rolling; only hand-write a newtype when `nutype` cannot express the rule.

```rust
use nutype::nutype;

#[nutype(
    sanitize(trim),
    validate(not_empty),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Display, Serialize, Deserialize),
)]
pub struct ProcessName(String);
```

Terminal value objects (`PaneId`, `Cols`, `Rows`) follow the same rule rather
than passing bare `u16`/`usize`.

### Structs
- **Always derive `TypedBuilder` + `Getters`** on data structs, at minimum,
  including protocol messages, status views, and event structs. The exceptions
  are RAII resource guards and stateful runtime controllers whose construction
  wires side-effecting resources (e.g. `RawModeGuard`, `ServiceRuntime`,
  `HolderServer`, `Supervisor`): these use a hand-written constructor, and a
  small private helper struct local to such a controller may use a plain struct
  literal.
- **Domain definitions are not serde types.** `ProcessSpec`, `Settings` and
  their kin derive `WithSetters` with `#[set_with]` and `#[getset(get = "pub",
  set_with = "pub")]` where they are edited by value. The export file has its
  own serde DTOs in `muster-workspace/src/exchange`, each with
  `#[serde(deny_unknown_fields)]` and converted to and from the domain with
  `TryFrom`/`From`. A domain value on a wire or in a file names its DTO through
  `muster_protocol::wire::WireForm`, and the field keeps its domain type with
  `#[serde(with = "muster_protocol::wire::form")]` (`optional_form`,
  `form_list`). The export file's coordination entries live in
  `muster-protocol/src/wire/`, because a `WireForm` impl must sit with the
  trait or the type. Only validated newtypes derive serde.
- Fields are private; expose access through `Getters`, never `pub` fields.
  This holds for clap `Args` structs and test fixtures too. The exceptions:
  - A deps struct (`SupervisorDeps`, `ServiceDeps`): its boxed ports are
    moved out once by the controller it builds, which destructures it, so its
    fields are `pub(super)` and it has no getters.
  - A controller whose impl is split across the files of its own module
    (`Supervisor`) may give its fields `pub(super)`; when those files sit in
    sibling feature folders (`MusterMcp`), `pub(crate)`.
  - A private helper struct owned by one controller and built by it with a
    struct literal (`RecordGuard`, `SharedWriter`) may give its fields
    `pub(super)`.

```rust
#[derive(Clone, Debug, PartialEq, Eq, Getters, WithSetters, TypedBuilder)]
#[set_with]
pub struct ProcessSpec {
    #[getset(get = "pub", set_with = "pub")]
    name: ProcessName,
    #[getset(get = "pub", set_with = "pub")]
    command: CommandLine,
}
```

### Defaults
- **Defaults live in the database, never in Rust or serde.** The initial
  migration seeds the settings row, and a new process takes the `default_*`
  settings for every field `muster add` leaves out, so every stored value is
  explicit. Never use `#[serde(default)]`: an optional field is an `Option`,
  and a field that tells absent from `null` is read by hand.
- **Protocol bounds are named constants, not defaults.** How long an MCP
  call may block, a page's default and largest size (`DEFAULT_LIST_LIMIT`,
  `MAX_LIST_LIMIT`) and a log read's size bound what one call costs, not what
  the user configures, so they are constants beside the code that enforces
  them. A tool description, an argument's description in its input schema
  and the server instructions name them through `muster-mcp/src/runtime/described.rs`
  placeholders, never by repeating the number.

### Secret config fields
Secrets must use a non-empty newtype, add `#[serde(skip_serializing)]`, and use a
custom `Debug` that prints `[REDACTED]` (never `#[derive(Debug)]`).

### Error handling
- Use `thiserror` for all error types.
- Each domain/adapter module defines its own error enum with descriptive
  `#[error("...")]` messages.
- The top-level `MusterError` in `crate::error` is a lean aggregate: just
  `#[error(transparent)]` + `#[from]`. Let each error's own `Display` speak.
- Fallible operations return `Result`, never panic via `.expect()`/`.unwrap()`.
  The only tolerated panics are in tests and a top-level panic hook that gives
  an attached terminal back before reporting.

### Methods, not free functions
A function belongs to a type: a method on the value it reads, an associated
constructor (`Args::from_command_line`), a `From`/`TryFrom` for a conversion,
or a method on the struct that runs the work (`Dispatcher`). A run of
functions passing the same first argument is a type waiting to be written. A
free function needs a concrete reason, such as a signature a framework fixes
(serde's `with` modules, a clap value parser), `main`, or a macro. Never
wrap functions in a struct that holds nothing just to say they are methods.

### Name functions for what they do
A function's name says what it does or returns, never who calls it or where
it is used: `agent_command`, not `words_for_register`; `parse_scope`, not
`cli_scope_helper`. A function a second caller would want under another name
is misnamed.

### No pass-through functions
Never write a function whose only job is to call another function with the
same or trivially reshaped arguments. Call the target directly. A wrapper
earns its place only by doing real work: validation, a conversion, error
mapping, or composing several calls.

### Module structure
A folder is for **grouping**, not decoration.
- **Group by feature or concern, not by kind.** A folder holds what changes
  together: muster-mcp's `process/` holds the process tools, their arguments
  and their views. Never a folder per kind of item, such as `args/`,
  `views/` or `types/`. tokio groups by concern, with `net/`, `sync/`,
  `fs/`, `io/`, `runtime/` and `time/`, and no well-regarded crate has a
  `structs/`, `traits/` or `args/` folder.
- **A level past about 10 files keeps only folders.** Once a crate or folder
  holds more than about 10 files, its level keeps only the entry file
  (`lib.rs` or `mod.rs`) and folders, plus at most a couple of genuinely
  crate-wide files, such as the crate's error.
- **Grouping keeps a crate's paths.** A folder made to group modules is
  private, and its parent re-exports what those modules offered, so moving a
  module between folders never changes another crate's imports.
- **Single-file module -> flat file** (`foo.rs`, never `foo/mod.rs` alone). A
  folder containing nothing but `mod.rs` is forbidden.
- **Multiple sibling files -> folder**, where `mod.rs` only declares and
  re-exports. One type per file.
- **Avoid module inception.** Never name a child module the same as its folder
  (`clippy::module_inception`); name the aggregate's file for its role, e.g.
  `entity`, not the folder, or name the folder for its concern, e.g.
  `session/` for `attach.rs`.

```rust
// muster-domain/src/process/mod.rs
mod ended_run;
mod entity;
mod icon;
mod policy;
mod ready_check;
mod state;

pub use ended_run::*;
pub use entity::*;
pub use icon::*;
pub use policy::*;
pub use ready_check::*;
pub use state::*;
```

## Service and holder

### Single-owner event loops
- The service, each holder and `muster view` run one synchronous loop that
  owns all of their state: `ServiceRuntime` owns every project's
  `Supervisor`, `HolderServer` owns its child's emulator, keyboard tracker
  and log, and the view's `Hub` owns its `Floor` and its streams. Every
  other thread (socket acceptor, client readers, PTY reader, timers, the
  view's pollers and connections) only sends events to that loop over a
  `crossbeam-channel`, an ask with a reply channel of its own; none of them
  touches the state. A holder's acceptor also owns its socket, which it
  alone binds again. The exceptions are the service's `LedgerSender`, which
  works from the stored delivery queue alone, and its `WakeRetrier`, a
  thread with a pending list of its own, fed arrivals over a channel, that
  asks the mailbox and the waker directly and answers no event. The one
  thing the view's pollers read from the hub is its `watched` flag, an
  `AtomicBool` the hub alone sets as the first page connects and the last
  one goes, which the parking pollers wait on.
- Nothing blocking runs on a loop. A socket read, a holder round trip or a
  bounded wait goes to a helper thread whose result comes back as an event.
- The only async runtime is the one `rmcp` needs inside `muster mcp`. It is
  shut down in the background once the client disconnects, so a tool call
  still blocking never keeps the server alive.
- Every vte parser goes through `BoundedParser`, which drops a sequence that
  runs past `MAX_PENDING_BYTES` without dispatching, so no child can grow a
  parser's buffer without bound. The one exception is the emulator's own
  `ansi::Processor`, which drives alacritty's `Term` through its `Handler`
  rather than a vte `Perform`, so `BoundedParser` cannot hold it. It is
  bounded by the emulator's `ModeScanner`, whose `BoundedParser` reads the
  same bytes first: each byte that parser drops resets the processor and
  never reaches it.

### Processes outlive the service
- Every child runs under its own holder, launched detached from the muster
  binary. A service stop, crash or upgrade never touches a running child: the
  next service adopts the live holders and rebuilds each screen from them.
- A holder's socket is a runtime artifact, not state: every one lives in
  `/tmp/muster-<uid>/<key of the state dir>/`, a short path that always fits
  a Unix socket address and that no logout removes, with the spec and error
  files of a launch beside it. No holder binds in the state directory any
  more; only holders an earlier muster started still have their sockets in
  its `holders/sock`. A record names its socket's full path, so a holder is
  adopted wherever it bound.
- A holder's acceptor thread owns its socket. Once a second without a client
  it looks whether the socket is still at its path, and binds it again, its
  folders made and checked private, when nothing is there; it never takes
  the place of anything else put there. Open connections carry on. A holder
  an earlier muster started never binds again.
- Service start reads the holder records once, as a `RecordScan`, and
  judges every holder by it with the adoption rule (`is_serving`: pid alive
  and socket accepts); adoption and both sweeps share that one reading. An
  unserved holder whose child runs on is adopted too, on a thread of its
  own, which waits a few seconds for a deleted socket to be bound again.
  Every sweep keeps the socket of a holder whose record cannot be read,
  named by the record file's stem, since that holder may well be running;
  such a holder is reported as unreadable, never as running.
- Service start sweeps the folder in the state directory an earlier muster
  bound holder sockets in once it has adopted the holders still serving
  there: every handover file goes, a serving holder's too, since a spec is
  read once at launch and an error file only by the launch waiting on it,
  and so do the sockets of holders no longer serving; the folder goes once
  it is empty. Only this folder counts its own absence as nothing to do
  before its parent is checked; `/tmp/muster-<uid>` is always checked
  first, so a squatted one is reported even before its key folder exists.
- On exit the service waits out launches still in flight, leaves every holder
  running, removes its socket and releases its lock before it answers the
  client that stopped it. A holder serves until a supervisor has collected its
  child's exit.

### PTY handling
- Spawn children under a PTY via `portable-pty`. Parse output through
  `alacritty_terminal`, wrapped by `TerminalEmulator`, into a screen and
  scrollback model the holder repaints onto any client that attaches.
- PTY read/write runs off the loop; reader threads only shuttle bytes and
  lifecycle events as messages, never shared locks on the loop's state.
- `muster attach` puts the user's terminal in raw mode through a RAII guard that
  restores on drop and on panic. Never leave the terminal in raw mode on exit.

### Testing
- **Tests live inline**, in `#[cfg(test)] mod tests { ... }` in the same file.
  `muster-workspace/tests/exec` holds the integration tests that run the
  built binary, as one crate whose suites share the fixtures in its
  `common/`.
- **Test-only types live in `#[cfg(test)]` fixture files** of their module,
  one type per file as elsewhere (`muster-holder/src/fixture/testing.rs`,
  `muster-service/src/holder_client/connection/watch.rs`,
  `muster-service/src/supervisor/testing/`), never inline in a `mod tests`.
  A fixture another crate's tests use is gated
  `#[cfg(any(test, feature = "testing"))]` and `pub`, and the other crate
  enables `testing` only from its dev-dependencies. A fake is shared, not
  copied: one `ChannelSink` and one `ThreadLauncher` with its `Holders` and
  one holder `Harness` (`muster-holder`), one `FakeService`
  (`muster-client`), one `FakeAgentMarkers`, `FakeMailbox`,
  `FakeMailFlags` and `FakeMailImages` (`muster-domain`'s
  `coordination/testing/`), one raw HTTP client with its `HttpReply`
  (`muster-web/src/http/reply/http_reply.rs`) and one event-stream reader,
  `EventReader` (`muster-web/src/http/reply/event_reader.rs`), which share
  the request they send and the head they parse (`reply_head.rs`), one `wait_until`
  (`muster-os/src/testing/test_wait.rs`). The
  exec suite keeps its own `wait_until` in `tests/exec/common/wait.rs`, with
  a 30 s bound for a whole binary's start and stop. Every fixture fn gets a
  doc comment.
- **A `testing` gate never changes behaviour unless a test arms it.** Cargo
  unifies features under `cargo test`, so the `muster` binary the exec suite
  runs is built with every `testing` feature its dev-dependencies turn on,
  while the shipped binary has none.
- **Snapshot CLI output with `insta`**: help text, tables and JSON. Tests run
  on CI, not locally (see Commands), so a new or changed snapshot is written
  by hand, read line by line against the code that prints it, and verified
  by CI; never accept a `.snap.new` unread.
- **Use getters** to read private fields in tests rather than making fields `pub`.
- Pure domain logic (state machines, config parsing) has direct unit tests with
  no terminal involved.
- Tests that spawn a service or holder use isolated state directories and stop
  every process they start.

## Commands

Use the `justfile`:

```bash
just build        # cargo build --workspace
just check        # cargo check --workspace --all-targets
just test         # cargo test --workspace --all-features
just run          # run the CLI (just run -- ps, just run -- up)
just fmt          # format every crate (nightly rustfmt, honors rustfmt.toml)
just fmt-check    # verify formatting
just lint         # cargo clippy --workspace --all-targets --all-features -- -D warnings
just lint-crates  # cargo clippy -p <crate> --all-targets -- -D warnings, for each crate alone
just package      # package every crate as crates.io would, unverified: verifying resolves siblings from crates.io, so `cargo publish` verifies each at release
just bump 0.12.0  # set the release version of every crate and its sibling pins
just audit        # check Cargo.lock against the RustSec advisory database
just vendor-web   # re-vendor the view page's libraries, font and icons from pinned tarballs
just page-test    # check the view page in Chromium against a fake stream
just demo-view    # record the view demo from a sandboxed stack into docs/view-demo/out
just ci           # what CI runs: fmt-check + lint + lint-crates + test + package + audit
```

Formatting requires nightly rustfmt (for the unstable import options). `just fmt`
locates the installed nightly toolchain and overrides `RUSTFMT`; it does not
change any global tool config.

**Tests run on CI, not locally.** Locally run only `just fmt`, `just lint`
and `just lint-crates`; `just test`, `package` and `audit` run on the pull
request's CI, which runs `just ci`.

## Working in this repo

muster's own coordination is always in use here. A session or subagent
starts by reading the notes and todos (`muster note`, `muster todo`, or
`note_read` and `todo_list`), takes a lock or claims a todo before work
another must not repeat, and leaves a note when it learns something the next
one would otherwise rediscover.

## Releasing

A release is a version bump on `main`: `just bump <version>` on a branch,
merge it, and the release workflow publishes every crate not yet at that
version through crates.io Trusted Publishing, then tags it. A version
whose `v<version>` tag sits on another commit at that version is
released, so the run does nothing, a revert back to it included; a tag on
a commit at another version is a stray one, and the run fails until it is
gone. Otherwise only the commit that set the version releases it, so the
crates, the tag and the `release` branch come from one tree, and a re-run
of that commit's run finishes a release that failed part way. Any other
commit fails loudly, naming that commit: re-run its release run. GitHub
re-runs a run only within 30 days, and a later merge can cancel a bump's
run while it waits behind another, so re-run it promptly; once it cannot
be re-run, the way out is a new version bump. Before any upload it looks
every crate up, and fails at once if one has never been published,
because Trusted Publishing cannot create a crate name. It also fails when
the plugin's version in `plugin.json` or `marketplace.json` is not the
release's. The publish job, where dependency build scripts run, holds a
read-only token and the Trusted Publishing id token; the GitHub release
and its tag come from `create-release`, a job that builds nothing and
alone may write to the repository.

Last, a job of its own, `push-release-branch`, fast-forwards the `release`
branch to the released commit, which is what `muster mcp add` pins every
agent's marketplace to. It runs no cargo and builds nothing, reads the
repository with a read-only token, and is the only job that sees the
deploy key:

- The ruleset "Release branch" on `refs/heads/release` blocks creating,
  updating, deleting and force-pushing it for everyone but deploy keys.
  Its bypass covers every deploy key and lifts the no-rewind rule too, so
  forward-only rests on the workflow's plain push, which git refuses to
  run as anything but a fast-forward.
- The ruleset "Release tags" on `refs/tags/v*` blocks updating, deleting
  and force-pushing a tag; creating one stays open, so `create-release`
  can tag. A `v<version>` tag someone creates early on a commit not at
  that version fails that version's release run until the tag is gone,
  which takes turning the ruleset off.
- The write deploy key's private half is `RELEASE_DEPLOY_KEY`, a secret of
  the `release-branch` environment, which only `main` can deploy from.
  The job fails at once, before any push, when the secret is empty, writes
  it to a 0600 file in `$RUNNER_TEMP`, pushes over SSH against GitHub's
  published ed25519 host key, and removes the file.
- Keep it the only write deploy key: the bypass would let any other one
  rewrite `release`. And no `pull_request_target`, `workflow_run` or other
  workflow that runs on `main` for outside input may name the
  `release-branch` environment, which checks only the branch.

The first release creates the branch the same way; until then `mcp add`
fails at its marketplace add, changing nothing.

### First release of the split crates

0.11.0 is on crates.io as the single `muster-workspace` crate; the eleven
library crates are new names. Their first release is **0.12.0**, done once:

1. Check each name is still free: `curl -s -o /dev/null -w '%{http_code}'
   https://crates.io/api/v1/crates/<crate>` answers 404 for all eleven.
2. On crates.io, Account Settings -> API Tokens: create a token with the
   `publish-new` scope only, crate pattern `muster-*`, short expiry.
3. On a branch from a freshly fetched `main`: `just bump 0.12.0`, commit
   `chore(release): bump version to 0.12.0`, and open the PR. Wait for CI to
   pass and for review. Published versions are permanent, so nothing may
   change in a library crate after the next step.
4. Check out the PR's head with a clean tree (`git rev-parse HEAD` equals
   the PR head; note it as the published sha), and from it publish the
   eleven by hand in dependency order (every normal and dev dependency
   before the crate that names it), each
   with `CARGO_REGISTRY_TOKEN=<token> cargo publish -p <crate> --locked`:
   `muster-domain`, `muster-application`, `muster-os`, `muster-terminal`,
   `muster-store`, `muster-herdr`, `muster-protocol`, `muster-holder`,
   `muster-service`, `muster-client`, `muster-mcp`. Not `muster-workspace`:
   CI publishes it. crates.io rate-limits new names; on HTTP 429 that crate
   was not published, so wait the time it names and retry the same crate
   before going on to the next.
5. For each of the eleven: crate page -> Settings -> Trusted Publishing ->
   Add: GitHub, owner `sagoez`, repository `muster`, workflow `release.yml`.
   Then require Trusted Publishing for it, as `muster-workspace` does.
6. Revoke the token.
7. Merge the PR with no further commits. The workflow finds the eleven at
   0.12.0, publishes only `muster-workspace` 0.12.0, and tags `v0.12.0`.
   If `main` moved meanwhile, first
   `git fetch` and check that
   `git diff <published sha> origin/main -- muster-domain muster-application muster-os muster-terminal muster-store muster-herdr muster-protocol muster-holder muster-service muster-client muster-mcp`
   is empty. If it is not, the published libraries no longer match `main`:
   do not merge; bump again (0.12.1) and release that, which CI publishes in
   full, all twelve crates.

If the bump reached `main` before step 4, its release run fails at the
lookup and publishes nothing. Do steps 4 to 6 from the bump commit on
`main`, and run the release on that same commit: re-run its failed release
job if `main` has not moved since. If `main` has moved, publish from
`main`'s current tip instead (after the step 7 check against the bump
commit), then start the workflow by hand on `main` (`workflow_dispatch`
with `version: 0.12.0`), so the libraries and `muster-workspace` come from
one tree. Re-running a job on the commit it ran on also finishes any release
that stopped half way: crates already at the version are skipped.

### First release of muster-web

`muster-web` is a new crate name, so the release workflow fails at its
lookup until it exists. The first release that includes it, version `<v>`,
is done once by hand, as above:

1. Check the name is still free: `curl -s -o /dev/null -w '%{http_code}'
   https://crates.io/api/v1/crates/muster-web` answers 404.
2. Create a token with the `publish-new` scope, plus `publish-update` for
   its siblings, crate pattern `muster-*`, short expiry.
3. Open the `just bump <v>` PR and wait for CI and review.
4. From the PR's head with a clean tree (note it as the published sha),
   publish by hand at `<v>`, in the order of the split crates' step 4,
   every sibling `muster-web` needs before it (`muster-domain`,
   `muster-application`, `muster-os`, `muster-terminal`, `muster-store`,
   `muster-herdr`, `muster-protocol`, `muster-holder`, `muster-service`,
   `muster-client`, `muster-mcp`), then `muster-web`, each with
   `CARGO_REGISTRY_TOKEN=<token> cargo publish -p <crate> --locked`. Not
   `muster-workspace`: CI publishes it.
5. On `muster-web`'s crate page: Settings -> Trusted Publishing -> Add:
   GitHub, owner `sagoez`, repository `muster`, workflow `release.yml`; then
   require Trusted Publishing for it.
6. Revoke the token.
7. Merge the PR with no further commits, with the same check of `main`
   against the published sha as the split crates' step 7, `muster-web`
   added to the paths. The workflow finds every library at `<v>` and
   publishes only `muster-workspace`.

### First release of muster-tracker

`muster-tracker` is a new crate name too. The first release that includes it
follows the steps of muster-web's, with `muster-tracker` in its place and two
differences. In step 4, publish by hand only `muster-domain`, `muster-os` and
then `muster-tracker` at `<v>`, the two it needs before it. In step 7, check
those three paths against the published sha; the workflow then finds them at
`<v>` and publishes every other crate.

## Review gate

Every new feature passes this gate before it is called done:

1. **Four adversarial reviewers**, run in parallel as independent subagents.
   Each gets the full diff and one lens: correctness and edge cases;
   concurrency, process lifecycle and failure paths; security and untrusted
   input (MCP, IPC, the database, the export file); architecture and the rules
   in this file.
   Each reviewer tries to break the change, and every finding is verified
   against the code before it is acted on. Each finding that survives owes a
   regression test that fails without its fix. Since tests run on CI, that
   failure is shown on the pull request's CI, the test pushed to the feature
   branch before its fix, or argued from the code: which assertion the old
   code breaks, and why.
2. **`/code-review`** on the same diff after the adversarial findings are fixed.
3. Repeat both until a full round surfaces no Critical or Important finding
   and only a few Minor ones (a handful, never dozens), and CI is green on
   the feature branch's pull request; merging it is then the user's. Those
   Minors are logged as a backlog, not left unrecorded.

## Git

- **Never add AI attribution to commits or PRs** - no `Co-Authored-By`, no
  "Generated with" footer. Commit text reads as if the author wrote it.
- **Never use `git checkout` / `git restore`** (or anything that discards
  uncommitted changes) without asking first.
- **Never commit to or push `main`, and never merge: merging is the
  user's.** Committing and pushing a feature branch is part of opening the
  pull request the user asked for, so CI can run the tests the Commands
  section keeps off local machines. Never force-push, rewrite or discard
  pushed history without asking first.

## Environment

- **Do not install software globally or change global tool config** without
  explicit permission (no `mise use -g`, `rustup default`, `apt`, `npm -g`, ...).
- When a specific tool/version is needed, use an isolated per-project mechanism.
