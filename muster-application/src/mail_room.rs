use muster_domain::{
    config::ConfigError,
    coordination::{AgentId, Delivery, MailArrival, Notice, Outgoing, Sent, Woken},
    port::{MailFlags, MailWaker, Mailbox},
    terminal_workspace::PaneAddress,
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
    /// turn's end, which read whatever the flag says. A send that claimed
    /// the recipient's wake, which the mailbox grants one send per batch of
    /// unread mail, has `waker` make the mail known; a wake that reached no
    /// one, as for an agent mid-turn, gives the claim up for the next send.
    /// The flags of agents the send's pruning forgot are lowered, so their
    /// files go with them.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the message cannot be stored.
    pub fn send(&self, message: &Outgoing, waker: &dyn MailWaker) -> Result<Sent, ConfigError> {
        let sent = self.mailbox.send(message)?;
        self.deliver(message.recipient(), &sent, waker);
        Ok(sent)
    }

    /// Makes the notices a todo write stored known as [`Self::send`] makes
    /// a send known. Each is already stored, so nothing here can fail it.
    pub fn announce(&self, notices: &[Notice], waker: &dyn MailWaker) {
        self.flag(notices);
        self.wake_all(notices, waker);
    }

    /// Raises the flag of each notice's recipient that was seen, so its
    /// hooks read the notice even if no wake follows.
    pub fn flag(&self, notices: &[Notice]) {
        for notice in notices {
            self.raise(notice.recipient(), notice.sent());
        }
    }

    /// Wakes each notice's recipient whose wake the notice claimed.
    pub fn wake_all(&self, notices: &[Notice], waker: &dyn MailWaker) {
        for notice in notices.iter().filter(|notice| notice.sent().claims_wake()) {
            self.wake(notice.recipient(), notice.sent(), waker);
        }
    }

    /// Lowers the flags of the agents `sent`'s pruning forgot, raises
    /// `recipient`'s when it was seen, and wakes it when `sent` claimed its
    /// wake.
    fn deliver(&self, recipient: &AgentId, sent: &Sent, waker: &dyn MailWaker) {
        self.raise(recipient, sent);
        if sent.claims_wake() {
            self.wake(recipient, sent, waker);
        }
    }

    /// Lowers the flags of the agents `sent`'s pruning forgot and raises
    /// `recipient`'s when it was seen.
    fn raise(&self, recipient: &AgentId, sent: &Sent) {
        for agent in sent.forgotten() {
            self.flags.lower(agent);
        }
        if sent.recipient_seen() {
            self.flags.raise(recipient);
        }
    }

    /// Has `waker` make the mail `sent` to `recipient` known, giving its
    /// claim back when the wake reached no one. A release that fails leaves
    /// the claim to lapse.
    fn wake(&self, recipient: &AgentId, sent: &Sent, waker: &dyn MailWaker) {
        let arrival = MailArrival::builder()
            .recipient(recipient.clone())
            .address(sent.recipient_address().clone())
            .build();
        if waker.wake(&arrival) == Woken::Nobody {
            let _ = self.mailbox.release_wake(recipient, sent.id());
        }
    }

    /// Records that a new session of `agent` started, seen in `project`, in
    /// the terminal workspace pane at `address` or outside one, so the mail
    /// then waiting shows as sent before it and a send can wake it there.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the start cannot be recorded.
    pub fn start_session(
        &self,
        agent: &AgentId,
        project: Option<&ProjectRoot>,
        address: Option<&PaneAddress>,
    ) -> Result<(), ConfigError> {
        self.mailbox.start_session(agent, project, address)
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
    /// never not at all. The mailbox ends the batch's wake claim with the
    /// mark, even when more remains, so the next send may wake the agent.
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
            Author, EntryPosition, MessageBody, Notice, WAKE_CLAIM_LIFETIME,
            testing::{FakeMailFlags, FakeMailbox, RecordingWaker},
        },
        value::{EpochSeconds, WorkspacePaneId},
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

    /// Sends `text` to the recipient from the human, waking no one.
    fn send(room: &MailRoom<'_>, text: &str) {
        send_waking(room, text, &RecordingWaker::default());
    }

    /// Sends `text` to the recipient from the human, through `waker`.
    fn send_waking(room: &MailRoom<'_>, text: &str, waker: &RecordingWaker) {
        room.send(
            &Outgoing::builder()
                .sender(Author::human())
                .recipient(recipient())
                .project(None)
                .body(MessageBody::try_new(text).unwrap())
                .build(),
            waker,
        )
        .unwrap();
    }

    /// The arrival of mail for the recipient, in the pane at `address`.
    fn arrival(address: Option<&PaneAddress>) -> MailArrival {
        MailArrival::builder()
            .recipient(recipient())
            .address(address.cloned())
            .build()
    }

    /// The pane the recipient's session runs in.
    fn address() -> PaneAddress {
        PaneAddress::builder()
            .pane(WorkspacePaneId::try_new("w3:p1").unwrap())
            .server("/run/herdr.sock".into())
            .build()
    }

    /// A burst of mail wakes its agent once, in the pane its session started
    /// in, so one prompt carries the whole batch.
    #[test]
    fn a_burst_of_mail_wakes_once() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        room.start_session(&recipient(), None, Some(&address()))
            .unwrap();
        let waker = RecordingWaker::default();

        send_waking(&room, "first", &waker);
        send_waking(&room, "second", &waker);

        assert_eq!(waker.woken(), [arrival(Some(&address()))]);
    }

    /// A wake that reached no one, as for an agent mid-turn, leaves the next
    /// send to try again.
    #[test]
    fn a_wake_that_reached_no_one_is_tried_again() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        let waker = RecordingWaker::default();
        waker.reach(Woken::Nobody);

        send_waking(&room, "first", &waker);
        waker.reach(Woken::Agent);
        send_waking(&room, "second", &waker);
        send_waking(&room, "third", &waker);

        assert_eq!(waker.woken(), [arrival(None), arrival(None)]);
    }

    /// Mail shown ends its batch's wake though more remains unread, so a
    /// turn that ends before showing the rest leaves the next send to wake
    /// the agent.
    #[test]
    fn mail_shown_in_part_lets_the_next_send_wake() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        let waker = RecordingWaker::default();
        for text in ["one", "two", "three"] {
            send_waking(&room, text, &waker);
        }
        let delivery = room
            .collect(&recipient(), None, 2, MailCheck::Always)
            .unwrap()
            .unwrap();
        room.acknowledge(&recipient(), &delivery).unwrap();

        send_waking(&room, "four", &waker);

        assert!(flags.is_raised(&recipient()));
        assert_eq!(waker.woken(), [arrival(None), arrival(None)]);
    }

    /// A claim that stood past its lifetime, as one a killed sender left or
    /// a notice the user missed, is taken by the next send.
    #[test]
    fn a_claim_past_its_lifetime_is_taken_over() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        let waker = RecordingWaker::default();
        send_waking(&room, "first", &waker);

        mailbox.set_clock(EpochSeconds::new(WAKE_CLAIM_LIFETIME.as_secs() - 1));
        send_waking(&room, "within", &waker);
        mailbox.set_clock(EpochSeconds::new(WAKE_CLAIM_LIFETIME.as_secs()));
        send_waking(&room, "past", &waker);

        assert_eq!(waker.woken(), [arrival(None), arrival(None)]);
    }

    /// A flag that cannot be raised still lets the send wake its agent,
    /// whose hooks read the database whatever the flag says.
    #[test]
    fn a_flag_not_raised_still_wakes() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        let waker = RecordingWaker::default();
        flags.refuse_raises();

        send_waking(&room, "hi", &waker);

        assert_eq!(waker.woken(), [arrival(None)]);
    }

    /// Mail sent after the recipient read what was waiting wakes it again.
    #[test]
    fn mail_after_a_read_wakes_again() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = room(&mailbox, &flags);
        let waker = RecordingWaker::default();
        send_waking(&room, "first", &waker);
        let delivery = room
            .collect(&recipient(), None, 4, MailCheck::Always)
            .unwrap()
            .unwrap();
        room.acknowledge(&recipient(), &delivery).unwrap();

        send_waking(&room, "second", &waker);

        assert_eq!(waker.woken(), [arrival(None), arrival(None)]);
    }

    /// What a todo write stored for `recipient` as message `id`, seen or
    /// not, claiming its wake or not.
    fn notice(recipient: &str, id: i64, seen: bool, claims_wake: bool) -> Notice {
        Notice::builder()
            .recipient(AgentId::parse(recipient).unwrap())
            .sent(
                Sent::builder()
                    .id(EntryPosition::try_new(id).unwrap())
                    .recipient_seen(seen)
                    .recipient_address(None)
                    .claims_wake(claims_wake)
                    .forgotten(Vec::new())
                    .build(),
            )
            .build()
    }

    /// Each notice a todo write stored raises its seen recipient's flag,
    /// and only one that claimed the wake wakes it.
    #[test]
    fn announce_raises_and_wakes_each_notice() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = MailRoom::builder().mailbox(&mailbox).flags(&flags).build();
        let waker = RecordingWaker::default();

        room.announce(
            &[
                notice("one", 1, true, true),
                notice("two", 2, true, false),
                notice("never", 3, false, false),
            ],
            &waker,
        );

        assert!(flags.is_raised(&AgentId::parse("one").unwrap()));
        assert!(flags.is_raised(&AgentId::parse("two").unwrap()));
        assert!(!flags.is_raised(&AgentId::parse("never").unwrap()));
        assert_eq!(waker.woken(), [MailArrival::builder()
            .recipient(AgentId::parse("one").unwrap())
            .address(None)
            .build()]);
    }

    /// Flagging raises each seen recipient's flag and wakes no one; waking
    /// then reaches only the recipient whose wake was claimed.
    #[test]
    fn flagging_wakes_no_one_and_waking_raises_no_flag() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = MailRoom::builder().mailbox(&mailbox).flags(&flags).build();
        let waker = RecordingWaker::default();
        let notices = [notice("one", 1, true, true), notice("two", 2, true, false)];

        room.wake_all(&notices, &waker);
        assert!(!flags.is_raised(&AgentId::parse("one").unwrap()));
        assert_eq!(waker.woken().len(), 1);

        room.flag(&notices);
        assert!(flags.is_raised(&AgentId::parse("one").unwrap()));
        assert!(flags.is_raised(&AgentId::parse("two").unwrap()));
        assert_eq!(waker.woken().len(), 1);
    }

    /// A send to a name never seen wakes no one, since no agent holds it.
    #[test]
    fn a_send_to_a_name_never_seen_wakes_no_one() {
        let (mailbox, flags) = (FakeMailbox::default(), FakeMailFlags::default());
        let room = MailRoom::builder().mailbox(&mailbox).flags(&flags).build();
        let waker = RecordingWaker::default();

        send_waking(&room, "hi", &waker);

        assert!(waker.woken().is_empty());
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
        room.start_session(&recipient(), None, None).unwrap();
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
