use muster_client::{Action, ActionReport, Outcome, ProcessOutcome, ProcessView};
use muster_domain::{process::ProcessState, pty::ExitOutcome};
use strum::EnumMessage;

use crate::cli::{
    rows::{
        health::Health,
        report::{HINT_SEPARATOR, SUMMARY_SEPARATOR},
        row::Row,
        row_kind::RowKind,
    },
    status::{FailureReason, SupervisedHolder},
};

/// Between the parts of one outcome's detail.
pub(super) const DETAIL_SEPARATOR: &str = ": ";
/// What follows an outcome the command stopped waiting for.
const PS_FOLLOW_UP: &str = "the wait ended first; `muster ps` shows how it ends";
/// Words an outcome's detail may run to on its line; a longer one keeps
/// its first clause there and the rest goes on a dimmed line under it.
const SHORT_DETAIL_WORDS: usize = 4;
/// Opens the pid of a process's running child.
const PID_WORD: &str = "pid";
/// What follows a crash its restart policy is about to retry.
const RESTARTING_FOLLOW_UP: &str = "restarting under its restart policy";
/// What a pause that did not apply says, before the state.
const NOT_PAUSED: &str = "not paused: it is";
/// What a resume that did not apply says, before the state.
const NOT_RESUMED: &str = "not resumed: it is";
/// How a pause or resume that did not apply words a process that ended,
/// when the report does not say whether it was stopped or exited.
const ENDED: &str = "not running";

/// What became of one process in an action's report.
#[derive(Clone, Debug)]
pub(super) struct OutcomeLine<'a> {
    /// What the action did with it.
    process: &'a ProcessOutcome,
    /// The outcome's word.
    word: String,
    /// How its child ended, the pid of one that runs.
    facts: Vec<String>,
    /// The dimmed lines under it: why it was left alone or not started, each
    /// thing supervision said that the words do not already say, and what
    /// frees a port that kept it from starting.
    notes: Vec<String>,
    /// Everything said so far, so no notice repeats it.
    said: Vec<String>,
}

impl<'a> OutcomeLine<'a> {
    /// What became of `process` in `report`.
    pub(super) fn of(report: &ActionReport, process: &'a ProcessOutcome) -> Self {
        let mut line = Self {
            process,
            word: process
                .outcome()
                .get_message()
                .unwrap_or_default()
                .to_string(),
            facts: Vec::new(),
            notes: Vec::new(),
            said: Vec::new(),
        };
        line.say_outcome(report.action());
        line.said.push(line.word.clone());
        line.said.extend(line.facts.iter().cloned());
        line.say_notices(report);
        line.say_freeing_hint(report);
        if let Some(pid) = line.status().and_then(ProcessView::pid) {
            line.facts.push(format!("{PID_WORD} {pid}"));
        }
        line
    }

    /// The row of this line, with why the process failed from `reasons`
    /// under it unless a note already says it.
    pub(super) fn row(mut self, reasons: &[FailureReason]) -> Row {
        let reason = reasons
            .iter()
            .find(|reason| reason.name() == self.process.name())
            .filter(|reason| !self.notes.contains(reason.whole()))
            .map(|reason| reason.text().clone());
        self.notes.extend(reason);
        self.notes.into_iter().fold(
            Row::stated(
                RowKind::from(self.process.outcome()),
                self.process.name().to_string(),
                self.word,
                self.facts.join(SUMMARY_SEPARATOR),
            ),
            Row::with_note,
        )
    }

    /// How the process stood when the action was done.
    fn status(&self) -> Option<&'a ProcessView> {
        self.process.status().as_ref()
    }

    /// Words what `action` did beyond the outcome's own word.
    fn say_outcome(&mut self, action: Action) {
        match self.process.outcome() {
            Outcome::Unchanged => self.say_unchanged(action),
            Outcome::Crashed | Outcome::Exited => self.say_ended(),
            Outcome::StillStarting | Outcome::StillStopping | Outcome::Waiting => {
                self.notes.push(PS_FOLLOW_UP.to_string());
            },
            Outcome::Refused | Outcome::NotStarted | Outcome::Unsupervised => self.say_refused(),
            Outcome::Started
            | Outcome::Restarted
            | Outcome::AlreadyRunning
            | Outcome::Stopped
            | Outcome::WasNotRunning
            | Outcome::StillRunning
            | Outcome::Paused
            | Outcome::AlreadyPaused
            | Outcome::Resumed
            | Outcome::Gone => {},
        }
    }

    /// Words a pause or resume that did not apply, with the state it found.
    fn say_unchanged(&mut self, action: Action) {
        let Some(status) = self.status() else {
            return;
        };
        let words = Self::unchanged_words(action).unwrap_or(&self.word);
        // The report's exit carries no reason, so a process that ended reads
        // only as not running, never as exited or stopped.
        let state = match status.state() {
            ProcessState::Exited => ENDED.to_string(),
            state => Health::from(state).to_string(),
        };
        self.word = format!("{words} {state}");
    }

    /// What a pause or resume that did not apply says before the state.
    fn unchanged_words(action: Action) -> Option<&'static str> {
        match action {
            Action::Pause => Some(NOT_PAUSED),
            Action::Resume => Some(NOT_RESUMED),
            Action::Up
            | Action::Down
            | Action::Start
            | Action::Stop
            | Action::Restart
            | Action::Kill
            | Action::Run
            | Action::Remove => None,
        }
    }

    /// States how the run ended, and whether its policy is starting another.
    fn say_ended(&mut self) {
        let Some(status) = self.status() else {
            return;
        };
        self.facts.extend(
            status
                .last_exit()
                .as_ref()
                .map(|exit| ExitOutcome::from(exit).to_string()),
        );
        if status.state() == ProcessState::Restarting {
            self.facts.push(RESTARTING_FOLLOW_UP.to_string());
        }
    }

    /// Words why the process was left alone: the whole reason when it is a
    /// few words, else its first clause, the rest as a note.
    fn say_refused(&mut self) {
        if let Some(reason) = self.process.reason() {
            self.said.push(reason.clone());
            self.word.clone_from(reason);
        }
        if self.word.split_whitespace().count() <= SHORT_DETAIL_WORDS {
            return;
        }
        if let Some((head, rest)) = self.word.split_once(DETAIL_SEPARATOR) {
            self.notes.push(rest.to_string());
            self.word = head.to_string();
        }
    }

    /// Notes each thing supervision said about the process in `report` that
    /// the line does not already say.
    fn say_notices(&mut self, report: &ActionReport) {
        for notice in report
            .notices()
            .iter()
            .filter(|notice| notice.process().as_ref() == Some(self.process.name()))
        {
            let joined = self.said.join(DETAIL_SEPARATOR);
            if !notice
                .message()
                .split(DETAIL_SEPARATOR)
                .all(|part| joined.contains(part))
            {
                self.said.push(notice.message().clone());
                self.notes.push(notice.message().clone());
            }
        }
    }

    /// Adds what frees the port that kept the process from starting to the
    /// last note.
    fn say_freeing_hint(&mut self, report: &ActionReport) {
        let hint = self
            .process
            .block()
            .as_ref()
            .and_then(SupervisedHolder::of_view)
            .and_then(|holder| holder.freeing_hint(report.project().name()));
        let Some(hint) = hint else {
            return;
        };
        match self.notes.last_mut() {
            Some(last) => last.push_str(&format!("{HINT_SEPARATOR}{hint}")),
            None => self.notes.push(hint),
        }
    }
}
