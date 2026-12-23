use std::iter;

use muster_domain::coordination::LedgerEntry;

/// Keeps the character after it from formatting anything.
const ESCAPE: char = '\\';
/// What starts a mention.
const MENTION: char = '@';
/// Shows as nothing, and parts a mention's mark from the name after it.
const WORD_JOINER: char = '\u{2060}';
/// Shows as a space, and indents no line into a code block.
const HARD_SPACE: char = '\u{a0}';
/// Ends a line without starting a paragraph.
const LINE_BREAK: &str = "  \n";

/// `entry` as the Markdown of a comment: what it is and who wrote it, then
/// what it says, as plain text.
pub(super) fn comment_body(entry: &LedgerEntry) -> String {
    format!(
        "**{}** by {} (muster)\n\n{}",
        entry.kind(),
        plain(entry.agent().as_ref()),
        plain(entry.detail().as_ref())
    )
}

/// `text` as Markdown that shows it as it is: no formatting, link, HTML or
/// mention, each line kept.
fn plain(text: &str) -> String {
    text.lines()
        .map(plain_line)
        .collect::<Vec<_>>()
        .join(LINE_BREAK)
}

/// `line` as Markdown that shows it as it is.
fn plain_line(line: &str) -> String {
    let words = line.trim_start();
    let indent = line.chars().count() - words.chars().count();
    let mut plain: String = iter::repeat_n(HARD_SPACE, indent).collect();
    for char in words.chars() {
        if char.is_ascii_punctuation() {
            plain.push(ESCAPE);
        }
        plain.push(char);
        if char == MENTION {
            plain.push(WORD_JOINER);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character Markdown could act on is escaped, so nothing in an
    /// entry links, formats or mentions anyone.
    #[test]
    fn text_formats_nothing_and_mentions_no_one() {
        assert_eq!(plain("@ana"), "\\@\u{2060}ana");
        assert_eq!(plain("https://a.b/c"), "https\\:\\/\\/a\\.b\\/c");
        assert_eq!(plain("<b> *x* `y`"), "\\<b\\> \\*x\\* \\`y\\`");
        assert_eq!(
            plain("a\n    b\n\nc"),
            "a  \n\u{a0}\u{a0}\u{a0}\u{a0}b  \n  \nc"
        );
    }
}
