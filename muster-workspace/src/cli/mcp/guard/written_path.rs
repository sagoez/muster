use std::path::{Component, Path, PathBuf};

/// A path a call names, which may not exist yet.
#[derive(Clone, Copy, Debug)]
pub struct WrittenPath<'a>(pub &'a Path);

impl WrittenPath<'_> {
    /// It with its deepest existing folder resolved, so a file not written
    /// yet, or one reached through a symlink, is matched to its project.
    pub fn canonical(self) -> PathBuf {
        let Self(path) = self;
        path.ancestors()
            .find_map(|ancestor| {
                let resolved = ancestor.canonicalize().ok()?;
                let rest = path.strip_prefix(ancestor).ok()?;
                Some(resolved.join(rest))
            })
            .unwrap_or_else(|| path.to_path_buf())
    }

    /// It as [`Self::canonical`] gives it, with each `..` left past its
    /// deepest existing folder taking back the folder before it, as a path
    /// that does not exist yet resolves.
    pub fn resolved(self) -> PathBuf {
        self.canonical()
            .components()
            .fold(PathBuf::new(), |mut read, part| {
                if part == Component::ParentDir {
                    read.pop();
                } else {
                    read.push(part);
                }
                read
            })
    }
}
