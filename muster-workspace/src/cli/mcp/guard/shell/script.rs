/// Characters that end one simple command and start the next, outside quotes.
const SEPARATORS: [char; 6] = [';', '&', '|', '\n', '(', ')'];
/// Ends a line, and with it a comment.
const NEWLINE: char = '\n';
/// Opens and closes a single-quoted word.
const SINGLE_QUOTE: char = '\'';
/// Opens and closes a double-quoted word.
const DOUBLE_QUOTE: char = '"';
/// Escapes the next character outside single quotes.
const BACKSLASH: char = '\\';
/// Starts a comment at the start of a word.
const COMMENT: char = '#';
/// Opens a redirection; doubled, a heredoc or a here-string, after which
/// nothing more is read.
const REDIRECT_IN: char = '<';

/// A shell command line, as the agent sent it.
#[derive(Clone, Copy, Debug)]
pub struct Script<'a>(pub &'a str);

impl Script<'_> {
    /// It cut into simple commands at every separator outside quotes,
    /// leaving out comments, and ending at the first heredoc or here-string
    /// outside quotes, whose body is not read.
    pub fn segments(self) -> Vec<String> {
        let chars: Vec<char> = self.0.chars().collect();
        let mut segments = vec![String::new()];
        let (mut single, mut double) = (false, false);
        let mut at = 0;
        while let Some(&character) = chars.get(at) {
            let quoted = single || double;
            at += 1;
            if character == BACKSLASH && !single {
                Self::push(&mut segments, character);
                if let Some(&next) = chars.get(at) {
                    Self::push(&mut segments, next);
                    at += 1;
                }
                continue;
            }
            if character == SINGLE_QUOTE && !double {
                single = !single;
            } else if character == DOUBLE_QUOTE && !single {
                double = !double;
            } else if !quoted && character == COMMENT && Self::starts_word(&chars, at - 1) {
                while chars.get(at).is_some_and(|next| *next != NEWLINE) {
                    at += 1;
                }
                continue;
            } else if !quoted && character == REDIRECT_IN && chars.get(at) == Some(&REDIRECT_IN) {
                break;
            } else if !quoted && SEPARATORS.contains(&character) {
                segments.push(String::new());
                continue;
            }
            Self::push(&mut segments, character);
        }
        segments
    }

    /// Adds `character` to the last of `segments`.
    fn push(segments: &mut [String], character: char) {
        if let Some(current) = segments.last_mut() {
            current.push(character);
        }
    }

    /// Whether the character at `at` of `chars` starts a word.
    fn starts_word(chars: &[char], at: usize) -> bool {
        at == 0
            || chars
                .get(at - 1)
                .is_some_and(|before| before.is_whitespace() || SEPARATORS.contains(before))
    }
}
