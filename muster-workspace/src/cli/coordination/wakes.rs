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
    /// The global --project as given, which the machine-wide log refuses.
    project: Option<&'a str>,
}

impl<'a> WakesRun<'a> {
    /// A run listing at most `limit` wakes from `mailbox`, `project` being
    /// the global --project as given.
    pub fn new(mailbox: &'a dyn Mailbox, limit: PageSize, project: Option<&'a str>) -> Self {
        Self {
            mailbox,
            limit,
            project,
        }
    }

    /// Lists the newest wakes, each as its recipient and how far it got;
    /// its JSON is the same list.
    ///
    /// # Errors
    /// Returns [`CliError::Usage`] for --project, and [`CliError`] when the
    /// log cannot be read.
    pub fn run(self) -> Result<Answer, CliError> {
        if self.project.is_some() {
            return Err(CliError::Usage(WakesWords::MachineWide.to_string()));
        }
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

#[cfg(test)]
mod tests {
    use muster_domain::coordination::{AgentId, Reach, testing::FakeMailbox};

    use super::*;

    /// A mailbox whose log holds one wake.
    fn logged() -> FakeMailbox {
        let mailbox = FakeMailbox::default();
        mailbox
            .record_wake(
                &AgentId::exactly("bob").unwrap(),
                Reach::Prompted,
                WakeAttempt::Send,
            )
            .unwrap();
        mailbox
    }

    /// A wake's time is written in JSON as every other listing writes one.
    #[test]
    fn a_wake_is_dated_as_other_listings_are() {
        let mailbox = logged();
        let at = mailbox.recent_wakes(1).unwrap()[0].at().to_wire();

        let answer = WakesRun::new(&mailbox, PageSize::default(), None)
            .run()
            .unwrap();

        assert_eq!(answer.json()["wakes"][0]["at"], at);
    }

    /// The log is the machine's, so a named project is refused rather than
    /// ignored.
    #[test]
    fn a_named_project_is_refused() {
        let mailbox = logged();
        let run = WakesRun::new(&mailbox, PageSize::default(), Some("shop")).run();

        assert!(matches!(run, Err(CliError::Usage(_))));
    }
}
