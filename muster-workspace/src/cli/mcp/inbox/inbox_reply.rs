use std::sync::Arc;

use getset::Getters;
use muster_application::MailRoom;
use muster_domain::{
    coordination::{AgentId, Delivery},
    port::{LocalState, MailFlags},
};
use typed_builder::TypedBuilder;

/// What the mail hook prints, and the mail it shows, left undelivered
/// until [`InboxReply::shown`] says the text reached the agent.
#[derive(Getters, TypedBuilder)]
pub struct InboxReply {
    /// The hook's reply, one line of JSON.
    #[getset(get = "pub")]
    text: String,
    /// The agent the mail is for.
    recipient: AgentId,
    /// The mail the text shows.
    delivery: Delivery,
    /// Where the mail is kept.
    state: Arc<dyn LocalState>,
    /// The flags announcing mail.
    flags: Arc<dyn MailFlags>,
}

impl InboxReply {
    /// Marks the mail delivered now that the text was printed; a mark that
    /// fails leaves it to show again on a later hook.
    pub fn shown(&self) {
        let _ = MailRoom::builder()
            .mailbox(self.state.as_ref())
            .flags(self.flags.as_ref())
            .build()
            .acknowledge(&self.recipient, &self.delivery);
    }
}
