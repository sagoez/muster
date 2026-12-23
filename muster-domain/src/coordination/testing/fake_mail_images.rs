use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use super::guarded::lock;
use crate::{coordination::MailImageError, port::MailImages};

/// Where [`FakeMailImages`] says each copy is.
const KEPT_IN: &str = "/kept";
/// The extension of the files it takes for images.
const IMAGE_EXTENSION: &str = "png";

/// Mail images in memory: a source named `.png` is an image, kept under its
/// own name in `/kept`, and any other is not one.
#[derive(Debug)]
pub struct FakeMailImages {
    /// The copies kept and not discarded, in the order they were made.
    kept: Mutex<Vec<PathBuf>>,
    /// The copy each sweep spared, in order.
    swept: Mutex<Vec<Option<PathBuf>>>,
}

impl FakeMailImages {
    /// A fake that keeps nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            kept: Mutex::new(Vec::new()),
            swept: Mutex::new(Vec::new()),
        }
    }

    /// The copies kept and not discarded, in the order they were made.
    pub fn kept(&self) -> Vec<PathBuf> {
        lock(&self.kept).clone()
    }

    /// The copy each sweep spared, in order, none for a message without one.
    pub fn swept(&self) -> Vec<Option<PathBuf>> {
        lock(&self.swept).clone()
    }
}

impl Default for FakeMailImages {
    fn default() -> Self {
        Self::new()
    }
}

impl MailImages for FakeMailImages {
    fn keep(&self, source: &Path) -> Result<PathBuf, MailImageError> {
        let name = source
            .file_name()
            .filter(|_| {
                source
                    .extension()
                    .is_some_and(|found| found == IMAGE_EXTENSION)
            })
            .ok_or_else(|| MailImageError::NotAnImage(source.to_path_buf()))?;
        let copy = Path::new(KEPT_IN).join(name);
        lock(&self.kept).push(copy.clone());
        Ok(copy)
    }

    fn discard(&self, kept: &Path) {
        lock(&self.kept).retain(|copy| copy != kept);
    }

    fn sweep(&self, sent: Option<&Path>) {
        lock(&self.swept).push(sent.map(Path::to_path_buf));
    }
}
