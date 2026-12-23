use std::fmt::{self, Display, Formatter};

use muster_domain::coordination::Author;

/// Columns before an author attribution suffix on a listed line.
const ATTRIBUTION_GAP: &str = "  ";

/// Who wrote a coordination entry, as a trailing `(by <name>)`. It says
/// nothing for the human, so a human's own lists stay uncluttered and an
/// agent's contributions stand out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Attribution<'a>(pub(crate) &'a Author);

impl Display for Attribution<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.0.is_human() {
            return Ok(());
        }
        write!(f, "{ATTRIBUTION_GAP}(by {})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The human writer gets no attribution; an agent gets a `(by name)` suffix.
    #[test]
    fn attribution_marks_only_agents() {
        assert_eq!(Attribution(&Author::human()).to_string(), "");
        assert_eq!(
            Attribution(&Author::agent("claude")).to_string(),
            "  (by claude)"
        );
    }
}
