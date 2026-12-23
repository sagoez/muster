//! The commands that change what runs and wait for it.

use muster_client::{
    Action, ActionReport, ExitView, Outcome, ProcessOutcome, ServiceClient, SettleWatch, WaitView,
};
use muster_domain::{process::ProcessState, project::Project, value::PositiveDuration};
use muster_os::path::home_dir;
use muster_protocol::service::{ProcessAction, WaitOutcome, WaitSpec, WaitStatus};

use super::dispatcher::Dispatcher;
use crate::cli::{
    control::{
        process_args::ProcessArgs,
        process_choice::ProcessChoice,
        start_args::StartArgs,
        wait::{WaitRows, Waiting},
        wait_args::WaitArgs,
    },
    failure::error::CliError,
    present::{answer_form::AnswerForm, next_step::NextSteps, or_end::OrEnd, presenter::Presenter},
    status::{ActionRows, FailureReason, LineFit, ReasonReader, Title},
};

/// What an action came to, with why each failed process failed.
type Acted = (ActionReport, Vec<FailureReason>);

impl Dispatcher<'_> {
    /// Prints `result` of an action, with why each failed process failed, into
    /// the frame `presenter` opened, its next step naming `project` when given,
    /// and exits with a failure when a process did not end up as asked; that
    /// code is set first, so an output that cannot be written keeps it.
    pub(super) fn finish_action(
        presenter: Presenter,
        json: bool,
        project: Option<&Project>,
        result: Result<Acted, CliError>,
    ) {
        match result {
            Ok((report, reasons)) => {
                AnswerForm::of(json).finish(report.failed(), &report, |report| {
                    presenter
                        .finish(
                            &ActionRows::builder()
                                .done(report)
                                .reasons(&reasons)
                                .project(project)
                                .home(home_dir().as_deref())
                                .build()
                                .report(),
                        )
                        .or_end();
                });
            },
            Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
        }
    }

    /// Runs `run` for `action` on the invocation's project through the service
    /// and prints its report through `presenter`: in a frame titled for the
    /// action and the project, with a spinner while its processes settle, at a
    /// terminal.
    fn act(
        &self,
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
        let project = self.project_or_fail(json);
        presenter
            .open(Title::of_action(action, project.name()))
            .or_end();
        let mut spinners = presenter.spinners();
        let result = self.invocation.connect().and_then(|client| {
            let report = run(presenter, &client, &project, &mut spinners)?;
            let reasons = if json {
                Vec::new()
            } else {
                Self::crashed_runs_reasons(&client, &project, &report, presenter.reason_fit())
            };
            Ok((report, reasons))
        });
        drop(spinners);
        Self::finish_action(presenter, json, self.project_to_name(&project), result);
    }

    /// Why each process whose run `report` found failed did, cut to `fit`:
    /// read only while the process still stands on that failed run, failed or
    /// waiting to restart with the same last exit, so a run its policy has
    /// since started never lends it a reason.
    pub(super) fn crashed_runs_reasons(
        client: &ServiceClient,
        project: &Project,
        report: &ActionReport,
        fit: LineFit,
    ) -> Vec<FailureReason> {
        let crashed: Vec<&ProcessOutcome> = report
            .processes()
            .iter()
            .filter(|process| process.outcome() == Outcome::Crashed)
            .collect();
        if crashed.is_empty() {
            return Vec::new();
        }
        let Ok(status) = client.for_project(project).status() else {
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
        ReasonReader::builder()
            .client(client)
            .project(project)
            .fit(fit)
            .build()
            .reasons(failed)
    }

    /// Applies a lifecycle `action` to the process `target` names, or to the one
    /// chosen at a terminal when it names none.
    pub(super) fn control(&self, target: &ProcessArgs, action: ProcessAction) {
        let (name, json) = (target.name().clone(), target.json());
        let presenter = Self::asking_first(
            Presenter::detect(json),
            json,
            name.is_none(),
            Presenter::can_choose_process,
        );
        self.act(
            presenter,
            json,
            action.into(),
            |presenter, client, project, watch| {
                let choice = ProcessChoice::builder()
                    .project(project)
                    .name(name.as_ref())
                    .presenter(presenter)
                    .build();
                client
                    .for_project(project)
                    .control(|status| choice.among(status), action, watch)
            },
        );
    }

    /// Starts or restarts the process `args` names, then, with `--wait`, waits
    /// for its new run to be ready.
    pub(super) fn start(&self, args: StartArgs, action: ProcessAction) {
        let timeout = *args.timeout();
        if !args.wait() {
            return self.control(args.target(), action);
        }
        let target = args.target();
        let (name, json) = (target.name().clone(), target.json());
        let presenter = Self::asking_first(
            Presenter::detect(json),
            json,
            name.is_none(),
            Presenter::can_choose_process,
        );
        let project = self.project_or_fail(json);
        let result = self.invocation.connect().and_then(|client| {
            let name = ProcessChoice::builder()
                .project(&project)
                .name(name.as_ref())
                .presenter(presenter)
                .build()
                .listed_by(&client)?;
            Ok(Waiting::builder()
                .limit(timeout.map(PositiveDuration::into_inner))
                .build()
                .through(
                    |spec| {
                        client
                            .for_project(&project)
                            .control_waiting(&name, action, spec)
                    },
                    |spec| client.for_project(&project).wait(&name, spec),
                )?)
        });
        Self::finish_wait(json, self.project_to_name(&project), result);
    }

    /// Waits for what `args` names on its process, chosen at a terminal when it
    /// names none.
    pub(super) fn wait(&self, args: WaitArgs) {
        let json = args.json();
        let presenter = Self::asking_first(
            Presenter::detect(json),
            json,
            args.name().is_none(),
            Presenter::can_choose_process,
        );
        let until = args
            .condition()
            .unwrap_or_else(|error| AnswerForm::of(json).fail(&error));
        let project = self.project_or_fail(json);
        let result = self.invocation.connect().and_then(|client| {
            let name = ProcessChoice::builder()
                .project(&project)
                .name(args.name().as_ref())
                .presenter(presenter)
                .build()
                .listed_by(&client)?;
            let send = |spec: &WaitSpec| client.for_project(&project).wait(&name, spec);
            Ok(Waiting::builder()
                .until(until)
                .since(*args.since())
                .limit(args.timeout().map(PositiveDuration::into_inner))
                .build()
                .through(send, send)?)
        });
        Self::finish_wait(json, self.project_to_name(&project), result);
    }

    /// Prints how a wait ended, its next step naming `project` when given, and
    /// exits with a failure unless it matched; that code is set first, so an
    /// output that cannot be written keeps it.
    fn finish_wait(json: bool, project: Option<&Project>, result: Result<WaitOutcome, CliError>) {
        match result {
            Ok(outcome) => {
                let failed = outcome.status() != WaitStatus::Matched;
                AnswerForm::of(json).finish(failed, &WaitView::from(&outcome), |_| {
                    let rows = WaitRows::builder()
                        .outcome(&outcome)
                        .steps(NextSteps::new(project, home_dir().as_deref()))
                        .fit(Presenter::Plain.reason_fit())
                        .build()
                        .report();
                    Presenter::Plain.body(&rows).or_end();
                });
            },
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }

    /// Starts the project's autostart processes, saying when it has none.
    pub(super) fn up(&self, json: bool) {
        self.act(
            Presenter::detect(json),
            json,
            Action::Up,
            |_, client, project, watch| {
                let none_autostart = !self
                    .invocation
                    .store()?
                    .stack(project.root())?
                    .is_some_and(|stack| stack.autostarts_any());
                Ok(client
                    .for_project(project)
                    .up(watch)?
                    .with_none_autostart(none_autostart))
            },
        );
    }

    /// Stops every process of the project.
    pub(super) fn down(&self, json: bool) {
        self.act(
            Presenter::detect(json),
            json,
            Action::Down,
            |_, client, project, watch| Ok(client.for_project(project).down(watch)?),
        );
    }
}
