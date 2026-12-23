use std::path::{Path, PathBuf};

use muster_domain::{
    coordination::{MailImageError, MessageBody},
    port::MailImages,
};

/// A message's body with the image it carries, if any, until the message is
/// stored: muster's copy of the image goes again when this is dropped before
/// [`Enclosure::stored`], so a send refused for any reason leaves none.
pub struct Enclosure<'a> {
    /// Where the copies are kept.
    images: &'a dyn MailImages,
    /// The copy the body names, if any, until its message is stored.
    kept: Option<PathBuf>,
    /// What the message says, its image named on the last line.
    body: MessageBody,
}

impl<'a> Enclosure<'a> {
    /// `body` carrying a copy of the image at `source`, when one is given.
    ///
    /// # Errors
    /// Returns a [`MailImageError`] for an image that cannot be copied, or
    /// a body that leaves no room to name it.
    pub fn of(
        images: &'a dyn MailImages,
        body: MessageBody,
        source: Option<&Path>,
    ) -> Result<Self, MailImageError> {
        let mut enclosure = Self {
            images,
            kept: source.map(|source| images.keep(source)).transpose()?,
            body,
        };
        if let Some(kept) = &enclosure.kept {
            enclosure.body = enclosure
                .body
                .with_image(kept)
                .map_err(MailImageError::NoRoom)?;
        }
        Ok(enclosure)
    }

    /// What the message says, its image named on the last line.
    pub fn body(&self) -> &MessageBody {
        &self.body
    }

    /// Leaves the copy to the message, now stored, and drops the copies past
    /// their retention, as storing a message drops the messages past theirs.
    pub fn stored(mut self) {
        let kept = self.kept.take();
        self.images.sweep(kept.as_deref());
    }
}

impl Drop for Enclosure<'_> {
    fn drop(&mut self) {
        if let Some(kept) = &self.kept {
            self.images.discard(kept);
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::coordination::{
        MESSAGE_BODY_MAX_BYTES, MessageBodyError, testing::FakeMailImages,
    };

    use super::*;

    /// The image every test sends, and where its copy is kept.
    const SHOT: &str = "/shots/a.png";
    const KEPT: &str = "/kept/a.png";

    /// The body saying `text`.
    fn body(text: &str) -> MessageBody {
        MessageBody::try_new(text).unwrap()
    }

    /// A stored message keeps its copy, which the sweep spares; one without
    /// an image sweeps too.
    #[test]
    fn a_stored_message_keeps_its_image() {
        let images = FakeMailImages::new();

        let carrying = Enclosure::of(&images, body("look"), Some(Path::new(SHOT))).unwrap();
        assert_eq!(carrying.body().image_line(), Some("[image: /kept/a.png]"));
        carrying.stored();
        Enclosure::of(&images, body("hi"), None).unwrap().stored();

        assert_eq!(images.kept(), [PathBuf::from(KEPT)]);
        assert_eq!(images.swept(), [Some(PathBuf::from(KEPT)), None]);
    }

    /// A message never stored, or whose body leaves no room for the image,
    /// leaves no copy and drops no other.
    #[test]
    fn a_message_not_stored_leaves_no_image() {
        let images = FakeMailImages::new();

        drop(Enclosure::of(&images, body("look"), Some(Path::new(SHOT))).unwrap());
        let full = body(&"x".repeat(MESSAGE_BODY_MAX_BYTES));
        let refused = Enclosure::of(&images, full, Some(Path::new(SHOT)));

        assert_eq!(
            refused.err(),
            Some(MailImageError::NoRoom(MessageBodyError::TooLong))
        );
        assert!(images.kept().is_empty());
        assert!(images.swept().is_empty());
    }
}
