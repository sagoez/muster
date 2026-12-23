//! The commands that show a running process: `attach`, `open` and `run`.

use std::process::exit;

use muster_client::{Action, ClientError, this_binary};
use muster_domain::{
    project::Project,
    value::{DetachKey, ProcessName, ProcessRef},
};
use muster_os::path::home_dir;

use super::dispatcher::Dispatcher;
use crate::cli::{
    command_line::{CommandName, cli_exit::CliExit},
    control::process_choice::ProcessChoice,
    failure::error::CliError,
    pane::{open::PaneOpening, open_args::OpenArgs, opened_line::OpenedLine},
    present::{answer_form::AnswerForm, or_end::OrEnd, presenter::Presenter},
    session::{
        attachment::Attachment,
        host::host_terminal::HostTerminal,
        pump::{announce::Announce, attach_end::AttachEnd},
    },
    stack::{run::RunPlan, run_args::RunArgs},
    status::{ActionRows, Title},
};

impl Dispatcher<'_> {
    /// The key that detaches `muster attach`, from the settings.
    ///
    /// # Errors
    /// Returns a [`CliError`] when the settings cannot be read.
    fn detach_key(&self) -> Result<DetachKey, CliError> {
        Ok(self.invocation.store()?.load()?.detach_key().clone())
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
    pub(super) fn attach(&self, name: Option<&ProcessRef>, read_only: bool, json: bool) {
        let presenter = Presenter::detect(json);
        let prepared = HostTerminal::stdio().and_then(|terminal| {
            if name.is_none() {
                presenter.can_choose_process()?;
            }
            let store = self.invocation.store()?;
            let project = self.invocation.project(store.as_ref())?;
            Ok((terminal, project, self.detach_key()?))
        });
        let (terminal, project, detach) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => AnswerForm::of(json).fail(&error),
        };
        presenter
            .open(Title::of_command(CommandName::Attach, project.name()))
            .or_end();
        let result = self.invocation.connect().and_then(|client| {
            let name = ProcessChoice::builder()
                .project(&project)
                .name(name)
                .presenter(presenter)
                .build()
                .running(&client)?;
            Attachment::builder()
                .name(name.clone())
                .terminal(terminal)
                .read_only(read_only)
                .detach(detach)
                .announce(Self::announcer(presenter))
                .build()
                .run(client, &project)
                .map(|end| (name, end))
        });
        match result {
            Ok((name, end)) => Self::finish_attach(presenter, &project, &name, read_only, &end),
            Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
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
            CliExit::ActionFailed.set();
        }
        if let Some(line) = end.closing_line(project.root(), name, read_only) {
            presenter.conclude(&line).or_end();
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
    pub(super) fn open(&self, args: &OpenArgs) {
        let Some(workspace) = self.invocation.ports().terminal_workspace() else {
            self.attach(args.name().as_ref(), args.read_only(), args.json());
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
            let store = self.invocation.store()?;
            self.invocation.project(store.as_ref())
        });
        let project = match project {
            Ok(project) => project,
            Err(error) => AnswerForm::of(json).fail(&error),
        };
        presenter
            .open(Title::of_command(CommandName::Open, project.name()))
            .or_end();
        let result = self.invocation.connect().and_then(|client| {
            PaneOpening::builder()
                .project(&project)
                .args(args)
                .binary(&this_binary())
                .presenter(presenter)
                .build()
                .beside(&client, workspace.as_ref())
        });
        match result {
            Ok(view) => AnswerForm::of(json).print(&view, |view| {
                presenter.conclude(&OpenedLine(view).to_string()).or_end();
            }),
            Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
        }
    }

    /// Adds a command to a project, starts it under the service and attaches
    /// this terminal to it. Without a terminal, with `--json`, or when the start
    /// failed or the command already ended, it reports the start like `start`
    /// instead. Its arguments, project and the detach key are checked first and
    /// the service reached next, so neither a bad command line nor a service
    /// that cannot start leaves anything added.
    pub(super) fn run_command(&self, args: &RunArgs) {
        let json = args.json();
        let presenter = Presenter::detect(json);
        let prepared = self.invocation.store().and_then(|store| {
            let plan = RunPlan::prepare(self.invocation, store.as_ref(), args)?;
            let attach = match (json, HostTerminal::stdio()) {
                (false, Ok(terminal)) => Some((terminal, self.detach_key()?)),
                (true, _) | (false, Err(_)) => None,
            };
            Ok((store, plan, attach))
        });
        let (store, plan, attach) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => AnswerForm::of(json).fail(&error),
        };
        if let Some(name) = plan.project_name() {
            presenter
                .open(Title::of_action(Action::Run, &name))
                .or_end();
        }
        let name = plan.draft().name().clone();
        let mut spinners = presenter.spinners();
        let started = self.invocation.connect().and_then(|client| {
            plan.carry_out(
                &self.invocation.editor(store.as_ref()),
                &client,
                &mut spinners,
            )
            .map(|(project, report)| (client, project, report))
        });
        drop(spinners);
        let (client, project, report) = match started {
            Ok(started) => started,
            Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
        };
        let reasons = if json {
            Vec::new()
        } else {
            Self::crashed_runs_reasons(&client, &project, &report, presenter.reason_fit())
        };
        let named = self.project_to_name(&project);
        let Some((terminal, detach)) = attach.filter(|_| !report.failed()) else {
            return Self::finish_action(presenter, json, named, Ok((report, reasons)));
        };
        let rows = ActionRows::builder()
            .done(&report)
            .reasons(&reasons)
            .project(named)
            .home(home_dir().as_deref())
            .build()
            .report();
        presenter.body(&rows).or_end();
        match Attachment::builder()
            .name(name.clone())
            .terminal(terminal)
            .read_only(false)
            .detach(detach)
            .announce(Self::announcer(presenter))
            .build()
            .run(client, &project)
        {
            Ok(end) => Self::finish_attach(presenter, &project, &name, false, &end),
            Err(CliError::Client(ClientError::NotRunning(_))) => presenter.close(&rows).or_end(),
            Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
        }
    }
}
