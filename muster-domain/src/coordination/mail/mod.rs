//! Messages one agent sends another, which the recipient's hooks deliver.

mod delivery;
mod mail_arrival;
mod mail_trust;
mod message;
mod message_body;
mod message_body_error;
mod message_kind;
mod notice;
mod notice_reason;
mod outgoing;
mod seen_agent;
mod sent;
mod woken;

pub use delivery::*;
pub use mail_arrival::*;
pub use mail_trust::*;
pub use message::*;
pub use message_body::*;
pub use message_body_error::*;
pub use message_kind::*;
pub use notice::*;
pub use notice_reason::*;
pub use outgoing::*;
pub use seen_agent::*;
pub use sent::*;
pub use woken::*;
