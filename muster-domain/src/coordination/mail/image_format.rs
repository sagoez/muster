use strum::{Display, EnumIter, IntoEnumIterator};

/// A kind of image a message may carry: those agents can look at. Its name
/// is its file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumIter)]
#[strum(serialize_all = "kebab-case")]
pub enum ImageFormat {
    /// Portable Network Graphics.
    Png,
    /// JPEG.
    Jpg,
    /// Graphics Interchange Format.
    Gif,
    /// WebP, a RIFF container.
    Webp,
}

impl ImageFormat {
    /// The format `bytes` are in by how they start, whatever their file was
    /// called; none for anything else.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Option<Self> {
        Self::iter().find(|format| format.opens(bytes))
    }

    /// Whether `bytes` start as this format does.
    fn opens(self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Jpg => bytes.starts_with(b"\xff\xd8\xff"),
            Self::Gif => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            Self::Webp => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each format is known by its first bytes, and text, an empty file and
    /// another RIFF container are none.
    #[test]
    fn a_format_is_known_by_how_it_starts() {
        assert_eq!(
            ImageFormat::of(b"\x89PNG\r\n\x1a\nrest"),
            Some(ImageFormat::Png)
        );
        assert_eq!(ImageFormat::of(b"\xff\xd8\xff\xe0"), Some(ImageFormat::Jpg));
        assert_eq!(ImageFormat::of(b"GIF89a.."), Some(ImageFormat::Gif));
        assert_eq!(
            ImageFormat::of(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(ImageFormat::Webp)
        );
        for other in [&b"RIFF\0\0\0\0WAVE"[..], b"RIFF", b"", b"<svg>", b"secret"] {
            assert_eq!(ImageFormat::of(other), None, "{other:?}");
        }
    }
}
