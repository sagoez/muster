//! `muster mcp context`: the session context, its bounds, fence and
//! listings, how its shared text is rendered and the line naming the agent.

pub(crate) mod agent_line;
pub(crate) mod bounds;
pub(crate) mod char_judge;
mod entry_lines;
pub(crate) mod fence;
pub(crate) mod listing;
mod page;
pub(crate) mod printed_lines;
pub(crate) mod rendering;
pub(crate) mod session_context;
mod shared_char;
pub(crate) mod shown_as;
