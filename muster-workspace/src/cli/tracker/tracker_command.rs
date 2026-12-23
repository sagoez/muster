use clap::Subcommand;
use muster_domain::coordination::TrackerKind;

use crate::cli::command_line::args::{TRACKER_KINDS, one_of};

/// Tracker actions under `muster tracker`. Absent, where the project's
/// ledger is sent is shown.
#[derive(Subcommand)]
pub enum TrackerCommand {
    /// Send this project's ledger to a tracker, for the todos linked to its issues.
    ///
    /// Each intent, decision and handover agents record on a linked todo
    /// becomes a comment on the issue, readable by everyone who can read the
    /// issue. Link a todo with `muster todo link`.
    Connect {
        /// The tracker.
        #[arg(value_parser = one_of::<TrackerKind>(&TRACKER_KINDS))]
        kind: TrackerKind,
        /// The Jira Cloud site, such as acme.atlassian.net. Only Jira takes it.
        #[arg(long)]
        site: Option<String>,
        /// The Linear team or Jira project whose issues todos may be linked
        /// to, by the key its issues start with, such as ENG.
        #[arg(long)]
        team: String,
        /// The shell command that prints the tracker's API token.
        ///
        /// Such as `op read op://dev/linear/token`. The service runs it when it
        /// first needs the token and again once the token is rejected. muster
        /// keeps the command, never the token, so do not write the token itself
        /// into it. For Jira it prints `email:token`.
        #[arg(long)]
        token_command: String,
    },
    /// Send again after a pause, once its cause is fixed.
    Resume,
    /// Stop sending the ledger, and unlink every todo.
    ///
    /// Comments already sent stay on their issues.
    Disconnect,
}
