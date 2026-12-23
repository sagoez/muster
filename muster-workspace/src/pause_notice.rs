use std::{sync::Arc, thread};

use muster_domain::{
    coordination::PauseReason,
    port::{PauseNotice, SettingsReader},
    value::ProjectRoot,
};

use crate::notifier::DesktopNotifier;

/// The summary of a pause notice, over the project, why and what to do.
const SUMMARY: &str = "Ledger sync paused";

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
        if !DesktopNotifier::is_on(self.settings.as_ref()) {
            return;
        }
        let notice = DesktopNotifier::notification(
            SUMMARY,
            &format!("{}: {}", root.as_ref().display(), reason.advice()),
        );
        thread::spawn(move || {
            let _ = notice.show();
        });
    }
}
