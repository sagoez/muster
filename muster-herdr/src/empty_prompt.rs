//! Whether an agent's input line, as its pane shows it, holds nothing the
//! user typed.

/// Starts the input line of Claude Code's prompt.
const PROMPT_MARK: char = '\u{276F}';
/// Draws the rules above and below Claude Code's input box.
const RULE_MARK: char = '\u{2500}';

/// Whether `line` is a rule, drawn of [`RULE_MARK`] alone.
fn is_rule(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && line.chars().all(|mark| mark == RULE_MARK)
}

/// Whether Claude Code's input box, the last two rules of `screen` and what
/// lies between them, holds a [`PROMPT_MARK`] line with nothing after the
/// mark and no line under it with anything on it, so a draft of several
/// lines reads as typed. Only the box counts, so a bare mark in the
/// transcript above never reads as an empty prompt; a screen with no box,
/// as another agent's, reads as not empty, so a nudge never lands on a
/// draft muster cannot see, and a placeholder the prompt shows reads as
/// not empty too, which only costs a notification.
pub(crate) fn empty_prompt(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let rules: Vec<usize> = (0..lines.len()).filter(|at| is_rule(lines[*at])).collect();
    let [.., top, bottom] = rules[..] else {
        return false;
    };
    let mut boxed = lines[top + 1..bottom].iter();
    boxed
        .next()
        .and_then(|line| line.trim_start().strip_prefix(PROMPT_MARK))
        .is_some_and(|rest| rest.trim().is_empty())
        && boxed.all(|line| line.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only an input box whose mark has nothing after it, and nothing on
    /// the lines below the mark, is empty; a mark outside the box never
    /// counts.
    #[test]
    fn only_a_bare_input_box_is_empty() {
        let rule = "\u{2500}\u{2500}\u{2500}";
        let cases = [
            (format!("{rule}\n\u{276F}\u{a0}\n{rule}\n  status"), true),
            (
                format!("\u{276F} done before\nreply\n{rule}\n\u{276F} \n{rule}"),
                true,
            ),
            (
                format!("{rule}\n\u{276F} delete the old migrations and\n{rule}"),
                false,
            ),
            (
                format!("{rule}\n\u{276F} \n  then drop the table\n{rule}"),
                false,
            ),
            (format!("{rule}\n  pasted\n\u{276F} \n{rule}"), false),
            ("reply\n\u{276F} \n> ".to_string(), false),
            ("\u{276F} \nreply\n\u{276F} half typed".to_string(), false),
            (format!("{rule}\n\u{276F} "), false),
            ("$ ls\nsrc\n$ ".to_string(), false),
            (String::new(), false),
        ];
        for (screen, expected) in cases {
            assert_eq!(empty_prompt(&screen), expected, "{screen:?}");
        }
    }
}
