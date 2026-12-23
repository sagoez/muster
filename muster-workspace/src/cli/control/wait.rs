//! `muster wait` and `--wait`: waiting on the service for a process's output,
//! port, URL, state or readiness, without the bound an agent's call has.

use std::time::{Duration, Instant};

use muster_client::{ClientError, ElapsedSeconds};
use muster_domain::value::OutputCursor;
use muster_protocol::service::{
    WAIT_KIND_PROPERTY, WaitCondition, WaitOutcome, WaitSpec, WaitStatus,
};
use strum::{EnumMessage, EnumProperty};
use typed_builder::TypedBuilder;

use crate::cli::{
    command_line::CommandName,
    present::next_step::NextSteps,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::LineFit,
};

/// Longest one wait request asks the service for; a longer wait is a series
/// of them, each continuing from where the last one stopped.
const WAIT_CHUNK: Duration = Duration::from_secs(30);
/// Opens the line naming where the wait's output ends.
const CURSOR_WORD: &str = "cursor";
/// Opens what was waited for.
const WAITING_FOR: &str = "waiting for";
/// Opens how long the wait took.
const AFTER: &str = "after";

/// A wait on a process, sent as a series of requests.
#[derive(Clone, Debug, TypedBuilder)]
pub struct Waiting {
    /// What to wait for, the process's default when absent.
    #[builder(default)]
    until: Option<WaitCondition>,
    /// Where its output counts from, when it does not count from now.
    #[builder(default)]
    since: Option<OutputCursor>,
    /// The longest to wait, without end when absent.
    limit: Option<Duration>,
}

impl Waiting {
    /// Waits until the process matches or the limit passes. `first` sends the
    /// first request, which may carry an action; `next` sends each later one,
    /// which continues from the cursor the last one returned.
    ///
    /// # Errors
    /// Returns the [`ClientError`] of a request the service refused or could
    /// not answer.
    pub fn through(
        self,
        first: impl FnOnce(&WaitSpec) -> Result<WaitOutcome, ClientError>,
        mut next: impl FnMut(&WaitSpec) -> Result<WaitOutcome, ClientError>,
    ) -> Result<WaitOutcome, ClientError> {
        let deadline = self.limit.map(|limit| Instant::now() + limit);
        let mut outcome = first(&Self::request(self.since, self.until, deadline))?;
        let mut waited = outcome.elapsed();
        while outcome.status() == WaitStatus::Waiting
            && deadline.is_none_or(|deadline| Instant::now() < deadline)
        {
            outcome = next(&Self::request(
                Some(*outcome.cursor()),
                Some(outcome.until().clone()),
                deadline,
            ))?;
            waited = waited.saturating_add(outcome.elapsed());
        }
        Ok(outcome.with_elapsed(waited))
    }

    /// The request that waits for `until` from `since`, at most
    /// [`WAIT_CHUNK`] and never past `deadline`.
    fn request(
        since: Option<OutputCursor>,
        until: Option<WaitCondition>,
        deadline: Option<Instant>,
    ) -> WaitSpec {
        let left = deadline.map_or(WAIT_CHUNK, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        WaitSpec::builder()
            .until(until)
            .since(since)
            .timeout(left.min(WAIT_CHUNK))
            .build()
    }
}

/// How a wait ended, for a person.
#[derive(Clone, Copy, TypedBuilder)]
pub struct WaitRows<'a> {
    /// How it ended.
    outcome: &'a WaitOutcome,
    /// Names what to run next.
    steps: NextSteps<'a>,
    /// What the output lines under it are cut to.
    fit: LineFit,
}

impl WaitRows<'_> {
    /// A `◇` match, a `▲` wait that ran out of time or a `■` failure, what
    /// was waited for and for how long, with the matched line or the run's
    /// last lines dimmed under it, the cursor, and what to run next.
    pub fn report(self) -> Report {
        let elapsed = ElapsedSeconds::from(self.outcome.elapsed());
        let status = self.outcome.status();
        let row = Row::stated(
            RowKind::of_property(status.get_str(WAIT_KIND_PROPERTY)),
            self.outcome.process().to_string(),
            status.get_message().unwrap_or_default(),
            format!("{WAITING_FOR} {} {AFTER} {elapsed}", self.outcome.until()),
        );
        let row = self
            .outcome
            .matched()
            .iter()
            .map(|matched| matched.line().clone())
            .chain(self.outcome.tail().iter().cloned())
            .map(|line| self.fit.fitted(&line))
            .fold(row, Row::with_note);
        let cursor = self.outcome.cursor();
        let name = self.outcome.process();
        let next_step = match status {
            WaitStatus::Matched | WaitStatus::Stopped => None,
            WaitStatus::Waiting => self.steps.keep_waiting(name, self.outcome.until(), *cursor),
            WaitStatus::NotRunning => self.steps.start_it(name),
            WaitStatus::Exited => self.steps.see_output(name),
            WaitStatus::Crashed => self.steps.see_why(name),
            WaitStatus::ReadyTimeout => self.steps.see_why_not_ready(name),
        };
        Report::new(CommandName::Wait.invocation(), vec![
            row,
            Row::unlabeled(RowKind::Plain, format!("{CURSOR_WORD} {cursor}")),
        ])
        .with_next_step(next_step)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, path::PathBuf, thread};

    use muster_domain::{
        project::Project,
        value::{ProcessName, ProjectName, ProjectRoot},
    };
    use muster_protocol::service::{MatchedLine, StateGoal};

    use super::*;
    use crate::cli::rows::row::NOTE_INDENT;

    /// A width every fixture line fits in.
    const WIDE: usize = 100;
    /// A width the fixture's tail lines do not fit in.
    const NARROW: usize = 8;

    /// A wait that ended `status` with its output at `cursor`.
    fn outcome(status: WaitStatus, cursor: u64) -> WaitOutcome {
        WaitOutcome::builder()
            .process(ProcessName::try_new("api").unwrap())
            .status(status)
            .until(WaitCondition::State(StateGoal::Running))
            .cursor(OutputCursor::new(cursor))
            .elapsed(Duration::from_millis(2140))
            .build()
    }

    #[test]
    fn a_wait_continues_from_each_cursor_until_it_ends() {
        let sent = Cell::new(Vec::new());
        let calls = Cell::new(0u64);

        let ended = Waiting::builder()
            .limit(None)
            .build()
            .through(
                |spec| {
                    assert_eq!(*spec.since(), None);
                    Ok(outcome(WaitStatus::Waiting, 10))
                },
                |spec| {
                    let mut seen = sent.take();
                    seen.push(*spec.since());
                    sent.set(seen);
                    calls.set(calls.get() + 1);
                    let status = if calls.get() < 2 {
                        WaitStatus::Waiting
                    } else {
                        WaitStatus::Matched
                    };
                    Ok(outcome(status, 10 + calls.get()))
                },
            )
            .unwrap();

        assert_eq!(ended.status(), WaitStatus::Matched);
        assert_eq!(sent.take(), [
            Some(OutputCursor::new(10)),
            Some(OutputCursor::new(11))
        ]);
        assert_eq!(
            ended.elapsed(),
            Duration::from_millis(3 * 2140),
            "elapsed counts every request"
        );
    }

    #[test]
    fn a_limit_ends_the_wait_as_waiting() {
        let ended = Waiting::builder()
            .limit(Some(Duration::from_millis(1)))
            .build()
            .through(
                |spec| {
                    assert!(*spec.timeout() <= Duration::from_millis(1));
                    thread::sleep(Duration::from_millis(5));
                    Ok(outcome(WaitStatus::Waiting, 0))
                },
                |_| panic!("the limit passed"),
            )
            .unwrap();

        assert_eq!(ended.status(), WaitStatus::Waiting);
    }

    #[test]
    fn a_failed_wait_shows_the_run_s_last_lines() {
        let crashed = WaitOutcome::builder()
            .process(ProcessName::try_new("api").unwrap())
            .status(WaitStatus::Crashed)
            .until(WaitCondition::Ready)
            .cursor(OutputCursor::new(90))
            .elapsed(Duration::from_millis(1200))
            .tail(vec!["Error: boom".to_string(), "    at main".to_string()])
            .build();
        let matched = WaitOutcome::builder()
            .process(ProcessName::try_new("api").unwrap())
            .status(WaitStatus::Matched)
            .until(WaitCondition::State(StateGoal::Running))
            .matched(Some(
                MatchedLine::builder()
                    .line("Listening on :3000".to_string())
                    .at(OutputCursor::new(4))
                    .build(),
            ))
            .cursor(OutputCursor::new(30))
            .elapsed(Duration::from_millis(5))
            .build();
        let timed_out = outcome(WaitStatus::Waiting, 120);
        let shop = Project::builder()
            .root(ProjectRoot::try_new(PathBuf::from("/home/me/shop")).unwrap())
            .name(ProjectName::try_new("shop").unwrap())
            .build();

        insta::assert_snapshot!(format!(
            "{}\n---\n{}\n---\n{}",
            WaitRows::builder()
                .outcome(&crashed)
                .steps(NextSteps::new(None, None))
                .fit(LineFit::of_width(WIDE))
                .build()
                .report()
                .plain(),
            WaitRows::builder()
                .outcome(&matched)
                .steps(NextSteps::new(None, None))
                .fit(LineFit::of_width(WIDE))
                .build()
                .report()
                .plain(),
            WaitRows::builder()
                .outcome(&timed_out)
                .steps(NextSteps::new(Some(&shop), None))
                .fit(LineFit::of_width(WIDE))
                .build()
                .report()
                .plain()
        ));
        assert!(
            WaitRows::builder()
                .outcome(&crashed)
                .steps(NextSteps::new(Some(&shop), None))
                .fit(LineFit::of_width(WIDE))
                .build()
                .report()
                .plain()
                .ends_with("Run muster logs -p shop api to see why it failed.")
        );
        let last = |status| {
            WaitRows::builder()
                .outcome(&outcome(status, 0))
                .steps(NextSteps::new(None, None))
                .fit(LineFit::of_width(WIDE))
                .build()
                .report()
                .plain()
                .lines()
                .last()
                .map(str::to_string)
        };
        assert_eq!(
            last(WaitStatus::NotRunning).as_deref(),
            Some("Run muster start api to start it.")
        );
        assert_eq!(
            last(WaitStatus::Exited).as_deref(),
            Some("Run muster logs api to see what it printed.")
        );
        assert_eq!(
            last(WaitStatus::ReadyTimeout).as_deref(),
            Some("Run muster logs api to see why it is not ready.")
        );
        assert!(
            WaitRows::builder()
                .outcome(&crashed)
                .steps(NextSteps::new(None, None))
                .fit(LineFit::of_width(NARROW))
                .build()
                .report()
                .plain()
                .lines()
                .filter(|line| line.starts_with(NOTE_INDENT))
                .all(|line| line.chars().count() <= NARROW + NOTE_INDENT.len()),
            "a tail line is cut to the width"
        );
    }
}
