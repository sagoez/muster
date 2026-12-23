use muster_domain::config::ConfigError;

use super::listing::Listing;

/// Bytes kept back for the lines that say what was left out: one for each
/// listing, and one more for each that can hold a row that does not read.
/// The tests render the longest of them.
pub(super) const OMISSIONS_RESERVE: usize = 480;
/// Breaks the context's lines.
pub(super) const LINE_BREAK: &str = "\n";
/// Opens a line saying what was left out.
const OMISSION_OPEN: &str = "[";
/// Follows a count of entries left out when more were never read.
pub(super) const OR_MORE: &str = " or more";
/// Stands for the count when only rows never read were left out.
const UNCOUNTED: &str = "more";
/// Follows the count of rows that could not be read, and what they are;
/// the rest still show.
const UNREADABLE: &str = "could not be read]";

/// The listings laid out so far, and the bytes left for the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Page {
    /// The lines of the listings so far.
    lines: Vec<String>,
    /// The bytes the next listings may take.
    left: usize,
}

impl Page {
    /// An empty page with `room` bytes to fill.
    pub(super) fn of(room: usize) -> Self {
        Self {
            lines: Vec::new(),
            left: room,
        }
    }

    /// The bytes the next listings may take.
    pub(super) fn left(&self) -> usize {
        self.left
    }

    /// The lines laid out.
    pub(super) fn into_lines(self) -> Vec<String> {
        self.lines
    }

    /// Lays out `listing` of `rows`, read up to one past its limit, in what
    /// is left of the page and at most what that listing may take: its
    /// heading, each entry `render` fits in what is left, passing over one
    /// that does not so smaller ones after it still show, then a line
    /// counting what was left out and one counting the rows that could not
    /// be read. Rows stop being tried once too little room is left or the
    /// limit is reached, and every row within it not tried is counted; the
    /// row past it, never tried nor counted, only says there may be more.
    /// Nothing is laid out for no rows. The heading and entries come out of
    /// what is left, the two counting lines out of the room kept back for
    /// them.
    pub(super) fn list<T>(
        &mut self,
        listing: Listing,
        rows: &[Result<T, ConfigError>],
        render: impl Fn(&T, usize) -> Option<String>,
    ) {
        if rows.is_empty() {
            return;
        }
        let budget = self.left.min(listing.max_bytes());
        let heading = listing.heading();
        let limit = listing.limit();
        let mut used = heading.len() + LINE_BREAK.len();
        let fits_heading = used <= budget;
        let mut entries = Vec::new();
        let (mut index, mut left_out, mut unreadable) = (0, 0, 0);
        for row in rows {
            let left = budget.saturating_sub(used);
            if !fits_heading || index == limit || left < listing.min_entry_bytes() {
                break;
            }
            index += 1;
            match row
                .as_ref()
                .map(|item| render(item, left - LINE_BREAK.len()))
            {
                Err(_) => unreadable += 1,
                Ok(Some(entry)) if entry.len() + LINE_BREAK.len() <= left => {
                    used += entry.len() + LINE_BREAK.len();
                    entries.push(entry);
                },
                Ok(_) => left_out += 1,
            }
        }
        let untried = &rows[index..rows.len().min(limit)];
        let untried_unreadable = untried.iter().filter(|row| row.is_err()).count();
        unreadable += untried_unreadable;
        left_out += untried.len() - untried_unreadable;
        if fits_heading {
            self.lines.push(heading.to_owned());
            self.lines.extend(entries);
            self.left -= used;
        }
        let omitted = LeftOut {
            count: left_out,
            beyond: rows.len() > limit,
        };
        self.lines.extend(omitted.line(listing));
        if unreadable > 0 {
            self.lines.push(Self::unreadable_line(listing, unreadable));
        }
    }

    /// The line saying `count` rows of `listing` could not be read.
    fn unreadable_line(listing: Listing, count: usize) -> String {
        let (one, many) = listing.nouns();
        let noun = if count == 1 { one } else { many };
        format!("{OMISSION_OPEN}{count} {noun} {UNREADABLE}")
    }

    /// The bytes `lines` take once each ends its line.
    pub(super) fn byte_len(lines: &[String]) -> usize {
        lines.iter().map(|line| line.len() + LINE_BREAK.len()).sum()
    }
}

/// What a listing left out for room.
struct LeftOut {
    /// The entries read and left out.
    count: usize,
    /// Whether there may be more past the listing's limit, never read.
    beyond: bool,
}

impl LeftOut {
    /// The line saying so under `listing`; none when nothing was left out.
    fn line(&self, listing: Listing) -> Option<String> {
        let (one, many) = listing.nouns();
        let (count, noun) = match (self.count, self.beyond) {
            (0, false) => return None,
            (0, true) => (UNCOUNTED.to_owned(), many),
            (count, true) => (format!("{count}{OR_MORE}"), many),
            (count @ 1, false) => (count.to_string(), one),
            (count, false) => (count.to_string(), many),
        };
        Some(format!("{OMISSION_OPEN}{count} {noun} {}", listing.more()))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use strum::IntoEnumIterator;

    use super::*;
    use crate::cli::mcp::context::{entry_lines::TODO_MAX_BYTES, session_context::PAST_LIMIT};

    /// The longest lines saying what was left out, every listing's at once
    /// with the unreadable counts of those read row by row, fit the bytes
    /// kept back for them, so they never push the context past its cap.
    #[test]
    fn the_longest_omissions_fit_their_reserve() {
        let left_out = Listing::iter().filter_map(|listing| {
            LeftOut {
                count: listing.limit(),
                beyond: true,
            }
            .line(listing)
        });
        let unreadable = [Listing::Todos, Listing::Threads, Listing::Notes]
            .map(|listing| Page::unreadable_line(listing, listing.limit()));

        let lines: Vec<String> = left_out.chain(unreadable).collect();

        assert!(
            Page::byte_len(&lines) <= OMISSIONS_RESERVE,
            "{}: {lines:?}",
            Page::byte_len(&lines)
        );
    }

    /// An agent with a short name still shows in the little room left once
    /// others took theirs.
    #[test]
    fn a_short_name_shows_in_the_last_of_the_room() {
        let line = "- \"bob\"";
        let budget = Listing::Agents.heading().len() + line.len() + 2 * LINE_BREAK.len();

        let mut page = Page::of(budget);
        page.list(Listing::Agents, &[Ok(line)], |line, room| {
            (line.len() <= room).then(|| (*line).to_owned())
        });
        let lines = page.lines;

        assert_eq!(lines, [Listing::Agents.heading(), line]);
    }

    /// A listing renders only while an entry could still show: one too big
    /// for the room left is rendered only up to it and passed over for
    /// smaller ones after it, and once the room is full no row is rendered
    /// and every row not tried is counted, with "or more" only when a row
    /// past the limit was read.
    #[test]
    fn a_listing_renders_only_what_could_show() {
        let rendered = Cell::new(0);
        let calls = Cell::new(0);
        let rows: Vec<Result<usize, ConfigError>> =
            [30, 500].into_iter().chain([30; 998]).map(Ok).collect();
        let entry = 30 + LINE_BREAK.len();
        let budget = Listing::Notes.heading().len() + LINE_BREAK.len() + 3 * entry;

        let limit = Listing::Notes.limit();
        let mut page = Page::of(budget);
        page.list(Listing::Notes, &rows, |size, room| {
            calls.set(calls.get() + 1);
            rendered.set(rendered.get() + (*size).min(room + 1));
            (*size <= room).then(|| "x".repeat(*size))
        });
        let used = budget - page.left;
        let lines = page.lines;

        assert_eq!(used, budget, "{lines:?}");
        assert_eq!(lines.len(), 5, "the heading, three entries, a count");
        assert_eq!(calls.get(), 4, "no row rendered once the room is full");
        assert!(
            rendered.get() < 200,
            "the big entry stopped at the room: {}",
            rendered.get()
        );
        assert_eq!(
            lines[4],
            format!(
                "{OMISSION_OPEN}{}{OR_MORE} notes {}",
                limit - 3,
                Listing::Notes.more()
            ),
            "the rows within the limit, the one past it only saying there are more"
        );

        let mut page = Page::of(budget);
        page.list(Listing::Notes, &rows[..10], |size, room| {
            (*size <= room).then(|| "x".repeat(*size))
        });
        let lines = page.lines;
        assert_eq!(
            lines[4],
            format!("{OMISSION_OPEN}7 notes {}", Listing::Notes.more()),
            "the one too big and the six never tried, exactly"
        );
    }

    /// A row past a full listing, within its limit, that does not read is
    /// counted as one that could not be read, never as one left out for
    /// room, and one left out is counted in the singular; the row past the
    /// limit, never tried, is counted as neither, and only says there are
    /// more.
    #[test]
    fn an_unreadable_row_past_the_room_is_counted_as_unreadable() {
        let rows: Vec<Result<usize, ConfigError>> = vec![Ok(30), Err(ConfigError::TooManyLocks)];
        let budget = Listing::Notes.heading().len() + LINE_BREAK.len() + 30 + LINE_BREAK.len();
        let fit = |size: &usize, room: usize| (*size <= room).then(|| "x".repeat(*size));

        let mut page = Page::of(budget);
        page.list(Listing::Notes, &rows, fit);
        let lines = page.lines;

        assert_eq!(
            lines.last().unwrap(),
            &format!("{OMISSION_OPEN}1 note {UNREADABLE}")
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains(Listing::Notes.more())),
            "{lines:?}"
        );

        let mut page = Page::of(budget);
        page.list(Listing::Notes, &[Ok(30), Ok(30)], fit);
        let lines = page.lines;
        assert_eq!(
            lines.last().unwrap(),
            &format!("{OMISSION_OPEN}1 note {}", Listing::Notes.more())
        );

        let full: Vec<Result<usize, ConfigError>> = (0..Listing::Todos.limit())
            .map(|_| Ok(30))
            .chain([Err(ConfigError::TooManyLocks)])
            .collect();
        let one_todo = Listing::Todos.heading().len() + LINE_BREAK.len() + 30 + LINE_BREAK.len();
        let mut page = Page::of(one_todo);
        page.list(Listing::Todos, &full, fit);
        let lines = page.lines;
        assert_eq!(
            lines.last().unwrap(),
            &format!(
                "{OMISSION_OPEN}{}{OR_MORE} open todos {}",
                Listing::Todos.limit() - 1,
                Listing::Todos.more()
            ),
            "an unreadable row past the limit, never tried, is not counted, only says there are more"
        );
    }

    /// A listing with no rows pushes nothing, not even its heading.
    #[test]
    fn an_empty_listing_pushes_nothing() {
        let rows: Vec<Result<usize, ConfigError>> = Vec::new();

        let mut page = Page::of(Listing::Todos.max_bytes());
        page.list(Listing::Todos, &rows, |size, room| {
            (*size <= room).then(|| "x".repeat(*size))
        });
        let used = Listing::Todos.max_bytes() - page.left;
        let lines = page.lines;

        assert_eq!(used, 0);
        assert!(lines.is_empty(), "{lines:?}");
    }

    /// The line counting todos left out takes its room from what is kept
    /// back for such lines, never again from the notes' room.
    #[test]
    fn the_todos_omission_line_leaves_the_notes_room_whole() {
        let rows: Vec<Result<usize, ConfigError>> = (0..Listing::Todos.limit() + PAST_LIMIT)
            .map(|_| Ok(TODO_MAX_BYTES / 4))
            .collect();

        let mut page = Page::of(TODO_MAX_BYTES);
        page.list(Listing::Todos, &rows, |size, room| {
            (*size <= room).then(|| "x".repeat(*size))
        });
        let used = TODO_MAX_BYTES - page.left;
        let lines = page.lines;

        let omission = lines.last().unwrap().clone();
        assert!(omission.contains(Listing::Todos.more()), "{lines:?}");
        assert_eq!(
            used + omission.len() + LINE_BREAK.len(),
            Page::byte_len(&lines)
        );
    }
}
