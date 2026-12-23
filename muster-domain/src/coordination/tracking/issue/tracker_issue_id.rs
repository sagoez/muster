use nutype::nutype;

/// Most characters a tracker's own id for an issue holds, well past a UUID.
const TRACKER_ISSUE_ID_MAX_CHARS: usize = 128;

/// A tracker's own id for an issue, which no move or rename changes: visible
/// ASCII with no space.
#[nutype(
    validate(not_empty, len_char_max = TRACKER_ISSUE_ID_MAX_CHARS, predicate = is_visible_ascii),
    derive(Debug, Clone, PartialEq, Eq, Hash, AsRef, Display)
)]
pub struct TrackerIssueId(String);

/// Whether `id` is visible ASCII with no space.
fn is_visible_ascii(id: &str) -> bool {
    id.chars().all(|char| char.is_ascii_graphic())
}
