use std::path::Path;

use muster_os::bounded_read::read_bounded;

/// Largest file a detector reads; anything bigger is not a stack definition
/// worth guessing from.
const MAX_SOURCE_BYTES: u64 = 1024 * 1024;

/// The folder `muster init` reads the files of.
#[derive(Clone, Copy, Debug)]
pub struct SourceFolder<'a>(pub &'a Path);

impl SourceFolder<'_> {
    /// The text of the first of `names` under it that is a regular file no
    /// larger than [`MAX_SOURCE_BYTES`].
    pub fn read_first(self, names: &[&str]) -> Option<String> {
        names.iter().find_map(|name| Self::read(&self.0.join(name)))
    }

    /// The text of each of `names` under it that can be read, in order.
    pub fn read_each(self, names: &[&str]) -> Vec<String> {
        names
            .iter()
            .filter_map(|name| Self::read(&self.0.join(name)))
            .collect()
    }

    /// Whether any of `names` under it is a file.
    pub fn any_exists(self, names: &[&str]) -> bool {
        names.iter().any(|name| self.0.join(name).is_file())
    }

    /// The text of `path` when it is a regular UTF-8 file no larger than
    /// [`MAX_SOURCE_BYTES`].
    fn read(path: &Path) -> Option<String> {
        read_bounded(path, MAX_SOURCE_BYTES).ok()
    }
}
