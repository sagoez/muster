//! `muster ps`, `notices` and `muster` alone.

use std::time::SystemTime;

use console::Term;
use directories::BaseDirs;
use muster_client::{NoticeLog, NoticeView, ProjectTarget, ProjectView, ServiceClient};
use muster_domain::{config::Stack, project::Project, value::ProjectRoot};
use muster_protocol::service::ProjectStatus;

use super::dispatcher::Dispatcher;
use crate::cli::{
    failure::{error::CliError, error_chain::ErrorChain},
    present::{answer_form::AnswerForm, output::Output},
    rows::{
        health::Health,
        row::{NOTE_INDENT, Row},
    },
    status::{
        FailureReason, LineFit, NoticeList, PsContext, PsLines, PsShape, PsTable, ReasonReader,
    },
};

/// What `notices` adds when no service runs to raise its own.
const NO_SERVICE_NOTICES: &str = "the service is not running; showing the stored notices only";

/// What `ps` prints.
struct PsReading {
    /// What the service runs, by project.
    statuses: Vec<ProjectStatus>,
    /// The stored stack of each project that reads.
    stacks: Vec<Stack>,
    /// Each project whose stack could not be read, with why.
    unread: Vec<(ProjectRoot, String)>,
    /// Why each failed process failed, where the layout shows it.
    reasons: Vec<FailureReason>,
    /// Whether a next step must name the project.
    name_project: bool,
}

impl Dispatcher<'_> {
    /// `muster` alone: `ps` inside a project, `ps --all` outside one.
    pub(super) fn bare(&self) {
        let inside = self
            .invocation
            .store()
            .and_then(|store| self.invocation.target(store.as_ref()));
        match inside {
            Ok(ProjectTarget::Registered(_)) => self.ps(Self::line_layout(false), false),
            Ok(ProjectTarget::Unregistered(_)) => self.ps(Self::line_layout(true), false),
            Err(error) => AnswerForm::Lines.fail(&error),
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
    pub(super) fn ps(&self, shape: PsShape, json: bool) {
        match self.read_ps(shape, json) {
            Ok(PsReading {
                statuses,
                stacks,
                unread,
                reasons,
                name_project,
            }) => {
                let views: Vec<ProjectView> = statuses.iter().map(ProjectView::from).collect();
                AnswerForm::of(json).print(&views, |_| {
                    if shape.wide() {
                        Output::Line(
                            &PsTable::builder()
                                .statuses(&statuses)
                                .shape(shape)
                                .stacks(&stacks)
                                .unread(&unread)
                                .build()
                                .render(),
                        )
                        .emit();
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
                    Output::Line(&PsLines::new(&statuses, &context).render()).emit();
                });
            },
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }

    /// Reads what `ps` prints in `shape`, or as JSON with `json`.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a project that does not resolve or a service
    /// that cannot be reached.
    fn read_ps(&self, shape: PsShape, json: bool) -> Result<PsReading, CliError> {
        let project = if shape.all() {
            None
        } else {
            let store = self.invocation.store()?;
            Some(self.invocation.project(store.as_ref())?)
        };
        let client = self.invocation.connect()?;
        let statuses = client.ps(project.as_ref().map(Project::root))?;
        let (stacks, unread) = self.stored_stacks(&statuses);
        let reasons = if json || shape.wide() {
            Vec::new()
        } else {
            Self::failed_runs_reasons(&client, &statuses)
        };
        let name_project = project
            .as_ref()
            .is_none_or(|project| self.project_to_name(project).is_some());
        Ok(PsReading {
            statuses,
            stacks,
            unread,
            reasons,
            name_project,
        })
    }

    /// Why each failed process of `statuses` failed, each cut to fit stdout,
    /// where `ps` draws it.
    fn failed_runs_reasons(
        client: &ServiceClient,
        statuses: &[ProjectStatus],
    ) -> Vec<FailureReason> {
        let fit = LineFit::on_terminal(&Term::stdout(), NOTE_INDENT.len());
        statuses
            .iter()
            .flat_map(|status| {
                let failed = status
                    .processes()
                    .iter()
                    .filter(|process| Health::of_process(process) == Health::Failed);
                ReasonReader::builder()
                    .client(client)
                    .project(status.project())
                    .fit(fit)
                    .build()
                    .reasons(failed)
            })
            .collect()
    }

    /// The stored stack of each project in `statuses` that is still registered
    /// and reads, then each project whose stack could not be read with why, so
    /// `ps` still shows what the service runs and says what it could not add.
    fn stored_stacks(
        &self,
        statuses: &[ProjectStatus],
    ) -> (Vec<Stack>, Vec<(ProjectRoot, String)>) {
        let roots = statuses.iter().map(|status| status.project().root());
        let store = match self.invocation.store() {
            Ok(store) => store,
            Err(error) => {
                let why = ErrorChain(&error).to_string();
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
                Err(error) => unread.push((root.clone(), ErrorChain(&error).to_string())),
            }
        }
        (stacks, unread)
    }

    /// Prints the current project's stored notices, with the service's own when
    /// one already runs, never starting it.
    pub(super) fn notices(&self, json: bool) {
        let project = self.project_or_fail(json);
        let result = self.invocation.store().and_then(|store| {
            Ok(NoticeLog::stored(
                self.invocation.service(),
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
                AnswerForm::of(json).print(&views, |_| {
                    Self::show(
                        &NoticeList::builder()
                            .project(&project)
                            .notices(log.notices())
                            .now(SystemTime::now())
                            .build()
                            .report(),
                    );
                });
                if !log.service_running() {
                    Row::warning(NO_SERVICE_NOTICES).print_on_stderr();
                }
            },
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }
}
