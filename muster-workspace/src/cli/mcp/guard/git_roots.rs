use std::{
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::cli::mcp::guard::shell::shell_scan::{GIT, GIT_DIR_FLAG};

/// How long all the gits finding checkouts' roots may run together before
/// the one still running is killed, inside the guard's own deadline.
const GIT_DEADLINE: Duration = Duration::from_secs(2);
/// How often a git is checked for having ended.
const GIT_POLL: Duration = Duration::from_millis(10);
/// The git command printing the working tree's root.
const SHOW_TOPLEVEL: [&str; 2] = ["rev-parse", "--show-toplevel"];
/// Variables that would point git at another repository than the folder's.
const GIT_LOCATION_ENV: [&str; 2] = ["GIT_DIR", "GIT_WORK_TREE"];
/// Variables keeping that git from taking locks or asking for anything.
const GIT_QUIET_ENV: [(&str, &str); 2] =
    [("GIT_OPTIONAL_LOCKS", "0"), ("GIT_TERMINAL_PROMPT", "0")];
/// Ends git's output line.
const LINE_END: u8 = b'\n';

/// The search for the checkouts one call touches, its gits sharing one
/// deadline.
#[derive(Clone, Copy, Debug)]
pub struct GitRoots {
    /// When the git still running is killed, and no other starts.
    deadline: Instant,
}

impl GitRoots {
    /// A search starting now.
    pub fn start() -> Self {
        Self {
            deadline: Instant::now() + GIT_DEADLINE,
        }
    }

    /// The root of the git working tree holding `dir`, or none outside one,
    /// when git cannot run, or past the deadline, when git is killed.
    pub fn holding(&self, dir: &Path) -> Option<PathBuf> {
        if Instant::now() >= self.deadline {
            return None;
        }
        let mut command = Command::new(GIT);
        command
            .arg(GIT_DIR_FLAG)
            .arg(dir)
            .args(SHOW_TOPLEVEL)
            .envs(GIT_QUIET_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for name in GIT_LOCATION_ENV {
            command.env_remove(name);
        }
        let mut child = command.spawn().ok()?;
        loop {
            if child.try_wait().ok()?.is_some() {
                break;
            }
            if Instant::now() >= self.deadline {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            thread::sleep(GIT_POLL);
        }
        let output = child.wait_with_output().ok()?;
        if !output.status.success() {
            return None;
        }
        let mut root = output.stdout;
        if root.last() == Some(&LINE_END) {
            root.pop();
        }
        (!root.is_empty()).then(|| PathBuf::from(OsString::from_vec(root)))
    }
}
