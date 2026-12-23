//! The unix helpers muster's service, holders, clients and stores share:
//! private state and socket directories, process groups and signals, detached
//! spawns, bounded reads, locks that survive a panic, and text made safe to
//! print.

pub mod clock;
mod files;
pub mod locked;
mod process;
pub mod sanitize;
#[cfg(any(test, feature = "testing"))]
mod testing;

pub use files::{bounded_read, dir_refusal, no_state_dir, path, private_dir, private_subdir};
pub use process::{
    bounded_child, child_group, open_files, process_identity, signal_hold, signal_target, spawn,
};
#[cfg(any(test, feature = "testing"))]
pub use testing::{test_fifo, test_scratch, test_script, test_wait};
