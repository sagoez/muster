use muster_client::{NoteEntry, PageSize};
use muster_domain::{
    coordination::{
        Author, NOTE_BODY_MAX_CHARS, NOTE_KEY_MAX_CHARS, NoteBody, ScratchpadKey,
        ScratchpadKeyError,
    },
    port::CoordinationStore,
    value::ProjectRoot,
};
use muster_protocol::wire::WireForm;
use serde_json::json;
use typed_builder::TypedBuilder;

use crate::cli::{
    coordination::{note_command::NoteCommand, page_cursor::PageCursor},
    failure::error::CliError,
    rows::{answer::Answer, attribution::Attribution, row::Row, row_kind::RowKind},
};

/// What a refusal calls a note's body.
const NOTE_BODY: &str = "note body";
/// What a refusal calls a note's key.
const NOTE_KEY: &str = "note key";
/// Line printed when the project has no notes yet.
const EMPTY_NOTE: &str = "no notes; write one with `muster note set <key> <body>`";
/// The JSON key of the listed notes.
const NOTES: &str = "notes";
/// The JSON key of whether notes follow the listed page.
const MORE: &str = "more";
/// The JSON key of where the next page starts.
const CURSOR: &str = "cursor";
/// Line printed under a page that more notes follow, before the cursor.
const MORE_NOTE: &str = "more follow; read on with `muster note --cursor ";
/// The JSON key of the key a write saved.
const SAVED: &str = "saved";
/// The JSON key of the key a delete named.
const KEY: &str = "key";
/// The JSON key of whether a delete found something.
const DELETED: &str = "deleted";

/// The notes of a project, as `muster note` reads and changes them.
#[derive(Clone, Copy, TypedBuilder)]
pub struct Notes<'a> {
    /// Where they are kept.
    store: &'a dyn CoordinationStore,
    /// The project.
    project: &'a ProjectRoot,
    /// Who a change is credited to.
    author: &'a Author,
}

impl Notes<'_> {
    /// Runs a `muster note` action, returning what to print. Absent a
    /// subcommand, lists one page of `limit` note keys after the position
    /// `cursor` names.
    ///
    /// # Errors
    /// Returns [`CliError`] when a key or cursor is invalid, a requested note is
    /// absent, or the store cannot be read or written.
    pub fn run(
        &self,
        command: Option<NoteCommand>,
        limit: PageSize,
        cursor: Option<&str>,
    ) -> Result<Answer, CliError> {
        match command {
            None => self.list(limit, cursor),
            Some(NoteCommand::Get { key }) => self.get(&key),
            Some(NoteCommand::Set { key, body }) => self.set(&key, &body),
            Some(NoteCommand::Rm { key }) => self.remove(&key),
        }
    }

    /// Parses a user-supplied note key into a validated [`ScratchpadKey`].
    ///
    /// # Errors
    /// Returns [`CliError::InvalidNoteKey`] when the key is blank or
    /// whitespace-only, or [`CliError::TooLong`] past [`NOTE_KEY_MAX_CHARS`].
    fn key(key: &str) -> Result<ScratchpadKey, CliError> {
        ScratchpadKey::try_new(key).map_err(|error| match error {
            ScratchpadKeyError::LenCharMaxViolated => CliError::TooLong {
                what: NOTE_KEY,
                max: NOTE_KEY_MAX_CHARS,
                found: key.trim().chars().count(),
            },
            ScratchpadKeyError::NotEmptyViolated => CliError::InvalidNoteKey(key.to_string()),
        })
    }

    /// Lists one page of `limit` note keys after the position `cursor`
    /// names, one per line, without their bodies, and how to read on when
    /// more follow; its JSON is `note_read`'s listing.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidCursor`] for a cursor no page printed, or a
    /// store read failure.
    fn list(&self, limit: PageSize, cursor: Option<&str>) -> Result<Answer, CliError> {
        let after = cursor.map(|raw| PageCursor(raw).position()).transpose()?;
        let page = self
            .store
            .scratchpad_page(self.project, after, limit.into_inner())?;
        let entries: Vec<NoteEntry> = page.entries().iter().map(NoteEntry::from).collect();
        let mut rows: Vec<Row> = page
            .entries()
            .iter()
            .map(|note| {
                Row::unlabeled(
                    RowKind::Plain,
                    format!("{}{}", note.key().as_ref(), Attribution(note.author())),
                )
            })
            .collect();
        if rows.is_empty() && after.is_none() {
            rows.push(Row::unlabeled(RowKind::Hint, EMPTY_NOTE));
        }
        let mut answer = json!({ NOTES: entries, MORE: page.next().is_some() });
        if let Some(next) = page.next() {
            rows.push(Row::unlabeled(RowKind::Hint, format!("{MORE_NOTE}{next}`")));
            answer[CURSOR] = json!(next.to_string());
        }
        Answer::of(rows, &answer)
    }

    /// Prints the body of the note under `key`, one row per line so the framed
    /// layout stays intact and piped output reproduces the body verbatim.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidNoteKey`] for a blank key, [`CliError::UnknownNote`]
    /// when no note is stored under it, or a store read failure.
    fn get(&self, key: &str) -> Result<Answer, CliError> {
        let parsed = Self::key(key)?;
        let note = self
            .store
            .scratchpad(self.project, &parsed)?
            .ok_or_else(|| CliError::UnknownNote(key.to_string()))?;
        let rows = note
            .body()
            .lines()
            .map(|line| Row::unlabeled(RowKind::Plain, line.to_string()))
            .collect();
        Answer::of(rows, &note.to_wire())
    }

    /// Creates or replaces the note under `key` with `body`.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidNoteKey`] for a blank key,
    /// [`CliError::TooLong`] for a body past [`NOTE_BODY_MAX_CHARS`], or a store
    /// write failure.
    fn set(&self, key: &str, body: &str) -> Result<Answer, CliError> {
        let parsed = Self::key(key)?;
        let body = NoteBody::try_new(body).map_err(|_| CliError::TooLong {
            what: NOTE_BODY,
            max: NOTE_BODY_MAX_CHARS,
            found: body.chars().count(),
        })?;
        self.store
            .set_scratchpad(self.project, self.author, &parsed, &body)?;
        Answer::of(
            vec![Row::unlabeled(
                RowKind::Ok,
                format!("saved '{}'", parsed.as_ref()),
            )],
            &json!({ SAVED: parsed.as_ref() }),
        )
    }

    /// Deletes the note under `key`. Deleting an absent note is not an error.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidNoteKey`] for a blank key, or a store write failure.
    fn remove(&self, key: &str) -> Result<Answer, CliError> {
        let parsed = Self::key(key)?;
        let deleted = self.store.delete_scratchpad(self.project, &parsed)?;
        let row = if deleted {
            Row::unlabeled(RowKind::Ok, format!("removed '{}'", parsed.as_ref()))
        } else {
            Row::unlabeled(
                RowKind::Hint,
                format!("no note '{}' to remove", parsed.as_ref()),
            )
        };
        Answer::of(
            vec![row],
            &json!({ KEY: parsed.as_ref(), DELETED: deleted }),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::LazyLock};

    use super::{super::memory_coordination::MemoryCoordination, *};

    /// The notes of a project, `project`, changed by the human.
    fn notes<'a>(store: &'a dyn CoordinationStore, project: &'a ProjectRoot) -> Notes<'a> {
        static HUMAN: LazyLock<Author> = LazyLock::new(Author::human);
        Notes::builder()
            .store(store)
            .project(project)
            .author(&HUMAN)
            .build()
    }

    /// The project every test note belongs to.
    fn project() -> ProjectRoot {
        ProjectRoot::try_new(PathBuf::from("/repo")).unwrap()
    }

    /// Setting then listing shows the key; getting returns the body verbatim.
    #[test]
    fn set_then_get_and_list() {
        let store = MemoryCoordination::default();
        notes(&store, &project())
            .set("plan", "line one\nline two")
            .unwrap();

        let listed = notes(&store, &project())
            .list(PageSize::default(), None)
            .unwrap();
        assert_eq!(listed.rows().len(), 1);
        assert_eq!(listed.rows()[0].detail(), "plan");
        assert_eq!(listed.json()["notes"][0]["key"], "plan");
        assert!(listed.json()["notes"][0].get("body").is_none());

        let body = notes(&store, &project()).get("plan").unwrap();
        assert_eq!(body.rows().len(), 2);
        assert_eq!(body.rows()[0].detail(), "line one");
        assert_eq!(body.rows()[1].detail(), "line two");
        assert_eq!(body.json()["body"], "line one\nline two");
    }

    /// The in-memory store refuses the session context's reads with an
    /// error rather than a panic.
    #[test]
    fn the_memory_store_refuses_the_session_context_reads() {
        let store = MemoryCoordination::default();
        assert!(store.recent_notes(&project(), 1, 1).is_err());
        assert!(store.open_todos(&project(), 1).is_err());
    }

    /// A body past the maximum is refused with its length, and not stored.
    #[test]
    fn an_oversized_body_is_refused() {
        let store = MemoryCoordination::default();
        let body = "x".repeat(NOTE_BODY_MAX_CHARS + 1);
        assert!(matches!(
            notes(&store, &project()).set("plan", &body),
            Err(CliError::TooLong { max: NOTE_BODY_MAX_CHARS, found, .. })
                if found == NOTE_BODY_MAX_CHARS + 1
        ));
        assert!(store.scratchpads(&project()).unwrap().is_empty());
    }

    /// An empty store lists a hint rather than nothing.
    #[test]
    fn list_reports_empty() {
        let store = MemoryCoordination::default();
        let listed = notes(&store, &project())
            .list(PageSize::default(), None)
            .unwrap();
        assert_eq!(listed.rows()[0].detail(), EMPTY_NOTE);
        assert_eq!(listed.rows()[0].kind(), RowKind::Hint);
        assert_eq!(listed.json()["notes"], json!([]));
        assert_eq!(listed.json()["more"], false);
    }

    /// A listing pages by `limit` and `cursor` as `note_read` does, printing
    /// the cursor to read on with; text no page printed is refused.
    #[test]
    fn list_pages_by_cursor() {
        let store = MemoryCoordination::default();
        for key in ["one", "two", "three"] {
            notes(&store, &project()).set(key, "b").unwrap();
        }
        let two = PageSize::try_new(2).unwrap();

        let first = notes(&store, &project()).list(two, None).unwrap();
        assert_eq!(first.json()["notes"].as_array().unwrap().len(), 2);
        assert_eq!(first.json()["more"], true);
        let cursor = first.json()["cursor"].as_str().unwrap().to_string();
        assert_eq!(first.rows()[2].detail(), &format!("{MORE_NOTE}{cursor}`"));

        let rest = notes(&store, &project()).list(two, Some(&cursor)).unwrap();
        assert_eq!(rest.json()["notes"][0]["key"], "three");
        assert_eq!(rest.json()["more"], false);
        assert!(rest.json().get("cursor").is_none());
        assert!(matches!(
            notes(&store, &project()).list(two, Some("three")),
            Err(CliError::InvalidCursor(_))
        ));
    }

    /// A note an agent wrote is attributed in the list; the human's is not.
    #[test]
    fn list_attributes_agent_notes() {
        let store = MemoryCoordination::default();
        notes(&store, &project()).set("mine", "human note").unwrap();
        store
            .set_scratchpad(
                &project(),
                &Author::agent("claude"),
                &ScratchpadKey::try_new("theirs").unwrap(),
                &NoteBody::try_new("agent note").unwrap(),
            )
            .unwrap();

        let listed = notes(&store, &project())
            .list(PageSize::default(), None)
            .unwrap();
        let details: Vec<&str> = listed
            .rows()
            .iter()
            .map(|row| row.detail().as_str())
            .collect();
        assert!(details.contains(&"mine"), "human note is unadorned");
        assert!(
            details.contains(&"theirs  (by claude)"),
            "agent note is attributed: {details:?}"
        );
    }

    /// Getting an absent note errors so scripts see a non-zero exit.
    #[test]
    fn get_absent_is_an_error() {
        let store = MemoryCoordination::default();
        assert!(matches!(
            notes(&store, &project()).get("ghost"),
            Err(CliError::UnknownNote(key)) if key == "ghost"
        ));
    }

    /// Removing reports success, then reports absence idempotently.
    #[test]
    fn remove_is_idempotent() {
        let store = MemoryCoordination::default();
        notes(&store, &project()).set("plan", "body").unwrap();

        let first = notes(&store, &project()).remove("plan").unwrap();
        assert_eq!(first.rows()[0].kind(), RowKind::Ok);
        assert_eq!(first.json(), &json!({"key": "plan", "deleted": true}));
        let second = notes(&store, &project()).remove("plan").unwrap();
        assert_eq!(second.rows()[0].kind(), RowKind::Hint);
        assert_eq!(second.json()["deleted"], false);
    }

    /// A blank key is rejected before the store is touched.
    #[test]
    fn a_blank_key_is_rejected() {
        let store = MemoryCoordination::default();
        assert!(matches!(
            notes(&store, &project()).set("   ", "body"),
            Err(CliError::InvalidNoteKey(_))
        ));
    }
}
