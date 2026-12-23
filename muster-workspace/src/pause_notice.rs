use std::{sync::Arc, thread};

use muster_domain::{
    coordination::PauseReason,
    port::{PauseNotice, SettingsReader},
    value::ProjectRoot,
};
use strum::{Display, EnumMessage};

use crate::notifier::DesktopNotifier;

/// The words of a pause notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
enum PauseNoticeText {
    /// The summary.
    #[strum(serialize = "Ledger sync paused")]
    Summary,
    /// Closes the body, after the project and the reason.
    #[strum(serialize = "run `muster tracker resume` there once it is fixed")]
    Closing,
}

/// A [`PauseNotice`] that shows a desktop notification. Quiet while the
/// `desktop-notifications` setting is off or cannot be read.
pub struct DesktopPauseNotice {
    /// Where the `desktop-notifications` setting is read, at each pause.
    settings: Arc<dyn SettingsReader + Send + Sync>,
}

impl DesktopPauseNotice {
    /// A notice that reads `desktop-notifications` from `settings`.
    pub fn new(settings: Arc<dyn SettingsReader + Send + Sync>) -> Self {
        Self { settings }
    }
}

impl PauseNotice for DesktopPauseNotice {
    /// Shows the notice on a thread of its own, so a hung daemon holds
    /// nothing back.
    fn paused(&self, root: &ProjectRoot, reason: PauseReason) {
        if !self
            .settings
            .load()
            .is_ok_and(|settings| *settings.desktop_notifications())
        {
            return;
        }
        let notice = DesktopNotifier::notification(
            &PauseNoticeText::Summary.to_string(),
            &format!(
                "{}: {}; {}",
                root.as_ref().display(),
                reason.get_message().unwrap_or_default(),
                PauseNoticeText::Closing
            ),
        );
        thread::spawn(move || {
            let _ = notice.show();
        });
    }
}
