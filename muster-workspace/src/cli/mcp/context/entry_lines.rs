use muster_domain::{
    coordination::{Author, ClaimState, LedgerEntry, Lock, NotePreview, SeenAgent, Todo},
    project::Project,
    value::EpochSeconds,
};
use typed_builder::TypedBuilder;

use super::{page::LINE_BREAK, rendering::Rendering};
use crate::cli::mcp::quoted::{Credit, Quoted};

/// The most bytes one note takes as shown, escaped and quoted, so no note
/// can crowd out the rest.
pub(super) const NOTE_MAX_BYTES: usize = 800;
/// The most bytes one todo takes as shown.
pub(super) const TODO_MAX_BYTES: usize = 400;
/// The most bytes one open thread's entry takes.
const THREAD_MAX_BYTES: usize = 300;
/// The most bytes an agent's name takes as shown.
const AGENT_NAME_MAX_BYTES: usize = 80;
/// The most bytes a lock's name takes as shown: past the longest name.
const LOCK_NAME_MAX_BYTES: usize = 120;
/// The most bytes a note's key takes as shown.
const KEY_MAX_BYTES: usize = 200;
/// The most bytes a todo's id takes as shown.
const ID_MAX_BYTES: usize = 80;
/// The most bytes a listed project's name takes.
const LISTED_NAME_MAX_BYTES: usize = 80;
/// The most bytes a listed project's folder takes.
const LISTED_ROOT_MAX_BYTES: usize = 200;
/// Bytes kept back in a note for the line saying how much of it was cut.
pub(super) const CUT_RESERVE: usize = 80;
/// The most characters of a note's body read: one past what a note could
/// show, as every character shows as a byte or more, so a cut is always
/// seen.
pub(super) const NOTE_READ_CHARS: usize = NOTE_MAX_BYTES + 1;
/// Marks the project this context is for among the registered ones.
pub(super) const CURRENT_MARK: &str = " (this one)";
/// Opens each listed todo and note.
pub(super) const ITEM: &str = "- ";
/// Opens a todo's status.
const STATUS_OPEN: &str = "[";
/// Closes a todo's status.
const STATUS_CLOSE: &str = "]";
/// Opens who wrote an entry.
const BYLINE_OPEN: &str = "(";
/// Closes who wrote an entry.
const BYLINE_CLOSE: &str = ")";
/// Ends a note's heading line.
const NOTE_HEADING_END: &str = ":";
/// Opens a held todo's claim, before its holder.
const CLAIM_HELD: &str = " [claimed";
/// Between the holder and what the lease has left.
const CLAIM_LEFT: &str = ",";
/// Closes a held todo's claim.
const CLAIM_LEFT_TAIL: &str = "left]";
/// Opens what a held lock has left.
const LOCK_LEFT: &str = "[";
/// Opens a lapsed claim, before its holder.
const CLAIM_LAPSED: &str = " [claim";
/// Closes a lapsed claim.
const CLAIM_LAPSED_TAIL: &str = "lapsed]";
/// Opens the line under a cut body, before the bytes cut. It starts unlike
/// any body line, which all start with [`BODY_QUOTE`], so no body can forge
/// it.
pub(super) const CUT_LEAD: &str = "  [muster cut";
/// Follows the bytes cut from a body.
pub(super) const CUT_TAIL: &str = "more bytes; note_read has the whole note]";

/// How each shared entry shows in the context of one project.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub(super) struct EntryLines<'a> {
    /// The project the context is for.
    project: &'a Project,
    /// The time leases are measured to.
    now: EpochSeconds,
}

impl EntryLines<'_> {
    /// One open todo as a line, bounded by [`TODO_MAX_BYTES`]: who wrote it,
    /// its id and status, who holds it, and last its title quoted, so nothing a
    /// title holds can pass for a claim after it; none when that line would not
    /// fit in `room`, found without rendering past it.
    pub(super) fn todo(&self, todo: &Todo, room: usize) -> Option<String> {
        let lead = format!(
            "{ITEM}{} {} {STATUS_OPEN}{}{STATUS_CLOSE}{} ",
            Self::byline(todo.author()),
            Quoted(todo.id().as_ref()).within(ID_MAX_BYTES),
            todo.effective_status(self.now),
            self.claim(todo),
        );
        let fixed = lead.len();
        let cap = TODO_MAX_BYTES.saturating_sub(fixed);
        let left = room.checked_sub(fixed)?;
        let title = if left >= cap {
            Quoted(todo.title().as_ref()).within(cap)
        } else {
            let (title, cut) = Rendering::Quoted.fitted(todo.title().as_ref(), left, 0);
            if cut > 0 {
                return None;
            }
            title
        };
        Some(format!("{lead}{title}"))
    }

    /// One open thread as a line, bounded by [`THREAD_MAX_BYTES`]: who wrote
    /// its newest entry, its todo's id and the entry's kind, then the entry's
    /// detail quoted; none when that line would not fit in `room`.
    pub(super) fn thread(entry: &LedgerEntry, room: usize) -> Option<String> {
        let todo = entry.todo().as_ref().map(AsRef::<str>::as_ref)?;
        let lead = format!(
            "{ITEM}{} {} {STATUS_OPEN}{}{STATUS_CLOSE} ",
            Self::byline(&entry.agent().author()),
            Quoted(todo).within(ID_MAX_BYTES),
            entry.kind(),
        );
        let cap = THREAD_MAX_BYTES.saturating_sub(lead.len());
        let left = room.checked_sub(lead.len())?;
        let detail = if left >= cap {
            Quoted(entry.detail().as_ref()).within(cap)
        } else {
            let (detail, cut) = Rendering::Quoted.fitted(entry.detail().as_ref(), left, 0);
            if cut > 0 {
                return None;
            }
            detail
        };
        Some(format!("{lead}{detail}"))
    }

    /// One held lock as a line: who holds it, its name quoted, and what it has
    /// left; none when that line would not fit in `room`.
    pub(super) fn lock(&self, lock: &Lock, room: usize) -> Option<String> {
        let line = format!(
            "{ITEM}{} {} {LOCK_LEFT}{} {CLAIM_LEFT_TAIL}",
            Self::byline(lock.owner()),
            Quoted(lock.name().as_ref()).within(LOCK_NAME_MAX_BYTES),
            humantime::format_duration(lock.expires_in(self.now)),
        );
        (line.len() <= room).then_some(line)
    }

    /// One seen agent as a line, its name bounded; none when that line would
    /// not fit in `room`.
    pub(super) fn agent(agent: &SeenAgent, room: usize) -> Option<String> {
        let line = format!(
            "{ITEM}{}",
            Quoted(agent.name().as_ref()).within(AGENT_NAME_MAX_BYTES)
        );
        (line.len() <= room).then_some(line)
    }

    /// One registered project as a line, its name and folder quoted, marked
    /// when the context is for it; none when that line would not fit in `room`.
    pub(super) fn project(&self, listed: &Project, room: usize) -> Option<String> {
        let mark = if listed.root() == self.project.root() {
            CURRENT_MARK
        } else {
            ""
        };
        let line = format!(
            "{ITEM}{} ({}){mark}",
            Quoted(listed.name().as_ref()).within(LISTED_NAME_MAX_BYTES),
            Quoted(&listed.root().as_ref().display().to_string()).within(LISTED_ROOT_MAX_BYTES),
        );
        (line.len() <= room).then_some(line)
    }

    /// One note, bounded by [`NOTE_MAX_BYTES`] and `room`: who wrote it and
    /// its key quoted, then its body quoted line by line, cut to what fits with
    /// a line saying how much was left off; none when not even the start of
    /// its body fits, found without rendering past it.
    pub(super) fn note(note: &NotePreview, room: usize) -> Option<String> {
        let heading = format!(
            "{ITEM}{} {}{NOTE_HEADING_END}",
            Self::byline(note.author()),
            Quoted(note.key().as_ref()).within(KEY_MAX_BYTES),
        );
        let fixed = heading.len() + LINE_BREAK.len();
        let budget = NOTE_MAX_BYTES
            .saturating_sub(fixed)
            .min(room.checked_sub(fixed)?);
        let start = note.body_start().as_ref();
        let (kept, cut, read) = if note.is_whole() {
            let body = start.trim_end();
            let (kept, cut) = Rendering::Body.fitted(body, budget, CUT_RESERVE);
            let trailing = if cut == 0 {
                0
            } else {
                start.len() - body.len()
            };
            (kept, cut + trailing, start.len())
        } else {
            let (kept, cut) = Rendering::Body.fitted(start, budget.checked_sub(CUT_RESERVE)?, 0);
            (
                kept,
                cut + note.unread_bytes(),
                start.len() + note.unread_bytes(),
            )
        };
        if cut == 0 {
            return Some(format!("{heading}{LINE_BREAK}{kept}"));
        }
        if cut >= read {
            return None;
        }
        Some(format!(
            "{heading}{LINE_BREAK}{kept}{LINE_BREAK}{CUT_LEAD} {cut} {CUT_TAIL}"
        ))
    }

    /// How many characters of each note's body to read in `room` bytes: one
    /// past what the room could show, so a cut is always seen. Every note up to
    /// the listing's limit is still read, as one passed over for its size
    /// leaves the room to smaller ones after it.
    pub(super) fn note_chars(room: usize) -> usize {
        NOTE_READ_CHARS.min(room + 1)
    }

    /// Who holds `todo`, as a suffix for its line: its holder and what
    /// its lease has left, or whose lease ran out.
    fn claim(&self, todo: &Todo) -> String {
        match todo.claim_state(self.now) {
            ClaimState::Unclaimed => String::new(),
            ClaimState::Held { owner, expires_in } => format!(
                "{CLAIM_HELD} {}{CLAIM_LEFT} {} {CLAIM_LEFT_TAIL}",
                Credit(owner),
                humantime::format_duration(expires_in)
            ),
            ClaimState::Stale { owner } => {
                format!("{CLAIM_LAPSED} {} {CLAIM_LAPSED_TAIL}", Credit(owner))
            },
        }
    }

    /// Who wrote an entry, as its byline.
    fn byline(author: &Author) -> String {
        format!("{BYLINE_OPEN}{}{BYLINE_CLOSE}", Credit(author))
    }
}
