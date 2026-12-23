use std::path::Path;

use muster_client::{Action, ActionReport, NoticeView, Outcome, ProcessOutcome};
use muster_domain::{project::Project, value::ProcessName};
use muster_os::path::home_relative;
use typed_builder::TypedBuilder;

use super::{notice_line::NoticeLine, outcome_line::OutcomeLine};
use crate::cli::{
    present::next_step::NextSteps,
    rows::{
        report::{Report, tally},
        row::Row,
        row_kind::RowKind,
    },
    status::{FailureReason, Title},
};

/// The `up` report when the service started and refused nothing.
const NOTHING_TO_START: &str = "nothing to start: every process set to autostart is running";
/// How to start what `up` leaves alone.
const UP_HINT: &str = "`muster start <name>` starts a process that does not autostart";
/// The `up` report of a project with no process set to autostart, and how
/// to make `up` start one.
const NONE_AUTOSTART: &str = "no process starts on up; `muster set <name> --autostart` adds one";
/// The report of an action that stopped nothing.
const NOTHING_RUNNING: &str = "nothing was running";
/// The report of an action that touched no process.
const NOTHING_DONE: &str = "nothing to do";
/// Heading of the notices an action raised about processes it did not act on.
const OTHER_NOTICES: &str = "other notices, about processes this command did not touch:";

/// What an action came to, as a person reads it.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct ActionRows<'a> {
    /// What the action did.
    done: &'a ActionReport,
    /// Why each failed process failed.
    #[builder(default)]
    reasons: &'a [FailureReason],
    /// The project the next step names, as a command run with `-p` or
    /// outside the project needs.
    #[builder(default)]
    project: Option<&'a Project>,
    /// The home folder, written as `~`.
    #[builder(default)]
    home: Option<&'a Path>,
}

impl ActionRows<'_> {
    /// One row per process saying what became of it, with what supervision
    /// said about it, then any other notices as context, under the project's
    /// folder. An `up` leaves out what it found running already, which only
    /// its JSON lists, and says so when that is everything. A failed process
    /// shows why, unless a note already says it, and the report ends saying
    /// how to see more.
    pub fn report(&self) -> Report {
        let shown = self.shown();
        let acted: Vec<Row> = shown
            .iter()
            .map(|process| OutcomeLine::of(self.done, process).row(self.reasons))
            .collect();
        let summary = tally(&acted);
        let mut rows = vec![Row::unlabeled(
            RowKind::Dim,
            home_relative(self.done.project().root(), self.home),
        )];
        if acted.is_empty() {
            rows.extend(self.nothing_done());
        }
        rows.extend(acted);
        rows.extend(self.other_notices());
        let titled = Report::new(
            Title::of_action(self.done.action(), self.done.project().name()),
            rows,
        )
        .with_failure(self.done.failed())
        .with_next_step(self.next_step(&shown));
        match summary {
            Some(summary) => titled.with_summary(summary),
            None => titled,
        }
    }

    /// The processes shown: all but what an `up` found running already.
    fn shown(&self) -> Vec<&ProcessOutcome> {
        self.done
            .processes()
            .iter()
            .filter(|process| {
                !matches!(
                    (self.done.action(), process.outcome()),
                    (Action::Up, Outcome::AlreadyRunning)
                )
            })
            .collect()
    }

    /// How to see why one of `shown` crashed: the log of the first that
    /// launched, or the notices when none did.
    fn next_step(&self, shown: &[&ProcessOutcome]) -> Option<String> {
        let steps = NextSteps::new(self.project, self.home);
        let crashed: Vec<&ProcessName> = shown
            .iter()
            .filter(|process| process.outcome() == Outcome::Crashed)
            .map(|process| process.name())
            .collect();
        match crashed.iter().find(|name| !self.never_launched(name)) {
            Some(name) => steps.see_why(name),
            None if !crashed.is_empty() => steps.see_why_not_launched(),
            None => None,
        }
    }

    /// Whether the run of `name` that failed never launched.
    fn never_launched(&self, name: &ProcessName) -> bool {
        self.reasons
            .iter()
            .any(|reason| reason.name() == name && reason.never_launched())
    }

    /// The notices about processes the action did not touch, under their
    /// heading; nothing without one.
    fn other_notices(&self) -> Vec<Row> {
        let notices = self.done.other_notices();
        (!notices.is_empty())
            .then(|| Row::unlabeled(RowKind::Dim, OTHER_NOTICES))
            .into_iter()
            .chain(notices.iter().map(Self::other_notice))
            .collect()
    }

    /// The line of `notice`, about a process the action did not touch.
    fn other_notice(notice: &NoticeView) -> Row {
        NoticeLine::builder()
            .kind(RowKind::Hint)
            .label(NoticeLine::label_of(notice))
            .message(notice.message())
            .build()
            .row()
    }

    /// What to say when the action touched no process.
    fn nothing_done(&self) -> Vec<Row> {
        match self.done.action() {
            Action::Up if self.done.none_autostart() => {
                vec![Row::unlabeled(RowKind::Ok, NONE_AUTOSTART)]
            },
            Action::Up => vec![
                Row::unlabeled(RowKind::Ok, NOTHING_TO_START),
                Row::unlabeled(RowKind::Dim, UP_HINT),
            ],
            Action::Down | Action::Stop | Action::Kill | Action::Remove => {
                vec![Row::unlabeled(RowKind::Ok, NOTHING_RUNNING)]
            },
            Action::Start | Action::Restart | Action::Pause | Action::Resume | Action::Run => {
                vec![Row::unlabeled(RowKind::Ok, NOTHING_DONE)]
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_client::{PortBlockView, ProcessView};
    use muster_domain::{
        process::ProcessState,
        pty::{ExitCause, ExitOutcome},
    };
    use muster_protocol::service::{NoticeLevel, ProcessStatus};

    use super::*;
    use crate::cli::{
        present::json_text::JsonText,
        rows::report::plain,
        status::{ServiceStop, testing::*},
    };

    /// What became of process `named`, listed as `status`.
    fn outcome(named: &str, outcome: Outcome, status: Option<ProcessStatus>) -> ProcessOutcome {
        ProcessOutcome::builder()
            .name(name(named))
            .outcome(outcome)
            .status(status.as_ref().map(ProcessView::from))
            .build()
    }

    /// An `up` that started one process, saw another crash, and was refused
    /// a third, while a process it did not touch raised an error.
    fn up_report() -> ActionReport {
        ActionReport::builder()
            .project(shop_view())
            .action(Action::Up)
            .processes(vec![
                outcome(
                    "dev server",
                    Outcome::Started,
                    Some(process(
                        "dev server",
                        ProcessState::Running,
                        Some(4123),
                        None,
                    )),
                ),
                outcome(
                    "café",
                    Outcome::Crashed,
                    Some(process(
                        "café",
                        ProcessState::Crashed,
                        None,
                        Some(ExitOutcome::Failed(ExitCause::Status(127))),
                    )),
                ),
                ProcessOutcome::builder()
                    .name(name("api"))
                    .outcome(Outcome::Refused)
                    .reason(Some(
                        "cannot start: the pid 4242 may still run unsupervised".to_string(),
                    ))
                    .status(None)
                    .build(),
            ])
            .notices(vec![notice_view(
                Some("café"),
                NoticeLevel::Error,
                "failed: exit 127",
            )])
            .other_notices(vec![notice_view(
                Some("cron"),
                NoticeLevel::Error,
                "failed: signal SIGKILL",
            )])
            .build()
    }

    #[test]
    fn up_report_snapshot() {
        let report = up_report();
        assert!(report.failed());
        let rows = ActionRows::builder().done(&report).build().report();
        assert_eq!(rows.title(), "muster up · shop");
        assert_eq!(rows.summary().as_deref(), Some("2 failed · 1 ok"));
        assert!(rows.failed(), "the frame closes as a failure");
        insta::assert_snapshot!("up_report_plain", plain(&rows));
        insta::assert_snapshot!("up_report_json", JsonText::of(&report).unwrap().to_string());
    }

    /// What became of `named`, which the held port in `status` kept from
    /// starting, as `outcome`; a refusal carries the block's words as its
    /// reason, as the service gives them.
    fn blocked_outcome(outcome: Outcome, status: ProcessStatus) -> ProcessOutcome {
        let block = status.blocked_on().clone().unwrap();
        ProcessOutcome::builder()
            .name(status.name().clone())
            .outcome(outcome)
            .reason(Some(block.to_string()))
            .block(Some(PortBlockView::from(&block)))
            .status(Some(ProcessView::from(&status)))
            .build()
    }

    /// An `up` names what frees each held port that kept a process from
    /// starting, after why it did not start; a port held outside muster gets
    /// no hint.
    #[test]
    fn up_report_with_a_block_shows_the_hint() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Up)
            .processes(vec![
                blocked_outcome(
                    Outcome::NotStarted,
                    blocked("web", 5173, held_by("admin site", "web")),
                ),
                blocked_outcome(
                    Outcome::Refused,
                    blocked("api", 3000, held_by("shop", "dev server")),
                ),
                blocked_outcome(Outcome::NotStarted, blocked("docs", 8000, held_outside())),
            ])
            .notices(vec![])
            .other_notices(vec![])
            .build();

        assert!(report.failed());
        insta::assert_snapshot!(
            "up_report_blocked_plain",
            plain(&ActionRows::builder().done(&report).build().report())
        );
        insta::assert_snapshot!(
            "up_report_blocked_json",
            JsonText::of(&report).unwrap().to_string()
        );
    }

    /// Every framed command's plain fallback, which a pipe, `NO_COLOR` or a
    /// dumb terminal gets: one line per fact under the project's folder,
    /// with no title, summary or frame.
    #[test]
    fn every_framed_command_falls_back_to_plain_lines() {
        let running = || Some(process("api", ProcessState::Running, Some(4200), None));
        let framed = [
            (Action::Up, Outcome::Started, running()),
            (Action::Down, Outcome::Stopped, None),
            (Action::Start, Outcome::Started, running()),
            (Action::Stop, Outcome::Stopped, None),
            (Action::Restart, Outcome::Restarted, running()),
            (Action::Run, Outcome::Started, running()),
            (Action::Remove, Outcome::Stopped, None),
        ];
        let reports: Vec<Report> = framed
            .into_iter()
            .map(|(action, settled, status)| {
                let report = ActionReport::builder()
                    .project(shop_view())
                    .action(action)
                    .processes(vec![outcome("api", settled, status)])
                    .notices(vec![])
                    .other_notices(vec![])
                    .build();
                let rows = ActionRows::builder().done(&report).build().report();
                assert!(!rows.failed(), "{action}");
                rows
            })
            .chain([Report::from(ServiceStop::Stopped)])
            .collect();
        let titles: Vec<&str> = reports
            .iter()
            .map(|report| report.title().as_str())
            .collect();
        assert_eq!(titles, vec![
            "muster up · shop",
            "muster down · shop",
            "muster start · shop",
            "muster stop · shop",
            "muster restart · shop",
            "muster run · shop",
            "muster rm · shop",
            "muster service",
        ]);
        let printed: Vec<String> = reports.iter().map(plain).collect();
        insta::assert_snapshot!("framed_plain", printed.join("\n\n"));
    }

    /// The notice that says why a process was left alone belongs to the
    /// report and is printed once, on that process's row, not again as
    /// context.
    #[test]
    fn a_refusal_notice_is_printed_once_on_its_row() {
        let reason = "cannot start: the pid 4242 may still run unsupervised";
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Up)
            .processes(vec![
                ProcessOutcome::builder()
                    .name(name("api"))
                    .outcome(Outcome::Refused)
                    .reason(Some(reason.to_string()))
                    .status(None)
                    .build(),
            ])
            .notices(vec![])
            .other_notices(vec![notice_view(Some("api"), NoticeLevel::Error, reason)])
            .build()
            .claiming_notices_about(&[name("api")]);

        assert!(report.other_notices().is_empty());
        let rendered = plain(&ActionRows::builder().done(&report).build().report());
        assert_eq!(
            rendered,
            "/home/me/shop\n■ api  cannot start\n  the pid 4242 may still run unsupervised"
        );
        assert!(!rendered.contains("other notices"), "{rendered}");
    }

    /// A notice about a process the command did not act on is shown as
    /// context and never fails the command.
    #[test]
    fn a_neighbours_crash_does_not_fail_the_command() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Stop)
            .processes(vec![outcome("api", Outcome::Stopped, None)])
            .notices(vec![])
            .other_notices(vec![notice_view(
                Some("cron"),
                NoticeLevel::Error,
                "failed: exit 1",
            )])
            .build();

        assert!(!report.failed());
        let rendered = plain(&ActionRows::builder().done(&report).build().report());
        assert!(rendered.contains("other notices"), "{rendered}");
    }

    #[test]
    fn an_up_that_started_nothing_says_so_and_how_to_start_the_rest() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Up)
            .processes(vec![])
            .notices(vec![])
            .other_notices(vec![])
            .build();
        assert!(!report.failed());
        insta::assert_snapshot!(
            "up_nothing",
            plain(&ActionRows::builder().done(&report).build().report())
        );
    }

    /// An `up` shows a row for an autostart process it found stopping or
    /// paused, and leaves out only the one it found running.
    #[test]
    fn an_up_shows_what_it_found_stopping_or_paused() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Up)
            .processes(vec![
                outcome("web", Outcome::AlreadyRunning, None),
                outcome("worker", Outcome::StillStopping, None),
                outcome("db", Outcome::AlreadyPaused, None),
            ])
            .notices(vec![])
            .other_notices(vec![])
            .build();

        let rendered = plain(&ActionRows::builder().done(&report).build().report());

        assert!(!rendered.contains("web"), "{rendered}");
        let row = |named: &str| {
            rendered
                .lines()
                .find(|line| line.contains(named))
                .unwrap_or_else(|| panic!("no row for {named}: {rendered}"))
                .to_string()
        };
        assert!(row("worker").contains("still stopping"), "{rendered}");
        assert!(row("db").contains("already paused"), "{rendered}");
    }

    /// An `up` of a project where nothing autostarts says so and how to
    /// change it, never that every autostart process is running.
    #[test]
    fn an_up_with_nothing_set_to_autostart_says_so() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Up)
            .processes(vec![])
            .notices(vec![])
            .other_notices(vec![])
            .build()
            .with_none_autostart(true);

        let rendered = plain(&ActionRows::builder().done(&report).build().report());
        assert!(
            rendered.contains("no process starts on up; `muster set <name> --autostart` adds one"),
            "{rendered}"
        );
        assert!(!rendered.contains("every process"), "{rendered}");
    }

    /// A pause of a process that is not running says it was not paused and
    /// why, rather than that there was nothing to do.
    #[test]
    fn a_pause_of_a_stopped_process_says_it_was_not_paused() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Pause)
            .processes(vec![outcome(
                "api",
                Outcome::Unchanged,
                Some(process("api", ProcessState::Exited, None, None)),
            )])
            .notices(vec![])
            .other_notices(vec![])
            .build();

        assert_eq!(
            plain(&ActionRows::builder().done(&report).build().report()),
            "/home/me/shop\n■ api  not paused: it is not running"
        );
    }

    /// A stop still waiting on its process when the wait ends fails and says
    /// how to follow it up.
    #[test]
    fn a_stop_still_stopping_fails_and_says_so() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Stop)
            .processes(vec![outcome(
                "dev server",
                Outcome::StillStopping,
                Some(process(
                    "dev server",
                    ProcessState::Stopping,
                    Some(4123),
                    None,
                )),
            )])
            .notices(vec![])
            .other_notices(vec![])
            .build();
        assert!(report.failed());
        insta::assert_snapshot!(
            "stop_still_stopping",
            plain(&ActionRows::builder().done(&report).build().report())
        );
    }

    /// A restart that failed shows the failure reason under its line and
    /// ends saying which log to read; `failed` replaces `crashed`, here and
    /// in the notices it repeats.
    #[test]
    fn an_action_failure_shows_its_reason() {
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Restart)
            .processes(vec![outcome(
                "infra",
                Outcome::Crashed,
                Some(process(
                    "infra",
                    ProcessState::Crashed,
                    None,
                    Some(ExitOutcome::Failed(ExitCause::Status(1))),
                )),
            )])
            .notices(vec![notice_view(
                Some("infra"),
                NoticeLevel::Error,
                "failed: exit 1",
            )])
            .other_notices(vec![notice_view(
                Some("cron"),
                NoticeLevel::Error,
                "failed: signal SIGKILL",
            )])
            .build();
        let reason = FailureReason::builder()
            .root(shop_project().root().clone())
            .name(name("infra"))
            .text(CONFLICT.to_string())
            .whole(CONFLICT.to_string())
            .never_launched(false)
            .build();
        let rows = ActionRows::builder()
            .done(&report)
            .reasons(&[reason])
            .build()
            .report();
        assert_eq!(rows.summary().as_deref(), Some("1 failed"));
        let rendered = plain(&rows);
        assert!(!rendered.contains("crashed"), "{rendered}");
        assert!(
            rendered.contains("\n▲ cron   failed  signal SIGKILL\n"),
            "another process's notice reads like a process line: {rendered}"
        );
        insta::assert_snapshot!("action_failure", rendered);
        let shop = shop_project();
        let named = plain(
            &ActionRows::builder()
                .done(&report)
                .project(Some(&shop))
                .build()
                .report(),
        );
        assert!(
            named.ends_with("\nRun muster logs -p shop infra to see why it failed."),
            "run with -p or outside the project, the step names it: {named}"
        );
        let github = project_at(".github", "/home/me/code/.github");
        let folder = plain(
            &ActionRows::builder()
                .done(&report)
                .project(Some(&github))
                .home(Some(Path::new("/home/me")))
                .build()
                .report(),
        );
        assert!(
            folder.ends_with("\nRun muster logs -p '~/code/.github' infra to see why it failed."),
            "a name that reads as a folder is named by its folder: {folder}"
        );
        let homed = plain(
            &ActionRows::builder()
                .done(&report)
                .home(Some(Path::new("/home/me")))
                .build()
                .report(),
        );
        assert!(
            homed.starts_with("~/shop\n"),
            "the folder reads from `~` as `muster ps` writes it: {homed}"
        );
    }

    /// A run that never launched shows its launch error once, though the
    /// reason was cut and the note was not, and ends pointing at the
    /// notices, not at a log it never wrote.
    #[test]
    fn a_launch_failure_is_shown_once_and_points_at_the_notices() {
        let error = "could not start the process: working directory is missing or not a \
                     directory: /home/me/shop/sub";
        let report = ActionReport::builder()
            .project(shop_view())
            .action(Action::Start)
            .processes(vec![outcome(
                "nl",
                Outcome::Crashed,
                Some(process(
                    "nl",
                    ProcessState::Crashed,
                    None,
                    Some(ExitOutcome::FAILED_UNKNOWN),
                )),
            )])
            .notices(vec![notice_view(Some("nl"), NoticeLevel::Error, error)])
            .other_notices(vec![])
            .build();
        let reason = FailureReason::builder()
            .root(shop_project().root().clone())
            .name(name("nl"))
            .text("could not start the process: working…".to_string())
            .whole(error.to_string())
            .never_launched(true)
            .build();
        let rendered = plain(
            &ActionRows::builder()
                .done(&report)
                .reasons(&[reason])
                .build()
                .report(),
        );
        assert_eq!(rendered.matches("could not start").count(), 1, "{rendered}");
        assert!(
            rendered.ends_with("\nRun muster notices to see why it did not start."),
            "{rendered}"
        );
    }
}
