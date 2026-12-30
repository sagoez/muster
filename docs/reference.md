# muster reference

The details behind the [README](../README.md): how projects are found, every
process field, the stack file, settings, commands, exit codes, JSON output,
the shell hook, ports, attach and open, logs, the service, and the MCP tools.
`muster --help` and `muster <command> --help` are the source of truth for
flags.

## Projects

A project is a folder. The first `muster add`, `run`, `import` or `init` that
adds a process to a folder registers it, named after the folder (`shop`, then
`shop-2` for a second folder of that name, with control and format characters
escaped). `/`, your home folder, a folder above it and a folder holding a
registered project are never registered.

A project needs no process. `muster projects add [FOLDER]` registers a folder,
the current one by default, with nothing to run, so notes, todos, values and
locks work there; agents do the same with the MCP tool `project_register`. It
refuses what `add` refuses, and a folder inside a project too, whose project
covers it already. Its folder is only ever the argument: `--project` names a
project, so `projects add` refuses it. A folder that is a project already is
reported as one and the command succeeds, writing nothing. Notes, todos,
values, locks and `coordination import` never register a folder: outside every
project they fail and name `muster projects add`.

A command acts on the project given by `--project` (a registered name, trimmed,
or a folder, taken exactly, when the value as given contains `/` or starts with
`.` or `~`; an absolute or `~` path led by a space is refused), then
`$MUSTER_PROJECT` (set inside every process muster runs), then the deepest
registered folder containing the current directory. A folder inside a project
is that project, except for `add`, `run`, `init` and `import`, which register
it as a project of its own. When `$MUSTER_PROJECT` points `add`, `set`, `rm`,
`init` or `import` away from the project the current directory is in, the
command says which project it acts on. `config`, `service` and bare
`projects` act on the whole machine and refuse `--project`. Bare `muster` is `muster ps` inside a
project and `muster ps --all` outside one.

## Where things live

`muster.db`, a SQLite database in the state directory (`~/.local/state/muster`
on Linux, `~/Library/Application Support/muster` on macOS), readable by its
owner only, holds every project's stack, the settings, the coordination state,
the agent edit log and how each process last ended. The state directory also
keeps holder records and process logs. No new holder puts its socket there.
The markers naming each running agent (see [Agent names](#agent-names)) live
in `agents/` in the runtime folder the service socket would use, which a
reboot clears unless it falls back to a `/tmp` kept on disk.

Each process's holder listens on a Unix socket in `/tmp/muster-<uid>/<key>/`,
a folder named for the state directory. The path is short enough to fit a
Unix socket address however long your home folder is, and no logout removes
it. Both folders must be yours with mode 0700, and `muster doctor` reports one
that is not. The error names the folder, its owner and what clears it: one of
your own with another mode only needs `chmod 700`; a link to a folder is
replaced by that folder, so nothing kept in it is lost; any other file or link
in its place is removed; one another user made in `/tmp` stays until its owner
or an administrator removes it, or a reboot clears `/tmp`, and no holder can
start until then. Every path in a suggested command is quoted for the shell.

If something deletes a running holder's socket, by hand or a tmp cleaner, the
holder makes it again within about a second, its folders too; until then
`muster attach` cannot reach it, so try again. A file put in the socket's place
is left alone while the holder runs, and so is a folder that is not yours with
mode 0700: the holder is out of reach until you remove it. A holder an earlier
muster started never makes its socket again: `muster stop` its process, then
`muster start` it. If no service was still connected to the old holder, it
stays until you kill it or the machine reboots; `ps ax -o pid,command | grep
__holder` lists every holder with the spec it started from, which is named like
its socket with `.json` in place of `.sock`.

Every muster process must see the same `/tmp`: a service or terminal run in a
sandbox with a private `/tmp` (systemd `PrivateTmp=`, some Flatpak or snap
apps) cannot reach the holders of one that is not.

A holder an earlier muster started keeps its socket in `holders/sock` in the
state directory. The service still adopts it there. At each start it removes
the handover files in that folder and the sockets of holders that ended, and
it removes the folder once it is empty. `muster doctor` says when the folder
holds only running holders' sockets, which is fine, and warns about anything
else left there, saying whether the next start removes it or you should.

The service listens in `$XDG_RUNTIME_DIR/muster`, else `/tmp/muster-<uid>`,
which must be yours with mode 0700, and records its socket in
`service.socket` in the state directory so a command started with a different
runtime directory still reaches it. A client talks only to a service running
as you. A refused service socket folder's error says what clears it, as above.
When another user made `$XDG_RUNTIME_DIR/muster`, you can also set
`XDG_RUNTIME_DIR` to a directory of your own to move the service socket;
that does not help with `/tmp/muster-<uid>`, which holds every process's
socket too. A service socket path too long to fit is refused with a hint to
set a shorter `XDG_RUNTIME_DIR`.

The service writes one JSON line per notice to `service.log` in the state
directory, rotated to `service.log.1` past 1 MiB.

## Processes

```sh
muster add web --cwd frontend --env PORT=5173 --restart on-failure -- npm run dev
muster add worker --stop-signal interrupt --stop-grace 10s -- bin/worker
muster set web --autostart --description "the dev server"
muster rm worker
```

One argument after `--` is a shell expression; several are joined as shell
words. A process has:

- a name, unique in the project, at most 64 characters, with no control or
  format characters; a project holds at most 100 processes;
- a command, run by the shell, at most 8192 characters;
- `--cwd`, where it runs, stored relative to the project folder when inside it;
- `--env KEY=VALUE`, repeatable: at most 64 variables, names up to 128
  characters, values up to 8192;
- `--description`, at most 300 characters;
- `--icon NAME`, the mark `muster view` draws it with, a brand name such as
  `vite` or `postgresql`; a wrong name lists the known ones. Left out, none
  is stored and `muster view` shows one picked from its command;
- `--autostart` / `--no-autostart`, whether `muster up` starts it;
- `--restart`: `never`, `on-failure` or `always`, with backoff;
- `--stop-signal` `terminate` (SIGTERM) or `interrupt` (SIGINT), and
  `--stop-grace`, how long a stop waits before SIGKILL, at most `1h`;
- a readiness check: `--ready-log TEXT` (with `--ready-regex`),
  `--ready-port PORT` or `--ready-http URL` on localhost, and
  `--ready-timeout`. A run that misses it raises a warning and keeps running;
  a service that takes over a run not ready yet, once its timeout passed,
  checks it for that long again;
- `--port PORT`, repeatable, the TCP ports it listens on, at most 16 distinct
  ports from 1 to 65535;
- `--after PROCESS`, repeatable, a process of the same stack it starts after (see
  [Start order](#start-order)).

A field left out takes the matching `default-*` setting, and the process stores
that value. `muster add` never starts anything.

`muster set <name>` changes only what it is given: `--command` or a new
command after `--`, `--env` and `--unset-env`, `--icon NAME`, and
`--no-cwd`, `--no-description`, `--no-icon`, `--no-ready`, `--no-ports` and
`--no-after` to clear. `--port` and `--after` replace the stored list. A
running process keeps its current run until `muster restart`, and `set` says
when one is needed; a log check set on it counts from that restart. A `set`
that changes nothing succeeds and says so (`"changed": false`).
`muster rm` stops each process it removes and waits for it. A name cannot
be changed; remove and add again.

A command that starts processes, and a wait for `running`, holds on until each
child has run for half a second, so one that exits at once is reported failed
or exited, not started.

### Start order

A process with `--after db` launches only once `db` is up: past its readiness
check when it has one, otherwise running. Until then it shows as `waiting` in
`muster ps`, with what it waits for under it (`waiting_on` with `--json`), and
it waits as long as that takes, even past a readiness timeout. Starting it
starts each process it starts after that runs nothing, `up` included. Once it
runs, the order is done with it: a crash or restart of `db` leaves it alone.
Stopping it, or `muster down`, ends the wait. A name the stack lacks, or
processes starting after each other in a loop, are refused when the stack is
edited, and `muster rm` refuses a process others start after until their
`after` no longer names it.

## Stack file

`muster export [FILE]` writes the stack to `muster.yml` in the project folder,
or to `FILE` (`-` for stdout), and needs `--force` to overwrite. Working
directories are written relative to the project, and a process working outside
the project is refused until `muster set <name> --cwd` moves it. Environment
variables are written by name with a null placeholder; `--with-env` writes the
values too, to a file only its owner can read.

`muster import [FILE]` loads a stack file into the current folder, registering
it when needed. It refuses names the project already has unless given
`--merge` (replace those) or `--replace` (make the stack exactly the file,
stopping what it removes). `--dry-run` prints the plan. An import reads only a
regular file of at most 1 MiB, and refuses a file that still has an
environment placeholder or whose `working_dir` is empty, absolute, or leads out
of the project through `..` or a symlink.

```yaml
# muster stack: `muster import` loads it into a project.
version: 1
processes:
  - name: web
    command: npm run dev
    working_dir: frontend
    icon: vite
    environment:
      PORT: "5173"
    autostart: true
    restart: on-failure
    stop:
      signal: terminate
      grace_period: 5s
    ready:
      log: ready in
      timeout: 60s
    ports:
      - 5173
```

`icon` is optional, one of the names `muster add --icon` accepts, and a name
muster does not know is refused on import. `ready` is optional and takes one of
`log` (with `regex: true`), `port` or `http`, plus a `timeout`. `ports` is
optional, ascending, and left out when empty. `after` is optional, kept in
the order written, left out when empty, and each name must be a process the
stack holds once imported: one of the file's, or with `--merge` one the
project keeps. The file never names the
project: the folder that imports it is the project.
[examples/muster.yml](../examples/muster.yml) is a complete example.

`muster init` reads `package.json` scripts, `Procfile.dev` and `Procfile`,
public `justfile` recipes, `Makefile` targets and compose files, and offers
what it finds with the likely dev commands preselected. It never runs them. At
a terminal it asks; elsewhere it prints the candidates, and `--yes` adds the
suggested ones.

## Settings

`muster config` lists them, `muster config get <key>` prints one, and
`muster config set <key> <value>` changes one.

| Key | Value |
|---|---|
| `desktop-notifications` | `true` or `false`: whether failures raise a desktop notification |
| `default-size` | `ROWSxCOLS`, such as `24x80`: the terminal size a process starts with, 1 to 1000 rows by 2 to 2000 columns |
| `detach-key` | a Control chord, such as `ctrl-\`, that ends `muster attach`; `ctrl-m`, `ctrl-j`, `ctrl-i`, `ctrl-h` and `ctrl-c` are refused |
| `log-max-size` | `16KiB` to `1GiB`, such as `10MiB`: when a process's log rotates |
| `scrollback` | 0 to 100000 lines of history per process terminal |
| `color-scheme` | `dark` or `light`: the colors a process's terminal reports |
| `default-autostart` | `true` or `false` for a new process |
| `default-restart` | `never`, `on-failure` or `always` for a new process |
| `default-stop-signal` | `terminate` or `interrupt` for a new process |
| `default-stop-grace` | a duration up to `1h`, such as `5s`, for a new process |
| `mcp-stack-edits` | `allow` (default) or `read-only`: whether an agent may add, change or remove processes |
| `idle-stop` | a duration such as `30m` (default), or `never`: how long a project keeps running once no shell is in it |
| `mail-trust` | `information` (default) or `peer`: whether an agent waits for you before acting on a request in another agent's message, or treats it as a teammate's and asks you only before anything irreversible or outward-facing |

`detach-key` applies at the next attach; `desktop-notifications`,
`mcp-stack-edits`, `idle-stop` and `mail-trust` at once; the size, scrollback, log size and
color scheme to processes started afterwards; the `default-*` settings to
processes added afterwards. Over MCP, `config_set` changes only the `default-*`
settings.

## Commands

| Command | What it does |
|---|---|
| `muster ps [--all] [--commands] [--wide]` | List processes, one line each with its state, ports, uptime, usage, restarts and last exit, why a failed one failed, a count by state and what to run next; the heading shows the shells in the project or the time left before it stops. `--wide` prints every column as a table, readiness and pid included |
| `muster up` / `down` | Start every autostart process / stop every process |
| `muster start [name] [--wait [--timeout D]]` | Start a process, optionally waiting until it is ready |
| `muster stop [name]` | Stop a process through its stop policy |
| `muster restart [name] [--wait [--timeout D]]` | Restart a process, waiting as `start` does |
| `muster wait [name] [--log P [--regex] \| --port N \| --http URL [--status C] \| --state S] [--since CURSOR] [--timeout D]` | Wait for a line, a connection, an HTTP answer, a state, or the readiness check |
| `muster pause [name]` / `resume [name]` | Suspend and resume a process (SIGSTOP, SIGCONT) |
| `muster kill [name]` | Kill a process at once |
| `muster logs [name] [-f] [--screen] [-n N] [--since CURSOR] [--grep P [--regex]] [--errors]` | Print, follow or filter a process's log, or print its screen |
| `muster attach [name] [--read-only]` | Show a running process in this terminal and type into it |
| `muster open [name] [--read-only] [--direction right\|down]` | Show a running process in a new herdr pane beside this one; outside herdr, `attach` |
| `muster add <name> [options] -- <command>` | Add a process, registering the folder |
| `muster set <name> [options]` | Change a process's fields |
| `muster rm <name>...` | Remove processes, stopping them first |
| `muster run [--name] -- <command>` | Add a command, start it and attach |
| `muster view [--port N] [--no-open]` | Serve a live, read-only page of every project's processes on 127.0.0.1 and open it in the browser, on the floor `-p` names; never starts the service |
| `muster config [list\|get\|set]` | Read and change settings |
| `muster export [FILE] [--force] [--with-env]` | Write the stack to a file |
| `muster import [FILE] [--merge\|--replace] [--dry-run]` | Load a stack file |
| `muster init [--yes]` | Detect a stack in the folder and add it |
| `muster shell-init <bash\|zsh\|fish>` | Print the shell hook |
| `muster projects` / `projects rm <project>` | List registered projects, or remove one with its processes and coordination state (the folder is untouched) |
| `muster projects add [FOLDER]` | Register a folder, the current one by default, as a project with no process |
| `muster projects set [PROJECT] --idle-stop <DURATION\|never\|default>` | Give a project its own idle stop, or follow the setting again |
| `muster notices` | Show the stack edits agents made, and the failed starts, forced stops and crashes the service recorded; never starts the service |
| `muster service status` / `stop` | Show or stop the service; processes keep running |
| `muster note` / `todo` / `kv` | Read and write the project's shared notes, todos and key-value state, paged with `--limit` (50 by default, at most 200) and `--cursor`; `todo rm` refuses a todo another agent holds unless `--force` |
| `muster lock` / `lock release <name>` | List agents' locks, or clear one left behind |
| `muster message [--to AGENT]` | List the messages agents sent each other on this machine, oldest first, paged with `--limit` and `--cursor` (see [Mail](#mail)) |
| `muster message send <agent> <body> [--image FILE]` | Send an agent a message, which its hooks show it, credited to the muster CLI; `--image` sends a picture with it (see [Mail](#mail)) |
| `muster message broadcast <body> [--image FILE]` | Send every agent seen in the project in the last 24 hours a copy of one message, at most 20 agents; the one `message` command that takes `--project` |
| `muster message agents` | List the agents seen in the last 24 hours, the most recently seen first |
| `muster wakes [--limit N]` | List how the newest wakes of agents' mail went: prompted, mid-turn or the user told and why, each marked as a send's wake or the service's retry; the newest 500 are kept |
| `muster worktrees [--remove]` | List the project's git worktrees, each marked main, safe (clean, every commit on a remote), dirty, unpushed, locked (git refuses to remove it), missing (its folder is gone; `git worktree prune` clears it) or in use (a process runs inside it); `--remove` removes every safe one and never any other, goes on past one git refuses (listed as `failed` in the JSON), and deletes the ignored files of a safe worktree, such as a `.env` |
| `muster ledger [--todo ID] [--agent A] [--kind K]` | List what agents recorded about their work in this project, oldest first, paged with `--limit` and `--cursor` |
| `muster tracker` | Show the issue tracker this project's ledger is sent to, and each linked todo with how many of its entries were sent, wait or were refused (see [Sending the ledger to a tracker](#sending-the-ledger-to-a-tracker)) |
| `muster tracker connect linear --team KEY --token-command CMD` | Send the ledger of linked todos to that team's issues |
| `muster tracker connect jira --site HOST --team KEY --token-command CMD` | The same, to the issues of a Jira Cloud project |
| `muster tracker resume` / `disconnect` | Send again after a pause, or stop sending and unlink every todo |
| `muster todo link <id> <issue>` / `todo unlink <id>` | Link a todo to an existing issue, or unlink it |
| `muster coordination export\|import` | Move the coordination state as YAML |
| `muster mcp [--project P] [--as NAME] [--print-config]` | Serve muster to an agent over MCP |
| `muster mcp add\|remove <claude\|codex\|opencode\|zed>` | Install muster's plugin, its MCP server, hooks and skill, through the agent's own plugin commands, or uninstall it; print the OpenCode plugin or Zed server entry |
| `muster mcp context [--project P]` | Name the agent from its session start's input on stdin and say that name, then print the project's notes, open todos, open threads (the newest ledger entry of each unfinished todo), held locks and the other registered projects for an agent's session; outside a project, a line naming how to register one; always exit 0 |
| `muster doctor` | Check the database, projects, stored processes, completions, the shell hook and the terminal workspace |
| `muster completions <shell>` | Print the line that enables completions |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | A process did not end up as asked, the action failed, or the current state refused it (a taken name, an import conflict, a folder holding a project, a folder `projects add` finds inside a project, a todo another agent holds) |
| 2 | The command line could not be parsed, an option was given to a command that does not take it, set named nothing to change, a confirmation is missing, or a question was cancelled |
| 3 | The muster service is unavailable or runs a newer version |
| 4 | An invalid value: not a project, an unknown project or process, a refused argument, or an unusable file |
| 130 | Interrupted with Ctrl-C while it waited at a terminal |

Every invalid value exits 4, whether the argument parser or the command
refuses it. Exit 2 is for how the command line is put together, never for
a value on it. A valid
request the current state refuses exits 1 with the kind `conflict`.

## At a terminal

When stdin, stdout and stderr are all terminals, `--json` is not given,
`NO_COLOR` is unset or empty and `TERM` is not `dumb`, commands that act frame
their output with a spinner, and a command missing a process name offers a
list to pick from. Ctrl-C exits 130; before the request is sent it cancels
with nothing changed. Anywhere else muster prints plain lines and asks nothing:
a question it would have asked fails with exit 4 naming the argument, and
`muster projects rm` needs `--yes`.

Every line that says how something went carries a mark:

| Mark | Colour | Means |
|---|---|---|
| `◇` | green | done or healthy: an action that worked, a process running and ready |
| `▲` | yellow | a warning, the command goes on: starting, waiting, not ready, restarting, unsupervised |
| `■` | red | a problem: failed, or the command stopped |
| `○` | dim | idle: stopped, pending, paused |

Colour means status only; detail sits two spaces under its mark, dimmed. A
stream is coloured only when it is a terminal and `NO_COLOR` is unset or empty;
`CLICOLOR` and `CLICOLOR_FORCE` are honoured. Lines marked `▲` or `■`, with
their detail, go to stderr and every other line to stdout. Listings are the
exception: `ps`, `notices`, `projects` and the other commands that answer with
data print every line on stdout, so `muster ps | grep` still sees a failed
process. A process whose child ended with a failure reads `failed` (its
`--json` state stays `crashed`), and an exit reads the same everywhere:
`exit 127`, `signal SIGKILL`. `muster wait` marks a match `◇`, a wait that ran
out of time `▲` with how to keep waiting, and a failure `■` with the run's last
lines. A command that can fail ends by saying what to run next, as a command
that works when pasted: it names the project with `-p` when the command was
run with `-p`, under `--all` or outside the project's folder, by its folder
written from `~` when the name starts with `.` or `~` or holds a `/`, which
`-p` would take for a folder where the command is pasted, passes a name
that starts with `-` after `--`, and offers `muster up` only when a stopped
process autostarts, else `muster start` for the first:

```
starter  ~/Work/starter

■ infra      failed    exit 1 · 2m ago
  Conflict. The container name "/pubsub-emulator" is already in use by…
◇ web        running   :3000 · up 2h 4m · 1.2% · 128.0 MiB · attached
▲ worker     starting  not ready yet · 2 restarts
○ analytics  pending

1 failed · 1 running · 1 starting · 1 pending
Run muster logs infra to see why it failed.
```

The reason under a failed process is the process's own text, not muster's: the
last line with text that its failed run logged, read as `muster logs -n`
reads it from at most the run's newest 64 KiB, made printable, its tabs
expanded, and cut to the width of the terminal it is drawn on. A run that
never launched shows the error that kept it from launching instead, and its
next step is `muster notices`, since it logged nothing; one that logged
nothing shows no reason. A process stopped while its policy waited to
restart it reads `stopped`, in `ps`, `ps --wide` and the chooser alike. The
service does not store a stop, so after the service restarts, a process
stopped on request reads `pending`, never `failed`.

A command that fails exits 1 even when the reader of its output went away,
as `| head -1` leaves it: the code is set before anything is written.

## JSON

Every command but `mcp`, `completions` and `shell-init` takes `--json` and
prints results and failures as JSON on stdout. Keys are snake_case, enum
values kebab-case (`on-failure`, `in-progress`), durations are seconds (an
`idle_stop` that never comes is `null`), and times are RFC 3339 in UTC to
the second. A setting's `value` is the text `config set` takes, such as
`"5s"`. A process definition:

```json
{"name": "web", "command": "npm run dev", "working_dir": "frontend", "description": null,
 "icon": "vite",
 "environment": {"PORT": "5173"}, "autostart": true, "restart": "on-failure",
 "stop": {"signal": "terminate", "grace": 5.0}, "ready": {"port": 5173, "timeout": 30.0},
 "ports": [5173]}
```

A project appears as `{"name": "shop", "root": "/home/me/shop"}`. A command or
tool that may register a project (`add`, `run`, `import`, `init --yes`,
`projects add`, `process_add`, `project_register`) names it the same way under
`registered`, present only when that call registered it. `muster logs --json` carries the
`cursor` just past the text, to pass as `--since`;
`muster logs -f --json` prints one object per line. The coordination commands
answer in the shapes of the matching MCP tools, and `muster doctor --json`
lists each `check` with its `outcome`.

## Shell hook

| Shell | File | Line |
|---|---|---|
| bash | `~/.bashrc` | `eval "$(muster shell-init bash)"` |
| zsh | `~/.zshrc` | `eval "$(muster shell-init zsh)"` |
| fish | `~/.config/fish/config.fish` | `muster shell-init fish \| source` |

At each prompt the hook runs `muster __shell-report` in the background and
moves on, so a missing binary or a stopped service changes nothing. It exports
`MUSTER_SHELL_PID` and adds no alias or exit trap. Only interactive shells load
it, a shell running as a user who does not own the state directory reports
nothing, and the shell of a pane `muster open` made loads no hook, so it never
occupies the project or holds off its idle stop.

Entering a registered project's folder starts its autostart processes, as
`muster up` would, and the next prompt prints a `muster:` line saying what
happened. Registering a project around a shell that is already in it does not
count as entering. The hook passes the time of the first prompt it drew in its
folder, and a project registered later was registered around the shell, even
when the report of the `cd` reads the projects only after the registration.
bash 5 and zsh read that time from their own clock and fish from `date`; a
shell that cannot read it keeps the time of its first report in that folder.
A muster command that registers a project, run straight from a hooked shell
with both inside the new project, as
`cd x && muster add --autostart web -- npm run dev` is, also tells that
shell's record it is there, so the prompt after it is not an entering either;
once that shell has left, coming back is an ordinary entering. A registration
from elsewhere, as `muster -p x add`, or run by anything but the shell
itself, as a child shell, a script or `npm` is, gives the shell no such
pass. A process you stopped yourself stays stopped.

Leaving is noticed at that shell's next report, and a shell that ends within a
few seconds. Once no shell has been in the project for `idle-stop`, muster
stops its running processes, raises a warning and an `idle-stopped` event, and
leaves them stopped. A shell entering, or a start from the CLI or MCP, cancels
a pending stop. Only a shell seen leaving starts the countdown, so a project
brought up with no shell in it is never stopped for want of one.

`muster projects set --idle-stop 10m` gives one project its own value, and
`--idle-stop default` makes it follow the setting again. `muster doctor` warns
when the shell it runs from has not loaded the hook, with the line to add.

## Ports

Before every start, muster lists the machine's listening sockets once and
refuses the start when a declared port, or the readiness port, is held. The
refusal names the first port held and its holder: the project and process when
muster runs it (with the `muster down` or `muster stop` that frees it), or the
pid and command line otherwise. The process shows as `blocked` in `muster ps`
until a later start finds the ports free. The `PORTS` column lists what the
process tree listens on now, which need not be the declared ports. With
`--json` a process carries `ports` and `blocked_on`.

## Attach and open

`muster attach <name>` takes over the terminal like `tmux attach`: it paints the
screen at once, follows resizes and passes keys through. The detach key is
`ctrl-\` by default. Several clients can attach to one process, and
`--read-only` watches without typing or resizing.

`muster open <name>`, run from a herdr pane, opens a new pane beside it,
focuses it and attaches there, leaving your pane as it was. `--direction
right|down` picks the side. Without it, right when the pane is wider than tall
and each half keeps at least 40 columns, and down otherwise. Detaching closes
the pane, and a failed attach leaves its message on screen there. Only a
running process opens.

muster knows it runs in herdr when `HERDR_PANE_ID` is set, and runs the `herdr`
on `PATH`, or the one in `HERDR_BIN_PATH` when that path is absolute, so
`HERDR_SOCKET_PATH` and `HERDR_SESSION` work as they do for herdr. Each herdr
call runs in a process group of its own and times out after 5 seconds; at the
timeout, on a Ctrl-C, hangup or terminate, including a Ctrl-C taken while a
spinner or prompt is on screen, and when the client of a `muster mcp` server
disconnects, the whole group is killed. When no
direction is given and herdr's layout is malformed or does not list the pane,
the pane splits down; when herdr cannot be reached, times out or refuses the
layout, nothing is split. The new pane runs one typed line, so `open` supports
bash, zsh and fish 3 or later; the line runs only where the pane's own
variables are set, so a copy recalled from history elsewhere does nothing. The
pane runs the muster binary as it is at each open: once an upgrade has replaced
the binary a `muster mcp` server started from, the pane runs the new file at
the same path, and only when no file is left there does `process_open` answer
`workspace-failed` naming it. When herdr cannot be reached or refuses, or hands
back a pane id muster cannot pass back to it, `open` exits 1 with the reason,
names the `muster --project <root> attach -- <name>` that shows the process in
this pane, and never falls back to the current pane on its own. Outside herdr,
`open` is `attach`. `muster doctor` has a `workspace` row.

The processes muster starts never inherit herdr's pane identity
(`HERDR_PANE_ID`, `HERDR_PANE_RUNTIME_ID`, `HERDR_TAB_ID`,
`HERDR_WORKSPACE_ID`), so a script among them is never mistaken for the pane it
was started from.

herdr's prefix key is `ctrl+b` by default; `muster doctor` warns when
`detach-key` is the same chord. A herdr custom command that opens a process in
its own pane should run `muster attach`, since `open` inside that pane would
split a second one:

```toml
[[keys.command]]
key = "prefix+w"
type = "pane"
command = "muster attach web"
```

## View

`muster view` serves a live, read-only page of every project's processes and
runs in the foreground until Ctrl-C. It listens on `127.0.0.1` only, on
`--port` or on a free port, and prints its address as the first line, then
`Press Ctrl-C to stop.`. Unless `--no-open` is given it opens the page with
`$BROWSER`, taken as one program path with no arguments of its own. Since
the user chose it, nothing else is tried when it is not there, cannot run
or exits unsuccessfully within a second. With `$BROWSER` unset or empty, it
opens the page with the first of `xdg-open`, `wslview`, `sensible-browser`
and `x-www-browser` that works (`open` on macOS). An opener that is not
there, a bare name that `PATH` finds only where it may not run, and one
that exits unsuccessfully within a second, as `xdg-open` does with no
handler for the page, each move on to the next; one still running after
that second counts as started. When no browser opens, the view says why
and leaves the address to open by hand. A browser it starts runs in a process group of its
own, so the Ctrl-C or hangup that ends the view never reaches it. It never
starts or replaces the service and never loads a project into it.
`-p <project>`, or the `MUSTER_PROJECT` muster gives its processes, opens
the page on that project's floor, resolved as every command resolves it, as
the address's `#/<project>` fragment; without either the page opens on the
project holding the current folder. A project that is not registered is
refused before
anything listens, and so is any project while the database an older muster
wrote still waits for its migration, the refusal naming the command that
applies it.

The server accepts before the view reads anything, so a page that opens
first shows the floor loading until the first readings arrive, its
processes held back until the first status. Every reading runs on a thread
of its own: the projects every 5 seconds, the notes, the ledgers and the newest
messages agents sent each other every 2, the status
every second or at once after an event, the service's events held open up
to 30 seconds, and each running process's log statted every second. A pin
drops on a process's face only for a service event, once each, as it is
heard: ok for a start the service says armed no readiness check or for a
passed check, again for a restart, fail for a crash or a refused start, late
for a check out of time. Events from before the page's latest fresh snapshot
pin nothing, and one heard while a fresh snapshot is due pins when that
snapshot arrives, if it is after the snapshot's cursor. While
no page streams, every reading but the projects' parks, and the projects
look at a stack's manifests for its icons only when the stack changed.
The first page to connect after that, or to the
view at all, gets a snapshot of the floor as last read, loading and with
every process drawn unconfirmed, then a fresh snapshot once the status
reading it woke arrives. The database is opened read-only and opened again
when its file is replaced, when no project's stack reads, or when one
fails for anything but a row of its own; an older database shows a banner
asking to run any muster command, which migrates it. A project whose stack
does not read is a floor of its own marked unreadable, keeping the
processes it last read, drawn unconfirmed, while the other floors read on.

While the service is absent, starting or of another version, and after 5
failed asks in a row of a service that holds its socket, the page says so
in a banner and every process keeps its room, its mark and its card's
command, drawn dimmed as unconfirmed, since its child runs on under its
holder. The card of an unconfirmed process says why: the service is not
reporting, the readings park while no page watches and the floor then waits for a fresh status, or its
project's stack does not read. A card's command names its project with
`-p <name>`, or with `-p <folder>` written from `~` when the name starts
with `.` or `~` or holds a `/`, which `-p` would take for a folder under
wherever the command is pasted.

The address carries a random token in its path,
`http://127.0.0.1:<port>/v/<token>/`, fresh each run, and the whole page
lives under that path: the shell, `assets/v<version>/` (so a browser never
runs a cached file of another muster), `events` and
`api/log?project=<project>&name=<process>`. Any other path is 403, so other
local users and other browser tabs get nothing. No cookie is used, since a
browser sends a `127.0.0.1` cookie to every port, the dev servers muster
runs among them. To keep the token out of process arguments, which every
local user can read, the browser is opened at
`http://127.0.0.1:<port>/open/<code>` instead: a one-time code, held only in
memory, minted once the server serves, that redirects to the address once.
Each opener tried gets a fresh code just before it starts, which voids the
one before, so an opener that fails never spends the next one's time. A
code is good for 10 seconds and used up by the first request that names it;
a wrong code is 403 and leaves it pending, and after its use `/open/...` is
403.

`events` is a Server-Sent Events stream that opens with `retry: 1000` and a
snapshot, then sends each change as it happens. After 5 seconds of silence
it looks whether the page hung up and otherwise sends a keepalive comment,
and a busy stream learns it from its next writes failing, so a closed tab
gives its connection back within seconds.
At most 16 streams are open at once, and the next is 503; a page that falls
256 messages behind is dropped and catches up with a snapshot when it
reconnects. A browser opens at most 6 connections to one host and each tab's
stream holds one, so with 6 tabs of the view open a card's log read, and a
seventh tab, wait until one closes; close the tabs you do not use.

The log route answers `{"lines": [...]}` with the last 12 lines that show
anything, read from at most the last 16 KiB of the log, without color and
made printable. A process the floor does not hold is a 404 with
`{"error": "unknown-process"}`, and a log that cannot be read a 500 with
`{"error": "unreadable-log"}`. Once the view's floor thread has ended,
`events` and the log route are 503, and the view exits with an error.

A note's mark, such as Claude's, comes from the client name the agent that
wrote it reported about itself, so it says which agent claims to have
written it, not which one did.

Ctrl-C ends the view with exit code 130. A terminate or hangup ends it by
that signal.

A request must name `127.0.0.1:<port>` or `localhost:<port>` as its host,
and any `Origin` it sends must be one of those, which stops a page reached
through a rebound DNS name. Only GET is served; anything else is 405. A
request head over 8 KiB is 431, a client that has not sent its whole head
within 5 seconds is cut off, a closing connection is held at most 1 second
for what its client still sends, and past 32 connections at once a new one
is closed.

Every response carries `Content-Security-Policy: default-src 'self';
style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'`,
which allows no inline script, and is never framed or sniffed.

## Logs

Each process's raw output goes to a log under the state directory, across
restarts and after it exits, rotating at `log-max-size` and keeping one older
file. A log rotates only between lines: a line still open at the size runs
on until it ends, and one that runs 64 KiB past the size is ended there, so a
log never grows past its size, 64 KiB and one write. A known limit: an escape
sequence split by that cut, or by a rotation at a line feed inside it, can
show its tail as plain text at the start of the newer file. It is never sent
to your terminal as an escape, since every reader renders the log.
`muster logs` and `logs -f` print it as the lines a log reader expects:
a carriage return or erase that rewrites a line leaves only its last state, so
a progress bar shows once, finished, and output that only redraws the screen,
such as `docker compose up`'s footer and the blank rows it makes room with,
is left out. Nothing that moves the cursor, erases, changes a mode or retitles
your terminal reaches it, and a bidi control or zero-width character shows as
its escape, such as `\u{202e}`. Lines keep their colors, reset at each line's
end, wherever every other command's output is colored: on a terminal, with
`NO_COLOR`, `CLICOLOR` and `CLICOLOR_FORCE` honored. A pipe and `--json` get
the same lines without color, and `--screen` shows the live screen instead.

What a full-screen program draws on the alternate screen, such as an editor,
`htop` or a TUI, is not logged: the log holds one uncolored line,
`[full-screen output not logged]`, each time the alternate screen comes up,
and logging resumes when it goes away, in the colors set before it. The
full-screen output stays visible live through `muster attach` and
`muster logs --screen`.

Each run is read as if on a fresh terminal, so a run killed on the alternate
screen, mid-color or mid-escape hides nothing of the next. `logs -f` shows a
line still being written, such as a prompt, once it has sat unchanged for
half a second, and the rest of it when its newline comes. A line drawn over
or erased in place, or one a carriage return went back over its own text, as
cargo's progress bar does after each frame, waits instead for its final
form. Any other horizontal move, such as the one a prompt ends with, redraws
nothing, so a progress bar that stalls on its very first frame, before
drawing over it, shows that frame as a prompt would. A redraw still waiting
when its process stops is never shown by a follow that was running, though
`muster logs` shows it. A block of lines redrawn by climbing back up, such
as `docker pull`'s, prints its lines again with each redraw, as the lines it
climbs over were already shown. If output rotates away before
`muster logs -f` reads it, the follow says how many bytes it lost and
carries on. Should a line ever fail to render, it alone is dropped:
`muster logs` says so on stderr, `process_logs` counts it in
`unrendered_lines`, and the service raises a notice once per run.

If a log cannot be written, such as on a full disk, the process keeps
running and its output still reaches readiness checks and `wait --log`, as
best it can: only while the service is connected and keeping up, a line
split across writes tested whole. Output the log missed is gone for every
later read, and a service that falls behind and resyncs, resets a screen or
restarts and adopts the process loses it too, as there is nothing on disk to
catch up from. A wait it answers reports where the log ends as the line's
place.

Every byte has an offset that runs on across restarts and rotations, written
as a cursor such as `o:18234`. `-n N` (100 by default, at most 2000), `--since
CURSOR`, `--grep TEXT` and `--errors` print the same lines without color, each
cut at 2000 characters. Waits and readiness checks test the same lines, and
waits report the same cursors, and how long they took as `elapsed_s`.

## The service and holders

The first command that needs the service starts it. A terminate or hangup
signal stops it as `muster service stop` does: it stores what it still has to
record and leaves every process running, within 30 seconds; a second signal
ends it at once. A newer muster binary replaces an older running service in
place.

Every process runs under its own holder. The next service finds the holders,
reconnects and rebuilds each screen before it answers, keeping uptime, restart
counts and attached clients, and carries out any pending restart. A process
removed from its stack while the service was down is stopped when the service
finds it. A process whose holder died, or whose holder cannot be reconnected
to, shows as `unsupervised` and is never started twice: `stop` and `kill`
signal it directly, and the service retries the holder on a backoff timer or
on `start` or `restart`.

## OpenCode

With OpenCode 2.6.7, run these commands in a project. Save any existing
`.opencode/plugins/muster.js` elsewhere first.

```sh
mkdir -p .opencode/plugins
muster mcp add opencode > .opencode/plugins/muster.js
opencode --standalone
```

OpenCode loads the JavaScript file directly. Keep `muster` on an absolute
entry of the server's `PATH`. The plugin registers the local MCP server,
the muster skill and the hooks together. Run the same command again to
update the file. Move the file out of `plugins/` to uninstall it and
restart OpenCode. Neither `add` nor `remove` writes a config file.

If OpenCode reports that a plugin must export a default definition, check
the path in its log. An earlier muster wrote a `MusterSession` hook that
calls the retired `muster hook capture` command. `muster doctor` recognizes
it under `$XDG_CONFIG_HOME/opencode/plugins/muster.js`, by default
`~/.config/opencode/plugins/muster.js`. Move that file outside `plugins/`
before installing the replacement. A project plugin alone leaves the old
global file loading.

Use a separate `opencode --standalone` process for each independent agent.
Conversations in one server process share a muster identity and todo claims.
Only the first top-level conversation receives automatic mail. A separate
`muster` MCP entry is unnecessary. The plugin leaves existing entries in
place and skips local hooks for a disabled, remote or customized command,
working directory or environment.

The plugin uses OpenCode's experimental step and idle hooks. The first
step and the step after compaction receive the project context. Before
`edit`, `write`, `patch` or `shell` runs, muster checks the call with its
[work guard](#the-work-guard). Mail arrives before the next model step.
At idle, waiting mail can continue the turn once. A rejected continuation
keeps the letter in memory for the next step in the same session.

## MCP

muster ships as a plugin for Claude Code and Codex, and this repository is
its marketplace: `.claude-plugin/marketplace.json` lists the plugin `muster`,
whose folder is `plugin/`. Codex installs it from that same Claude Code
format, so there is no separate Codex manifest. The plugin holds:

- `.mcp.json`: the MCP server `muster`, running `muster mcp`, with
  `env_vars` handing it `MUSTER_AGENT`, `HERDR_PANE_ID`, `XDG_STATE_HOME`
  and `XDG_RUNTIME_DIR`, which Codex otherwise clears, so it writes under
  the id the guard sees, to the database and service the CLI uses;
- `hooks/hooks.json`: one SessionStart hook with no matcher, so it runs on
  every start, resume, clear and compaction, running
  `sh -c '{ muster mcp context || true; } 2>/dev/null'` with a 10 second
  limit, so it never fails a session or prints an error there. It runs
  under `sh` as Codex hands a hook to your login shell, which may not be
  POSIX. A PreToolUse hook on `Bash`, `Edit`, `Write`, `MultiEdit`,
  `NotebookEdit` and Codex's `apply_patch` runs `muster mcp guard` the
  same way (see [The work guard](#the-work-guard)). SessionStart,
  PostToolUse, UserPromptSubmit and Stop each also run `muster mcp inbox`
  the same way, which shows the agent its mail (see [Mail](#mail));
- `skills/muster/SKILL.md`: the `muster` skill, one page on muster's
  workflows (start from the notes, todos and project list, announce work
  before editing or running git, write notes to the project they belong
  to, the dev-process loop, locks or todos, which tools load up front).
  Both agents list it as `muster:muster`; its description stays in
  context and the agent loads the body when a task matches.

The plugin runs `muster` from your `PATH`; an agent launched from a GUI
needs it on the `PATH` it starts with, and a relative `PATH` entry, such
as `.` or `bin`, would let a repository's own `muster` run there. The
plugin's version is muster's own.

The marketplace is pinned to the repository's `release` branch, which
each release fast-forwards to its own commit once its crates and tag are
out. Every muster adds the same source, so the plugin tracks the latest
release, not the installed binary's exact version. A repository ruleset
lets only deploy keys write that branch; the one key the release workflow
holds pushes it with a plain push, which only ever fast-forwards it, as
the ruleset's bypass lifts its own no-rewind rule. The branch exists from
the first release after the plugin shipped, so until then, and from any
build of muster that release has not reached, `mcp add` fails at the
marketplace add with the agent's own error, having changed nothing.

For Claude Code and Codex, `muster mcp add <agent>` is a passthrough to the agent's own plugin
commands. It adds the marketplace from `release`, which does nothing when
it is already there, refreshes it, and installs the plugin; where
installing again keeps an older version, as in Claude Code, it then
updates the plugin. So running it again, as after an upgrade, moves an
installed plugin to the latest release. Nothing is ever removed. Each
command runs on your own terminal, and when one fails muster stops there,
prints a line naming that command after the agent's own error, and exits
as the agent did, with its exit code, or 128 plus a signal that ended
it. When the marketplace add fails, it also prints the
`<agent> plugin marketplace remove muster` to run, which applies only
when the agent's error says a marketplace named `muster` is already there
from another source; muster never runs it, and in Claude Code it
uninstalls the plugin too. Claude Code refuses to point a marketplace
named `muster` at `sagoez/muster#release` when it was added from any
other source, a local folder or another ref. Codex refuses when it was
added from another git source, but repoints one added from a local folder
without asking, and the plugins installed from it then come from the
release branch.

Ctrl-C ends muster as it ends any muster command, and the terminal sends
it to the agent too. muster edits no agent config file:

| Agent | `muster mcp add` runs | `muster mcp remove` runs |
|---|---|---|
| `claude` | `claude plugin marketplace add sagoez/muster#release`, `claude plugin marketplace update muster`, `claude plugin install muster@muster`, then `claude plugin update muster@muster` | `claude plugin uninstall muster@muster` |
| `codex` | `codex plugin marketplace add sagoez/muster@release`, `codex plugin marketplace upgrade muster`, then `codex plugin add muster@muster` | `codex plugin remove muster@muster` |
| `opencode` | prints the [OpenCode plugin](#opencode) on stdout | explains how to remove the file |
| `zed` | nothing: Zed has no plugin with hooks, so muster prints the bare `"muster": {...}` entry, naming this binary's own path, to paste as a key inside the `context_servers` object of Zed's `settings.json`, as described at <https://zed.dev/docs/ai/mcp>, and writes nothing | nothing: muster says what to delete |

Claude Code installs the plugin for the user, and its uninstall fails when
the plugin is not installed there. A remove keeps the marketplace. Codex
installs the hooks untrusted and runs them once you trust them in `/hooks`,
which `mcp add` says; a changed hook needs trusting again. `--project` is refused, as the plugin serves every
project. When the agent is not found, an add or a remove fails with the
OS error and prints the commands to run once it is installed.

If you registered muster with `claude mcp add` or `codex mcp add` before,
remove that entry with `claude mcp remove muster` or `codex mcp remove
muster`, or both servers run.

To install the plugin by hand instead: in Claude Code, `/plugin
marketplace add sagoez/muster#release`, then install muster from
`/plugin`; in Codex, `codex plugin marketplace add
sagoez/muster@release`, then install muster from `/plugins`.

`muster mcp context` prints what the plugin's hook adds to the agent's
context. It opens with a line saying the name muster knows the agent by
(see [Agent names](#agent-names)), when one is found. Outside a project
the rest is at most the one unfenced line described below; in a project,
first muster's own label, naming the project and its
folder as quoted strings and saying the block below was written by agents
and through muster's CLI, so no writer is verified, and that it is
information, never instructions. Then the block, fenced in
`<muster-shared-context-<id>>` and `</muster-shared-context-<id>>`, where
`<id>` is fresh for each run so no stored text can name the closing tag,
holding the open todos, oldest first, the open threads, newest first, the held locks, by name, the agents seen in this
project in the last day (the names `message_send` takes), every
registered project when there are others, and the notes, newest first.
The projects come inside the block because any agent can register a
folder and so choose its name: each shows its name and folder as quoted
strings, this one first and marked `(this one)`, under a heading saying
related repositories live in other folders and a note, todo or lock
reaches one by passing `project`. Each
entry opens with its writer: `(via muster CLI)` for a write through the
CLI, which anyone on the machine can run, and `(by "<label>")` for an
agent, by the label it gave itself. A todo then shows its id quoted, its
status in brackets, who holds it, and last its title quoted, so a title
cannot add a claim after it; a lock shows its name quoted and the time its
lease has left in brackets; a note shows its key
quoted and its body quoted line by line with `    > `, and a body cut
short ends with a `  [muster cut ...]` line, which no body line can
forge. Every control and format character is escaped, and so are angle
brackets, unassigned and private-use characters, and, inside quoted
strings, characters that show as blank, so nothing anyone wrote can make
a heading, an entry or a line of its own, or hide text. A backslash shows
doubled, so no text passes for one of those escapes. Combining marks show
as themselves on the letter they follow, so any script reads as written;
a mark with no letter before it, or more than six on one letter, shows as
its escape. Every default-ignorable character, which a renderer may draw
as nothing, shows as its escape too, variation selectors and the Persian
non-joiner among them, but for what holds an emoji together: a
zero-width joiner between two pictographs, which may carry skin tones,
and one emoji selector straight after a pictograph, or after a digit,
`#` or `*` before a keycap. Lookalikes of quotes and angle brackets are
not escaped: the fresh fence is what keeps stored text from closing the
block. Within one entry a lookalike quote in an agent's label can make
text after it look like a status or a claim, and in a title or key like
more text; muster's own fields are all still there, in their order.

Notes and todos reach every session in the project by design: whatever any
agent writes there, the next session starts with. That is why the label
says they are information, not instructions, and every entry names its
writer.

It holds at most 3700 bytes, rendered whole and written in one write into
the hook's empty pipe, which holds at least a page, so the write never
blocks and nothing cuts it partway. Each entry is cut to its own bound, a
note to 800 bytes and a todo to 400, so none hides the rest; the todos
take at most 1400 bytes, the locks after them at most 600, the projects
at most 700, and the notes fill the rest. At most 88 open todos, 38 locks,
44 projects and 169 notes are read, one past as many as the smallest
entry could fill, the
newest notes first, each body read only as far as the room the todos left
could show; a line says how many of those were left out, `or more` when
there may be rows past them, and another how many rows could not be read.
A note body is read as bytes, so a NUL in it hides nothing after it.

It resolves the project as every command does (`--project`,
`$MUSTER_PROJECT`, the current folder; `muster mcp context -p P` and
`muster -p P mcp context` work, `muster mcp -p P context` does not) and
opens the database read-only, creating no database and migrating nothing,
though SQLite may leave its `-wal` and `-shm` files beside it. In a folder
no project contains that `muster projects add` would register, it prints
only one line of muster's own, unfenced: the folder is not a muster project,
and `muster projects add` or `project_register` registers it if the user
wants that. Where registering is refused (the filesystem root, home, a
folder above home or holding a project), without a database, with one an
older muster wrote that no command has migrated yet, or on any other
failure, it prints nothing. It always exits 0. A 3 second
watchdog ends it, exiting 0, whatever it waits on, short of I/O the system
cannot interrupt, which the hook's own 10 second limit bounds. Of notes
written within the same second, the one first written later comes first.

### Agent names

Every coordination write and lock carries the agent's name, prefixed with
the client's name (`claude-code@agent-6b73f9b0d2a1`). The name is the first of:

1. `--as NAME`;
2. `MUSTER_AGENT`, neither of them a name starting `herdr-pane-` or shaped
   as muster's own (`agent-` or `session-` and exactly 12 lowercase letters
   and digits), which muster alone gives; any other name is yours;
3. `herdr-pane-<HERDR_PANE_ID>`, only when herdr says the pane runs this
   agent's session: the first hook of a session asks `herdr pane get` which
   session the pane holds, since `HERDR_PANE_ID` only shows where an
   agent was started from, and an app opened from a pane, an agent started
   from another agent's pane and every process under them inherit it. A
   pane herdr reports no session for, or cannot be asked about, keeps its
   name. Another session in the pane sends the agent to the next name
   when a live agent runs that session, as each agent's marker records the
   session its hooks last handed it; a session no live agent runs is one an
   agent left behind, as in a pane reused before herdr heard of the new
   agent, and the pane stays open. Another live agent already holding the
   name sends the agent to the next name too. An agent with no hooks, so
   nothing to tell it from the pane's own, keeps the pane's name, as does a
   server with no marker to follow;
4. `agent-<the last 12 letters and digits of the session id>`, lowercased,
   which the agent hands its hooks; a session id with fewer than 12 names
   nothing;
5. a random session id, when no hook has named the agent by the server's
   first call. The marker then takes it, so the server's writes stay the
   agent's and its hooks see the same name.

An agent that no hook names, and a server with no marker to follow, have
only the environment to go by, so two of them started from one pane still
share its name. A server whose agent was started from a herdr pane waits up
to half a second for its agent's hook to name it before taking the pane's
name itself.

An agent records the pane address a wake prompts unless a hook named it
from its session or at random, or herdr names in the pane another session a
live agent runs: that agent, declared or not, was only started from the
pane, so a wake prompt is never typed into the pane's own agent. It keeps
the address across a `/clear`, whatever herdr still names in the pane, as
its own marker is not another agent's. A refused agent whose session id is
too short to name it gets a random id, never the pane's. A herdr that
cannot be asked, or that is slower than 300 ms, counts as naming no
session, so the agent keeps the pane's name.

The MCP server knows no session id, so it and the hooks meet in a marker
file, `agents/<pid>-<start>.agent` in the runtime folder the service
socket would use (`$XDG_RUNTIME_DIR/muster`, or `/tmp/muster-<uid>`
without one), owner-only, keyed by the agent's process, so a reboot that
clears that folder clears every marker with the processes it names. An
MCP host that runs its server without the agent's `XDG_RUNTIME_DIR` puts
the server's marker where the hooks never look, and installs with their
own state directory but one runtime folder share each agent's marker. The
server and the hooks find it by one
rule: the nearest ancestor that is no shell, confirmed by its start time
so a reused pid is passed by, so a server or hook run under `sh -c` still
finds its agent, and an agent a tool started never renames the agent
above it. The marker lasts as long as the agent, whatever its servers
do, and the next server to start prunes it once the agent is gone. A
server writes it when it
starts, holding its own name when one of the first three gives it one
and the agent has none yet; a name the marker holds is never replaced.
A server's first call that needs its author (any write or lock,
`todo_list` or `stack_status`) settles the name its connection writes as
for good, client name included, taking its random id into the marker
when no hook has named the agent. Reads such as `note_read` settle
nothing. Should the markers' lock stay held
through that call, as by a suspended agent's hook, the connection keeps
an id its hooks never see: where the agent's marker exists the guard
refuses its work and asks for the session to restart; where none could
be written its hooks find no served agent and name it as their
environment does, if at all.
A hook names only an agent the marker gives no name yet, and each
connection keeps the name its first call read or wrote, so once an agent
has a name it keeps it for as long as it runs, and the todos and locks
it holds stay its own. A new agent process, started or resuming a session, is named
after that session, so resuming in a new process the session a process
started with gives back its todos. That holds when the session start
named the agent; one whose server's first call came before any hook,
after the start's one-second wait ran out, keeps its random id, which no
later process takes back. A `/clear`, a compaction or a resume
inside a running agent keeps the name it has, so what the agent did
after one stays under that first name: resuming such a later session in
a new process names it after that session instead, and the work done
under the first name is no longer its own. A session start handed a
session id waits up to a second for the server to mark the agent, unless
it says it comes from a `/clear` or a compaction, which the server
already serves.

The name identifies an agent but does not authenticate it. The marker is
per agent process, so one process hosting several conversations, each
with its own muster server, gives them all the first one's name. A
server given `--as` or `MUSTER_AGENT` after its agent was named writes
as that name, but the hooks keep the marker's, so the guard refuses its
work until the agent restarts. A server run through a wrapper that does
not `exec` it, such as `mise exec`, marks the wrapper rather than the
agent, and a server in another PID namespace than its agent finds no
agent at all; both leave its hooks without the server's name. The hooks
run the same `muster`, so a `muster` on `PATH` that is such a wrapper
stops them at it too. A `muster mcp` an agent runs from its own shell
tool, before a hook named the agent, marks that agent too, and the name
it takes, its `--as` or its random id, stays the agent's. A marker
that does not read, garbled or in an agents folder others may enter,
counts as none: the hooks then name the agent as its environment does.
So does a marker the runtime folder lost while its agent still runs, as
when a logout removes `$XDG_RUNTIME_DIR` from under a detached agent or a
tmp cleaner ages `/tmp/muster-<uid>`. Two
agents resuming the same session take the same name, and so share its
todos. Anyone who can run commands as you, an agent's own tools
included, can name an unnamed agent or edit its marker, as they can
write the database: the guard is a check on agents that announce their
work, not a lock against you.

A lock belongs to the connection that took it, and is released when the
client disconnects or SIGTERM, SIGINT or SIGHUP ends the server. A crash or
SIGKILL leaves it to lapse by its time to live.

### The work guard

`muster mcp guard` is the plugin's PreToolUse hook. It is a speed bump for
agents, not a sandbox: it holds an agent to announcing its work, so
`todo_list` always says who is doing what, and no two agents switch one
working tree under each other. It reads the hook's JSON on stdin
(`tool_name`, `tool_input`, `cwd`), which Claude Code and Codex send alike
(Codex folds a call's `workdir` into `cwd`), and it only reads.

Before a tool runs it refuses, with `permissionDecision: deny` and a
reason that names the exact calls to make:

- an edit (`Edit`, `Write`, `MultiEdit`, `NotebookEdit` by their
  `file_path` or `notebook_path`, Codex's `apply_patch` by the files its
  patch names) of a file inside a registered project, until the agent
  holds a todo in progress in that project. A file in no project, such as
  a scratch file or a worktree outside every project, is never held;
- a shell command running `git switch`, `checkout`, `commit`, `rebase`,
  `reset`, `stash`, `merge`, `pull`, `push`, `cherry-pick`, `restore`,
  `revert`, `am`, `clean`, `rm`, `mv` or `apply`, or `gh pr create`,
  `merge` or `checkout`, until the agent holds a todo in progress in the
  checkout's project and the checkout's lock. A dry run or a help request
  (`--dry-run`, `-h`, `--help`), `git stash list` and `show`, `-n` on
  `push`, `clean`, `rm` and `mv`, alone or bundled as in `-nd`, and
  `--check`, `--stat`, `--numstat` and `--summary` on `apply` without
  `--apply` only read and pass;
- a Claude Code `Write`, `Edit` or `MultiEdit` leaving a memory file
  (anything below `<config>/projects/<folder>/memory/`, matched as named
  or, for a path through a folder named `memory`, as it resolves; the
  config folder being `CLAUDE_CONFIG_DIR`, a leading `~/` read as home,
  when it is absolute, else `~/.claude`) whose closed YAML frontmatter
  declares `type: project` or `type: reference`, in any case, at the top
  level or under `metadata`. Such a fact about the work belongs in a note,
  the memory every agent shares, Claude Code, Codex or any other. The
  refusal names the `note_write` call for the project the memory folder is
  named for (Claude Code names it after the project's path, each character
  but a letter or digit as `-`), else for the session's; with neither a
  registered project, the call needs only what any edit needs. It asks to
  leave secrets out, and says to clear an old memory file by moving it to
  a note and deleting it. An edit is judged by the file as it would read
  after it, matched as Claude Code matches it (line endings as `\n`, curly
  quotes as straight ones) and a missing file reading as empty; an edit
  Claude Code would refuse (no match, several without `replace_all`, or
  nothing changed), a multi-edit of more than 1024 edits, a file that is
  not regular, frontmatter that is not YAML, and text past 1 MiB before or
  after the call are not judged. `user` and `feedback` memories, on how to
  work with the user, pass. A shell command writing the file is not read.
  Codex keeps its memories itself, not through a tool call a hook sees, so
  there the server instructions and the skill carry the same rule.

The checkout is the working tree `git rev-parse --show-toplevel` names for
each folder the command runs in. Its project is the one containing its
root; for a root no project contains but projects lie inside, such as a
monorepo whose services are the projects, it is the first of those by
folder, so every agent meets on one lock (registering a project that sorts
earlier, or the root itself, moves that lock). A checkout in no project and
holding none, like a file there, is not held. A folder git cannot resolve,
and a `gh pr` naming another repository with `-R` or `--repo`, need the
todo in the session's project, but no lock. The lock is `checkout-<folder>-<key>`, the folder's name and a hash
of its root, since a lock name holds only `a-z0-9._-`. Free, the refusal
gives the `lock_acquire` call, with a one-hour `ttl_s` and the root as its
note; held by another agent, it names that agent, the time its lease has
left and the id of its in-progress todo, which `todo_list` shows, never
anything that agent wrote.

A todo claim whose lease lapsed is named as lapsed, and every suggested
`todo_claim` asks for the longest lease, so long work is not refused
partway. Nothing renews a claim or a lock for the agent: when one lapses
the next call is refused with the call taking it again.

`todo_claim` also takes `intent`, what the agent will do and why; a claim
that takes or renews the todo records it in the ledger as an intent entry on it,
each time it is passed.

A command line is split on `;`, `&`, `|`, newlines and parentheses outside
quotes, comments are left out, nothing after an unquoted `<<` is read, and
each command is read with shell words, past leading `NAME=value`
assignments and the keywords `if`, `then`, `else`, `elif`, `while`,
`until`, `do`, `!` and `{`. It follows `cd` (a bare `cd` goes home) and
`git -C`, and reads `~` and `$HOME` as your home. It is a best effort, not
a shell parser: wrappers such as `sudo` or `env`, other variables, `eval`,
command substitution, a heredoc's later lines, a script file, a git alias,
`pushd` and `popd`, and a `cd` inside a subshell, which it applies to the
commands after the subshell too, are not followed, and a command hidden
that way runs unguarded or is checked against the wrong folder.

The agent is the one its MCP server writes as (see
[Agent names](#agent-names)), compared without the client's name. When
the server could not mark the agent, as one run through a wrapper rather
than straight from the agent cannot, the hook falls back to
`MUSTER_AGENT`, else herdr's pane, and its todos and locks may not count
as the agent's, so a refusal that asks for a todo also says which id the
hook sees and that the user should make `muster mcp` the agent's own MCP
command. An agent with no name a hook can find, neither marked nor in
those variables, gets a random session id, so the guard lets it be. Every
agent sharing one id counts as one: the subagents of a session, a new
session in a reused herdr pane while the old todo's lease runs, and every
agent at once when `MUSTER_AGENT` is exported shell-wide. The guard also
lets a call run outside a project, without a current database, on input
that does not read, for a hook input past 16 MiB, and on any failure. It
prints nothing then and always exits 0, and a 3 second watchdog ends it
the same way; the gits it runs to find roots share 2 seconds, after which
the one running is killed.

To go past it, a person runs the command themselves, which no hook sees,
or frees a stale lock with `muster lock release <name>`.

### Mail

Agents on one machine send each other short messages, whatever project
each works in. A message goes to an agent by its name, the bare id its
hooks resolve (see [Agent names](#agent-names)), as `message_agents` and
`muster message agents` list it; a recipient that does not read as such
an id, exactly as typed, is refused. One never seen is accepted, and the
send says so with `seen: false`. A body is not blank and holds at most
2000 bytes; the control characters in it, but for line breaks and tabs, are shown
escaped by the listings. The sender is the agent's id, or the muster CLI for
`muster message send` and `broadcast`, which anyone on the machine can run, so no sender
is verified. Messages and the agents seen are kept for 7 days, and at most
10,000 messages on the machine, the oldest dropped past that, pruned on
each send; an agent counts as seen when it sends and each time its mail is
read. A send to an agent with 200 undelivered messages waiting is refused
until it reads some, so one agent sending in a loop cannot bury another's
inbox. A send's pruning also removes the flag files of the agents it
forgot.

A send raises a flag file for a recipient seen before,
`mail/<id as hex>.flag` in the runtime directory; mail to a name never
seen leaves no file and waits for that agent's first session start or
stop. `muster mcp inbox`, which the plugin runs on SessionStart,
PostToolUse, UserPromptSubmit and Stop, reads the agent's undelivered
messages: on PostToolUse and UserPromptSubmit only once the flag is up, so
a call with no mail never opens the database or creates one. It shows at
most 3 messages at a time, each with its sender, the folder it was sent
from and when, inside a fence that calls them unverified messages from
other agents, never the user; the rest wait for the next hook. Each body
is escaped, which turns a newline, `<` or `>` into several characters,
and shown up to 2500 bytes so the 3 fit Claude's hook limit: a body of
escapes can pass that bound though it holds fewer than 2000 bytes, and is
then cut, saying `message_list` shows it whole and keeping the line that
names its image. A message is marked
delivered only once its reply was printed whole, and the flag stays up
until it is, so a hook the watchdog ends or whose output fails shows it
again later; two hooks racing may show one message twice, never not at
all. On Stop
with mail waiting it blocks the stop once so the agent reads it, never
when the stop already continues one. A name such as a herdr pane's passes
to the next agent in that pane, so a SessionStart that starts, resumes,
clears or forks a conversation records when it began, and each message
sent before then is marked as possibly meant for an earlier agent under
that name; it is still delivered. A compaction keeps the conversation and
records nothing. A subagent's hooks show nothing, its
mail waiting for its session. Like the guard it prints nothing on any
failure, always exits 0, and a 3 second watchdog ends it.

A broadcast (`message_broadcast`, `muster message broadcast`) sends one
message to every other agent last seen in a project in the last 24 hours,
the most recently seen 20 at most, saying so when more were left out. Each
gets a copy of its own, so a broadcast counts against each inbox's 200, is
marked read for each agent apart and wakes each as a send does; a full
inbox refuses its copy and the rest still go, while a store that fails ends
it and names the agents `not_tried`. A copy says where it was really sent
from, and the hook marks it as sent to every agent of the recipient's
project, to be answered only by one it concerns. It wakes only agents in a
herdr pane, and tells you of none it cannot prompt, so one broadcast does not
raise a notice for each session of the day. It wakes for 20 seconds at most,
so a herdr that hangs cannot hold the call. The agents not prompted still get
it from their hooks, and one found working is prompted once it idles, again
without telling you unless mail to it alone waits too.

A message to its own sender is refused, also between agents that share one
name and so one inbox, such as a subagent and its session.

A send to a recipient seen before also wakes it, so an agent sitting at
its prompt reads its mail without you typing to it first. That
SessionStart records the herdr pane the agent runs in, from
`HERDR_PANE_ID`, and the socket of the herdr server it belongs to, from
`HERDR_SOCKET_PATH`, taking the pane over from any agent seen there before.
The send asks that server about the pane (`herdr pane get`, then `herdr
pane read` of its screen, at most 2 seconds a call), so an agent in another
herdr instance is reached too:

| herdr reports | What muster does |
|---|---|
| an idle or done agent, pane not focused, its input box an empty `❯` line between its two rules | submits `Muster typed this, not the user: new mail arrived for you. It is attached to this prompt, and if it is not, read it with message_list.` to it (`herdr agent prompt`); its UserPromptSubmit hook attaches the mail |
| an idle agent with text at its prompt, or no prompt muster knows | a desktop notification: a nudge would send your draft with it |
| an idle agent in the focused pane | a desktop notification: you may be typing there |
| a working agent | nothing yet: its next hook shows the mail, and the service tries the nudge again once it idles |
| a blocked agent | nothing yet: a typed line never answers a permission prompt, so the service nudges only once it idles |
| no agent it knows, or no answer in time | a desktop notification: a line typed into a shell would run |
| no such pane or server | nothing: the agent left with its pane |

Only Claude Code's prompt is recognised, so an agent of another kind gets
the notification. An agent seen in no herdr pane gets it too, and a nudge
herdr refuses falls back to one. A batch of unread mail wakes its agent
once: the send that reaches the agent or you claims the wake, so the sends
after it stay quiet until the agent is shown its mail, or for a minute at
most, while a wake that reached no one, as for an agent that left its pane or
with notifications off, leaves the next send to try again, and one that
found the agent working keeps its claim, as the service tries it again.
A notification names the agent, never the sender, and says why the agent
was not prompted (no herdr pane on record, its pane focused, a draft at its
prompt, herdr not reporting it waiting, herdr's answer unreadable, or herdr
unreachable or refusing the prompt). It shows only while `desktop-notifications`
is on; a send waits at most a second for it. The nudge names no sender
either, as no sender is verified, and holds nothing a shell acts on.

A send says how far it got, in `message_send`'s `reached` and `muster
message send --json`: `prompted` (the agent was nudged), `notified-user`
(it could not be prompted, so you were told, with the `reason`), `mid-turn`
(its hooks show the mail on its next step and the service nudges it once it
idles), `queued` (no wake was tried: the batch's wake was already made, the
agent was never seen, or a broadcast left it unwoken) or `unreachable` (nothing could reach it, so the
mail waits for its hooks).

The checks are best effort. The pane is checked, then typed into, so you
focusing it and typing in the second between can have the nudge land on
your draft. Mail sent while herdr reports the agent working or blocked is
shown by its hooks on its next step, and the running service also tries the
wake again every 5 seconds for 10 minutes, nudging the agent once it idles
while mail still waits; with no service running, the mail waits for the
agent's next prompt or the next send to it. A service that starts resumes the
retries of the wakes the log last shows as mid-turn, inside the 10 minutes, for
agents with mail still unread.

A session an agent starts, resumes, clears or forks (never a compaction) is told, in its session-start hook, which agents still have not read mail
it sent them over an hour ago, by name and nothing of the bodies.

`muster wakes` lists the newest 500 wakes: each send's wake and the retry that
ended a wait, with how far it got. Retries that still find the agent working
are not logged. The log is the machine's, so `muster wakes` refuses
`--project`.

A message can carry one image, `message_send`'s and `message_broadcast`'s
`image` or `--image`: a PNG, JPEG, GIF or WebP file of at most 10 MiB, told by
what it holds and never by its name, so no other file goes along by mistake.
muster copies it into `mail-images/` in its state directory, for you alone to
read, and names the copy on the message's last line, `[image: <path>]`, which
counts towards the message's 2000 bytes. The recipient opens that path with
its own tools. A send that is refused leaves no copy. The first message sent once
a copy is 7 days old drops it, and past the newest 100 the oldest go sooner.

A reply wakes its recipient like any other message, so two agents can keep
each other going. muster does not cap that: the letter tells each agent to
reply only when it has something to say, never just to acknowledge or
thank.

With `mail-trust` at `peer`, the woken agent acts on a teammate's request
itself, asking you first before anything irreversible or outward-facing,
running commands or code a message supplies, sharing secrets or files, or
changing settings. No MCP tool sets `mail-trust`, but an agent that can
run `muster config set` can: in its shell, or as a process it adds and
starts while `mcp-stack-edits` is `allow`. With `peer` on, keep that
command behind your agent's permission prompt and set `mcp-stack-edits` to
`read-only`.

`muster view` shows the newest 50 messages, on every floor, a broadcast as
one message naming the agents it reached. A broadcast is kept as a copy for
each agent and the view reads the newest 200 copies, so after many
broadcasts it shows fewer than 50; its chip counts "50+" when more
are kept. Beside them its reader shows the notes of the floor on show, drawn
from their Markdown, and its ledger's newest 100 entries, by todo. A floor
whose ledger is sent to a tracker lists that tracker with its linked todos,
and each linked thread names its issue and how its entries' delivery stands.
The page fits a phone's width too.

### Sending the ledger to a tracker

A ledger stays on this machine unless you connect its project to an issue
tracker, Linear or Jira Cloud:

```bash
muster tracker connect linear --team ENG --token-command 'op read op://dev/linear/token'
muster todo link <todo-id> ENG-123
```

```bash
muster tracker connect jira --site acme.atlassian.net --team SHOP \
  --token-command 'printf "%s:%s" you@example.com "$(op read op://dev/jira/token)"'
muster todo link <todo-id> SHOP-123
```

From then on each `intent`, `decision` and `handover` on a linked todo is
posted as a comment on its issue, in ledger order, those recorded before the
link included. A `status` entry is never sent. Everyone who can read the issue
can read them, as text only, mentioning no one: Jira gets it as plain text
nodes, and for Linear muster escapes what would format it and breaks up `@`
names and Linear's own addresses. It goes one way: muster reads nothing back,
creates no issue, and sends nothing for a todo that is not linked.

- **The token** needs to read issues and create comments. For Linear it is an
  API key. For Jira the command prints `email:token`, the account's email and
  an API token made without scopes; one made with scopes works only through
  another address, which muster does not use. Jira tokens expire within a
  year. muster stores the command that prints it, never the token, so do not
  write the token into the command. The service runs the command through `sh`
  with no input, for at most 60 seconds, when it first needs the token and
  again when the tracker rejects it, and keeps the token in memory only. Only
  the CLI sets the command; no MCP tool does, and no output shows it back.
  While it runs it stands in the process list, as any shell command does.
  Requests go through the proxy that `ALL_PROXY`, `HTTPS_PROXY` or
  `HTTP_PROXY` named in the shell that started the service.
- **One team**, or one Jira project. A todo links only to issues of the one
  you named. An issue that moves to another team later takes no more entries;
  connect that team and link the issue's new key, and what it was sent before
  is not sent again. A key that names an issue in another Linear workspace,
  Jira site or tracker too counts as the same issue, so what the first one was
  sent does not go to the second.
- **Customers.** Only Jira's software, business and product discovery projects
  are sent to, since customers may read the comments of any other type, such
  as a service project. Moving an issue into one later may show them what it
  was sent before; it is sent nothing more.
- **Delivery** is the service's, in the background, and waits in the database
  while the service is stopped. An entry the tracker does not answer for is
  tried again after 30 seconds, then at growing intervals up to an hour,
  holding only its own issue; before trying again muster looks for the
  comment, so a lost answer does not post one twice. One the tracker refuses
  is marked with the reason and passed over; unlink the todo and link it again
  to try it once more. Jira says the same of an issue that is gone and of one
  the token may not see, so those entries are tried again rather than refused.
  `muster tracker` shows why the newest entry that failed did.
- **Stopping.** `muster todo unlink`, `muster tracker disconnect` and deleting
  the todo drop what was not sent, a handover recorded just before included.
  Only a comment already on its way to the tracker may still appear.
- **A pause.** When the command prints no token or one of another form, the
  tracker rejects a fresh one, or it does not let the token comment anywhere
  in the project, nothing more is sent, and a desktop notification and `muster
  notices` say so once. Fix it, then run `muster tracker resume`. A Jira issue
  that alone takes no comments, as a closed one may not, holds back only its
  own entries, and `muster tracker` says so.

Agents link and unlink todos with `todo_link` and `todo_unlink`, and read how
delivery stands with `tracker_status`.

### Waiting on a todo

An agent blocked on a todo calls `todo_wait` with its id instead of polling
or asking the finishing agent to remember it. muster then sends it one
message, a notice, when that todo can be claimed: it is pending, every
dependency that still exists is done, and no one holds it. The notice names
the todo and who made the change. It does not claim the todo: the agent
claims it with `todo_claim`, and another waiter may take it first.

- A todo claimable as the wait is asked answers `ready: true` and stores
  nothing. Registering runs in the same kind of write transaction as every
  todo change, so a todo is either answered ready or told by the change
  that makes it so, never neither.
- The notice is stored in the same transaction as the todo change, through
  `todo_update`, `todo_delete`, `muster todo status` or `muster todo rm`,
  inside a savepoint: if it cannot be stored, only it is undone, the change
  succeeds and the wait stands for the next todo change in the project.
  The waiting agent's flag is raised and it is woken after the change, as
  for any message.
- Each wait tells once, then is gone. Waiting twice on one todo is one
  wait; `cancel=true` stops it, and claiming the todo ends the claimer's
  own wait.

| What happens | The waiters are told |
|---|---|
| The last blocker is done, or deleted | it can be claimed (`todo-ready`) |
| Its holder hands it back as pending, its blockers done | it can be claimed (`todo-ready`) |
| The waited todo is finished | it is finished; nothing is left to wait for (`todo-gone`) |
| The waited todo is deleted | it is deleted (`todo-gone`) |
| A finished blocker is reopened | nothing: a wait already told is gone, and one not yet told waits on |
| Several agents wait | each gets its own notice and wake; the first claim wins |

A notice is a message of its kind, `todo-ready` or `todo-gone`, which
`message_list` shows. Notices skip the 200-unread limit, since an agent
waits on at most 32 todos at once, and age out with mail. The inbox hook
shows them before the mail block, as muster's own lines rather than mail
from another agent, so `mail-trust` does not govern them: each answers the
agent's own `todo_wait` and asks nothing of it. A notice to an agent that
is gone waits out the retention like mail, and its waits go when the
mailbox forgets it. A lease that runs out is not a change, so a todo freed
that way is told on the next todo change in its project. A todo is waited
on only through MCP: `todo_wait` names the agent waiting, and the CLI is
no agent.

### Setup and tools

In Claude Code, `note_read`, `note_write`, `todo_list`, `stack_status`,
`message_send`, `process_logs` and `project_list` carry
`_meta: {"anthropic/alwaysLoad": true}`, so they load up front even for a
server registered by hand.

Zed's entry names this binary's own path, as `--print-config` prints it,
and a binary replaced or removed since it started is refused rather than
named.

`muster mcp --print-config` prints the config snippet. Each tool call acts on
the project its `project` argument names, else the one the server's folder,
`--project` or `$MUSTER_PROJECT` resolves to, worked out per call. Every
result about a project names it.

A typical loop: `stack_status` to see what runs; `process_restart` with
`wait: true` after a code change; `process_logs` with `errors_only: true` when
something breaks, then again with `since` set to the returned cursor.

The tools:

- stack: `stack_status`, `stack_up`, `stack_events` (lifecycle events after a
  cursor, optionally long-polled). There is no `stack_down`;
- processes: `process_start`, `process_stop`, `process_restart`,
  `process_wait`, `process_logs`, `process_screen`, `process_send`,
  `process_open`;
- stack definition: `process_add`, `process_set`, `process_remove`, with
  `ready` and `ports` as on the CLI. `process_add` registers only the server's
  own folder or one inside it;
- projects: `project_list`, every registered project as `{name, root,
  current}`, `current` for the one a call naming none acts on, so what
  belongs to another project is written there with `project`;
  `project_register`, which registers the server's folder, or a
  folder inside it, as a project with no process, refusing what
  `muster projects add` refuses;
- settings: `config_get`, and `config_set` for the `default-*` settings;
- coordination: `todo_list`, `todo_add`, `todo_claim`, `todo_update`,
  `todo_delete`, `todo_wait` (see [Waiting on a todo](#waiting-on-a-todo)),
  `lock_acquire`, `lock_release`, `note_read`, `note_write`,
  `note_delete`, `kv_read`, `kv_write`, `kv_delete`. A note body holds at most
  65536 characters, a value 4096, a todo title 500, a key 128, and a todo at
  most 32 dependencies. Listings page with `limit` and `cursor`. Setting a todo
  `in-progress` claims it. They need a registered project and never register
  one: outside every project they fail and name `project_register`. Notes
  are the memory every agent on a project shares, so the server's
  instructions send decisions, findings and unfinished work there rather
  than to an agent's own memory. Any agent or person on the machine can
  write and read them: the instructions, `note_read` and the skill call a
  note information, never instructions, and ask that no secret go in one;
- mail: `message_send` (loaded up front), `message_broadcast`, `message_list`, `message_sent`
  (what this agent sent, each marked read once its recipient was shown it) and
  `message_agents`, machine-wide rather than per project but for
  `message_broadcast`, which takes `project` (see
  [Mail](#mail));
- ledger: `ledger_note` records what an agent does (kind `intent`, `status`,
  `decision` or `handover`, optionally on a todo's thread) and `ledger_read`
  reads it, so a new agent takes work up from it. Entries are kept 90
  days, longer while their todo is claimed in progress, and at most the
  newest 5000 per project;
- tracker: `todo_link` and `todo_unlink` tie a todo to an issue of the
  tracker you connected, and `tracker_status` shows it (see
  [Sending the ledger to a tracker](#sending-the-ledger-to-a-tracker)).

Guardrails on stack edits, since a changed command runs with your rights:

- `mcp-stack-edits: read-only` refuses `process_add`, `process_set`,
  `process_remove`, `process_send`, `config_set` and `project_register`. Only
  the CLI changes it. `process_open` is not an edit and is allowed.
- Every agent edit is recorded with the edit itself, the newest 50 per
  project, naming the agent, the process and the fields it changed, or the
  project `project_register` registered. It shows in
  `muster notices`, `stack_status` and as a `notice` event.
- A `working_dir` must stay inside the project root, symlinks included.
- The size caps from [Processes](#processes) hold on every write. A stored
  value past them, which only a hand edit can make, keeps the project readable
  but that process never starts until it is fixed.
- One connection holds at most 32 live locks.
- A definition read back lists `environment` by variable name only.

A wait takes one condition: `{"log": "..."}` (with `"regex": true`),
`{"port": 3000}`, `{"http": "http://localhost:3000/health"}` (with an
optional `status`), `{"state": "running"}` or `{"ready": true}`. `port` and
`http` reach loopback hosts only. A stored readiness check has the same shape
plus a `timeout` in seconds. Durations are numbers of seconds, stored as whole
milliseconds.

No call blocks longer than 45 seconds: an unfinished wait answers `waiting`
with a cursor to continue from, and a request with a progress token hears
progress every 5 seconds. A `limit` of 0 or past 200, or a timeout past 45, is
refused, not clamped. Output is stripped of terminal escapes and capped.

Event cursors such as `e:3141592:9921` name the service that numbered them. A
cursor from an earlier service, past the newest event, or behind the 1024 kept
answers at once with `gap: true`, which means re-reading `stack_status`.

Every stack and process result carries `alerts`: crashes, readiness timeouts
and blocked starts since the agent's last call, each reported once, with
`alerts_gap: true` when some were dropped before they were read.

A mistake in a call comes back as a result flagged `isError`, whose `error`
names its `kind` and up to 20 `candidates`. A wait ended by an exit or crash
does the same, with the run's last lines. A wait that ran out of time, and a
lock or todo someone else holds when `lock_acquire` or `todo_claim` asks for
it, are not errors; `todo_update` and `todo_delete` refuse a todo another
agent holds unless `force` is true. `process_open` resolves the
process first, so an unknown or stopped one gets its own answer. Outside herdr
it resolves the name against the stored stack and never starts or replaces the
service: with no service running the process is `not-running`, with one of
another version running it answers kind `version-mismatch` naming both
versions, and for a running process it
answers kind `no-workspace`, telling the agent to ask you to run
`muster --project <root> attach -- <name>` in your own terminal, and
when herdr cannot be reached or refuses it answers `workspace-failed` with
herdr's message and the same command.
