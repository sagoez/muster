//! `muster mcp inbox`: the hook that shows an agent the messages other
//! agents sent it, read from its hook input, fenced, and marked delivered
//! once the reply is printed.

pub(crate) mod inbox_answer;
pub(crate) mod inbox_input;
pub(crate) mod inbox_reply;
pub(crate) mod mail_letter;
pub(crate) mod unread_sent;
