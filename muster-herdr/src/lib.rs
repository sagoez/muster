//! The terminal workspace and mail waker ports over the herdr CLI: each call
//! runs the installed `herdr` binary as a short, bounded child and reads its
//! answer.

mod agent_verb;
mod empty_prompt;
#[cfg(test)]
mod fake_herdr;
mod herdr_call;
mod herdr_failure;
mod herdr_mail_waker;
mod herdr_pane_occupant;
mod herdr_workspace;
mod pane_verb;
mod pane_wake;
mod reply;
mod typed_line;

pub use herdr_mail_waker::*;
pub use herdr_pane_occupant::*;
pub use herdr_workspace::*;
