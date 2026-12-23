use getset::Getters;
use muster_domain::{coordination::Scratchpad, value::printable};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::shown_body::shown_body;
use crate::AgentMark;

/// One shared note as the notes panel shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub(crate) struct NoteView {
    /// The note's name.
    key: String,
    /// Its markdown body, as plain text.
    body: String,
    /// The mark of who last wrote it.
    author: AgentMark,
    /// Who last wrote it, as the store labels them.
    label: String,
    /// When it was last written, in seconds since the Unix epoch.
    at: u64,
}

impl From<&Scratchpad> for NoteView {
    fn from(note: &Scratchpad) -> Self {
        Self::builder()
            .key(printable(note.key().as_ref()))
            .body(shown_body(note.body()))
            .author(AgentMark::of(note.author()))
            .label(note.author().label().to_string())
            .at(note.updated_at().into_inner())
            .build()
    }
}
