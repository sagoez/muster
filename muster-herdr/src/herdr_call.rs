use std::{
    ffi::OsString,
    io::{self, Read},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, bounded};
use muster_domain::{terminal_workspace::HERDR_SOCKET_ENV, value::Pid};
use muster_os::{
    bounded_read::read_capped, child_group::ChildGroup, signal_hold::catch_ending_signals,
    signal_target::SignalTarget,
};
use rustix::process::Signal;

use super::herdr_failure::HerdrFailure;

/// The most bytes muster reads of what herdr prints on either stream.
const MAX_REPLY_BYTES: u64 = 1024 * 1024;
/// How often a herdr that closed its output is checked for having exited.
const EXIT_POLL: Duration = Duration::from_millis(10);
/// Puts the child in a process group of its own, which it leads.
const OWN_GROUP: i32 = 0;
/// Why a stream's reader ended without an answer.
const READER_LOST: &str = "the reader of herdr's output stopped";
/// Why a started herdr was stopped before it was asked anything.
const UNTRACKED: &str = "muster is exiting or already waits on too many herdr calls";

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
    let deadline = Instant::now() + timeout;
    let spawn_failed = |source| HerdrFailure::Spawn {
        program: program.to_path_buf(),
        source,
    };
    // Without the handlers the group is still killed at the timeout and when
    // an MCP client closes; only a signal would leave it behind.
    let _ = catch_ending_signals();
    let mut command = Command::new(program);
    if let Some(server) = server {
        command.env(HERDR_SOCKET_ENV, server);
    }
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(OWN_GROUP)
        .spawn()
        .map_err(spawn_failed)?;
    let Some(_tracked) = Pid::try_new(child.id()).ok().and_then(ChildGroup::track) else {
        stop(&mut child);
        return Err(spawn_failed(io::Error::other(UNTRACKED)));
    };
    let stdout = child.stdout.take().map(drained);
    let stderr = child.stderr.take().map(drained);
    let (Some(stdout), Some(stderr)) = (stdout, stderr) else {
        stop(&mut child);
        return Err(spawn_failed(io::Error::other(READER_LOST)));
    };
    let Some(stdout) = answer_by(&stdout, deadline) else {
        stop(&mut child);
        return Err(HerdrFailure::TimedOut(timeout));
    };
    let Some(stderr) = answer_by(&stderr, deadline) else {
        stop(&mut child);
        return Err(HerdrFailure::TimedOut(timeout));
    };
    let status = exit_by(&mut child, deadline, timeout)?;
    if status.success() {
        stdout.map_err(HerdrFailure::Unreadable)
    } else {
        Err(HerdrFailure::Exited {
            status,
            stderr: stderr.unwrap_or_default(),
        })
    }
}

/// Reads `pipe` on a thread of its own, up to [`MAX_REPLY_BYTES`] and then
/// to its end, so herdr never blocks on a full pipe; the text comes back on
/// the returned channel.
fn drained(mut pipe: impl Read + Send + 'static) -> Receiver<io::Result<String>> {
    let (sent, read) = bounded(1);
    thread::spawn(move || {
        let text = read_capped(&mut pipe, MAX_REPLY_BYTES);
        let drained = io::copy(&mut pipe, &mut io::sink());
        let _ = sent.send(drained.and(text));
    });
    read
}

/// What `reader` read, once it reaches its pipe's end before `deadline`;
/// none past it.
fn answer_by(
    reader: &Receiver<io::Result<String>>,
    deadline: Instant,
) -> Option<io::Result<String>> {
    match reader.recv_deadline(deadline) {
        Ok(text) => Some(text),
        Err(error) if error.is_disconnected() => Some(Err(io::Error::other(READER_LOST))),
        Err(_) => None,
    }
}

/// How `child` exited, once it does before `deadline`; past it, the child is
/// stopped and reaped.
///
/// # Errors
/// Returns [`HerdrFailure::TimedOut`] past `deadline`, or
/// [`HerdrFailure::Wait`] when the child cannot be waited on.
fn exit_by(
    child: &mut Child,
    deadline: Instant,
    timeout: Duration,
) -> Result<ExitStatus, HerdrFailure> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {},
            Err(error) => {
                stop(child);
                return Err(HerdrFailure::Wait(error));
            },
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            stop(child);
            return Err(HerdrFailure::TimedOut(timeout));
        }
        thread::sleep(EXIT_POLL.min(left));
    }
}

/// Kills `child`'s whole process group, so nothing it started outlives it
/// or holds its pipes open, then reaps it.
fn stop(child: &mut Child) {
    let group = Pid::try_new(child.id()).map(SignalTarget::Group);
    if !group.is_ok_and(|group| group.send(Signal::KILL).is_ok()) {
        let _ = child.kill();
    }
    let _ = child.wait();
}
