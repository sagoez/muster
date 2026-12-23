//! The session context's byte bounds, which its listings and its entries
//! share.

/// The most bytes the context holds: with the agent's line before it and
/// their line ends it fits one write into the hook's empty pipe, which
/// holds at least a page, so that write never blocks and the watchdog
/// cannot cut it; and it is under the 10,000 characters Claude Code keeps
/// of a hook's output.
pub const CONTEXT_MAX_BYTES: usize = 3_700;
/// The most bytes the open todos take, leaving the rest to the notes.
pub const TODOS_MAX_BYTES: usize = 1_400;
/// The most bytes the open threads take, after the todos.
pub const THREADS_MAX_BYTES: usize = 700;
/// The most bytes the held locks take, after the threads.
pub const LOCKS_MAX_BYTES: usize = 600;
/// The most bytes the agents seen in the project take, after the locks.
pub const AGENTS_MAX_BYTES: usize = 300;
/// The most bytes the registered projects take, after the agents.
pub const PROJECTS_MAX_BYTES: usize = 700;
/// Fewer bytes than any todo, thread or lock takes as shown: once less room
/// than this is left, no further one can fit.
pub const MIN_ENTRY_BYTES: usize = 16;
/// The fewest bytes a seen agent takes as shown, without its line end: a
/// one-letter name, `- "a"`. The session context's tests render that line.
pub const MIN_AGENT_BYTES: usize = 5;
/// The fewest bytes a registered project takes as shown, without its line
/// end: a one-letter name in the root folder, `- "a" ("/")`. The session
/// context's tests render that line.
pub const MIN_PROJECT_BYTES: usize = 11;
/// The fewest bytes a note takes as shown, without its line end: a
/// one-letter agent label and key and an empty body, `- (by "a") "k":` and
/// an empty quote line. The session context's tests render that note.
pub const MIN_NOTE_BYTES: usize = 22;

#[cfg(test)]
mod tests {
    use muster_domain::coordination::AgentId;

    use super::CONTEXT_MAX_BYTES;
    use crate::cli::mcp::context::{agent_line::AgentLine, printed_lines::PrintedLines};

    /// The least an empty pipe holds: one page, on every system muster
    /// runs on.
    const SMALLEST_PIPE_BYTES: usize = 4_096;
    /// What the longest id and the fullest context are made of.
    const LONG_PART: &str = "x";
    /// Repeats of it, past any bound an id or the context keeps.
    const LONG_REPEAT: usize = 200;

    /// The agent's line for the longest id, a full context and their line
    /// ends, as printed, fit the smallest empty pipe whole.
    #[test]
    fn the_context_fits_an_empty_pipe() {
        let longest = AgentId::parse(&LONG_PART.repeat(LONG_REPEAT)).unwrap();
        let printed = PrintedLines(&[
            AgentLine::naming(&longest),
            LONG_PART.repeat(CONTEXT_MAX_BYTES),
        ])
        .to_string();

        assert!(printed.len() <= SMALLEST_PIPE_BYTES, "{}", printed.len());
    }
}
