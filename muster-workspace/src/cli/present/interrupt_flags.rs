use std::{
    io,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

use muster_os::signal_hold::catch_ending_signals;
use signal_hook::{consts::SIGINT, flag::register};

/// What `SIGINT` drives once a guard first armed it: whether one arrived,
/// and how many guards are armed.
pub(super) struct Flags {
    /// Set by each `SIGINT`.
    pub(super) interrupted: Arc<AtomicBool>,
    /// Guards alive now; only the first clears the flag, so a prompt's guard
    /// inside a spinner's never clears the spinner's pending interrupt.
    pub(super) armed: Mutex<usize>,
}

impl Flags {
    /// Catches the ending signals and registers the flag `SIGINT` sets.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a handler that could not be registered.
    pub(super) fn register() -> io::Result<Self> {
        catch_ending_signals()?;
        let flags = Self {
            interrupted: Arc::new(AtomicBool::new(false)),
            armed: Mutex::new(0),
        };
        register(SIGINT, Arc::clone(&flags.interrupted))?;
        Ok(flags)
    }
}
