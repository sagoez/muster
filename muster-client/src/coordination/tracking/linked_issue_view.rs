use getset::{CopyGetters, Getters};
use muster_domain::coordination::LinkedThread;
use muster_os::sanitize::printable_lines;
use serde::Serialize;
use typed_builder::TypedBuilder;

/// The issue one todo is linked to, and how its ledger entries' delivery
/// stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct LinkedIssueView {
    /// The todo's id.
    #[getset(get = "pub")]
    todo: String,
    /// The issue's key.
    #[getset(get = "pub")]
    issue: String,
    /// Where people open it, once the tracker was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[getset(get = "pub")]
    url: Option<String>,
    /// How many entries are comments on it.
    #[getset(get_copy = "pub")]
    sent: usize,
    /// How many still wait to be sent.
    #[getset(get_copy = "pub")]
    waiting: usize,
    /// How many the tracker refused.
    #[getset(get_copy = "pub")]
    refused: usize,
    /// Why the newest entry that failed, refused or still waiting, did.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[getset(get = "pub")]
    failure: Option<String>,
}

impl From<&LinkedThread> for LinkedIssueView {
    fn from(thread: &LinkedThread) -> Self {
        let link = thread.link();
        Self {
            todo: link.todo().to_string(),
            issue: link.issue().to_string(),
            url: link.found().as_ref().map(|found| found.url().to_string()),
            sent: thread.sent(),
            waiting: thread.waiting(),
            refused: thread.refused(),
            failure: thread.failure().as_deref().map(printable_lines),
        }
    }
}
