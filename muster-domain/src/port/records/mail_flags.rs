use crate::coordination::AgentId;

/// Driven port: one flag per agent telling its hooks that mail waits, so a
/// hook run after every tool call finds out without opening the database.
/// A sender raises the flag after its message is stored, for an agent seen
/// before. A hook only peeks at it to read, and lowers it only once what it
/// showed is marked delivered and nothing remains, then checks again, so a
/// message stored meanwhile raises it again and a hook cut short leaves it
/// up.
pub trait MailFlags: Send + Sync {
    /// Raises `agent`'s flag. Returns whether it is raised: a flag that
    /// cannot be written leaves the mail to the hooks that read the
    /// database whatever the flag says.
    fn raise(&self, agent: &AgentId) -> bool;

    /// Lowers `agent`'s flag. Returns whether it was raised, which only
    /// one of two hooks lowering it at once sees.
    fn lower(&self, agent: &AgentId) -> bool;

    /// Whether `agent`'s flag is raised, read without lowering it, so a hook
    /// with no mail waiting never opens the database.
    fn is_raised(&self, agent: &AgentId) -> bool;
}
