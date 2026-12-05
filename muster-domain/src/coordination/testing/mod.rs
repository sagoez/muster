//! Coordination fakes other crates' tests share.

mod fake_agent_markers;
mod fake_mail_flags;
mod fake_mailbox;
mod guarded;
mod no_env;
mod recording_waker;

pub use fake_agent_markers::*;
pub use fake_mail_flags::*;
pub use fake_mailbox::*;
pub use no_env::*;
pub use recording_waker::*;
