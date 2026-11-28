use muster_domain::{
    config::ConfigError,
    coordination::{AgentId, Delivery, Outgoing, Sent},
    port::{MailFlags, Mailbox},
    value::ProjectRoot,
};
use typed_builder::TypedBuilder;

use crate::MailCheck;

/// Every message's way through: a send stores it, then raises its
/// recipient's flag; a hook reads what waits, shows it, then acknowledges
/// it, so a hook cut short before showing loses nothing.
#[derive(TypedBuilder)]
pub struct MailRoom<'a> {
    /// Where messages are kept.
    mailbox: &'a dyn Mailbox,
    /// The flags telling each agent's hooks mail waits.
    flags: &'a dyn MailFlags,
}

impl MailRoom<'_> {
    /// Sends `message` and raises its recipient's flag only for one seen
    /// before, so sends to names no agent holds leave no file behind. A
    /// flag not raised leaves the message to the next session start or
    /// turn's end, which read whatever the flag says. The flags of agents
    /// the send's pruning forgot are lowered, so their files go with them.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the message cannot be stored.
    pub fn send(&self, message: &Outgoing) -> Result<Sent, ConfigError> {
        let sent = self.mailbox.send(message)?;
        for agent in sent.forgotten() {
            self.flags.lower(agent);
        }
        if sent.recipient_seen() {
            self.flags.raise(message.recipient());
        }
        Ok(sent)
    }

    /// Records that a new session of `agent` started, seen in `project`, so
    /// the mail then waiting shows as sent before it.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the start cannot be recorded.
    pub fn start_session(
        &self,
        agent: &AgentId,
        project: Option<&ProjectRoot>,
    ) -> Result<(), ConfigError> {
        self.mailbox.start_session(agent, project)
    }

    /// At most `limit` of what waits for `recipient`, seen in `project`,
    /// still undelivered until [`MailRoom::acknowledge`]; none when `check`
    /// reads only flagged mail and no flag is raised. The flag stays as it
    /// is, so a hook that never shows the mail leaves it announced.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the mail cannot be read.
    pub fn collect(
        &self,
        recipient: &AgentId,
        project: Option<&ProjectRoot>,
        limit: usize,
        check: MailCheck,
    ) -> Result<Option<Delivery>, ConfigError> {
        if check == MailCheck::WhenFlagged && !self.flags.is_raised(recipient) {
            return Ok(None);
        }
        self.mailbox.waiting(recipient, project, limit).map(Some)
    }

    /// Marks `delivery` delivered to `recipient` once it was shown. The flag
    /// stays raised until the mark is written and nothing remains, so a hook
    /// cut short while marking leaves the mail announced, and a delivery of
    /// nothing marks nothing. Two hooks racing may show one message twice,
    /// never not at all.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the mark cannot be written; the flag is
    /// then left as it was.
    pub fn acknowledge(&self, recipient: &AgentId, delivery: &Delivery) -> Result<(), ConfigError> {
        let Some(through) = delivery.through() else {
            self.settle(recipient);
            return Ok(());
        };
        if self.mailbox.acknowledge(recipient, Some(through))? {
            self.flags.raise(recipient);
        } else {
            self.settle(recipient);
        }
        Ok(())
    }

    /// Lowers `recipient`'s flag, then reads again whether mail remains, so
    /// a message sent while it was lowered raises it again. A read that
    /// fails leaves the flag as it stood before.
    fn settle(&self, recipient: &AgentId) {
        let was_raised = self.flags.lower(recipient);
        let announce = self
            .mailbox
            .acknowledge(recipient, None)
            .unwrap_or(was_raised);
        if announce {
            self.flags.raise(recipient);
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        coordination::{
            Author, MessageBody,
            testing::{FakeMailFlags, FakeMailbox},
        },
        value::EpochSeconds,
    };

    use super::*;

    /// The agent every test message is for.
    const RECIPIENT: &str = "herdr-pane-3";

    /// The recipient's id.
    fn recipient() -> AgentId {
        AgentId::parse(RECIPIENT).unwrap()
    }

    /// The mail room over `mailbox` and `flags`, the recipient already seen
    /// there, as an agent whose session started is.
    fn room<'a>(mailbox: &'a FakeMailbox, flags: &'a FakeMailFlags) -> MailRoom<'a> {
        mailbox.waiting(&recipient(), None, 0).unwrap();
        MailRoom::builder().mailbox(mailbox).flags(flags).build()
    }

    /// A send to a name never seen raises no flag, so no file is left for a
    /// name no agent holds, and a check made whatever the flag says still
    /// finds the message.
    #[test]
    fn a_send_to_a_name_never_seen_raises_no_flag() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = MailRoom::builder().mailbox(&mailbox).flags(&flags).build();

        send(&room, "hi");

        assert!(!flags.is_raised(&recipient()));
        let delivery = room
            .collect(&recipient(), None, 4, MailCheck::Always)
            .unwrap()
            .unwrap();
        assert_eq!(bodies(&delivery), ["hi"]);
    }

    /// Sends `text` to the recipient from the human.
    fn send(room: &MailRoom<'_>, text: &str) {
        room.send(
            &Outgoing::builder()
                .sender(Author::human())
                .recipient(recipient())
                .project(None)
                .body(MessageBody::try_new(text).unwrap())
                .build(),
        )
        .unwrap();
    }

    /// The bodies `delivery` carries.
    fn bodies(delivery: &Delivery) -> Vec<String> {
        delivery
            .messages()
            .iter()
            .map(|message| message.body().to_string())
            .collect()
    }

    /// Mail waiting when a new session starts under the name shows as sent
    /// before it; mail sent after does not.
    #[test]
    fn mail_from_before_a_session_shows_as_such() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        send(&room, "for the last agent");
        mailbox.set_clock(EpochSeconds::new(60));
        room.start_session(&recipient(), None).unwrap();
        send(&room, "for this one");

        let delivery = room
            .collect(&recipient(), None, 4, MailCheck::Always)
            .unwrap()
            .unwrap();

        let earlier: Vec<bool> = delivery
            .messages()
            .iter()
            .map(|message| delivery.before_session(message))
            .collect();
        assert_eq!(earlier, [true, false]);
    }

    /// A send raises the flag; a flagged check takes the mail and lowers
    /// it, and the next flagged check reads nothing.
    #[test]
    fn a_send_raises_the_flag_a_flagged_check_takes() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);

        send(&room, "hi");
        assert!(flags.is_raised(&recipient()));

        assert_eq!(bodies(&shown(&room, 4).unwrap()), ["hi"]);
        assert!(!flags.is_raised(&recipient()));
        assert_eq!(shown(&room, 4), None);
    }

    /// A message whose flag never went up is read only by a check made
    /// whatever the flag says.
    #[test]
    fn an_unflagged_message_waits_for_an_always_check() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        flags.refuse_raises();
        let room = room(&mailbox, &flags);
        send(&room, "hi");

        assert_eq!(
            room.collect(&recipient(), None, 4, MailCheck::WhenFlagged)
                .unwrap(),
            None
        );
        let delivery = room
            .collect(&recipient(), None, 4, MailCheck::Always)
            .unwrap()
            .unwrap();
        assert_eq!(bodies(&delivery), ["hi"]);
    }

    /// More mail than one delivery holds keeps the flag up for the next.
    #[test]
    fn mail_past_the_limit_keeps_the_flag_up() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        for text in ["one", "two", "three"] {
            send(&room, text);
        }

        let first = shown(&room, 2).unwrap();
        assert_eq!(bodies(&first), ["one", "two"]);
        assert!(flags.is_raised(&recipient()));
        let rest = shown(&room, 2).unwrap();
        assert_eq!(bodies(&rest), ["three"]);
        assert!(!flags.is_raised(&recipient()));
    }

    /// Mail read by a hook that never showed it stays announced and waits
    /// for the next hook.
    #[test]
    fn mail_never_shown_waits_for_the_next_hook() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        send(&room, "hi");

        let unshown = room
            .collect(&recipient(), None, 4, MailCheck::WhenFlagged)
            .unwrap()
            .unwrap();
        assert_eq!(bodies(&unshown), ["hi"]);
        assert!(flags.is_raised(&recipient()));
        assert_eq!(bodies(&shown(&room, 4).unwrap()), ["hi"]);
    }

    /// A send lowers the flag of every agent its pruning forgot, and leaves
    /// the rest raised.
    #[test]
    fn a_send_lowers_the_flags_of_forgotten_agents() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        let gone = AgentId::parse("herdr-pane-9").unwrap();
        flags.raise(&gone);
        mailbox.forget_on_next_send(gone.clone());

        send(&room, "hi");

        assert!(!flags.is_raised(&gone));
        assert!(flags.is_raised(&recipient()));
    }

    /// An empty delivery whose read of what remains fails raises no flag
    /// that was down, so a turn's end with no mail never announces some.
    #[test]
    fn an_empty_delivery_never_raises_a_flag_that_was_down() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        let empty = room
            .collect(&recipient(), None, 4, MailCheck::Always)
            .unwrap()
            .unwrap();
        mailbox.refuse();

        assert!(room.acknowledge(&recipient(), &empty).is_ok());
        assert!(!flags.is_raised(&recipient()));
    }

    /// A mark that fails leaves the flag up, as a hook cut short while
    /// marking does.
    #[test]
    fn a_failed_mark_leaves_the_flag_up() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        send(&room, "hi");
        let delivery = room
            .collect(&recipient(), None, 4, MailCheck::WhenFlagged)
            .unwrap()
            .unwrap();
        mailbox.refuse();

        assert!(room.acknowledge(&recipient(), &delivery).is_err());
        assert!(flags.is_raised(&recipient()));
    }

    /// What a flagged check finds for the recipient, at most `limit`, now
    /// shown and acknowledged.
    fn shown(room: &MailRoom<'_>, limit: usize) -> Option<Delivery> {
        let delivery = room
            .collect(&recipient(), None, limit, MailCheck::WhenFlagged)
            .unwrap()?;
        room.acknowledge(&recipient(), &delivery).unwrap();
        Some(delivery)
    }
}
