use std::{collections::BTreeSet, time::Duration};

use muster_domain::{
    coordination::{AgentId, Audience, SentMessage},
    port::Mailbox,
    value::{EpochSeconds, ONE_HOUR},
};
use strum::Display;

/// How long a message sits unread before a new session is told of it.
pub const UNREAD_AFTER: Duration = ONE_HOUR;
/// The messages read at a time to find the unread ones.
const SENT_SCAN: usize = 50;
/// The most pages read, so a sender with a long history costs a bounded read.
const SENT_PAGES_MAX: usize = 20;
/// The most recipients named.
const NAMED_MAX: usize = 5;

/// The words of the note that tells a new session its earlier mail is still
/// unread, in muster's voice: it holds only agent names muster slugged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
enum UnreadWords {
    /// Opens the note.
    #[strum(serialize = "Mail sent as you is still unread by")]
    Lead,
    /// Joins the recipients named.
    #[strum(serialize = ", ")]
    Joiner,
    /// Closes the note.
    #[strum(
        serialize = ". Their sessions may have ended or be busy: message_sent lists what you \
            sent and whether it was read, and a note or todo reaches whoever picks the work up."
    )]
    Closing,
}

/// The agents whose mail from one sender went unread, to be told to a new
/// session of that sender.
pub struct UnreadSent {
    /// Each recipient's name once, in name order.
    recipients: BTreeSet<String>,
}

impl UnreadSent {
    /// The recipients of the messages `agent` sent, oldest first through at
    /// most [`SENT_PAGES_MAX`] pages, that were not shown within
    /// [`UNREAD_AFTER`] of `now`; a mailbox that cannot be read ends the
    /// read there.
    pub fn found(mailbox: &dyn Mailbox, agent: &AgentId, now: EpochSeconds) -> Self {
        let author = agent.author();
        let mut sent = Vec::new();
        let mut after = None;
        for _ in 0..SENT_PAGES_MAX {
            let Ok(page) = mailbox.sent_by(&author, after, SENT_SCAN) else {
                break;
            };
            sent.extend(page.entries().iter().cloned());
            after = *page.next();
            if after.is_none() {
                break;
            }
        }
        Self::of(&sent, now)
    }

    /// The recipients among `sent` still unread past [`UNREAD_AFTER`]. A
    /// broadcast's copies are left out: many go to sessions already ended,
    /// and naming those would crowd out an agent written to alone.
    fn of(sent: &[SentMessage], now: EpochSeconds) -> Self {
        Self {
            recipients: sent
                .iter()
                .filter(|message| !message.read())
                .filter(|message| *message.message().audience() == Audience::One)
                .filter(|message| message.message().sent_at().after(UNREAD_AFTER) <= now)
                .map(|message| message.message().recipient().to_string())
                .collect(),
        }
    }

    /// The note naming the first recipients, none when all was read.
    pub fn note(&self) -> Option<String> {
        if self.recipients.is_empty() {
            return None;
        }
        let names: Vec<&str> = self
            .recipients
            .iter()
            .take(NAMED_MAX)
            .map(String::as_str)
            .collect();
        Some(format!(
            "{} {}{}",
            UnreadWords::Lead,
            names.join(&UnreadWords::Joiner.to_string()),
            UnreadWords::Closing
        ))
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::coordination::{MessageBody, Outgoing, testing::FakeMailbox};

    use super::*;

    /// The agent that sends and the agent mail goes to.
    const SENDER: &str = "claude-1";
    /// The agent the mail is for.
    const RECIPIENT: &str = "claude-2";

    /// The sender's agent id.
    fn sender() -> AgentId {
        AgentId::exactly(SENDER).unwrap()
    }

    /// A mailbox where [`SENDER`] sent [`RECIPIENT`] one message, at the
    /// fake's clock.
    fn sent_one() -> FakeMailbox {
        let mailbox = FakeMailbox::default();
        mailbox.send(&outgoing(RECIPIENT)).unwrap();
        mailbox
    }

    /// A message from [`SENDER`] to the agent `to` alone.
    fn outgoing(to: &str) -> Outgoing {
        addressed(to, Audience::One)
    }

    /// A message from [`SENDER`] to the agent `to`, sent to `audience`.
    fn addressed(to: &str, audience: Audience) -> Outgoing {
        Outgoing::builder()
            .sender(sender().author())
            .recipient(AgentId::exactly(to).unwrap())
            .project(None)
            .body(MessageBody::try_new("hello").unwrap())
            .audience(audience)
            .build()
    }

    /// Unread copies of a broadcast name no one, so they never hide an agent
    /// written to alone.
    #[test]
    fn a_broadcast_left_unread_names_no_one() {
        let mailbox = sent_one();
        for copy in 0..NAMED_MAX {
            let ended = format!("agent-{copy}");
            mailbox.send(&addressed(&ended, Audience::Project)).unwrap();
        }
        let old = EpochSeconds::new(UNREAD_AFTER.as_secs());

        let note = UnreadSent::found(&mailbox, &sender(), old).note().unwrap();

        assert!(note.contains(RECIPIENT), "{note}");
        assert!(!note.contains("agent-"), "{note}");
    }

    /// A sender with more messages than one page still has an unread one
    /// past the first page named.
    #[test]
    fn an_unread_message_past_the_first_page_is_named() {
        let mailbox = sent_one();
        let recipient = AgentId::exactly(RECIPIENT).unwrap();
        let delivery = mailbox.waiting(&recipient, None, 10).unwrap();
        mailbox
            .acknowledge(&recipient, Some(delivery.through().unwrap()))
            .unwrap();
        let late = AgentId::exactly("claude-3").unwrap();
        for _ in 0..SENT_SCAN {
            mailbox.send(&outgoing(RECIPIENT)).unwrap();
        }
        mailbox.send(&outgoing(late.as_ref())).unwrap();
        let old = EpochSeconds::new(UNREAD_AFTER.as_secs());

        let note = UnreadSent::found(&mailbox, &sender(), old).note().unwrap();

        assert!(note.contains(&late.to_string()), "{note}");
    }

    /// Mail unread for over the wait is named; mail still young or already
    /// read is not, and nothing sent leaves no note.
    #[test]
    fn only_mail_unread_past_the_wait_is_named() {
        let mailbox = sent_one();
        let young = EpochSeconds::new(UNREAD_AFTER.as_secs() - 1);
        let old = EpochSeconds::new(UNREAD_AFTER.as_secs());

        assert_eq!(UnreadSent::found(&mailbox, &sender(), young).note(), None);
        let note = UnreadSent::found(&mailbox, &sender(), old).note().unwrap();
        assert!(note.contains(RECIPIENT), "{note}");
        assert_eq!(
            UnreadSent::found(&FakeMailbox::default(), &sender(), old).note(),
            None
        );

        let recipient = AgentId::exactly(RECIPIENT).unwrap();
        let delivery = mailbox.waiting(&recipient, None, 10).unwrap();
        mailbox
            .acknowledge(&recipient, Some(delivery.through().unwrap()))
            .unwrap();
        assert_eq!(UnreadSent::found(&mailbox, &sender(), old).note(), None);
    }
}
