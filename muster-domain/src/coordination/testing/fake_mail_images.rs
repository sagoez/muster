use std::path::{Path, PathBuf};

use crate::{coordination::MailImageError, port::MailImages};

/// Where [`FakeMailImages`] says each copy is.
const KEPT_IN: &str = "/kept";

/// Mail images in memory: a source named `.png` is an image, kept under its
/// own name in `/kept`, and any other is not one.
#[derive(Debug, Default)]
pub struct FakeMailImages;

impl MailImages for FakeMailImages {
    fn keep(&self, source: &Path) -> Result<PathBuf, MailImageError> {
        match (source.extension(), source.file_name()) {
            (Some(extension), Some(name)) if extension == "png" => {
                Ok(Path::new(KEPT_IN).join(name))
            },
            _ => Err(MailImageError::NotAnImage(source.to_path_buf())),
        }
    }
}
