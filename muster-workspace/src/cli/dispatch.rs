//! `cli::run`: every command, routed from its parsed arguments onto the
//! ports the composition root wired. Each command finds its project through
//! [`Invocation`], so there is one resolution rule for all of them.

use std::{
    cell::Cell,
    env,
    error::Error,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::{exit, id as own_pid},
    thread,
    time::{Duration, SystemTime},
};

use anstream::{AutoStream, ColorChoice};
use clap::error::{Error as ParseError, ErrorKind};
use clap_complete::CompleteEnv;
use console::Term;
use directories::{BaseDirs, ProjectDirs};
use muster_client::{
    Action, ActionReport, ClientError, ExitView, LogRead, NoticeView, OpenedState, Outcome,
    ProcessOutcome, ProjectIdentityView, ProjectTarget, ProjectView, ServiceClient, SettingView,
    SettingsView, SettleWatch, WaitView, env_project, process, resolve_project, this_binary,
};
use muster_domain::{
    config::{ImportMode, Stack},
    constants::{APP_NAME, MUSTER_PROJECT_ENV, MUSTER_SHELL_ENV},
    coordination::{AgentId, Author},
    occupancy::{LoadId, ReportStamp},
    port::LocalState,
    process::ProcessState,
    project::Project,
    value::{
        DetachKey, LocalPort, Pid, PositiveDuration, ProcessName, ProcessRef, ProjectName,
        ProjectRoot,
    },
};
use muster_herdr::OCCUPANT_CALL_TIMEOUT;
use muster_os::{
    clock::epoch_now,
    path::{expand_home, home_dir},
    private_dir::state_dir,
    sanitize::printable_lines,
};
use muster_protocol::service::{ProcessAction, ProjectStatus, WaitOutcome, WaitSpec, WaitStatus};
use muster_terminal::coloring::Coloring;

use super::{
    command_line::{
        args::{Args, completing_command, parse_from},
        cli_exit::CliExit,
        cli_ports::CliPorts,
        command::Command,
        completions::{CompletionShell, registration},
        invocation::Invocation,
    },
    config::{
        config_command::{set_rows as setting_rows, set_setting, settings, settings_table},
        config_subcommand::ConfigCommand,
    },
    control::{
        process::{follow_logs, named_or_chosen, running_named_or_chosen, warn_unrendered},
        process_args::ProcessArgs,
        start_args::StartArgs,
        wait::{condition, wait_rows, wait_through},
        wait_args::WaitArgs,
    },
    coordination::{
        kv::kv, ledger::LedgerRun, lock::lock, message::MessageRun,
        message_command::MessageCommand, note::note, todo::todo, wakes::WakesRun,
        worktrees::WorktreesRun, worktrees_mode::WorktreesMode,
    },
    diagnose::{
        doctor::{
            any_failed, completions_probe, database_probe, doctor_report, error_chain,
            legacy_probe, processes_probe, project_probe, projects_probe, shell_hook_probe,
            socket_probe, workspace_probe,
        },
        doctor_view::DoctorView,
    },
    failure::error::CliError,
    hook::{
        hooked_shell::{HOOK_SEARCH_DEPTH, ancestors_up_to},
        shell_init::shell_init,
        shell_report::shell_report,
    },
    logs::{
        followed_output::FollowedOutput, log_filter_args::LogFilterArgs,
        project_log_slice::ProjectLogSlice, rendered_log::RenderedLog, terminal_safe::TerminalSafe,
    },
    mcp::{
        context::{
            agent_line::AgentLine,
            fence::Fence,
            session_context::{CONTEXT_DEADLINE, NOT_A_PROJECT, printed_lines, session_context},
        },
        guard::{
            hook_answer::HookAnswer,
            memory_file::{CLAUDE_CONFIG_DIR_ENV, claude_dir},
        },
        hook_agent::{HookAgent, SESSION_MARKER_WAIT},
        hook_run::{HOOK_DEADLINE, hook_input, print_reply},
        inbox::inbox_answer::InboxAnswer,
        mcp_command::McpCommand,
        mcp_launch::McpLaunch,
        registration::{mcp_register::register, plugin_change::PluginChange},
        session_start::session_start_input::{SESSION_INPUT_WAIT, SessionStartInput},
    },
    pane::{open::open_here, open_args::OpenArgs},
    present::{
        emit::{
            emit_bytes, emit_line, fail_command, fail_framed, finish_result, print_result,
            set_exit_code, written,
        },
        presenter::Presenter,
    },
    project::{
        idle_stop_override::IdleStopOverride,
        projects::{
            REMOVE_ASKED, REMOVE_QUESTION, add_project, addition_rows, idle_stop_rows, list,
            list_rows, removal_rows, remove, remove_unreadable, set_idle_stop, unreadable_named,
        },
        projects_command::ProjectsCommand,
        registration::registered_row,
    },
    rows::{
        answer::Answer,
        health::Health,
        report::{NOTE_INDENT, Report, print_error, print_note, write_plain},
        row::Row,
        row_kind::RowKind,
    },
    service::{service_command::ServiceCommand, service_stopped::ServiceStopped},
    session::{
        attach::attach_named,
        host::host_terminal::HostTerminal,
        pump::{announce::Announce, attach_end::AttachEnd},
    },
    stack::{
        add::{add, add_rows},
        init::{
            AUTOSTART_ASKED, AUTOSTART_QUESTION, HERE_HINT, InitView, NOTHING_ADDED, add_chosen,
            added_outro, added_rows, candidate_rows, found_in, nothing_found, offered, offers_here,
            scanned, suggested,
        },
        rm::{removable, remove as remove_processes, rm_rows},
        run::RunPlan,
        run_args::RunArgs,
        set::{set, set_rows},
        set_args::SetArgs,
    },
    status::{
        failure_reason::FailureReason,
        output,
        ps_context::PsContext,
        ps_lines::render_lines,
        ps_shape::PsShape,
        reason_read::{failure_reasons, reason_width},
    },
    transfer::{
        coordination::coordination,
        coordination_command::CoordinationCommand,
        export::{Exported, export, export_rows},
        import::{apply, dry_run_view, import_mode, import_rows, plan, read},
    },
    view::{view_launch::ViewLaunch, view_started::ViewStarted},
};
use crate::{cli::command_line::CommandName, error::MusterError, shell::HookShell};

/// The flag that asks a command for JSON output.
const JSON_FLAG: &str = "--json";
/// The flag that answers a confirmation up front.
const YES_FLAG: &str = "--yes";
/// How `projects rm` ends when the person declined.
const NOTHING_REMOVED: &str = "nothing removed";
/// What `notices` adds when no service runs to raise its own.
const NO_SERVICE_NOTICES: &str = "the service is not running; showing the stored notices only";
/// The command words of `muster projects rm`, for its title.
const PROJECTS_RM_WORDS: &str = "projects rm";
/// Why `projects rm` named no project.
const PROJECTS_RM_UNNAMED: &str =
    "name the project to remove, by name or folder, or with --project";
/// Why `projects add` refuses the global --project.
const PROJECTS_ADD_FLAGGED: &str = "`projects add` takes the folder to register as its \
                                    argument, such as `muster projects add ./docs`; --project \
                                    names a project, not a folder to register";
/// Why `projects rm` and `set` refuse a project named both ways.
const PROJECT_NAMED_TWICE: &str =
    "name the project once: either after the action or with --project, not both";
/// Environment variable naming the user's shell, for the completions probe.
const SHELL_ENV: &str = "SHELL";
/// Environment variable controlling the XDG configuration root.
const XDG_CONFIG_HOME_ENV: &str = "XDG_CONFIG_HOME";
/// XDG configuration root under home when the environment does not override.
const XDG_CONFIG_HOME_DEFAULT: &str = ".config";
/// Ends a log printed on a terminal that did not end its last line.
const LINE_BREAK: &[u8] = b"\n";
/// What `muster view` prints after its address.
const VIEW_STOP_HINT: &str = "Press Ctrl-C to stop.";

/// What an action came to, with why each failed process failed.
type Acted = (ActionReport, Vec<FailureReason>);

/// The command line, parsed. A shell's completion hook is answered here from
/// `ports` and the process exits; a command line that does not parse exits
/// as a usage error, and one holding a value its argument refuses as an
/// invalid value, in JSON when `--json` was asked for.
pub fn parse_args(ports: &'static dyn CliPorts) -> Args {
    CompleteEnv::with_factory(move || completing_command(ports)).complete();
    match parse_from(env::args_os().collect()) {
        Ok(args) => args,
        Err(error) if !error.use_stderr() => error.exit(),
        Err(error) => {
            let failure = parse_failure(&error);
            if json_requested() {
                emit_line(&output::failure_json(&failure));
            } else {
                // Best effort: the exit code still reports the failure.
                let _ = error.print();
            }
            exit(CliExit::from(failure.kind()).code())
        },
    }
}

/// The failure a parse `error` reports: an invalid value when an argument
/// refused the value given, else a usage error.
pub(super) fn parse_failure(error: &ParseError) -> CliError {
    let message = error.render().to_string();
    match error.kind() {
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => CliError::InvalidArgument(message),
        _ => CliError::Usage(message),
    }
}

/// Whether the command line asks for JSON output, read before it is parsed
/// so a usage error can be answered in JSON too.
fn json_requested() -> bool {
    env::args_os().any(|arg| arg == JSON_FLAG)
}

/// Runs the command `args` names on `ports`, printing its result and exiting
/// with the code its outcome documents.
pub fn run(args: Args, ports: &dyn CliPorts) {
    let project_given = args.project().is_some();
    let invocation = Invocation::new(args.project().clone(), ports);
    let invocation = &invocation;
    match args.into_command() {
        Some(Command::Ps {
            all,
            commands,
            wide,
            json,
        }) => ps(
            invocation,
            PsShape::builder()
                .all(all)
                .commands(commands)
                .wide(wide)
                .build(),
            json,
        ),
        Some(Command::Up { json }) => act(
            invocation,
            Presenter::detect(json),
            json,
            Action::Up,
            |_, client, project, watch| {
                let none_autostart = !invocation
                    .store()?
                    .stack(project.root())?
                    .is_some_and(|stack| stack.autostarts_any());
                Ok(process::up(client, project, watch)?.with_none_autostart(none_autostart))
            },
        ),
        Some(Command::Down { json }) => act(
            invocation,
            Presenter::detect(json),
            json,
            Action::Down,
            |_, client, project, watch| Ok(process::down(client, project, watch)?),
        ),
        Some(Command::Start(args)) => start(invocation, args, ProcessAction::Start),
        Some(Command::Stop(target)) => control(invocation, &target, ProcessAction::Stop),
        Some(Command::Restart(args)) => start(invocation, args, ProcessAction::Restart),
        Some(Command::Wait(args)) => wait(invocation, args),
        Some(Command::Pause(target)) => control(invocation, &target, ProcessAction::Pause),
        Some(Command::Resume(target)) => control(invocation, &target, ProcessAction::Resume),
        Some(Command::Kill(target)) => control(invocation, &target, ProcessAction::Kill),
        Some(Command::Logs {
            name, filter, json, ..
        }) if !filter.is_empty() => filtered_logs(invocation, name, &filter, json),
        Some(Command::Logs {
            name,
            follow,
            screen,
            json,
            ..
        }) => logs(invocation, name, follow, screen, json),
        Some(Command::Attach {
            name,
            read_only,
            json,
        }) => attach(invocation, name.as_ref(), read_only, json),
        Some(Command::Open(args)) => open(invocation, &args),
        Some(Command::Notices { json }) => notices(invocation, json),
        Some(Command::Service { command }) => service(invocation, command),
        Some(Command::Add(args)) => {
            let json = args.json();
            let presenter = Presenter::detect(json);
            match add(invocation, args) {
                Ok(view) => {
                    print_result(json, &view, |view| written(presenter.show(&add_rows(view))))
                },
                Err(error) => fail_command(json, &error),
            }
        },
        Some(Command::Set(args)) => change(invocation, args),
        Some(Command::Rm { names, json }) => rm(invocation, &names, json),
        Some(Command::Config { command, json }) => config(invocation, command, json),
        Some(Command::Export {
            file,
            force,
            with_env,
            json,
        }) => match export(invocation, file.as_deref(), force, with_env) {
            Ok(Exported::Text(text)) if io::stdout().is_terminal() => {
                emit_bytes(printable_lines(&text).as_bytes());
            },
            Ok(Exported::Text(text)) => emit_bytes(text.as_bytes()),
            Ok(Exported::Written(view)) => {
                let presenter = Presenter::detect(json);
                print_result(json, &view, |view| {
                    written(presenter.show(&export_rows(view)))
                });
            },
            Err(error) => fail_command(json, &error),
        },
        Some(Command::Import {
            file,
            merge,
            replace,
            dry_run,
            json,
        }) => import(
            invocation,
            file.as_deref(),
            import_mode(merge, replace),
            dry_run,
            json,
        ),
        Some(Command::Init { yes, json }) => init(invocation, yes, json),
        Some(Command::Run(args)) => run_command(invocation, &args),
        Some(Command::View { port, no_open }) => view(invocation, port, no_open),
        Some(Command::Projects { command, json }) => projects(invocation, command, json),
        Some(Command::Note {
            command,
            limit,
            cursor,
            json,
        }) => with_root(invocation, json, CommandName::Note, |store, root| {
            note(
                command,
                limit,
                cursor.as_deref(),
                store,
                root,
                &Author::human(),
            )
        }),
        Some(Command::Todo {
            command,
            limit,
            cursor,
            json,
        }) => with_root(invocation, json, CommandName::Todo, |store, root| {
            todo(
                command,
                limit,
                cursor.as_deref(),
                store,
                root,
                &Author::human(),
            )
        }),
        Some(Command::Kv {
            command,
            limit,
            cursor,
            json,
        }) => with_root(invocation, json, CommandName::Kv, |store, root| {
            kv(
                command,
                limit,
                cursor.as_deref(),
                store,
                root,
                &Author::human(),
            )
        }),
        Some(Command::Lock { command, json }) => {
            with_root(invocation, json, CommandName::Lock, |store, root| {
                lock(command, store, root)
            })
        },
        Some(Command::Message {
            command,
            to,
            limit,
            cursor,
            json,
        }) => print_answer(
            json,
            CommandName::Message,
            invocation.store().and_then(|store| {
                let waker = invocation.ports().mail_waker(store.clone());
                let audience = matches!(command, Some(MessageCommand::Broadcast { .. }))
                    .then(|| invocation.project(store.as_ref()))
                    .transpose()?
                    .map(|project| project.root().clone());
                MessageRun::builder()
                    .command(command)
                    .to(to.as_deref())
                    .limit(limit)
                    .cursor(cursor.as_deref())
                    .state(store.as_ref())
                    .flags(invocation.ports().mail_flags().as_ref())
                    .waker(waker.as_ref())
                    .project_named(invocation.project_flag().is_some())
                    .audience(audience)
                    .build()
                    .run()
            }),
        ),
        Some(Command::Ledger {
            todo,
            agent,
            kind,
            limit,
            cursor,
            json,
        }) => with_root(invocation, json, CommandName::Ledger, |store, root| {
            LedgerRun::builder()
                .todo(todo.as_deref())
                .agent(agent.as_deref())
                .kind(kind.as_deref())
                .limit(limit)
                .cursor(cursor.as_deref())
                .ledger(store)
                .project(root)
                .build()
                .run()
        }),
        Some(Command::Wakes { limit, json }) => print_answer(
            json,
            CommandName::Wakes,
            invocation
                .store()
                .and_then(|store| WakesRun::new(store.as_ref(), limit).run()),
        ),
        Some(Command::Worktrees { remove, json }) => {
            let mode = if remove {
                WorktreesMode::RemoveSafe
            } else {
                WorktreesMode::List
            };
            with_root(invocation, json, CommandName::Worktrees, |_, root| {
                WorktreesRun::new(invocation.ports().worktrees().as_ref(), root, mode).run()
            })
        },
        Some(Command::Coordination { command, json }) => coordinate(invocation, command, json),
        Some(Command::Mcp {
            command: Some(McpCommand::Context),
            ..
        }) => print_session_context(invocation),
        Some(Command::Mcp {
            command: Some(McpCommand::Guard),
            ..
        }) => print_guard_answer(invocation),
        Some(Command::Mcp {
            command: Some(McpCommand::Inbox),
            ..
        }) => print_inbox(invocation),
        Some(Command::Mcp {
            command: Some(McpCommand::Add(args)),
            ..
        }) => pass_through(register(args.agent(), PluginChange::Add, project_given)),
        Some(Command::Mcp {
            command: Some(McpCommand::Remove(args)),
            ..
        }) => pass_through(register(args.agent(), PluginChange::Remove, project_given)),
        Some(Command::Mcp {
            command: None,
            print_config,
            agent,
        }) => serve_mcp(invocation, print_config, agent),
        Some(Command::Doctor { json }) => doctor(invocation, json),
        Some(Command::Completions { shell }) => completions(shell),
        Some(Command::ShellInit { shell }) => print_hook(ports, shell),
        Some(Command::ShellReport {
            pid,
            load,
            load_pid,
            seq,
            arrived,
        }) => {
            // A skipped report is retried at the next prompt; the hook shows
            // nothing either way.
            if let Ok(cwd) = invocation.cwd() {
                let load = LoadId::builder().started(load).pid(load_pid).build();
                let stamp = ReportStamp::builder().load(load).seq(seq).build();
                let _ = shell_report(ports, pid, stamp, arrived, &cwd);
            }
        },
        Some(Command::Holder { spec }) => internal(ports.run_holder(&spec)),
        Some(Command::RunService) => internal(ports.run_service()),
        None => bare(invocation),
    }
}

/// Prints `report`, data a command answers with, as plain lines on stdout
/// even at a terminal, so it reads and pastes as it is.
fn show(report: &Report) {
    written(write_plain(
        report,
        &mut anstream::stdout(),
        &mut anstream::stderr(),
        false,
    ));
}

/// Prints `error` to stderr in the CLI's voice and exits with the code its
/// kind documents: a command's own failure by its kind, stored state that
/// cannot be used as invalid input, anything else as a failed action.
fn fail_with(error: &(dyn Error + 'static)) -> ! {
    print_error(error);
    let code = if let Some(error) = error.downcast_ref::<CliError>() {
        CliExit::from(error.kind())
    } else if let Some(MusterError::Config(_)) = error.downcast_ref::<MusterError>() {
        CliExit::InvalidInput
    } else {
        CliExit::ActionFailed
    };
    exit(code.code());
}

/// Ends a hidden entry point: quietly on success, in the CLI's voice on
/// failure.
fn internal(result: Result<(), MusterError>) {
    if let Err(error) = result {
        fail_with(&error);
    }
}

/// The registered project the invocation acts on, or the command fails at
/// once, before anything else is done.
fn project_or_fail(invocation: &Invocation<'_>, json: bool) -> Project {
    match invocation
        .store()
        .and_then(|store| invocation.project(store.as_ref()))
    {
        Ok(project) => project,
        Err(error) => fail_command(json, &error),
    }
}

/// `muster` alone: `ps` inside a project, `ps --all` outside one.
fn bare(invocation: &Invocation<'_>) {
    let inside = invocation
        .store()
        .and_then(|store| invocation.target(store.as_ref()));
    match inside {
        Ok(ProjectTarget::Registered(_)) => ps(invocation, line_layout(false), false),
        Ok(ProjectTarget::Unregistered(_)) => ps(invocation, line_layout(true), false),
        Err(error) => fail_command(false, &error),
    }
}

/// The `ps` layout of one line per process, without commands, for every
/// project when `all`.
fn line_layout(all: bool) -> PsShape {
    PsShape::builder()
        .all(all)
        .commands(false)
        .wide(false)
        .build()
}

/// Prints the current project's processes, or every loaded project's as
/// `shape` asks, each under a heading naming the project: one line each
/// with why each failed one failed, or with `wide` the table. A process
/// whose stored directory leaves its root is named, with the fix.
fn ps(invocation: &Invocation<'_>, shape: PsShape, json: bool) {
    let result = (|| {
        let project = if shape.all() {
            None
        } else {
            let store = invocation.store()?;
            Some(invocation.project(store.as_ref())?)
        };
        let client = invocation.connect()?;
        let statuses = process::ps(&client, project.as_ref().map(Project::root))?;
        let (stacks, unread) = stored_stacks(invocation, &statuses);
        let reasons = if json || shape.wide() {
            Vec::new()
        } else {
            failed_runs_reasons(&client, &statuses)
        };
        let name_project = project
            .as_ref()
            .is_none_or(|project| project_to_name(invocation, project).is_some());
        Ok((statuses, stacks, unread, reasons, name_project))
    })();
    match result {
        Ok((statuses, stacks, unread, reasons, name_project)) => {
            let views: Vec<ProjectView> = statuses.iter().map(ProjectView::from).collect();
            print_result(json, &views, |_| {
                if shape.wide() {
                    emit_line(&output::render_wide(
                        &statuses,
                        shape.all(),
                        &stacks,
                        &unread,
                        shape.commands(),
                    ));
                    return;
                }
                let context = PsContext::builder()
                    .name_project(name_project)
                    .stacks(&stacks)
                    .unread(&unread)
                    .commands(shape.commands())
                    .reasons(&reasons)
                    .home(BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf()))
                    .now(SystemTime::now())
                    .build();
                emit_line(&render_lines(&statuses, &context));
            });
        },
        Err(error) => fail_command(json, &error),
    }
}

/// Why each failed process of `statuses` failed, each cut to fit stdout,
/// where `ps` draws it.
fn failed_runs_reasons(client: &ServiceClient, statuses: &[ProjectStatus]) -> Vec<FailureReason> {
    let width = reason_width(&Term::stdout(), NOTE_INDENT.len());
    statuses
        .iter()
        .flat_map(|status| {
            let failed = status
                .processes()
                .iter()
                .filter(|process| Health::of_process(process) == Health::Failed);
            failure_reasons(client, status.project(), failed, width)
        })
        .collect()
}

/// The stored stack of each project in `statuses` that is still registered
/// and reads, then each project whose stack could not be read with why, so
/// `ps` still shows what the service runs and says what it could not add.
fn stored_stacks(
    invocation: &Invocation<'_>,
    statuses: &[ProjectStatus],
) -> (Vec<Stack>, Vec<(ProjectRoot, String)>) {
    let roots = statuses.iter().map(|status| status.project().root());
    let store = match invocation.store() {
        Ok(store) => store,
        Err(error) => {
            let why = error_chain(&error);
            return (
                Vec::new(),
                roots.map(|root| (root.clone(), why.clone())).collect(),
            );
        },
    };
    let mut stacks = Vec::new();
    let mut unread = Vec::new();
    for root in roots {
        match store.stack(root) {
            Ok(stack) => stacks.extend(stack),
            Err(error) => unread.push((root.clone(), error_chain(&error))),
        }
    }
    (stacks, unread)
}

/// Prints `result` of an action, with why each failed process failed, into
/// the frame `presenter` opened, its next step naming `project` when given,
/// and exits with a failure when a process did not end up as asked; that
/// code is set first, so an output that cannot be written keeps it.
fn finish_action(
    presenter: Presenter,
    json: bool,
    project: Option<&Project>,
    result: Result<Acted, CliError>,
) {
    match result {
        Ok((report, reasons)) => {
            finish_result(json, report.failed(), &report, |report| {
                written(presenter.finish(&output::action_rows(
                    report,
                    &reasons,
                    project,
                    home_dir().as_deref(),
                )));
            });
        },
        Err(error) => fail_framed(presenter, json, &error),
    }
}

/// Runs `run` for `action` on the invocation's project through the service
/// and prints its report through `presenter`: in a frame titled for the
/// action and the project, with a spinner while its processes settle, at a
/// terminal.
fn act(
    invocation: &Invocation<'_>,
    presenter: Presenter,
    json: bool,
    action: Action,
    run: impl FnOnce(
        Presenter,
        &ServiceClient,
        &Project,
        &mut dyn SettleWatch,
    ) -> Result<ActionReport, CliError>,
) {
    let project = project_or_fail(invocation, json);
    written(presenter.open(&output::action_title(action, project.name())));
    let mut spinners = presenter.spinners();
    let result = invocation.connect().and_then(|client| {
        let report = run(presenter, &client, &project, &mut spinners)?;
        let reasons = if json {
            Vec::new()
        } else {
            crashed_runs_reasons(&client, &project, &report, presenter.reason_width())
        };
        Ok((report, reasons))
    });
    drop(spinners);
    finish_action(
        presenter,
        json,
        project_to_name(invocation, &project),
        result,
    );
}

/// `project` when a command's next step must name it: the command named it
/// with `-p`, or ran outside its folder, so a bare `muster logs` there would
/// not find it.
fn project_to_name<'a>(invocation: &Invocation<'_>, project: &'a Project) -> Option<&'a Project> {
    let named = invocation.project_flag().is_some()
        || invocation
            .cwd()
            .map_or(true, |cwd| !cwd.starts_with(project.root().as_ref()));
    named.then_some(project)
}

/// Why each process whose run `report` found failed did, cut to `width`:
/// read only while the process still stands on that failed run, failed or
/// waiting to restart with the same last exit, so a run its policy has
/// since started never lends it a reason.
fn crashed_runs_reasons(
    client: &ServiceClient,
    project: &Project,
    report: &ActionReport,
    width: usize,
) -> Vec<FailureReason> {
    let crashed: Vec<&ProcessOutcome> = report
        .processes()
        .iter()
        .filter(|process| process.outcome() == Outcome::Crashed)
        .collect();
    if crashed.is_empty() {
        return Vec::new();
    }
    let Ok(status) = process::status(client, project) else {
        return Vec::new();
    };
    let failed = status.processes().iter().filter(|process| {
        matches!(
            process.state(),
            ProcessState::Crashed | ProcessState::Restarting
        ) && crashed.iter().any(|reported| {
            reported.name() == process.name()
                && reported
                    .status()
                    .as_ref()
                    .and_then(|view| view.last_exit().clone())
                    == process
                        .last_exit()
                        .as_ref()
                        .map(|exit| ExitView::from(exit.outcome()))
        })
    });
    failure_reasons(client, project, failed, width)
}

/// `presenter`, once `check` says it can ask the question a command needs
/// when `needed`; otherwise the command fails at once, before it reaches
/// the service.
fn asking_first(
    presenter: Presenter,
    json: bool,
    needed: bool,
    check: impl FnOnce(Presenter) -> Result<(), CliError>,
) -> Presenter {
    if needed && let Err(error) = check(presenter) {
        fail_command(json, &error);
    }
    presenter
}

/// Applies a lifecycle `action` to the process `target` names, or to the one
/// chosen at a terminal when it names none.
fn control(invocation: &Invocation<'_>, target: &ProcessArgs, action: ProcessAction) {
    let (name, json) = (target.name().clone(), target.json());
    let presenter = asking_first(
        Presenter::detect(json),
        json,
        name.is_none(),
        Presenter::can_choose_process,
    );
    act(
        invocation,
        presenter,
        json,
        action.into(),
        |presenter, client, project, watch| {
            let pick = named_or_chosen(project, name.as_ref(), presenter);
            process::control(client, project, pick, action, watch)
        },
    );
}

/// Starts or restarts the process `args` names, then, with `--wait`, waits
/// for its new run to be ready.
fn start(invocation: &Invocation<'_>, args: StartArgs, action: ProcessAction) {
    let timeout = *args.timeout();
    if !args.wait() {
        return control(invocation, args.target(), action);
    }
    let target = args.target();
    let (name, json) = (target.name().clone(), target.json());
    let presenter = asking_first(
        Presenter::detect(json),
        json,
        name.is_none(),
        Presenter::can_choose_process,
    );
    let project = project_or_fail(invocation, json);
    let result = invocation.connect().and_then(|client| {
        let name = named_or_chosen(&project, name.as_ref(), presenter)(&process::status(
            &client, &project,
        )?)?;
        Ok(wait_through(
            None,
            None,
            timeout.map(PositiveDuration::into_inner),
            |spec| process::control_waiting(&client, &project, &name, action, spec),
            |spec| process::wait(&client, &project, &name, spec),
        )?)
    });
    finish_wait(json, project_to_name(invocation, &project), result);
}

/// Waits for what `args` names on its process, chosen at a terminal when it
/// names none.
fn wait(invocation: &Invocation<'_>, args: WaitArgs) {
    let json = args.json();
    let presenter = asking_first(
        Presenter::detect(json),
        json,
        args.name().is_none(),
        Presenter::can_choose_process,
    );
    let until = condition(&args).unwrap_or_else(|error| fail_command(json, &error));
    let project = project_or_fail(invocation, json);
    let result = invocation.connect().and_then(|client| {
        let name = named_or_chosen(&project, args.name().as_ref(), presenter)(&process::status(
            &client, &project,
        )?)?;
        let send = |spec: &WaitSpec| process::wait(&client, &project, &name, spec);
        Ok(wait_through(
            until,
            *args.since(),
            args.timeout().map(PositiveDuration::into_inner),
            send,
            send,
        )?)
    });
    finish_wait(json, project_to_name(invocation, &project), result);
}

/// Prints how a wait ended, its next step naming `project` when given, and
/// exits with a failure unless it matched; that code is set first, so an
/// output that cannot be written keeps it.
fn finish_wait(json: bool, project: Option<&Project>, result: Result<WaitOutcome, CliError>) {
    match result {
        Ok(outcome) => {
            let failed = outcome.status() != WaitStatus::Matched;
            finish_result(json, failed, &WaitView::from(&outcome), |_| {
                let rows = wait_rows(
                    &outcome,
                    project,
                    home_dir().as_deref(),
                    Presenter::Plain.reason_width(),
                );
                written(Presenter::Plain.body(&rows));
            });
        },
        Err(error) => fail_command(json, &error),
    }
}

/// Prints a process's log or screen, or follows its log until interrupted;
/// the process is chosen at a terminal when `name` names none. A log is
/// printed as the lines a log reader shows, with nothing that moves the
/// cursor or changes the terminal, colored only on a terminal that draws
/// color. A screen printed to anything but a terminal is written byte for
/// byte; on a terminal only its text, layout and colors are.
fn logs(
    invocation: &Invocation<'_>,
    name: Option<ProcessRef>,
    follow: bool,
    screen: bool,
    json: bool,
) {
    let asking = name.is_none();
    let presenter = asking_first(
        Presenter::detect(json),
        json,
        asking,
        Presenter::can_choose_process,
    );
    let project = project_or_fail(invocation, json);
    if asking {
        written(presenter.open(&output::logs_title(project.name())));
    }
    let frame_open = Cell::new(asking);
    let pick = |status: &ProjectStatus| {
        let chosen = named_or_chosen(&project, name.as_ref(), presenter)(status)?;
        if frame_open.replace(false) {
            written(presenter.conclude(chosen.as_ref()));
        }
        Ok::<_, CliError>(chosen)
    };
    let on_terminal = !json && io::stdout().is_terminal();
    let coloring = log_coloring(json);
    let result = invocation.connect().and_then(|client| {
        if follow {
            let mut out = io::stdout().lock();
            match follow_logs(&client, &project, pick, json, coloring, &mut out)? {}
        }
        process::logs(&client, &project, pick, screen)
    });
    let framing = if frame_open.get() {
        presenter
    } else {
        Presenter::Plain
    };
    match result {
        Ok(read) if json => {
            let text = read.text_in(&project);
            print_result(json, &text, |_| {});
            warn_unrendered(read.name(), text.unrendered_lines().unwrap_or_default());
        },
        Ok(read) if read.log().is_some() => match print_log(&read, coloring) {
            Ok(dropped) => {
                warn_unrendered(read.name(), dropped);
            },
            Err(error) => written(Err(error)),
        },
        Ok(read) if on_terminal => written(print_safely(read.bytes())),
        Ok(read) => emit_bytes(read.bytes()),
        Err(error) => fail_framed(framing, json, &error),
    }
}

/// How `muster logs` colors a log: as anstream colors every other command's
/// output, so `NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`, `TERM` and whether
/// stdout is a terminal count the same; JSON is never colored.
fn log_coloring(json: bool) -> Coloring {
    if json || AutoStream::choice(&io::stdout()) == ColorChoice::Never {
        Coloring::Plain
    } else {
        Coloring::Colored
    }
}

/// Prints the log `read` holds as the lines a log reader shows, colored as
/// `coloring` asks, a piece at a time rather than built whole first, and
/// returns how many lines rendering dropped.
///
/// # Errors
/// Returns the [`io::Error`] of a failed write.
fn print_log(read: &LogRead, coloring: Coloring) -> io::Result<usize> {
    let mut stdout = io::stdout().lock();
    let mut out = RenderedLog::new(&mut stdout, coloring);
    out.write_all(read.bytes())?;
    out.finish()?;
    let dropped = out.take_faults();
    stdout.flush()?;
    Ok(dropped)
}

/// Prints `bytes` on this terminal through [`TerminalSafe`], ending on a
/// line break.
///
/// # Errors
/// Returns the [`io::Error`] of a failed write.
fn print_safely(bytes: &[u8]) -> io::Result<()> {
    let mut out = TerminalSafe::new(anstream::stdout());
    out.write_all(bytes)?;
    if !bytes.is_empty() && !bytes.ends_with(LINE_BREAK) {
        out.write_all(LINE_BREAK)?;
    }
    out.flush()
}

/// Prints the lines of a process's log that `filter` asks for, escapes
/// removed, through the log reader agents use; the process is chosen at a
/// terminal when `name` names none.
fn filtered_logs(
    invocation: &Invocation<'_>,
    name: Option<ProcessRef>,
    filter: &LogFilterArgs,
    json: bool,
) {
    let presenter = asking_first(
        Presenter::detect(json),
        json,
        name.is_none(),
        Presenter::can_choose_process,
    );
    let query = filter
        .query()
        .unwrap_or_else(|error| fail_command(json, &error));
    let project = project_or_fail(invocation, json);
    let result = invocation.connect().and_then(|client| {
        process::log_slice(
            &client,
            &project,
            named_or_chosen(&project, name.as_ref(), presenter),
            &query,
        )
    });
    match result {
        Ok(view) => {
            let report = ProjectLogSlice::builder()
                .project(ProjectIdentityView::from(&project))
                .slice(view)
                .build();
            print_result(json, &report, |report| {
                let view = report.slice();
                if view.omitted_lines() > 0 {
                    emit_line(&output::omitted_lines(view.omitted_lines()));
                }
                if !view.text().is_empty() {
                    emit_line(&printable_lines(view.text()));
                }
            });
            let view = report.slice();
            warn_unrendered(view.process(), view.unrendered_lines());
        },
        Err(error) => fail_command(json, &error),
    }
}

/// The key that detaches `muster attach`, from the settings.
///
/// # Errors
/// Returns a [`CliError`] when the settings cannot be read.
fn detach_key(invocation: &Invocation<'_>) -> Result<DetachKey, CliError> {
    Ok(invocation.store()?.load()?.detach_key().clone())
}

/// Says an attach's opening line through `presenter`.
fn announcer(presenter: Presenter) -> Announce {
    Box::new(move |line: &str| presenter.step(line))
}

/// Takes over this terminal to show a running process until the detach key,
/// the process's exit or a signal ends the session; the process is chosen
/// at a terminal, before the session takes it over, when `name` names none.
/// The terminal is checked first, so a command without one starts no
/// service.
fn attach(invocation: &Invocation<'_>, name: Option<&ProcessRef>, read_only: bool, json: bool) {
    let presenter = Presenter::detect(json);
    let prepared = HostTerminal::stdio().and_then(|terminal| {
        if name.is_none() {
            presenter.can_choose_process()?;
        }
        let store = invocation.store()?;
        let project = invocation.project(store.as_ref())?;
        Ok((terminal, project, detach_key(invocation)?))
    });
    let (terminal, project, detach) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => fail_command(json, &error),
    };
    written(presenter.open(&output::attach_title(project.name())));
    let result = invocation.connect().and_then(|client| {
        let name = running_named_or_chosen(&client, &project, name, presenter)?;
        attach_named(
            client,
            &project,
            name.clone(),
            terminal,
            read_only,
            detach,
            announcer(presenter),
        )
        .map(|end| (name, end))
    });
    match result {
        Ok((name, end)) => finish_attach(presenter, &project, &name, read_only, &end),
        Err(error) => fail_framed(presenter, json, &error),
    }
}

/// Closes the frame of an attach to `name` of `project`, `read_only` or
/// not, with what became of it once the terminal is back, then exits as it
/// ended: a failed exit fails the command, and a signal that ended the
/// session ends this process by the same signal.
fn finish_attach(
    presenter: Presenter,
    project: &Project,
    name: &ProcessName,
    read_only: bool,
    end: &AttachEnd,
) {
    let failed = match end {
        AttachEnd::Signalled(_) => true,
        AttachEnd::Exited(outcome) => outcome.is_failure(),
        AttachEnd::Detached => false,
    };
    if failed {
        set_exit_code(CliExit::ActionFailed);
    }
    if let Some(line) = output::attach_end_line(project.root(), name, read_only, end) {
        written(presenter.conclude(&line));
    }
    match end {
        AttachEnd::Signalled(signal) => {
            let _ = signal.resend();
            exit(CliExit::ActionFailed.code());
        },
        AttachEnd::Exited(outcome) if outcome.is_failure() => {
            exit(CliExit::ActionFailed.code());
        },
        AttachEnd::Detached | AttachEnd::Exited(_) => {},
    }
}

/// Shows a running process in a new pane of the terminal workspace this
/// runs in, beside this one, and returns once the pane is open; outside a
/// workspace, attaches to it here exactly as `muster attach` does.
fn open(invocation: &Invocation<'_>, args: &OpenArgs) {
    let Some(workspace) = invocation.ports().terminal_workspace() else {
        attach(
            invocation,
            args.name().as_ref(),
            args.read_only(),
            args.json(),
        );
        return;
    };
    let json = args.json();
    let presenter = Presenter::detect(json);
    let choosable = if args.name().is_none() {
        presenter.can_choose_process()
    } else {
        Ok(())
    };
    let project = choosable.and_then(|()| {
        let store = invocation.store()?;
        invocation.project(store.as_ref())
    });
    let project = match project {
        Ok(project) => project,
        Err(error) => fail_command(json, &error),
    };
    written(presenter.open(&output::open_title(project.name())));
    let result = invocation.connect().and_then(|client| {
        open_here(
            &client,
            &project,
            args,
            workspace.as_ref(),
            &this_binary(),
            presenter,
        )
    });
    match result {
        Ok(view) => print_result(json, &view, |view| {
            written(presenter.conclude(&output::opened_line(view)));
        }),
        Err(error) => fail_framed(presenter, json, &error),
    }
}

/// Prints the current project's stored notices, with the service's own when
/// one already runs, never starting it.
fn notices(invocation: &Invocation<'_>, json: bool) {
    let project = project_or_fail(invocation, json);
    let result = invocation.store().and_then(|store| {
        Ok(process::stored_notices(
            invocation.service(),
            store.as_ref(),
            &project,
        )?)
    });
    match result {
        Ok(log) => {
            let views: Vec<NoticeView> = log
                .notices()
                .iter()
                .map(|notice| NoticeView::for_project(notice, &project))
                .collect();
            print_result(json, &views, |_| {
                show(&output::notices_rows(
                    &project,
                    log.notices(),
                    SystemTime::now(),
                ));
            });
            if !log.service_running() {
                print_note(NO_SERVICE_NOTICES);
            }
        },
        Err(error) => fail_command(json, &error),
    }
}

/// Shows or stops the service, never starting it.
fn service(invocation: &Invocation<'_>, command: ServiceCommand) {
    match command {
        ServiceCommand::Status { json } => match invocation.service().status() {
            Ok(status) => {
                print_result(json, &status, |status| show(&output::service_rows(status)));
            },
            Err(error) => fail_command(json, &error.into()),
        },
        ServiceCommand::Stop { json } => {
            let presenter = Presenter::detect(json);
            written(presenter.open(&output::service_title()));
            match invocation.service().stop() {
                Ok(was_running) => {
                    let stopped = ServiceStopped::builder().stopped(was_running).build();
                    print_result(json, &stopped, |_| {
                        written(presenter.finish(&output::service_stop_rows(was_running)));
                    });
                },
                Err(error) => fail_framed(presenter, json, &error.into()),
            }
        },
    }
}

/// `muster set`: the change, then whether a running process waits for its
/// next start to take it.
fn change(invocation: &Invocation<'_>, args: SetArgs) {
    let json = args.json();
    let presenter = Presenter::detect(json);
    match set(invocation, args) {
        Ok(view) => print_result(json, &view, |view| written(presenter.show(&set_rows(view)))),
        Err(error) => fail_command(json, &error),
    }
}

/// `muster rm`: every name is checked before anything is removed, then the
/// removals are stored and the ones that ran waited for.
fn rm(invocation: &Invocation<'_>, names: &[ProcessRef], json: bool) {
    let presenter = Presenter::detect(json);
    let prepared = invocation.store().and_then(|store| {
        let project = invocation.editing_project(store.as_ref())?;
        let resolved = removable(store.as_ref(), &project, names)?;
        Ok((store, project, resolved))
    });
    let (store, project, resolved) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => fail_command(json, &error),
    };
    written(presenter.open(&output::action_title(Action::Remove, project.name())));
    let mut spinners = presenter.spinners();
    let result = invocation.connect().and_then(|client| {
        remove_processes(
            &client,
            &invocation.editor(store.as_ref()),
            &project,
            &resolved,
            &mut spinners,
        )
    });
    drop(spinners);
    match result {
        Ok(view) => {
            finish_result(json, view.failed(), &view, |view| {
                written(presenter.finish(&rm_rows(view)))
            });
        },
        Err(error) => fail_framed(presenter, json, &error),
    }
}

/// `muster config`: the list, one value, or a change.
fn config(invocation: &Invocation<'_>, command: Option<ConfigCommand>, json: bool) {
    match command {
        None | Some(ConfigCommand::List) => match settings(invocation) {
            Ok(settings) => print_result(json, &SettingsView::from(&settings), |_| {
                emit_line(&settings_table(&settings));
            }),
            Err(error) => fail_command(json, &error),
        },
        Some(ConfigCommand::Get { key }) => match settings(invocation) {
            Ok(settings) => {
                let view = SettingView::of(&settings, key);
                print_result(json, &view, |view| emit_line(view.value()));
            },
            Err(error) => fail_command(json, &error),
        },
        Some(ConfigCommand::Set { key, value }) => {
            let presenter = Presenter::detect(json);
            match set_setting(invocation, key, &value) {
                Ok(view) => {
                    print_result(json, &view, |view| {
                        written(presenter.show(&setting_rows(view)))
                    });
                },
                Err(error) => fail_command(json, &error),
            }
        },
    }
}

/// `muster import`: the whole file checked, the plan shown or applied in
/// one transaction, and removed processes that ran waited for.
fn import(
    invocation: &Invocation<'_>,
    file: Option<&str>,
    mode: ImportMode,
    dry_run: bool,
    json: bool,
) {
    let presenter = Presenter::detect(json);
    let prepared = invocation.store().and_then(|store| {
        let stack = read(invocation, store.as_ref(), file)?;
        let planned = plan(store.as_ref(), &stack, mode)?;
        Ok((store, stack, planned))
    });
    let (store, stack, planned) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => fail_command(json, &error),
    };
    if dry_run {
        let view = match dry_run_view(store.as_ref(), invocation.service(), &stack, &planned) {
            Ok(view) => view,
            Err(error) => fail_command(json, &error),
        };
        print_result(json, &view, |view| {
            written(presenter.show(&import_rows(view)))
        });
        return;
    }
    let mut spinners = presenter.spinners();
    let editor = invocation.editor(store.as_ref());
    let result = if planned.removed().is_empty() {
        apply(store.as_ref(), &editor, &stack, mode, None, &mut spinners)
    } else {
        invocation.connect().and_then(|client| {
            apply(
                store.as_ref(),
                &editor,
                &stack,
                mode,
                Some(&client),
                &mut spinners,
            )
        })
    };
    drop(spinners);
    match result {
        Ok(view) => {
            finish_result(json, view.failed(), &view, |view| {
                written(presenter.show(&import_rows(view)))
            });
        },
        Err(error) => fail_command(json, &error),
    }
}

/// `muster init`: what the folder's files offer, chosen at a terminal,
/// listed elsewhere, or the suggested ones added with `--yes`.
fn init(invocation: &Invocation<'_>, yes: bool, json: bool) {
    let presenter = Presenter::detect(json);
    let prepared = invocation.store().and_then(|store| {
        let target = invocation.registering_target(store.as_ref())?;
        let candidates = offered(store.as_ref(), target.root())?;
        let here = !invocation.names_project() && offers_here(&invocation.cwd()?, target.root());
        Ok((store, target, candidates, here))
    });
    let (store, target, candidates, offered_here) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => fail_command(json, &error),
    };
    let root = target.root();
    if json || yes || !presenter.is_interactive() || candidates.is_empty() {
        let (added, registered) = if yes {
            match add_chosen(
                store.as_ref(),
                &invocation.editor(store.as_ref()),
                root,
                &suggested(&candidates),
                None,
            ) {
                Ok(added) => added,
                Err(error) => fail_command(json, &error),
            }
        } else {
            (Vec::new(), None)
        };
        let view = InitView::builder()
            .folder(root.as_ref().clone())
            .candidates(candidates)
            .added(added)
            .registered(registered)
            .offered_here(offered_here)
            .build();
        print_result(json, &view, |view| {
            let report = match (view.candidates().is_empty(), yes) {
                (true, _) => nothing_found(view),
                (false, true) => added_rows(view),
                (false, false) => candidate_rows(view),
            };
            written(presenter.show(&report));
        });
        return;
    }
    written(presenter.open(&CommandName::Init.invocation()));
    let result = (|| {
        presenter
            .step(&scanned(root.as_ref()))
            .map_err(CliError::Terminal)?;
        if offered_here {
            presenter.step(HERE_HINT).map_err(CliError::Terminal)?;
        }
        presenter
            .step(&found_in(&candidates))
            .map_err(CliError::Terminal)?;
        let chosen = presenter.choose_candidates(&candidates)?;
        if chosen.is_empty() {
            return Ok(None);
        }
        let autostart = presenter.confirm(
            AUTOSTART_QUESTION,
            *store.load()?.default_autostart(),
            AUTOSTART_ASKED,
            YES_FLAG,
        )?;
        let (added, registered) = add_chosen(
            store.as_ref(),
            &invocation.editor(store.as_ref()),
            root,
            &chosen,
            Some(autostart),
        )?;
        if let Some(project) = &registered {
            presenter
                .body(&Report::new(CommandName::Init.invocation(), vec![
                    registered_row(project),
                ]))
                .map_err(CliError::Terminal)?;
        }
        Ok(Some((added, autostart)))
    })();
    match result {
        Ok(None) => written(presenter.conclude(NOTHING_ADDED)),
        Ok(Some((added, autostart))) => {
            written(presenter.conclude(&added_outro(&added, autostart)))
        },
        Err(error) => fail_framed(presenter, false, &error),
    }
}

/// Adds a command to a project, starts it under the service and attaches
/// this terminal to it. Without a terminal, with `--json`, or when the start
/// failed or the command already ended, it reports the start like `start`
/// instead. Its arguments, project and the detach key are checked first and
/// the service reached next, so neither a bad command line nor a service
/// that cannot start leaves anything added.
fn run_command(invocation: &Invocation<'_>, args: &RunArgs) {
    let json = args.json();
    let presenter = Presenter::detect(json);
    let prepared = invocation.store().and_then(|store| {
        let plan = RunPlan::prepare(invocation, store.as_ref(), args)?;
        let attach = match (json, HostTerminal::stdio()) {
            (false, Ok(terminal)) => Some((terminal, detach_key(invocation)?)),
            (true, _) | (false, Err(_)) => None,
        };
        Ok((store, plan, attach))
    });
    let (store, plan, attach) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => fail_command(json, &error),
    };
    if let Some(name) = plan.project_name() {
        written(presenter.open(&output::action_title(Action::Run, &name)));
    }
    let name = plan.draft().name().clone();
    let mut spinners = presenter.spinners();
    let started = invocation.connect().and_then(|client| {
        plan.carry_out(&invocation.editor(store.as_ref()), &client, &mut spinners)
            .map(|(project, report)| (client, project, report))
    });
    drop(spinners);
    let (client, project, report) = match started {
        Ok(started) => started,
        Err(error) => fail_framed(presenter, json, &error),
    };
    let reasons = if json {
        Vec::new()
    } else {
        crashed_runs_reasons(&client, &project, &report, presenter.reason_width())
    };
    let named = project_to_name(invocation, &project);
    let Some((terminal, detach)) = attach.filter(|_| !report.failed()) else {
        return finish_action(presenter, json, named, Ok((report, reasons)));
    };
    let rows = output::action_rows(&report, &reasons, named, home_dir().as_deref());
    written(presenter.body(&rows));
    match attach_named(
        client,
        &project,
        name.clone(),
        terminal,
        false,
        detach,
        announcer(presenter),
    ) {
        Ok(end) => finish_attach(presenter, &project, &name, false, &end),
        Err(CliError::Client(ClientError::NotRunning(_))) => written(presenter.close(&rows)),
        Err(error) => fail_framed(presenter, json, &error),
    }
}

/// `muster projects`: the list, a folder registered with no process, or one
/// project changed, or stopped and forgotten.
fn projects(invocation: &Invocation<'_>, command: Option<ProjectsCommand>, json: bool) {
    match command {
        None => {
            let listed = invocation
                .store()
                .and_then(|store| list(store.as_ref(), &invocation.cwd()?));
            match listed {
                Ok(listings) => {
                    print_result(json, &listings, |listings| show(&list_rows(listings)))
                },
                Err(error) => fail_command(json, &error),
            }
        },
        Some(ProjectsCommand::Add { folder }) => {
            let named = match invocation.project_flag() {
                Some(_) => Err(CliError::Usage(PROJECTS_ADD_FLAGGED.to_string())),
                None => Ok(folder),
            };
            let added = named.and_then(|named| {
                let store = invocation.store()?;
                let cwd = invocation.cwd()?;
                let folder = named.map_or_else(
                    || cwd.clone(),
                    |named| cwd.join(expand_home(Path::new(&named))),
                );
                add_project(
                    store.as_ref(),
                    &invocation.editor(store.as_ref()),
                    &folder,
                    home_dir().as_deref(),
                )
            });
            match added {
                Ok(addition) => {
                    print_result(json, &addition, |addition| show(&addition_rows(addition)))
                },
                Err(error) => fail_command(json, &error),
            }
        },
        Some(ProjectsCommand::Rm { project, yes }) => {
            match projects_operand(invocation, project).and_then(|named| {
                named.ok_or_else(|| CliError::Usage(PROJECTS_RM_UNNAMED.to_string()))
            }) {
                Ok(named) => remove_project(invocation, &named, yes, json),
                Err(error) => fail_command(json, &error),
            }
        },
        Some(ProjectsCommand::Set { project, idle_stop }) => {
            match projects_operand(invocation, project) {
                Ok(named) => set_project(invocation, named.as_deref(), idle_stop, json),
                Err(error) => fail_command(json, &error),
            }
        },
    }
}

/// The project a `projects` action names: its operand, or else the global
/// `--project`.
///
/// # Errors
/// Returns [`CliError::Usage`] when both name one, so neither is ignored.
fn projects_operand(
    invocation: &Invocation<'_>,
    operand: Option<String>,
) -> Result<Option<String>, CliError> {
    match (operand, invocation.project_flag()) {
        (Some(_), Some(_)) => Err(CliError::Usage(PROJECT_NAMED_TWICE.to_string())),
        (operand, flag) => Ok(operand.or_else(|| flag.map(str::to_string))),
    }
}

/// `muster projects set`: the project `named`, or the current one, given
/// the idle stop `choice` names.
fn set_project(
    invocation: &Invocation<'_>,
    named: Option<&str>,
    choice: IdleStopOverride,
    json: bool,
) {
    let presenter = Presenter::detect(json);
    let result = invocation.store().and_then(|store| {
        let project = match named {
            Some(named) => resolve_project(Some(named), None, &invocation.cwd()?, store.as_ref())?
                .registered()?,
            None => invocation.editing_project(store.as_ref())?,
        };
        set_idle_stop(
            store.as_ref(),
            &invocation.editor(store.as_ref()),
            &project,
            choice,
        )
    });
    match result {
        Ok(view) => print_result(json, &view, |view| {
            written(presenter.show(&idle_stop_rows(view)));
        }),
        Err(error) => fail_command(json, &error),
    }
}

/// `muster projects rm`: asks at a terminal, needs `--yes` elsewhere, then
/// stops the project's processes and forgets it. A project whose stored row
/// does not read is named by its folder and forgotten as it is.
fn remove_project(invocation: &Invocation<'_>, named: &str, yes: bool, json: bool) {
    let presenter = Presenter::detect(json);
    let prepared = invocation.store().and_then(|store| {
        let cwd = invocation.cwd()?;
        let target = match unreadable_named(store.as_ref(), named, &cwd)? {
            Some(root) => Err(root),
            None => Ok(resolve_project(Some(named), None, &cwd, store.as_ref())?.registered()?),
        };
        if !yes && !presenter.is_interactive() {
            return Err(CliError::NeedsYes(REMOVE_ASKED));
        }
        Ok((store, target))
    });
    let (store, target) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => fail_command(json, &error),
    };
    let title = match &target {
        Ok(project) => output::project_title(PROJECTS_RM_WORDS, project.name()),
        Err(root) => output::folder_title(PROJECTS_RM_WORDS, root),
    };
    written(presenter.open(&title));
    if !yes {
        match presenter.confirm(REMOVE_QUESTION, false, REMOVE_ASKED, YES_FLAG) {
            Ok(true) => {},
            Ok(false) => return written(presenter.conclude(NOTHING_REMOVED)),
            Err(error) => fail_framed(presenter, json, &error),
        }
    }
    let mut spinners = presenter.spinners();
    let result = match &target {
        Ok(project) => invocation.connect().and_then(|client| {
            remove(
                &client,
                store.as_ref(),
                invocation.notifier(),
                project,
                &mut spinners,
            )
        }),
        Err(root) => remove_unreadable(store.as_ref(), invocation.notifier(), root),
    };
    drop(spinners);
    match result {
        Ok(removal) => {
            finish_result(json, removal.failed(), &removal, |removal| {
                written(presenter.finish(&removal_rows(removal, home_dir().as_deref())));
            });
        },
        Err(error) => fail_framed(presenter, json, &error),
    }
}

/// Runs the coordination command `name` on the invocation's project,
/// printing its rows titled after it as data, or its JSON with `json`.
fn with_root(
    invocation: &Invocation<'_>,
    json: bool,
    name: CommandName,
    command: impl FnOnce(&dyn LocalState, &ProjectRoot) -> Result<Answer, CliError>,
) {
    let result = invocation.store().and_then(|store| {
        let project = invocation.project(store.as_ref())?;
        command(store.as_ref(), project.root())
    });
    print_answer(json, name, result);
}

/// Prints what the command `name` answered: its rows titled after it, or
/// its JSON with `json`, or its failure.
fn print_answer(json: bool, name: CommandName, result: Result<Answer, CliError>) {
    match result {
        Ok(answer) => finish_result(json, *answer.failed(), answer.json(), |_| {
            show(&Report::new(name.invocation(), answer.rows().clone()));
        }),
        Err(error) => fail_command(json, &error),
    }
}

/// `muster coordination`: export or restore the project's shared state.
fn coordinate(invocation: &Invocation<'_>, command: CoordinationCommand, json: bool) {
    let command = match command {
        CoordinationCommand::Export { file } => CoordinationCommand::Export {
            file: in_cwd_or_fail(invocation, &file, json),
        },
        CoordinationCommand::Import { file } => CoordinationCommand::Import {
            file: in_cwd_or_fail(invocation, &file, json),
        },
    };
    with_root(
        invocation,
        json,
        CommandName::Coordination,
        |store, root| coordination(command, store, root),
    );
}

/// `path` read against the current directory, or the command fails, as JSON
/// with `json`.
fn in_cwd_or_fail(invocation: &Invocation<'_>, path: &Path, json: bool) -> PathBuf {
    invocation
        .in_cwd(path)
        .unwrap_or_else(|error| fail_command(json, &error))
}

/// Ends `muster mcp add` or `remove` as `outcome` says: with the code of
/// the agent's command that failed, or with muster's own failure.
fn pass_through(outcome: Result<Option<i32>, CliError>) {
    match outcome {
        Ok(None) => {},
        Ok(Some(code)) => exit(code),
        Err(error) => fail_command(false, &error),
    }
}

/// What the context's deadline keeps beyond its waits, in milliseconds: the
/// marker's lock wait, a poll's overshoot and reading the state.
const CONTEXT_HEADROOM_MS: u128 = 1000;

/// A hook's wait for its agent's marker, the one herdr call that names the
/// agent, and their headroom fit the hook's deadline.
const _: () = assert!(
    SESSION_MARKER_WAIT.as_millis() + OCCUPANT_CALL_TIMEOUT.as_millis() + CONTEXT_HEADROOM_MS
        <= HOOK_DEADLINE.as_millis()
);

/// The context's waits for its input and its agent's marker, the one herdr
/// call that names the agent, and their headroom fit its deadline, so the
/// watchdog never ends a healthy run.
const _: () = assert!(
    SESSION_INPUT_WAIT.as_millis()
        + SESSION_MARKER_WAIT.as_millis()
        + OCCUPANT_CALL_TIMEOUT.as_millis()
        + CONTEXT_HEADROOM_MS
        <= CONTEXT_DEADLINE.as_millis()
);

/// `muster mcp context`: names the agent from the session id its
/// SessionStart hook input carries, read from stdin when that is no
/// terminal, and prints the line saying the name muster knows it by, then
/// the session context of the project `--project`, `MUSTER_PROJECT` or the
/// current folder names, rendered whole, all in one `write_all`, the state
/// read-only. In a folder no project contains that `muster projects add`
/// would register, the context is [`NOT_A_PROJECT`]. It prints no context in
/// a folder registration refuses, without a current database, or on any
/// other failure, and no name for an agent none is found for. A watchdog
/// ends it, exiting with success, at [`CONTEXT_DEADLINE`]; a thread stuck
/// in uninterruptible I/O is bounded only by the hook's own time limit. The
/// fence is fresh for each run.
fn print_session_context(invocation: &Invocation<'_>) {
    thread::spawn(|| {
        thread::sleep(CONTEXT_DEADLINE);
        exit(CliExit::Success.code());
    });
    let printed: Vec<String> = session_agent(invocation)
        .as_ref()
        .map(AgentLine::naming)
        .into_iter()
        .chain(project_context(invocation))
        .collect();
    if !printed.is_empty() {
        let _ = io::stdout()
            .lock()
            .write_all(printed_lines(&printed).as_bytes());
    }
}

/// The agent a session start names from its hook input on stdin, when it
/// has no name yet, waiting for the agent's server to mark it only while
/// that server may still be starting; none without a marked agent, as no
/// other name is sure to be the one its server writes as.
fn session_agent(invocation: &Invocation<'_>) -> Option<AgentId> {
    let input = SessionStartInput::from_stdin(SESSION_INPUT_WAIT);
    let markers = invocation.ports().agent_markers();
    let occupant = invocation.ports().pane_occupant();
    let hook = Pid::try_new(own_pid()).ok()?;
    HookAgent::builder()
        .markers(markers.as_ref())
        .occupant(occupant.as_ref())
        .env(&|key| env::var(key).ok())
        .session(input.as_ref().and_then(SessionStartInput::session))
        .hook(hook)
        .wait(input.as_ref().map_or(Duration::ZERO, |input| {
            input.marker_wait(SESSION_MARKER_WAIT)
        }))
        .build()
        .resolve_marked()
}

/// The session context of the project the invocation names, or
/// [`NOT_A_PROJECT`] in a folder `muster projects add` would register;
/// none in a folder registration refuses, without a current database, or
/// on any other failure.
fn project_context(invocation: &Invocation<'_>) -> Option<String> {
    let store = invocation
        .ports()
        .existing_state()
        .ok()
        .and_then(OpenedState::current)?;
    match invocation.project(store.as_ref()) {
        Ok(project) => session_context(store.as_ref(), &project, epoch_now(), &Fence::fresh()).ok(),
        Err(CliError::NotAProject { .. }) => invocation
            .target(store.as_ref())
            .ok()?
            .registrable_alone(home_dir().as_deref(), store.as_ref())
            .ok()
            .map(|_| NOT_A_PROJECT.to_owned()),
        Err(_) => None,
    }
}

/// `muster mcp guard`: answers the agent's PreToolUse hook read on stdin,
/// as the agent its MCP server writes as, and prints the answer, if any, in
/// one `write_all`. It reads its input first, so the agent never writes
/// into a closed pipe, and prints nothing for an agent no name is found
/// for; a watchdog ends it, exiting with success and so letting the call
/// run, at [`HOOK_DEADLINE`](crate::cli::mcp::hook_run::HOOK_DEADLINE).
fn print_guard_answer(invocation: &Invocation<'_>) {
    let Some((raw, hook)) = hook_input() else {
        return;
    };
    let env_root = env_project(env::var_os(MUSTER_PROJECT_ENV).map(PathBuf::from));
    let home = home_dir();
    let claude = claude_dir(
        env::var_os(CLAUDE_CONFIG_DIR_ENV).map(PathBuf::from),
        home.as_deref(),
    );
    let answer = HookAnswer::builder()
        .ports(invocation.ports())
        .env(&|key| env::var(key).ok())
        .hook(hook)
        .env_project(env_root.as_deref())
        .home(home.as_deref())
        .claude_dir(claude.as_deref())
        .build()
        .answer(&raw);
    if let Some(answer) = answer {
        let _ = print_reply(&answer);
    }
}

/// `muster mcp inbox`: answers the agent's mail hook read on stdin with the
/// mail waiting for it, and marks that mail delivered only once the reply
/// was printed whole, so a hook cut short shows it again later. It reads
/// its input first, so the agent never writes into a closed pipe, and a
/// watchdog ends it, showing nothing, at [`HOOK_DEADLINE`](crate::cli::mcp::hook_run::HOOK_DEADLINE).
fn print_inbox(invocation: &Invocation<'_>) {
    let Some((raw, hook)) = hook_input() else {
        return;
    };
    let reply = InboxAnswer::builder()
        .ports(invocation.ports())
        .env(&|key| env::var(key).ok())
        .hook(hook)
        .build()
        .answer(&raw);
    if let Some(reply) = reply
        && print_reply(reply.text()).is_ok()
    {
        reply.shown();
    }
}

/// Serves muster to agents as an MCP server over stdio, blocking until the
/// connecting agent disconnects; with `print_config`, prints the paste-in
/// config snippet, which names no project, instead. Each call resolves its
/// project from the folder `--project` names, or else the current one, so a
/// folder registered later is found and one entry serves every project.
fn serve_mcp(invocation: &Invocation<'_>, print_config: bool, agent: Option<String>) {
    if print_config {
        emit_line(&invocation.ports().mcp_config(&this_binary()));
        return;
    }
    let launch = invocation.store().and_then(|store| {
        let cwd = invocation.cwd()?;
        let base = if invocation.names_project() {
            invocation.target(store.as_ref())?.root().as_ref().clone()
        } else {
            cwd.clone()
        };
        Ok(McpLaunch::builder()
            .cwd(cwd)
            .base(base)
            .agent(agent)
            .build())
    });
    let launch = match launch {
        Ok(launch) => launch,
        Err(error) => fail_command(false, &error),
    };
    if let Err(error) = invocation.ports().serve_mcp(launch) {
        fail_with(&error);
    }
}

/// Serves `muster view` on `port`, or a free one, until interrupted: prints
/// its address first, then how to stop it, and opens the browser unless
/// `no_open`, saying so when that failed. The page opens on the floor of
/// the project `--project` or `MUSTER_PROJECT` names, which must be
/// registered, else on the one holding the current folder. A Ctrl-C ends
/// it as interrupted; a terminate or hangup ends it by that signal, as
/// `attach` does, so its parent sees the signal.
fn view(invocation: &Invocation<'_>, port: Option<LocalPort>, no_open: bool) {
    let cwd = invocation
        .cwd()
        .unwrap_or_else(|error| fail_command(false, &error));
    let floor = view_floor(invocation).unwrap_or_else(|error| fail_command(false, &error));
    let launch = ViewLaunch::builder()
        .port(port)
        .open(!no_open)
        .cwd(cwd)
        .floor(floor)
        .build();
    match invocation.ports().serve_view(launch, &announce_view) {
        Ok(Some(signal)) => {
            let _ = signal.resend();
            exit(CliExit::ActionFailed.code());
        },
        Ok(None) => exit(CliExit::Interrupted.code()),
        Err(error) => fail_with(&error),
    }
}

/// The registered project `--project` or `MUSTER_PROJECT` names, resolved
/// by the rule every command follows, as `muster view` opens on it; none
/// when neither names one, as the page then opens on the project holding
/// the current folder itself. The state is only read, so a view never
/// creates a database.
///
/// # Errors
/// Returns [`CliError::UnknownProject`] when no registered project, or no
/// database at all, matches it, [`CliError::OlderState`] while an older
/// muster's database waits for its migration, or the [`CliError`] of a
/// state that cannot be read.
fn view_floor(invocation: &Invocation<'_>) -> Result<Option<ProjectName>, CliError> {
    let Some(named) = invocation.project_named() else {
        return Ok(None);
    };
    let store = match invocation.ports().existing_state()? {
        OpenedState::Current(store) => store,
        OpenedState::Absent => return Err(CliError::UnknownProject(named)),
        OpenedState::Older => return Err(CliError::OlderState(named)),
    };
    Ok(Some(invocation.project(store.as_ref())?.name().clone()))
}

/// Prints the view's address and how to stop it, and warns on stderr why
/// the browser did not open when it did not.
fn announce_view(started: &ViewStarted) {
    emit_line(started.url());
    emit_line(VIEW_STOP_HINT);
    if let Some(note) = started.browser_note() {
        print_note(&note);
    }
}

/// Runs every doctor probe, prints each line or, with `json`, every probe as
/// JSON, and exits non-zero if any failed.
fn doctor(invocation: &Invocation<'_>, json: bool) {
    let opened = invocation.ports().open_state();
    let mut probes = vec![database_probe(&opened)];
    if let Ok(store) = &opened {
        let store = store.as_ref();
        probes.push(projects_probe(store));
        probes.push(processes_probe(store, store));
        probes.push(project_probe(&invocation.target(store)));
    }
    let config_dir =
        ProjectDirs::from("", "", APP_NAME).map(|dirs| dirs.config_dir().to_path_buf());
    probes.push(legacy_probe(
        state_dir().ok().as_deref(),
        config_dir.as_deref(),
    ));
    probes.push(socket_probe(&ServiceClient::socket_dirs()));
    let shell = env::var(SHELL_ENV).ok();
    let home = BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .unwrap_or_default();
    // The XDG root the shells actually read: the override when absolute,
    // else the conventional ~/.config.
    let xdg_config = env::var_os(XDG_CONFIG_HOME_ENV)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(XDG_CONFIG_HOME_DEFAULT));
    probes.push(completions_probe(shell.as_deref(), &home, &xdg_config));
    probes.push(shell_hook_probe(
        env::var(MUSTER_SHELL_ENV).ok().as_deref(),
        &ancestors_up_to(HOOK_SEARCH_DEPTH),
        shell.as_deref(),
    ));
    let detach = opened
        .as_ref()
        .ok()
        .and_then(|store| store.load().ok())
        .map(|settings| settings.detach_key().clone());
    probes.push(workspace_probe(
        invocation.ports().terminal_workspace().as_deref(),
        detach.as_ref(),
    ));
    let view = DoctorView::builder()
        .checks(&probes)
        .failed(any_failed(&probes))
        .build();
    finish_result(json, view.failed(), &view, |view| {
        written(Presenter::detect(false).show(&doctor_report(view.checks())));
    });
}

/// Prints the prompt hook for `shell`, running this binary.
fn print_hook(ports: &dyn CliPorts, shell: HookShell) {
    match shell_init(ports, shell, &this_binary()) {
        Ok(script) => emit_bytes(script.as_bytes()),
        Err(error) => fail_command(false, &error),
    }
}

/// Prints the shell-specific registration hook lines for completions.
fn completions(shell: CompletionShell) {
    let [hint, line] = registration(shell);
    show(&Report::new(CommandName::Completions.invocation(), vec![
        Row::unlabeled(RowKind::Dim, hint),
        Row::unlabeled(RowKind::Plain, line),
    ]));
}
