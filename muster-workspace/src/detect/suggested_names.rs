/// The names of a source's scripts, recipes or targets that look like a dev
/// process worth starting.
#[derive(Clone, Copy, Debug)]
pub struct SuggestedNames {
    /// Names suggested whole.
    pub(super) words: &'static [&'static str],
    /// Openings of names suggested, whatever follows.
    pub(super) prefixes: &'static [&'static str],
}

impl SuggestedNames {
    /// Whether `name` is one of the words, or starts with one of the
    /// prefixes.
    pub fn suggest(self, name: &str) -> bool {
        self.words.contains(&name) || self.prefixes.iter().any(|prefix| name.starts_with(prefix))
    }
}
