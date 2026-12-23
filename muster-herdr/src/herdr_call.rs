use std::{ffi::OsString, path::Path, process::Command, time::Duration};

use muster_domain::terminal_workspace::HERDR_SOCKET_ENV;
use muster_os::{
    bounded_child::{ChildBounds, ChildFailure},
    signal_hold::catch_ending_signals,
};

use super::herdr_failure::HerdrFailure;

/// The most bytes muster reads of what herdr prints on either stream.
const MAX_REPLY_BYTES: u64 = 1024 * 1024;

/// Runs `program` with `args` against the herdr server whose socket is
/// `server`, or else the one its environment names, and returns what it
/// printed on stdout once it exits 0, all within `timeout`. The child leads
/// a process group of its own, which muster tracks while it waits: past
/// `timeout` the whole group
/// is killed and the child reaped before this returns, so a hung herdr costs
/// at most `timeout` and leaves nothing behind, and an ending signal or a
/// closed MCP client kills the group as muster exits.
///
/// # Errors
/// Returns a [`HerdrFailure`] for a binary that would not start or could not
/// be tracked, a run past `timeout`, output past [`MAX_REPLY_BYTES`] or not
/// UTF-8, or an unsuccessful exit.
pub(super) fn call(
    program: &Path,
    args: &[OsString],
    server: Option<&Path>,
    timeout: Duration,
) -> Result<String, HerdrFailure> {
    // Without the handlers the group is still killed at the timeout and when
    // an MCP client closes; only a signal would leave it behind.
    let _ = catch_ending_signals();
    let mut command = Command::new(program);
    if let Some(server) = server {
        command.env(HERDR_SOCKET_ENV, server);
    }
    let (status, stdout, stderr) = ChildBounds::builder()
        .timeout(timeout)
        .max_bytes(MAX_REPLY_BYTES)
        .build()
        .run(command.args(args))
        .map_err(|failure| match failure {
            ChildFailure::Spawn(source) => HerdrFailure::Spawn {
                program: program.to_path_buf(),
                source,
            },
            ChildFailure::TimedOut => HerdrFailure::TimedOut(timeout),
            ChildFailure::Wait(error) => HerdrFailure::Wait(error),
        })?
        .into_parts();
    if status.success() {
        stdout.map_err(HerdrFailure::Unreadable)
    } else {
        Err(HerdrFailure::Exited {
            status,
            stderr: stderr.unwrap_or_default(),
        })
    }
}
