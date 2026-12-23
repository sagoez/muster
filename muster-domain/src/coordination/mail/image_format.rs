use strum::{Display, EnumIter, EnumMessage, IntoEnumIterator};

use crate::text::{ListForm, ValueList};

/// How a PNG file starts.
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
/// How a JPEG file starts.
const JPEG_START: &[u8] = b"\xff\xd8\xff";
/// How a GIF file starts, in either of its versions.
const GIF_STARTS: [&[u8]; 2] = [b"GIF87a", b"GIF89a"];
/// How a RIFF container starts.
const RIFF_START: &[u8] = b"RIFF";
/// What a WebP file's container says it holds, after its start and its size.
const WEBP_KIND: &[u8] = b"WEBP";
/// Where a RIFF container says what it holds.
const RIFF_KIND_AT: usize = 8;

/// A kind of image a message may carry: those agents can look at. Its name
/// is its file extension, its message what it is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumIter, EnumMessage)]
#[strum(serialize_all = "kebab-case")]
pub enum ImageFormat {
    /// Portable Network Graphics.
    #[strum(message = "PNG")]
    Png,
    /// JPEG.
    #[strum(message = "JPEG")]
    Jpg,
    /// Graphics Interchange Format.
    #[strum(message = "GIF")]
    Gif,
    /// WebP, a RIFF container.
    #[strum(message = "WebP")]
    Webp,
}

impl ImageFormat {
    /// The format `bytes` are in by how they start, whatever their file was
    /// called; none for anything else.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Option<Self> {
        Self::iter().find(|format| format.opens(bytes))
    }

    /// What every format is called, as alternatives in a sentence.
    #[must_use]
    pub fn names() -> String {
        ValueList::of_values(Self::iter().filter_map(|format| format.get_message()))
            .written(ListForm::Either)
    }

    /// Whether `bytes` start as this format does.
    fn opens(self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => bytes.starts_with(PNG_START),
            Self::Jpg => bytes.starts_with(JPEG_START),
            Self::Gif => GIF_STARTS.iter().any(|start| bytes.starts_with(start)),
            Self::Webp => {
                bytes.starts_with(RIFF_START)
                    && bytes
                        .get(RIFF_KIND_AT..)
                        .is_some_and(|rest| rest.starts_with(WEBP_KIND))
            },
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
