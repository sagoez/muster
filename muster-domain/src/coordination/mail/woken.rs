use crate::coordination::NoticeReason;

/// Who a wake reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woken {
    /// The agent itself, prompted to read its mail.
    Agent,
    /// The user, told the agent has mail, for the reason it could not be
    /// prompted.
    User(NoticeReason),
    /// No one yet: the agent is mid-turn, so its hooks show the mail on its
    /// next step and a retry once it idles may prompt it.
    Busy,
    /// No one: nothing could reach the agent or the user, so a later send
    /// tries again.
    Nobody,
    /// No one, as no wake was tried, so a later send may try.
    Untried,
}
