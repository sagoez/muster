use std::error::Error;

use getset::Getters;
use muster_os::sanitize::printable_lines;

use super::{row::Row, row_kind::RowKind};

/// Between a problem's head and its hint on one line of an error message,
/// and between a held port and the hint that frees it.
pub(crate) const HINT_SEPARATOR: &str = "; ";
/// The quotes a name in an error message is wrapped in, inside which a
/// [`HINT_SEPARATOR`] belongs to the name.
const QUOTES: [char; 2] = ['\'', '"'];

/// An error message as a person reads it: its head, and the hint lines
/// under it.
#[derive(Clone, Debug, PartialEq, Eq, Getters)]
#[getset(get = "pub")]
pub struct Problem {
    /// What went wrong.
    head: String,
    /// What to do about it, one line each.
    hints: Vec<String>,
}

impl Problem {
    /// `error`'s message, made printable line by line.
    pub fn of(error: &dyn Error) -> Self {
        Self::read(&printable_lines(&error.to_string()))
    }

    /// `message` split into its head and hints: the first line up to its
    /// first [`HINT_SEPARATOR`] outside quotes, then the rest of that line
    /// and every later line.
    fn read(message: &str) -> Self {
        let mut lines = message.lines();
        let first = lines.next().unwrap_or_default();
        let (head, hint) = match Self::separator_in(first) {
            Some(at) => (&first[..at], Some(&first[at + HINT_SEPARATOR.len()..])),
            None => (first, None),
        };
        Self {
            head: head.to_string(),
            hints: hint
                .into_iter()
                .chain(lines)
                .filter(|line| !line.trim().is_empty())
                .map(str::to_string)
                .collect(),
        }
    }

    /// Where `line` holds its first [`HINT_SEPARATOR`] outside a quoted
    /// name, so a name holding one stays whole. A quote opens a name only at
    /// the start of a word and closes it only at the end of one, so an
    /// apostrophe inside a word, as in `muster's`, opens nothing.
    fn separator_in(line: &str) -> Option<usize> {
        let mut open: Option<char> = None;
        let mut previous: Option<char> = None;
        let mut characters = line.char_indices().peekable();
        while let Some((at, character)) = characters.next() {
            let next = characters.peek().map(|(_, next)| *next);
            match open {
                Some(quote) if character == quote && next.is_none_or(Self::ends_word) => {
                    open = None;
                },
                Some(_) => {},
                None if QUOTES.contains(&character) && previous.is_none_or(char::is_whitespace) => {
                    open = Some(character);
                },
                None if line[at..].starts_with(HINT_SEPARATOR) => return Some(at),
                None => {},
            }
            previous = Some(character);
        }
        None
    }

    /// Whether `character` ends a quoted word: a space or punctuation after it.
    fn ends_word(character: char) -> bool {
        character.is_whitespace() || character.is_ascii_punctuation()
    }

    /// Prints it to stderr: a red `■`, its head, and its hints dimmed under
    /// it.
    pub fn print(&self) {
        self.hints
            .iter()
            .fold(Row::unlabeled(RowKind::Fail, &self.head), Row::with_note)
            .print_on_stderr();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The problem headed `head` with `hints` under it.
    fn problem(head: &str, hints: &[&str]) -> Problem {
        Problem {
            head: head.to_string(),
            hints: hints.iter().map(ToString::to_string).collect(),
        }
    }

    /// A problem's hint goes under its head, and a quoted name holding the
    /// separator stays whole.
    #[test]
    fn a_problem_heads_and_its_hint_goes_under() {
        assert_eq!(
            Problem::read("no registered project is named 'x'; `muster projects` lists them"),
            problem("no registered project is named 'x'", &[
                "`muster projects` lists them"
            ])
        );
        assert_eq!(
            Problem::read("no process 'a; b' in shop; valid names: 'c'"),
            problem("no process 'a; b' in shop", &["valid names: 'c'"])
        );
        assert_eq!(
            Problem::read("could not read /p"),
            problem("could not read /p", &[])
        );
        assert_eq!(
            Problem::read("cannot find muster's state directory; set HOME"),
            problem("cannot find muster's state directory", &["set HOME"]),
            "an apostrophe inside a word opens no quote"
        );
        assert_eq!(
            Problem::read("no project is named 'bob's'; `muster projects` lists them"),
            problem("no project is named 'bob's'", &[
                "`muster projects` lists them"
            ])
        );
    }
}
