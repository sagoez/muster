use std::fmt::{self, Display, Formatter};

/// Around the count of lines a filtered log read dropped.
const OMITTED_OPEN: &str = "[... ";
const OMITTED_CLOSE: &str = " earlier lines omitted]";

/// The line a filtered `muster logs` opens with when its caps dropped that
/// many of the oldest lines.
pub struct OmittedLines(pub usize);

impl Display for OmittedLines {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{OMITTED_OPEN}{}{OMITTED_CLOSE}", self.0)
    }
}
