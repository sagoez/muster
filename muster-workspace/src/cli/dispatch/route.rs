//! Every command, routed from its parsed arguments onto the ports the
//! composition root wired.

use muster_client::ClientError;
use muster_domain::{
    coordination::Author,
    occupancy::{LoadId, ReportStamp},
};
use muster_protocol::service::ProcessAction;

use super::{
    agent::{mcp, serve_mcp},
    control::{control, down, start, up, wait},
    ending::{internal, print_answer, with_root},
    logs::{filtered_logs, logs},
    projects::projects,
    session::{attach, open, run_command},
    settings::{completions, config, doctor, print_hook, service},
    stack::{add_process, change, init, rm},
    status::{bare, notices, ps},
    transfer::{coordinate, import, print_export},
    view::view,
};
use crate::cli::{
    command_line::{
        CommandName, args::Args, cli_ports::CliPorts, command::Command, invocation::Invocation,
    },
    coordination::{
        kv::kv, ledger::LedgerRun, lock::lock, message::MessageRun, note::note, todo::todo,
        wakes::WakesRun, worktrees::WorktreesRun, worktrees_mode::WorktreesMode,
    },
    hook::shell_report::shell_report,
    status::ps_shape::PsShape,
    transfer::{export::export, import::import_mode},
};

/// Runs the command `args` names on `ports`, printing its result and exiting
/// with the code its outcome documents.
pub fn run(args: Args, ports: &dyn CliPorts) {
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
        Some(Command::Up { json }) => up(invocation, json),
        Some(Command::Down { json }) => down(invocation, json),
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
        Some(Command::Add(args)) => add_process(invocation, args),
        Some(Command::Set(args)) => change(invocation, args),
        Some(Command::Rm { names, json }) => rm(invocation, &names, json),
        Some(Command::Config { command, json }) => config(invocation, command, json),
        Some(Command::Export {
            file,
            force,
            with_env,
            json,
        }) => print_export(json, export(invocation, file.as_deref(), force, with_env)),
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
                let images = invocation
                    .ports()
                    .mail_images()
                    .map_err(ClientError::from)?;
                MessageRun::builder()
                    .command(command)
                    .to(to.as_deref())
                    .limit(limit)
                    .cursor(cursor.as_deref())
                    .state(store.as_ref())
                    .flags(invocation.ports().mail_flags().as_ref())
                    .images(images.as_ref())
                    .waker(waker.as_ref())
                    .project_named(invocation.project_flag().is_some())
                    .target(invocation.target(store.as_ref()))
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
            invocation.store().and_then(|store| {
                WakesRun::new(store.as_ref(), limit, invocation.project_flag()).run()
            }),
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
            command: Some(command),
            ..
        }) => mcp(invocation, command),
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
