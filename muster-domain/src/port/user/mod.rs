//! Ports that reach the user: notifications, panes beside the caller, and
//! the wake an idle agent gets when mail arrives.

mod mail_waker;
mod notifier;
mod pane_occupant;
mod terminal_workspace;

pub use mail_waker::*;
pub use notifier::*;
pub use pane_occupant::*;
pub use terminal_workspace::*;
