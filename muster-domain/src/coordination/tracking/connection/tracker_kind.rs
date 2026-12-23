use strum::{Display, EnumIter, EnumMessage, EnumString};

/// An issue tracker a project's ledger can be sent to; its message is the
/// name people know it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, EnumIter, EnumMessage)]
#[strum(serialize_all = "kebab-case")]
pub enum TrackerKind {
    /// Linear, linear.app.
    #[strum(message = "Linear")]
    Linear,
    /// Jira Cloud, a site of atlassian.net.
    #[strum(message = "Jira")]
    Jira,
}
