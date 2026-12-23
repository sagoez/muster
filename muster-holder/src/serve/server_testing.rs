//! What the holder server's tests and their fixtures share: bounds, the test
//! child's request and a scratch directory.

use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::Path,
    time::Duration,
};

use muster_domain::{
    color_scheme::ColorScheme,
    pty::{SpawnRequest, testing::size},
};
use muster_os::{private_dir::PRIVATE_DIR_MODE, test_scratch::short_scratch};
use tempfile::TempDir;

use crate::fixture::testing::test_request;

/// First-supervisor deadline of a test holder: past any test's length, so
/// only the deadline test ever reaches one.
pub(crate) const SUPERVISOR_DEADLINE: Duration = Duration::from_secs(60);
/// Prefix of every test scratch directory.
const SCRATCH_PREFIX: &str = "mh-";
/// Initial PTY rows of every test child.
pub(super) const ROWS: u16 = 24;
/// Initial PTY cols of every test child.
pub(super) const COLS: u16 = 80;
/// Scrollback the test holder keeps.
pub(crate) const SCROLLBACK: usize = 100;
/// Directory the holder creates for its socket inside the scratch dir.
pub(crate) const SOCKET_DIR: &str = "sock";
/// File name of the test holder's socket.
pub(crate) const SOCKET_FILE: &str = "h.sock";
/// Pid the fake handle reports.
#[cfg(test)]
pub(crate) const FAKE_PID: u32 = 4242;
/// Why the fake handle refuses a resize.
#[cfg(test)]
pub(crate) const RESIZE_REFUSED: &str = "resize refused";

/// A request to run `command` as `dev server` of the project at `dir`,
/// whose terminal answers color queries from `color_scheme`.
pub(crate) fn request(dir: &Path, command: &str, color_scheme: ColorScheme) -> SpawnRequest {
    let request = test_request("dev server", command, Some(dir.to_path_buf()), None);
    SpawnRequest::builder()
        .process(request.process().clone())
        .command(request.command().clone())
        .project(request.project().clone())
        .size(size(ROWS, COLS))
        .scrollback(SCROLLBACK)
        .log_max_size(request.log_max_size())
        .color_scheme(color_scheme)
        .stop(request.stop())
        .build()
}

/// A scratch directory under a short root, private as the folder that holds
/// every socket folder must be, removed even when a test panics.
pub(crate) fn scratch() -> TempDir {
    let scratch = short_scratch(SCRATCH_PREFIX);
    fs::set_permissions(scratch.path(), Permissions::from_mode(PRIVATE_DIR_MODE)).unwrap();
    scratch
}
