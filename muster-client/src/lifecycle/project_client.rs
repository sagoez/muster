//! One project's processes, as both drivers act on them over the service:
//! `up`, `down`, the per-process lifecycle actions, removal, logs and
//! notices. Each one that acts waits for the processes it touched to settle,
//! then reports what became of them along with the notices supervision raised
//! about them meanwhile.

use std::{
    collections::HashSet,
    path::PathBuf,
    thread,
    time::{Duration, Instant, SystemTime},
};

use muster_domain::{port::StackEditLog, project::Project, value::ProcessName};
use muster_protocol::{
    holder::{LogQuery, ProcessLog},
    service::{
        BatchOutcome, EventKind, EventPage, EventSeq, LaunchEnvironment, Located, Notice,
        ProcessAction, ProcessStatus, ProjectStatus, ServiceRequest, ServiceResponse, WaitOutcome,
        WaitSpec,
    },
};

use crate::{
    connect::service_client::ServiceClient,
    failure::client_error::ClientError,
    lifecycle::{
        action::Action, action_report::ActionReport, outcome::Outcome,
        process_outcome::ProcessOutcome,
    },
    logs::{log_read::LogRead, log_slice_view::LogSliceView},
    notices::{notice_log::NoticeLog, notice_view::NoticeView},
    status::{
        port_block_view::PortBlockView, process_view::ProcessView,
        project_identity_view::ProjectIdentityView,
    },
    wait::{
        settle_watch::SettleWatch,
        settling::{Settling, UNBOUNDED},
        wait_end::WaitEnd,
    },
};

/// Pause between `ps` polls while waiting for processes to settle.
const SETTLE_POLL: Duration = Duration::from_millis(50);
/// How an answer to `ps` of one project that listed none is reported.
const EMPTY_STATUS: &str = "a status listing no project";

/// One project's processes, reached through the service.
#[derive(Clone, Copy)]
pub struct ProjectClient<'a> {
    /// The service asked.
    client: &'a ServiceClient,
    /// The project every request is about.
    project: &'a Project,
}

impl<'a> ProjectClient<'a> {
    /// The processes of `project`, reached through `client`.
    pub(crate) fn new(client: &'a ServiceClient, project: &'a Project) -> Self {
        Self { client, project }
    }

    /// The current status of the project.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or the
    /// project does not load.
    pub fn status(&self) -> Result<ProjectStatus, ClientError> {
        match self.client.send(&ServiceRequest::Ps {
            project: Some(self.project.root().clone()),
        })? {
            ServiceResponse::Status(answer) => answer
                .into_projects()
                .into_iter()
                .next()
                .ok_or(ClientError::UnexpectedAnswer(EMPTY_STATUS)),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Ok
            | ServiceResponse::Batch(_)
            | ServiceResponse::Log(_)
            | ServiceResponse::Located(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Notices(_)
            | ServiceResponse::Waited(_)
            | ServiceResponse::Events(_)
            | ServiceResponse::Error(_)) => Err(ClientError::unexpected(other, self.project, None)),
        }
    }

    /// Starts the project's `autostart` processes that are not running and
    /// reports each one the service started, once it settled, and each one it
    /// left stopped, with why. `watch` hears what is still starting meanwhile.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn up(&self, watch: &mut dyn SettleWatch) -> Result<ActionReport, ClientError> {
        self.up_within(UNBOUNDED, watch)
    }

    /// Like [`Self::up`], but waits at most `bound` for the processes to settle and
    /// otherwise reports them as still starting.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn up_within(
        &self,
        bound: Duration,
        watch: &mut dyn SettleWatch,
    ) -> Result<ActionReport, ClientError> {
        self.up_sending(bound, None, watch)
            .map(|(report, _)| report)
    }

    /// Like [`Self::up_within`], and waits, as `wait` asks, on each process it
    /// starts, in the same request; the waits come back in start order.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn up_waiting(
        &self,
        bound: Duration,
        wait: &WaitSpec,
        watch: &mut dyn SettleWatch,
    ) -> Result<(ActionReport, Vec<WaitOutcome>), ClientError> {
        self.up_sending(bound, Some(wait), watch)
    }

    /// Sends `Up`, with `wait` when given, then reports what settled within
    /// `bound` and how each wait ended.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    fn up_sending(
        &self,
        bound: Duration,
        wait: Option<&WaitSpec>,
        watch: &mut dyn SettleWatch,
    ) -> Result<(ActionReport, Vec<WaitOutcome>), ClientError> {
        let before = self.status()?;
        watch.ready_to_send()?;
        let sent = SystemTime::now();
        let request = ServiceRequest::Up {
            project: self.project.root().clone(),
            environment: LaunchEnvironment::current(),
            wait: wait.cloned(),
        };
        let response = match wait {
            Some(wait) => self.client.send_waiting(&request, *wait.timeout())?,
            None => self.client.send(&request)?,
        };
        let batch = self.batch(response)?;
        let settling = Settling::builder()
            .action(Action::Up)
            .before(&before)
            .names(batch.acted())
            .sent(sent)
            .bound(bound)
            .build();
        let report = self.settle(settling, watch)?;
        let report = report.with_found_already(&batch, &before);
        let report = self.with_refusals(report, &batch)?;
        Ok((report, batch.waits().clone()))
    }

    /// Stops every process of the project and reports each one the service
    /// stopped once it has gone. `watch` hears what is still stopping.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn down(&self, watch: &mut dyn SettleWatch) -> Result<ActionReport, ClientError> {
        let before = self.status()?;
        watch.ready_to_send()?;
        let sent = SystemTime::now();
        let batch = self.batch(self.client.send(&ServiceRequest::Down {
            project: self.project.root().clone(),
        })?)?;
        let settling = Settling::builder()
            .action(Action::Down)
            .before(&before)
            .names(batch.acted())
            .sent(sent)
            .build();
        let report = self.settle(settling, watch)?;
        self.with_refusals(report, &batch)
    }

    /// Applies `action` to the process of the project that `pick` picks from its
    /// current listing, and reports what became of it once it settled, telling
    /// `watch` while it waits.
    ///
    /// # Errors
    /// Returns the error of `pick` when it finds no process, or a
    /// [`ClientError`] when the service cannot be reached or refuses.
    pub fn control<E: From<ClientError>>(
        &self,
        pick: impl FnOnce(&ProjectStatus) -> Result<ProcessName, E>,
        action: ProcessAction,
        watch: &mut dyn SettleWatch,
    ) -> Result<ActionReport, E> {
        self.control_within(pick, action, UNBOUNDED, watch)
    }

    /// Like [`Self::control`], but waits at most `bound` for the process to settle and
    /// otherwise reports it as still starting or stopping. A stop or kill of a
    /// process that is not running is not sent, so a crashed process stays
    /// crashed and is reported as not running.
    ///
    /// # Errors
    /// Returns the error of `pick` when it finds no process, or a
    /// [`ClientError`] when the service cannot be reached or refuses.
    pub fn control_within<E: From<ClientError>>(
        &self,
        pick: impl FnOnce(&ProjectStatus) -> Result<ProcessName, E>,
        action: ProcessAction,
        bound: Duration,
        watch: &mut dyn SettleWatch,
    ) -> Result<ActionReport, E> {
        let before = self.status()?;
        let name = pick(&before)?;
        watch.ready_to_send()?;
        let sent = SystemTime::now();
        let idle = before
            .process(&name)
            .is_some_and(|process| !process.state().may_be_running());
        if !(Action::from(action).halts() && idle) {
            self.send_control(&name, action)?;
        }
        let names = [name];
        let settling = Settling::builder()
            .action(action.into())
            .before(&before)
            .names(&names)
            .sent(sent)
            .bound(bound)
            .build();
        Ok(self.settle(settling, watch)?)
    }

    /// Starts `name`, which `muster run` has just added to the project, and
    /// reports it like `start`, telling `watch` while it waits.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn start_added(
        &self,
        name: ProcessName,
        watch: &mut dyn SettleWatch,
    ) -> Result<ActionReport, ClientError> {
        let before = self.status()?;
        let sent = SystemTime::now();
        self.send_control(&name, ProcessAction::Start)?;
        let names = [name];
        let settling = Settling::builder()
            .action(Action::Run)
            .before(&before)
            .names(&names)
            .sent(sent)
            .build();
        self.settle(settling, watch)
    }

    /// Sends `action` for the process `name` of the project, with the caller's
    /// environment for a launch.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    fn send_control(&self, name: &ProcessName, action: ProcessAction) -> Result<(), ClientError> {
        self.expect_ok(
            self.client.send(&ServiceRequest::Control {
                project: self.project.root().clone(),
                name: name.clone(),
                action,
                environment: LaunchEnvironment::current(),
                wait: None,
            })?,
            Some(name),
        )
    }

    /// Applies `action` to the process `name` of the project and waits, as `wait`
    /// asks, on the run the action leaves; a start or restart only counts its
    /// new run.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn control_waiting(
        &self,
        name: &ProcessName,
        action: ProcessAction,
        wait: &WaitSpec,
    ) -> Result<WaitOutcome, ClientError> {
        let request = ServiceRequest::Control {
            project: self.project.root().clone(),
            name: name.clone(),
            action,
            environment: LaunchEnvironment::current(),
            wait: Some(wait.clone()),
        };
        self.waited(self.client.send_waiting(&request, *wait.timeout())?, name)
    }

    /// Waits, as `wait` asks, for the process `name` of the project.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn wait(&self, name: &ProcessName, wait: &WaitSpec) -> Result<WaitOutcome, ClientError> {
        let request = ServiceRequest::Wait {
            project: self.project.root().clone(),
            name: name.clone(),
            wait: wait.clone(),
        };
        self.waited(self.client.send_waiting(&request, *wait.timeout())?, name)
    }

    /// The lifecycle events of the project after `since` (the newest few without
    /// it), of `kinds` (every kind when empty), waiting at most `wait` for one
    /// when there are none yet.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn events(
        &self,
        since: Option<EventSeq>,
        kinds: &[EventKind],
        wait: Duration,
    ) -> Result<EventPage, ClientError> {
        let request = ServiceRequest::Events {
            project: Some(self.project.root().clone()),
            since,
            kinds: kinds.to_vec(),
            wait,
        };
        match self.client.send_waiting(&request, wait)? {
            ServiceResponse::Events(page) => Ok(page),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Ok
            | ServiceResponse::Batch(_)
            | ServiceResponse::Log(_)
            | ServiceResponse::Status(_)
            | ServiceResponse::Located(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Notices(_)
            | ServiceResponse::Waited(_)
            | ServiceResponse::Error(_)) => Err(ClientError::unexpected(other, self.project, None)),
        }
    }

    /// How the wait on the process `name` of the project ended, from `response`.
    ///
    /// # Errors
    /// Returns the [`ClientError`] for a refusal or an unexpected answer.
    fn waited(
        &self,
        response: ServiceResponse,
        name: &ProcessName,
    ) -> Result<WaitOutcome, ClientError> {
        match response {
            ServiceResponse::Waited(outcome) => Ok(outcome),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Ok
            | ServiceResponse::Batch(_)
            | ServiceResponse::Log(_)
            | ServiceResponse::Status(_)
            | ServiceResponse::Located(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Notices(_)
            | ServiceResponse::Events(_)
            | ServiceResponse::Error(_)) => {
                Err(ClientError::unexpected(other, self.project, Some(name)))
            },
        }
    }

    /// The recent notices of the project and of the service, with the agent edits
    /// `edits` keeps for the project, oldest first. An edit shows whether or not
    /// a service ran when it was made.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses,
    /// or the edit log cannot be read.
    pub fn notices(&self, edits: &dyn StackEditLog) -> Result<Vec<Notice>, ClientError> {
        NoticeLog::with_edits(self.service_notices()?, edits, self.project)
    }

    /// The recent notices the service raised about the project and itself, oldest
    /// first.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or refuses.
    pub fn service_notices(&self) -> Result<Vec<Notice>, ClientError> {
        match self.client.send(&ServiceRequest::Notices {
            project: self.project.root().clone(),
        })? {
            ServiceResponse::Notices(notices) => Ok(notices),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Ok
            | ServiceResponse::Batch(_)
            | ServiceResponse::Log(_)
            | ServiceResponse::Status(_)
            | ServiceResponse::Located(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Waited(_)
            | ServiceResponse::Events(_)
            | ServiceResponse::Error(_)) => Err(ClientError::unexpected(other, self.project, None)),
        }
    }

    /// The log of the process `pick` picks from the project's listing, the older
    /// generation first, whether or not it runs, or with `screen` its live
    /// terminal screen.
    ///
    /// # Errors
    /// Returns the error of `pick` when it finds no process, or a
    /// [`ClientError`] when the service cannot be reached or the log cannot be
    /// read.
    pub fn logs<E: From<ClientError>>(
        &self,
        pick: impl FnOnce(&ProjectStatus) -> Result<ProcessName, E>,
        screen: bool,
    ) -> Result<LogRead, E> {
        let name = pick(&self.status()?)?;
        let read = LogRead::builder().name(name.clone());
        if screen {
            return match self.client.send(&ServiceRequest::Screen {
                project: self.project.root().clone(),
                name: name.clone(),
            })? {
                ServiceResponse::Screen(screen) => {
                    Ok(read.log(None).end(None).bytes(screen.into_bytes()).build())
                },
                other @ (ServiceResponse::Hello { .. }
                | ServiceResponse::Ok
                | ServiceResponse::Batch(_)
                | ServiceResponse::Log(_)
                | ServiceResponse::Status(_)
                | ServiceResponse::ShellNotes(_)
                | ServiceResponse::Located(_)
                | ServiceResponse::Notices(_)
                | ServiceResponse::Waited(_)
                | ServiceResponse::Events(_)
                | ServiceResponse::Error(_)) => {
                    Err(ClientError::unexpected(other, self.project, Some(&name)).into())
                },
            };
        }
        let log = self.log_path(&name)?;
        let (start, bytes) = ProcessLog::at(&log)
            .stream()
            .map_err(|error| ClientError::log_read(&log, error))?;
        Ok(read
            .log(Some(log))
            .end(Some(start.advanced(bytes.len() as u64)))
            .bytes(bytes)
            .build())
    }

    /// Reads what `query` asks of the log of the process of the project that
    /// `pick` chooses from its listing, stripped and filtered, with where its
    /// current run began.
    ///
    /// # Errors
    /// Returns the error `pick` gives, or a [`ClientError`] when the service
    /// cannot be reached, the cursor is past the end of the output, or the log
    /// cannot be read.
    pub fn log_slice<E: From<ClientError>>(
        &self,
        pick: impl FnOnce(&ProjectStatus) -> Result<ProcessName, E>,
        query: &LogQuery,
    ) -> Result<LogSliceView, E> {
        let status = self.status()?;
        let name = pick(&status)?;
        let run_start = status
            .process(&name)
            .and_then(|process| *process.run_start());
        let log = self.log_path(&name)?;
        let slice = ProcessLog::at(&log)
            .slice(query)
            .map_err(|error| ClientError::log_read(&log, error))?;
        Ok(LogSliceView::for_slice(name, &slice, run_start))
    }

    /// The log every run of the process `name` writes to.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached or does not
    /// know the process.
    pub fn log_path(&self, name: &ProcessName) -> Result<PathBuf, ClientError> {
        match self.client.send(&ServiceRequest::Log {
            project: self.project.root().clone(),
            name: name.clone(),
        })? {
            ServiceResponse::Log(log) => Ok(log),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Ok
            | ServiceResponse::Batch(_)
            | ServiceResponse::Status(_)
            | ServiceResponse::Located(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Notices(_)
            | ServiceResponse::Waited(_)
            | ServiceResponse::Events(_)
            | ServiceResponse::Error(_)) => {
                Err(ClientError::unexpected(other, self.project, Some(name)))
            },
        }
    }

    /// Where the running process `name` can be reached: its holder's socket and
    /// its log.
    ///
    /// # Errors
    /// Returns [`ClientError::NotRunning`] or [`ClientError::UnknownProcess`]
    /// when there is nothing running to reach, or another [`ClientError`] when
    /// the service cannot be reached.
    pub fn locate(&self, name: &ProcessName) -> Result<Located, ClientError> {
        match self.client.send(&ServiceRequest::Locate {
            project: self.project.root().clone(),
            name: name.clone(),
        })? {
            ServiceResponse::Located(located) => Ok(located),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Ok
            | ServiceResponse::Batch(_)
            | ServiceResponse::Log(_)
            | ServiceResponse::Status(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Notices(_)
            | ServiceResponse::Waited(_)
            | ServiceResponse::Events(_)
            | ServiceResponse::Error(_)) => {
                Err(ClientError::unexpected(other, self.project, Some(name)))
            },
        }
    }

    /// Waits for each process `settling` names to settle, bounded by its action's
    /// wait for the longest stop grace among them and by its own bound, then
    /// reports what became of each against how it was listed before. Notices
    /// raised since the request about those processes belong to the report; any
    /// other notices are kept apart as context. `watch` hears which are still on
    /// their way at each look, and may end the wait.
    ///
    /// # Errors
    /// Returns [`ClientError::Interrupted`] when `watch` ended the wait, or
    /// another [`ClientError`] when the service cannot be reached.
    pub fn settle(
        &self,
        settling: Settling<'_>,
        watch: &mut dyn SettleWatch,
    ) -> Result<ActionReport, ClientError> {
        let (action, before, names, sent, bound) = (
            settling.action(),
            settling.before(),
            settling.names(),
            settling.sent(),
            settling.bound(),
        );
        let stop_grace = names
            .iter()
            .filter_map(|name| before.process(name).map(|process| *process.stop_grace()))
            .max()
            .unwrap_or_default();
        let own = action.settle_timeout(stop_grace);
        let deadline = Instant::now() + own.min(bound);
        let mut moved: HashSet<ProcessName> = HashSet::new();
        let (after, wait_ended) = loop {
            let after = self.status()?;
            let moving: Vec<&ProcessStatus> = names
                .iter()
                .filter_map(|name| after.process(name))
                .filter(|process| action.settling(process))
                .collect();
            moved.extend(moving.iter().map(|process| process.name().clone()));
            if watch.waiting(action, &moving).is_break() {
                return Err(ClientError::Interrupted);
            }
            if moving.is_empty() {
                break (after, WaitEnd::Settled);
            }
            if Instant::now() >= deadline {
                break (after, WaitEnd::at_deadline(own, bound));
            }
            thread::sleep(SETTLE_POLL);
        };
        if watch.waiting(action, &[]).is_break() {
            return Err(ClientError::Interrupted);
        }
        let processes = names
            .iter()
            .map(|name| {
                let now = after.process(name);
                let block = now
                    .and_then(|status| status.blocked_on().as_ref())
                    .filter(|_| !action.halts());
                ProcessOutcome::builder()
                    .name(name.clone())
                    .outcome(Outcome::settle(
                        action,
                        before.process(name),
                        now,
                        moved.contains(name),
                    ))
                    .reason(block.map(ToString::to_string))
                    .block(block.map(PortBlockView::from))
                    .status(now.map(ProcessView::from))
                    .build()
            })
            .collect();
        let (notices, other_notices): (Vec<NoticeView>, Vec<NoticeView>) = self
            .service_notices()?
            .iter()
            .filter(|notice| *notice.at() >= sent)
            .map(|notice| NoticeView::for_project(notice, self.project))
            .partition(|notice| {
                notice
                    .process()
                    .as_ref()
                    .is_some_and(|process| names.contains(process))
            });
        Ok(ActionReport::builder()
            .project(ProjectIdentityView::from(self.project))
            .action(action)
            .processes(processes)
            .notices(notices)
            .other_notices(other_notices)
            .wait_ended(wait_ended)
            .build())
    }

    /// `report` with each process `batch` left alone listed as refused, with
    /// its reason, the held port that kept it (from the refusal, else from its
    /// listing, since a launch may find the port after the answer) and how `ps`
    /// lists it now, and the notices about those processes counted as the
    /// report's own rather than as context.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached.
    fn with_refusals(
        &self,
        report: ActionReport,
        batch: &BatchOutcome,
    ) -> Result<ActionReport, ClientError> {
        if batch.refused().is_empty() {
            return Ok(report);
        }
        let now = self.status()?;
        let refused: Vec<ProcessOutcome> = batch
            .refused()
            .iter()
            .map(|refusal| {
                let listed = now.process(refusal.name());
                let block = refusal
                    .block()
                    .as_ref()
                    .or_else(|| listed.and_then(|status| status.blocked_on().as_ref()));
                ProcessOutcome::builder()
                    .name(refusal.name().clone())
                    .outcome(Outcome::Refused)
                    .reason(Some(refusal.reason().clone()))
                    .block(block.map(PortBlockView::from))
                    .status(listed.map(ProcessView::from))
                    .build()
            })
            .collect();
        let names: Vec<ProcessName> = batch
            .refused()
            .iter()
            .map(|refusal| refusal.name().clone())
            .collect();
        Ok(report.with_more(refused).claiming_notices_about(&names))
    }

    /// What a project-wide request did, from its answer.
    ///
    /// # Errors
    /// Returns the [`ClientError`] for a refusal or an unexpected answer.
    fn batch(&self, response: ServiceResponse) -> Result<BatchOutcome, ClientError> {
        match response {
            ServiceResponse::Batch(batch) => Ok(batch),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Ok
            | ServiceResponse::Log(_)
            | ServiceResponse::Status(_)
            | ServiceResponse::Located(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Notices(_)
            | ServiceResponse::Waited(_)
            | ServiceResponse::Events(_)
            | ServiceResponse::Error(_)) => Err(ClientError::unexpected(other, self.project, None)),
        }
    }

    /// `Ok` for a carried-out request about the project, and the process `name`
    /// when it names one; the refusal otherwise.
    ///
    /// # Errors
    /// Returns the [`ClientError`] for a refusal or an unexpected answer.
    pub fn expect_ok(
        &self,
        response: ServiceResponse,
        name: Option<&ProcessName>,
    ) -> Result<(), ClientError> {
        match response {
            ServiceResponse::Ok => Ok(()),
            other @ (ServiceResponse::Hello { .. }
            | ServiceResponse::Batch(_)
            | ServiceResponse::Log(_)
            | ServiceResponse::Status(_)
            | ServiceResponse::Located(_)
            | ServiceResponse::Screen(_)
            | ServiceResponse::ShellNotes(_)
            | ServiceResponse::Notices(_)
            | ServiceResponse::Waited(_)
            | ServiceResponse::Events(_)
            | ServiceResponse::Error(_)) => Err(ClientError::unexpected(other, self.project, name)),
        }
    }
}
