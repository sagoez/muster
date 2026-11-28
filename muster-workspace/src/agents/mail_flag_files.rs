use std::{
    fs,
    path::{Path, PathBuf},
};

use muster_domain::{coordination::AgentId, port::MailFlags};
use muster_os::private_subdir::PrivateSubdir;
use rustix::fs::{Mode, OFlags, open};

/// The folder under the runtime folder that holds every agent's mail flag.
const MAIL_DIR: &str = "mail";
/// What follows the hex of an agent's id in its flag's file name.
const FLAG_SUFFIX: &str = ".flag";
/// Mode of a flag file: its owner's alone.
const FLAG_FILE_MODE: Mode = Mode::RUSR.union(Mode::WUSR);

/// The mail flags, one empty file per agent with mail waiting, under
/// `<runtime dir>/mail/`: `<agent id as lowercase hex>.flag`, so ids that
/// differ only in case keep their own flags on a filesystem that ignores
/// case, and no id, `..` included, names anything but a file there. Only a
/// folder this user alone may enter is used, so another user can neither
/// raise nor read a flag.
#[derive(Debug, Clone)]
pub struct MailFlagFiles {
    /// The mail folder in the runtime folder.
    folder: PrivateSubdir,
}

impl MailFlagFiles {
    /// The mail flags under `runtime_dir`, the service socket's folder.
    pub fn under(runtime_dir: &Path) -> Self {
        Self {
            folder: PrivateSubdir::under(runtime_dir, MAIL_DIR),
        }
    }

    /// The flag file of `agent`.
    fn path(&self, agent: &AgentId) -> PathBuf {
        let mut name: String = agent
            .as_ref()
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        name.push_str(FLAG_SUFFIX);
        self.folder.dir().join(name)
    }
}

impl MailFlags for MailFlagFiles {
    /// Created without following a link, so a planted one is never written
    /// through.
    fn raise(&self, agent: &AgentId) -> bool {
        self.folder.ready().is_ok()
            && open(
                self.path(agent),
                OFlags::WRONLY | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                FLAG_FILE_MODE,
            )
            .is_ok()
    }

    /// Removing the file is the one atomic step, so of two hooks lowering
    /// it at once only one sees it raised.
    fn lower(&self, agent: &AgentId) -> bool {
        self.folder.is_private().unwrap_or(false) && fs::remove_file(self.path(agent)).is_ok()
    }

    /// Read without following a link, so a planted one never reads as mail.
    fn is_raised(&self, agent: &AgentId) -> bool {
        self.folder.is_private().unwrap_or(false)
            && fs::symlink_metadata(self.path(agent)).is_ok_and(|meta| meta.is_file())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};

    use muster_os::test_scratch::SHARED_DIR_MODE;
    use tempfile::TempDir;

    use super::*;

    /// The runtime folder each test uses, made by the first raise.
    const RUNTIME: &str = "run";

    /// The flags under a runtime folder in `scratch` not made yet.
    fn flags(scratch: &TempDir) -> MailFlagFiles {
        MailFlagFiles::under(&scratch.path().join(RUNTIME))
    }

    /// The agent id `raw`.
    fn agent(raw: &str) -> AgentId {
        AgentId::parse(raw).unwrap()
    }

    /// A raised flag is lowered once; another agent's flag is its own.
    #[test]
    fn a_raised_flag_lowers_once() {
        let scratch = TempDir::new().unwrap();
        let flags = flags(&scratch);

        assert!(!flags.lower(&agent("herdr-pane-3")));
        assert!(flags.raise(&agent("herdr-pane-3")));
        assert!(flags.raise(&agent("herdr-pane-3")));

        assert!(!flags.lower(&agent("reviewer")));
        assert!(flags.lower(&agent("herdr-pane-3")));
        assert!(!flags.lower(&agent("herdr-pane-3")));
    }

    /// A dotted id names a file in the mail folder, never a folder above.
    #[test]
    fn a_dotted_id_stays_in_the_mail_folder() {
        let scratch = TempDir::new().unwrap();
        let flags = flags(&scratch);
        let dotted = agent("..");

        assert!(flags.raise(&dotted));

        assert_eq!(
            flags.path(&dotted).parent(),
            Some(flags.folder.dir().as_path())
        );
        assert!(flags.lower(&dotted));
    }

    /// Ids that differ only in case name different files, which a
    /// filesystem that ignores case still keeps apart.
    #[test]
    fn ids_differing_in_case_keep_their_own_flags() {
        let scratch = TempDir::new().unwrap();
        let flags = flags(&scratch);
        let (upper, lower) = (agent("Bob"), agent("bob"));

        let (upper_file, lower_file) = (flags.path(&upper), flags.path(&lower));

        assert_ne!(
            upper_file.to_string_lossy().to_lowercase(),
            lower_file.to_string_lossy().to_lowercase()
        );
        assert!(flags.raise(&upper));
        assert!(!flags.lower(&lower));
        assert!(flags.is_raised(&upper));
    }

    /// No flag is raised or lowered in a mail folder others may enter.
    #[test]
    fn a_loose_mail_folder_holds_no_flag() {
        let scratch = TempDir::new().unwrap();
        let flags = flags(&scratch);
        assert!(flags.raise(&agent("reviewer")));
        fs::set_permissions(flags.folder.dir(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        assert!(!flags.raise(&agent("builder")));
        assert!(!flags.lower(&agent("reviewer")));
    }
}
