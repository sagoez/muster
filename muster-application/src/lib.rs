//! muster's use cases: stack editing, stack sync, the workspace beside the
//! caller, process lifecycle and the mail agents send each other, each
//! reaching the world only through the domain's ports.

#[cfg(test)]
mod editor_fakes;
#[cfg(test)]
mod editor_fixtures;
#[cfg(test)]
mod editor_step;
mod enclosure;
mod exit_decision;
mod mail_check;
mod mail_room;
mod process_lifecycle;
mod stack_editor;
mod stack_sync;
mod workspace;

pub use enclosure::*;
pub use exit_decision::*;
pub use mail_check::*;
pub use mail_room::*;
pub use process_lifecycle::*;
pub use stack_editor::*;
pub use stack_sync::*;
pub use workspace::*;
