/// When a hook reads its agent's mail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailCheck {
    /// Only while the agent's flag is raised, as a hook run after every
    /// tool call does, so it never opens the database for nothing.
    WhenFlagged,
    /// Whatever the flag says, as a session start or a turn's end does, so
    /// mail whose flag was never raised still arrives within a turn.
    Always,
}
