/// Who a wake reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woken {
    /// The agent itself, prompted to read its mail.
    Agent,
    /// The user, told the agent has mail.
    User,
    /// No one: the agent was busy, or nothing could reach it or the user,
    /// so a later send tries again.
    Nobody,
}
