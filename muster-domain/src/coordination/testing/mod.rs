//! Coordination fakes other crates' tests share.

mod fake_agent_markers;
mod fake_mail_flags;
mod fake_mail_images;
mod fake_mailbox;
mod fake_pane_occupant;
mod guarded;
mod no_env;
mod recording_notice;
mod recording_retry;
mod recording_waker;
mod tracking;

pub use fake_agent_markers::*;
pub use fake_mail_flags::*;
pub use fake_mail_images::*;
pub use fake_mailbox::*;
pub use fake_pane_occupant::*;
pub use no_env::*;
pub use recording_notice::*;
pub use recording_retry::*;
pub use recording_waker::*;
pub use tracking::*;
