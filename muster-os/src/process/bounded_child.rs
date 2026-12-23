//! A short helper program run to its end: bounded in time and output, and
//! killed with all it started once it runs too long.

use std::{
    io::{self, Read},
    os::unix::process::CommandExt,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, sync_channel},
    thread,
    time::{Duration, Instant},
};

use getset::Getters;
use muster_domain::value::Pid;
use rustix::process::Signal;
use thiserror::Error;
use typed_builder::TypedBuilder;

use crate::{bounded_read::read_capped, child_group::ChildGroup, signal_target::SignalTarget};

/// How often a child that closed its output is checked for having exited.
const EXIT_POLL: Duration = Duration::from_millis(10);
/// Puts the child in a process group of its own, which it leads.
const OWN_GROUP: i32 = 0;
/// Why a stream's reader ended without an answer.
const READER_LOST: &str = "the reader of its output stopped";
/// Why a started child was stopped before it was read.
const UNTRACKED: &str = "muster is exiting or already waits on too many calls";

/// What a child is allowed.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct ChildBounds {
    /// How long it may run.
    timeout: Duration,
    /// The most bytes it may print on either stream.
    max_bytes: u64,
}

/// What a child that ended in time left.
#[derive(Debug, TypedBuilder)]
pub struct EndedChild {
    /// How it exited.
    status: ExitStatus,
    /// What it printed on stdout, an error past the bound or not UTF-8.
    stdout: io::Result<String>,
    /// What it printed on stderr, under the same bound.
    stderr: io::Result<String>,
}

/// A child that ended in time without success.
#[derive(Debug, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct FailedChild {
    /// How it exited.
    status: ExitStatus,
    /// What it printed on stderr, empty when that does not read.
    stderr: String,
}

/// Why a child gave nothing.
#[derive(Debug, Error)]
pub enum ChildFailure {
    /// It would not start, or could not be tracked.
    #[error("it would not start: {0}")]
    Spawn(io::Error),
    /// It ran past its time and was killed.
    #[error("it ran past its time")]
    TimedOut,
    /// It could not be waited on.
    #[error("it could not be waited on: {0}")]
    Wait(io::Error),
}

impl EndedChild {
    /// What it printed on stdout, itself an error past the bound or not
    /// UTF-8.
    ///
    /// # Errors
    /// Returns a [`FailedChild`] when it did not exit with success.
    pub fn into_output(self) -> Result<io::Result<String>, FailedChild> {
        if self.status.success() {
            Ok(self.stdout)
        } else {
            Err(FailedChild {
                status: self.status,
                stderr: self.stderr.unwrap_or_default(),
            })
        }
    }
}

impl ChildBounds {
    /// Runs `command` with no input and waits for it to end. It leads a
    /// process group of its own, tracked while it runs: past its time the
    /// whole group is killed and the child reaped before this returns, so a
    /// hung program costs at most that and leaves nothing behind.
    ///
    /// # Errors
    /// Returns a [`ChildFailure`] when it does not start, cannot be tracked
    /// or waited on, or runs past its time.
    pub fn run(self, command: &mut Command) -> Result<EndedChild, ChildFailure> {
        let deadline = Instant::now() + self.timeout;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(OWN_GROUP)
            .spawn()
            .map_err(ChildFailure::Spawn)?;
        let Some(_tracked) = Pid::try_new(child.id()).ok().and_then(ChildGroup::track) else {
            stop(&mut child);
            return Err(ChildFailure::Spawn(io::Error::other(UNTRACKED)));
        };
        let ended = self.ended_by(&mut child, deadline);
        if ended.is_err() {
            stop(&mut child);
        }
        ended
    }

    /// What `child` left, once it closes its output and exits before
    /// `deadline`.
    ///
    /// # Errors
    /// Returns a [`ChildFailure`], leaving the child to be stopped.
    fn ended_by(self, child: &mut Child, deadline: Instant) -> Result<EndedChild, ChildFailure> {
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(ChildFailure::Spawn(io::Error::other(READER_LOST)));
        };
        let (stdout, stderr) = (self.drained(stdout), self.drained(stderr));
        let stdout = answer_by(&stdout, deadline)?;
        let stderr = answer_by(&stderr, deadline)?;
        Ok(EndedChild::builder()
            .status(exit_by(child, deadline)?)
            .stdout(stdout)
            .stderr(stderr)
            .build())
    }

    /// Reads `pipe` on a thread of its own, up to the bound and then to its
    /// end, so the child never blocks on a full pipe; the text comes back on
    /// the returned channel.
    fn drained(self, mut pipe: impl Read + Send + 'static) -> Receiver<io::Result<String>> {
        let (sent, read) = sync_channel(1);
        thread::spawn(move || {
            let text = read_capped(&mut pipe, self.max_bytes);
            let drained = io::copy(&mut pipe, &mut io::sink());
            let _ = sent.send(drained.and(text));
        });
        read
    }
}

/// What `reader` read, once it reaches its pipe's end before `deadline`.
///
/// # Errors
/// Returns [`ChildFailure::TimedOut`] past `deadline`.
fn answer_by(
    reader: &Receiver<io::Result<String>>,
    deadline: Instant,
) -> Result<io::Result<String>, ChildFailure> {
    match reader.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(text) => Ok(text),
        Err(RecvTimeoutError::Disconnected) => Ok(Err(io::Error::other(READER_LOST))),
        Err(RecvTimeoutError::Timeout) => Err(ChildFailure::TimedOut),
    }
}

/// How `child` exited, once it does before `deadline`.
///
/// # Errors
/// Returns [`ChildFailure::TimedOut`] past `deadline`, or
/// [`ChildFailure::Wait`] when the child cannot be waited on.
fn exit_by(child: &mut Child, deadline: Instant) -> Result<ExitStatus, ChildFailure> {
    loop {
        if let Some(status) = child.try_wait().map_err(ChildFailure::Wait)? {
            return Ok(status);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ChildFailure::TimedOut);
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
