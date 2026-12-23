use muster_client::open::attach_hint;
use muster_domain::{
    pty::ExitOutcome,
    value::{ProcessName, ProjectRoot},
};

use crate::cli::session::signals::ending_signal::EndingSignal;

/// Opens the line after a detach, before the process's name.
const DETACHED_FROM: &str = "detached from";
/// Follows the command that attaches again in the line after a detach.
const ATTACH_AGAIN: &str = "attaches again";
/// Follows the process's name in the line after it exited while attached.
const EXITED: &str = "exited";
/// Marks an exit that failed.
const FAILED: &str = "failed";

/// How a `muster attach` session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachEnd {
    /// The person pressed the detach key, or the terminal closed its input;
    /// the process keeps running.
    Detached,
    /// The process exited.
    Exited(ExitOutcome),
    /// A signal ended the client; the process keeps running.
    Signalled(EndingSignal),
}

impl AttachEnd {
    /// The line `muster attach` prints once the terminal is given back: that
    /// it detached and how to attach again to `name` of the project at
    /// `root`, as `read_only` as before, or how the process exited. A signal
    /// that ended the client leaves nothing to say.
    pub fn closing_line(
        &self,
        root: &ProjectRoot,
        name: &ProcessName,
        read_only: bool,
    ) -> Option<String> {
        match self {
            Self::Detached => Some(format!(
                "{DETACHED_FROM} {name}; `{}` {ATTACH_AGAIN}",
                attach_hint(root, name, read_only)
            )),
            Self::Exited(ExitOutcome::Succeeded) => Some(format!("{name} {EXITED}")),
            Self::Exited(outcome) => Some(format!("{name} {EXITED} ({FAILED}, {outcome})")),
            Self::Signalled(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::pty::ExitCause;

    use super::*;
    use crate::cli::status::testing::*;

    /// The line after an attach says it detached or how the process exited,
    /// and nothing after a signal ended the client.
    #[test]
    fn an_attach_ends_with_what_became_of_it() {
        let api = name("api");
        let shop = ProjectRoot::try_new(PathBuf::from("/srv/my shop")).unwrap();
        let line = |end: AttachEnd| end.closing_line(&shop, &api, false);

        assert_eq!(
            line(AttachEnd::Detached).as_deref(),
            Some(
                "detached from api; `muster --project '/srv/my shop' attach -- api` attaches again"
            )
        );
        let dashed = name("-dev server");
        let again = AttachEnd::Detached
            .closing_line(&shop, &dashed, true)
            .unwrap();
        let command = again.split('`').nth(1).unwrap();
        assert_eq!(shlex::split(command).unwrap(), vec![
            "muster",
            "--project",
            "/srv/my shop",
            "attach",
            "--read-only",
            "--",
            "-dev server"
        ]);
        assert_eq!(
            line(AttachEnd::Exited(ExitOutcome::Succeeded)).as_deref(),
            Some("api exited")
        );
        assert_eq!(
            line(AttachEnd::Exited(ExitOutcome::Failed(ExitCause::Status(2)))).as_deref(),
            Some("api exited (failed, exit 2)")
        );
        assert_eq!(
            line(AttachEnd::Exited(ExitOutcome::FAILED_UNKNOWN)).as_deref(),
            Some("api exited (failed, no exit status)")
        );
        assert_eq!(line(AttachEnd::Signalled(EndingSignal::Hangup)), None);
    }
}
