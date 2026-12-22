//! The shapes of herdr's JSON answers muster reads, deserialize-only. Only
//! the three whole answers, a pane's agent status and the codes of a pane
//! gone leave this module; the rest are their parts.

mod agent_session_info;
mod agent_status;
mod error_body;
mod error_reply;
mod gone_code;
mod layout;
mod layout_pane;
mod layout_reply;
mod layout_result;
mod pane_info;
mod pane_rect;
mod pane_reply;
mod pane_result;

pub use agent_status::*;
pub use error_reply::*;
pub use gone_code::*;
pub use layout_reply::*;
pub use pane_reply::*;
