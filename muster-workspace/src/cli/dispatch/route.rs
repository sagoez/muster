//! Every command, routed from its parsed arguments onto the ports the
//! composition root wired.

use muster_client::ClientError;
use muster_domain::{
    coordination::Author,
    occupancy::{LoadId, ReportStamp},
};
use muster_protocol::service::ProcessAction;

use super::dispatcher::Dispatcher;
use crate::cli::{
    command_line::{
        CommandName, args::Args, cli_ports::CliPorts, command::Command, invocation::Invocation,
    },
    coordination::{
        kv::Values, ledger::LedgerRun, lock::Locks, message::MessageRun, note::Notes, todo::Todos,
        wakes::WakesRun, worktrees::WorktreesRun, worktrees_mode::WorktreesMode,
    },
    hook::shell_report::ShellReport,
    status::PsShape,
    tracker::tracker_run::TrackerRun,
    transfer::{export::ExportRun, import::ImportFlags},
};

impl Dispatcher<'_> {
    /// Runs the command `args` names on `ports`, printing its result and exiting
    /// with the code its outcome documents.
    pub fn run(args: Args, ports: &dyn CliPorts) {
        let invocation = Invocation::new(args.project().clone(), ports);
        Dispatcher {
            invocation: &invocation,
        }
        .route(args.into_command());
    }

    /// Runs `command`, or bare `muster` when there is none.
    fn route(&self, command: Option<Command>) {
        match command {
            Some(Command::Ps {
                all,
                commands,
                wide,
                json,
            }) => self.ps(
                PsShape::builder()
                    .all(all)
                    .commands(commands)
                    .wide(wide)
                    .build(),
                json,
            ),
            Some(Command::Up { json }) => self.up(json),
            Some(Command::Down { json }) => self.down(json),
            Some(Command::Start(args)) => self.start(args, ProcessAction::Start),
            Some(Command::Stop(target)) => self.control(&target, ProcessAction::Stop),
            Some(Command::Restart(args)) => self.start(args, ProcessAction::Restart),
            Some(Command::Wait(args)) => self.wait(args),
            Some(Command::Pause(target)) => self.control(&target, ProcessAction::Pause),
            Some(Command::Resume(target)) => self.control(&target, ProcessAction::Resume),
            Some(Command::Kill(target)) => self.control(&target, ProcessAction::Kill),
            Some(Command::Logs {
                name, filter, json, ..
            }) if !filter.is_empty() => self.filtered_logs(name, &filter, json),
            Some(Command::Logs {
                name,
                follow,
                screen,
                json,
                ..
            }) => self.logs(name, follow, screen, json),
            Some(Command::Attach {
                name,
                read_only,
                json,
            }) => self.attach(name.as_ref(), read_only, json),
            Some(Command::Open(args)) => self.open(&args),
            Some(Command::Notices { json }) => self.notices(json),
            Some(Command::Service { command }) => self.service(command),
            Some(Command::Add(args)) => self.add_process(args),
            Some(Command::Set(args)) => self.change(args),
            Some(Command::Rm { names, json }) => self.rm(&names, json),
            Some(Command::Config { command, json }) => self.config(command, json),
            Some(Command::Export {
                file,
                force,
                with_env,
                json,
            }) => Self::print_export(
                json,
                ExportRun::builder()
                    .invocation(self.invocation)
                    .file(file.as_deref())
                    .force(force)
                    .with_env(with_env)
                    .build()
                    .run(),
            ),
            Some(Command::Import {
                file,
                merge,
                replace,
                dry_run,
                json,
            }) => self.import(
                file.as_deref(),
                ImportFlags::builder()
                    .merge(merge)
                    .replace(replace)
                    .build()
                    .into(),
                dry_run,
                json,
            ),
            Some(Command::Init { yes, json }) => self.init(yes, json),
            Some(Command::Run(args)) => self.run_command(&args),
            Some(Command::View { port, no_open }) => self.view(port, no_open),
            Some(Command::Projects { command, json }) => self.projects(command, json),
            Some(Command::Note {
                command,
                limit,
                cursor,
                json,
            }) => self.with_root(json, CommandName::Note, |store, root| {
                Notes::builder()
                    .store(store)
                    .project(root)
                    .author(&Author::human())
                    .build()
                    .run(command, limit, cursor.as_deref())
            }),
            Some(Command::Todo {
                command,
                limit,
                cursor,
                json,
            }) => Self::print_answer(
                json,
                CommandName::Todo,
                self.invocation.store().and_then(|store| {
                    let project = self.invocation.project(store.as_ref())?;
                    let waker = self.invocation.ports().mail_waker(store.clone());
                    Todos::builder()
                        .store(store.as_ref())
                        .project(project.root())
                        .author(&Author::human())
                        .trackers(store.as_ref())
                        .mailbox(store.as_ref())
                        .flags(self.invocation.ports().mail_flags().as_ref())
                        .waker(waker.as_ref())
                        .build()
                        .run(command, limit, cursor.as_deref())
                }),
            ),
            Some(Command::Kv {
                command,
                limit,
                cursor,
                json,
            }) => self.with_root(json, CommandName::Kv, |store, root| {
                Values::builder()
                    .store(store)
                    .project(root)
                    .author(&Author::human())
                    .build()
                    .run(command, limit, cursor.as_deref())
            }),
            Some(Command::Lock { command, json }) => {
                self.with_root(json, CommandName::Lock, |store, root| {
                    Locks::builder()
                        .store(store)
                        .project(root)
                        .build()
                        .run(command)
                })
            },
            Some(Command::Message {
                command,
                to,
                limit,
                cursor,
                json,
            }) => Self::print_answer(
                json,
                CommandName::Message,
                self.invocation.store().and_then(|store| {
                    let waker = self.invocation.ports().mail_waker(store.clone());
                    let images = self
                        .invocation
                        .ports()
                        .mail_images()
                        .map_err(ClientError::from)?;
                    MessageRun::builder()
                        .command(command)
                        .to(to.as_deref())
                        .limit(limit)
                        .cursor(cursor.as_deref())
                        .state(store.as_ref())
                        .flags(self.invocation.ports().mail_flags().as_ref())
                        .images(images.as_ref())
                        .waker(waker.as_ref())
                        .project_named(self.invocation.project_flag().is_some())
                        .target(self.invocation.target(store.as_ref()))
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
            }) => self.with_root(json, CommandName::Ledger, |store, root| {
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
            Some(Command::Tracker { command, json }) => {
                self.with_root(json, CommandName::Tracker, |store, root| {
                    TrackerRun::builder()
                        .store(store)
                        .project(root)
                        .build()
                        .run(command)
                })
            },
            Some(Command::Wakes { limit, json }) => Self::print_answer(
                json,
                CommandName::Wakes,
                self.invocation.store().and_then(|store| {
                    WakesRun::new(store.as_ref(), limit, self.invocation.project_flag()).run()
                }),
            ),
            Some(Command::Worktrees { remove, json }) => {
                let mode = if remove {
                    WorktreesMode::RemoveSafe
                } else {
                    WorktreesMode::List
                };
                self.with_root(json, CommandName::Worktrees, |_, root| {
                    WorktreesRun::new(self.invocation.ports().worktrees().as_ref(), root, mode)
                        .run()
                })
            },
            Some(Command::Coordination { command, json }) => self.coordinate(command, json),
            Some(Command::Mcp {
                command: Some(command),
                ..
            }) => self.mcp(command),
            Some(Command::Mcp {
                command: None,
                print_config,
                agent,
            }) => self.serve_mcp(print_config, agent),
            Some(Command::Doctor { json }) => self.doctor(json),
            Some(Command::Completions { shell }) => Self::completions(shell),
            Some(Command::ShellInit { shell }) => Self::print_hook(self.invocation.ports(), shell),
            Some(Command::ShellReport {
                pid,
                load,
                load_pid,
                seq,
                arrived,
            }) => {
                // A skipped report is retried at the next prompt; the hook shows
                // nothing either way.
                if let Ok(cwd) = self.invocation.cwd() {
                    let load = LoadId::builder().started(load).pid(load_pid).build();
                    let stamp = ReportStamp::builder().load(load).seq(seq).build();
                    let _ = ShellReport::builder()
                        .pid(pid)
                        .stamp(stamp)
                        .arrived(arrived)
                        .cwd(&cwd)
                        .build()
                        .send(self.invocation.ports());
                }
            },
            Some(Command::Holder { spec }) => {
                Self::internal(self.invocation.ports().run_holder(&spec))
            },
            Some(Command::RunService) => Self::internal(self.invocation.ports().run_service()),
            None => self.bare(),
        }
    }
}
