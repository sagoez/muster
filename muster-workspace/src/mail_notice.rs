use std::{sync::Arc, thread, time::Duration};

use crossbeam_channel::bounded;
use muster_domain::{
    coordination::{MailArrival, NoticeReason, Woken},
    port::{MailNotice, SettingsReader},
};
use strum::Display;

use crate::notifier::DesktopNotifier;

/// How long a send waits for its notice to show. A daemon slower than this
/// is left to finish on its own thread, so a hung one never holds a send.
const NOTICE_WAIT: Duration = Duration::from_secs(1);

/// The words of a mail notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
enum MailNoticeText {
    /// Leads the summary, before the agent's name.
    #[strum(serialize = "Mail for")]
    MailFor,
    /// Leads the body, before the reason.
    #[strum(serialize = "muster could not prompt it: ")]
    Body,
    /// Joins the reason to the closing.
    #[strum(serialize = "; ")]
    Joiner,
    /// Closes the body, after the reason.
    #[strum(serialize = "the mail shows on its next prompt or tool call.")]
    Closing,
}

/// A [`MailNotice`] that tells the user, by a desktop notification, that an
/// agent has mail it could not be prompted to read. Quiet while the
/// `desktop-notifications` setting is off or cannot be read.
pub struct DesktopMailNotice {
    /// Where the `desktop-notifications` setting is read, at each wake.
    settings: Arc<dyn SettingsReader + Send + Sync>,
}

impl DesktopMailNotice {
    /// A notice that reads `desktop-notifications` from `settings`.
    pub fn new(settings: Arc<dyn SettingsReader + Send + Sync>) -> Self {
        Self { settings }
    }
}

impl MailNotice for DesktopMailNotice {
    /// Shows the notice on a thread of its own and waits at most
    /// [`NOTICE_WAIT`] for it, so a CLI send that exits right after most
    /// likely still shows it, and a hung daemon costs a send no more. A
    /// notice shown or still pending counts as reaching the user, so the
    /// batch raises no second one; one refused, or notices off, reaches no
    /// one.
    fn notify(&self, arrival: &MailArrival, reason: NoticeReason) -> Woken {
        if !self
            .settings
            .load()
            .is_ok_and(|settings| *settings.desktop_notifications())
        {
            return Woken::Nobody;
        }
        let notice = DesktopNotifier::notification(
            &format!("{} {}", MailNoticeText::MailFor, arrival.recipient()),
            &format!(
                "{}{}{}{}",
                MailNoticeText::Body,
                reason.text(),
                MailNoticeText::Joiner,
                MailNoticeText::Closing
            ),
        );
        let (shown, done) = bounded(1);
        thread::spawn(move || {
            let _ = shown.send(notice.show().is_ok());
        });
        match done.recv_timeout(NOTICE_WAIT) {
            Ok(false) => Woken::Nobody,
            Ok(true) | Err(_) => Woken::User(reason),
        }
    }
}
