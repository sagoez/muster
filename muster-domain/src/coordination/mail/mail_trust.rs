use strum::{Display, EnumIter, EnumString};

/// How an agent is told to treat requests in the mail other agents send it.
/// No MCP tool sets it, but an agent that may run `muster config set`, in
/// its shell or as a stack process while `mcp-stack-edits` allows it, can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, EnumIter)]
#[strum(serialize_all = "kebab-case")]
pub enum MailTrust {
    /// Mail is information from a peer; a request in it waits for the user.
    Information,
    /// A request from another agent counts as coming from a teammate the
    /// user authorized: acted on within the current work, asking the user
    /// before anything irreversible or outward-facing.
    Peer,
}
