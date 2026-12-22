use muster_client::{PageSize, WakeLog};
use muster_domain::{
    coordination::{WakeAttempt, WakeRecord},
    port::Mailbox,
};
use muster_protocol::wire::WireForm;

use crate::cli::{
    coordination::wakes_words::WakesWords,
    failure::error::CliError,
    rows::{answer::Answer, row::Row, row_kind::RowKind},
};

/// One `muster wakes` run: the newest wakes of agents' mail, so a user can
/// see why mail was or was not read.
pub struct WakesRun<'a> {
    /// Where the wakes are logged.
    mailbox: &'a dyn Mailbox,
    /// How many wakes to list, newest first.
    limit: PageSize,
}

impl<'a> WakesRun<'a> {
    /// A run listing at most `limit` wakes from `mailbox`.
    pub fn new(mailbox: &'a dyn Mailbox, limit: PageSize) -> Self {
        Self { mailbox, limit }
    }

    /// Lists the newest wakes, each as its recipient and how far it got;
    /// its JSON is the same list.
    ///
    /// # Errors
    /// Returns [`CliError`] when the log cannot be read.
    pub fn run(self) -> Result<Answer, CliError> {
        let wakes = self.mailbox.recent_wakes(self.limit.into_inner())?;
        let mut rows: Vec<Row> = wakes.iter().map(Self::row).collect();
        if wakes.is_empty() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                WakesWords::NoWakes.to_string(),
            ));
        }
        Answer::of(rows, &WakeLog::of(&wakes))
    }

    /// The row of one wake: its time, recipient, how far it got, and the
    /// reason when the user was told instead.
    fn row(wake: &WakeRecord) -> Row {
        let reason = wake
            .reach()
            .reason()
            .map(|reason| format!("{}{}", WakesWords::Because, reason.text()))
            .unwrap_or_default();
        let retry = match wake.attempt() {
            WakeAttempt::Send => String::new(),
            WakeAttempt::Retry => WakesWords::Retry.to_string(),
        };
        Row::labeled(
            RowKind::Plain,
            format!(
                "{} {}{reason}{retry}",
                wake.recipient(),
                wake.reach().kind()
            ),
            wake.at().to_wire(),
        )
    }
}
