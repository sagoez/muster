//! What the page draws: each project's floor, its processes' faces and rooms,
//! the command each card suggests, the notes, the ledgers, and the mail
//! between agents.

mod ended_view;
mod face_view;
mod floor_view;
mod ledger_entry_view;
mod ledger_view;
mod link_view;
mod mail_view;
mod mark;
mod next_step;
mod next_verb;
mod note_view;
mod placement;
mod room;
mod shown_body;
mod thread_view;
mod unconfirmed;

pub(crate) use ended_view::*;
pub(crate) use face_view::*;
pub(crate) use floor_view::*;
pub(crate) use ledger_view::*;
pub(crate) use mail_view::*;
pub(crate) use next_step::*;
pub(crate) use note_view::*;
pub(crate) use placement::*;
#[cfg(test)]
pub(crate) use room::*;
pub(crate) use unconfirmed::*;
