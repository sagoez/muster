use std::fmt::{self, Display, Formatter};

use super::page::LINE_BREAK;

/// What a session-start hook prints, each line ended as the context's lines
/// are.
#[derive(Clone, Copy, Debug)]
pub struct PrintedLines<'a>(pub &'a [String]);

impl Display for PrintedLines<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|line| write!(f, "{line}{LINE_BREAK}"))
    }
}
