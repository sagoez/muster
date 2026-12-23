use getset::{CopyGetters, Getters};
use muster_domain::value::ProcessName;
use muster_protocol::service::{BatchOutcome, NoticeLevel, ProjectStatus};
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::{
    lifecycle::{action::Action, outcome::Outcome, process_outcome::ProcessOutcome},
    notices::notice_view::NoticeView,
    status::{process_view::ProcessView, project_identity_view::ProjectIdentityView},
    wait::wait_end::WaitEnd,
};

/// What a command that acts on processes did, once they settled: the
/// `--json` output of `up`, `down`, `start` and their siblings.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct ActionReport {
    /// The project.
    #[getset(get = "pub")]
    project: ProjectIdentityView,
    /// What was asked.
    #[getset(get_copy = "pub")]
    action: Action,
    /// Each process it acted on.
    #[getset(get = "pub")]
    processes: Vec<ProcessOutcome>,
    /// What supervision reported about those processes while it ran, such as
    /// why a start failed.
    #[getset(get = "pub")]
    notices: Vec<NoticeView>,
    /// Other notices raised meanwhile, about processes it did not act on;
    /// context only, never a reason to fail.
    #[getset(get = "pub")]
    other_notices: Vec<NoticeView>,
    /// How the wait for its processes ended.
    #[builder(default = WaitEnd::Settled)]
    #[getset(get_copy = "pub")]
    wait_ended: WaitEnd,
    /// Whether the project has no process `up` starts, as the person reads
    /// an `up` that started nothing.
    #[serde(skip)]
    #[builder(default)]
    #[getset(get_copy = "pub")]
    none_autostart: bool,
    /// The project, when the command registered it, as `run` does a new
    /// folder: present only then, as on every command that may register one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    #[getset(get = "pub")]
    registered: Option<ProjectIdentityView>,
}

impl ActionReport {
    /// The report naming `registered` as the project the command registered,
    /// when it registered one.
    pub fn with_registered(mut self, registered: Option<ProjectIdentityView>) -> Self {
        self.registered = registered;
        self
    }

    /// The report saying whether the project has no process `up` starts.
    pub fn with_none_autostart(mut self, none_autostart: bool) -> Self {
        self.none_autostart = none_autostart;
        self
    }

    /// The report with `more` processes listed after its own.
    pub fn with_more(mut self, more: impl IntoIterator<Item = ProcessOutcome>) -> Self {
        self.processes.extend(more);
        self
    }

    /// The report with each autostart process `batch` found running or starting,
    /// stopping, or paused already listed as such, with how `ps` listed it
    /// before the request.
    pub(crate) fn with_found_already(self, batch: &BatchOutcome, before: &ProjectStatus) -> Self {
        let found = [
            (batch.already_running(), Outcome::AlreadyRunning),
            (batch.stopping(), Outcome::StillStopping),
            (batch.paused(), Outcome::AlreadyPaused),
        ];
        let rows: Vec<ProcessOutcome> = found
            .into_iter()
            .flat_map(|(names, outcome)| {
                names.iter().map(move |name| {
                    ProcessOutcome::builder()
                        .name(name.clone())
                        .outcome(outcome)
                        .reason(None)
                        .status(before.process(name).map(ProcessView::from))
                        .build()
                })
            })
            .collect();
        self.with_more(rows)
    }

    /// The report with the notices about `names`, which it also lists, moved
    /// from the context into its own notices.
    pub fn claiming_notices_about(mut self, names: &[ProcessName]) -> Self {
        let (claimed, others): (Vec<NoticeView>, Vec<NoticeView>) =
            self.other_notices.into_iter().partition(|notice| {
                notice
                    .process()
                    .as_ref()
                    .is_some_and(|process| names.contains(process))
            });
        self.notices.extend(claimed);
        self.other_notices = others;
        self
    }

    /// Whether a process it acted on did not end up as asked, or
    /// supervision reported an error about one, so the command fails. A
    /// process still on its way when the caller's bound cut the wait short
    /// has not failed.
    pub fn failed(&self) -> bool {
        let cut_short = self.wait_ended == WaitEnd::CutShort;
        self.processes
            .iter()
            .map(|process| process.outcome())
            .any(|outcome| outcome.is_failure() && !(cut_short && outcome.is_unsettled()))
            || self
                .notices
                .iter()
                .any(|notice| *notice.level() == NoticeLevel::Error)
    }
}
