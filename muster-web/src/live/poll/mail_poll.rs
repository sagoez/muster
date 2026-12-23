use super::state_access::StateAccess;
use crate::{floor::VIEW_MAIL_READ_MAX, live::hub_event::HubEvent};

/// The newest messages agents sent each other, newest first: one past the
/// [`VIEW_MAIL_READ_MAX`] it shows letters from, so the floor can tell more are kept. None while
/// the state cannot be opened or the mail does not read. A failed read keeps
/// the state open, as a failed project's notes do: the projects' poller
/// reopens it when its file is replaced, so one bad row never makes every
/// read reopen the database.
pub fn read_mail(state: &mut StateAccess) -> Option<HubEvent> {
    let store = state.store().ok()?;
    store
        .latest_messages(VIEW_MAIL_READ_MAX + 1)
        .ok()
        .map(HubEvent::Mail)
}
