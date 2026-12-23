use clap::Subcommand;
use muster_domain::coordination::TodoStatus;

/// Todo actions under `muster todo`. Absent, todos are listed.
#[derive(Subcommand)]
pub enum TodoCommand {
    /// Add a new pending todo.
    Add {
        /// What the task is.
        title: String,
        /// Id of a todo this one depends on (repeatable).
        #[arg(long = "dep")]
        deps: Vec<String>,
    },
    /// Set a todo's status: pending, in-progress, or done.
    Status {
        /// Todo id.
        id: String,
        /// New status.
        status: TodoStatus,
        /// Change it even though an agent holds it.
        #[arg(long)]
        force: bool,
    },
    /// Link a todo to an issue, whose comments its ledger entries become.
    ///
    /// Needs a tracker, which `muster tracker connect` sets up. Intents,
    /// decisions and handovers already recorded on the todo are sent too.
    Link {
        /// Todo id.
        id: String,
        /// The key of an existing issue, such as ENG-123.
        issue: String,
    },
    /// Unlink a todo from its issue; comments already sent stay.
    Unlink {
        /// Todo id.
        id: String,
    },
    /// Delete a todo by id.
    Rm {
        /// Todo id.
        id: String,
        /// Delete it even though an agent holds it.
        #[arg(long)]
        force: bool,
    },
}
