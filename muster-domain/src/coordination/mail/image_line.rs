use std::path::Path;

use strum::Display;

/// The fragments of a message's last line when it names an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
pub(super) enum ImageLine {
    /// Sets the line apart from the words before it.
    #[strum(serialize = "\n\n")]
    Gap,
    /// Opens the line, before the image's path.
    #[strum(serialize = "[image: ")]
    Open,
    /// Closes the line.
    #[strum(serialize = "]")]
    Close,
}

impl ImageLine {
    /// `body` with a last line naming the image at `path`.
    pub(super) fn after(body: &str, path: &Path) -> String {
        format!(
            "{body}{}{}{}{}",
            Self::Gap,
            Self::Open,
            path.display(),
            Self::Close
        )
    }

    /// The last line of `body` when it reads as one naming an image.
    pub(super) fn of(body: &str) -> Option<&str> {
        body.lines().last().filter(|line| {
            line.starts_with(&Self::Open.to_string()) && line.ends_with(&Self::Close.to_string())
        })
    }
}
