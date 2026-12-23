use nutype::nutype;
use uuid::{Uuid, Version};

/// The id muster gives a comment before it is first sent, a UUID v4, so a
/// send whose answer was lost can be looked up rather than repeated.
#[nutype(
    validate(predicate = is_uuid_v4),
    derive(Debug, Clone, PartialEq, Eq, Hash, AsRef, Display)
)]
pub struct CommentId(String);

/// Whether `id` reads as a UUID v4.
fn is_uuid_v4(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|id| id.get_version() == Some(Version::Random))
}

impl CommentId {
    /// A fresh id for a comment not yet sent.
    ///
    /// # Errors
    /// Returns the newtype's validation error if its rule ever diverges from
    /// what a generated UUID v4 reads as.
    pub fn generate() -> Result<Self, CommentIdError> {
        Self::try_new(Uuid::new_v4().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A generated id reads back; text that is no UUID v4 does not.
    #[test]
    fn an_id_is_a_uuid_v4() {
        assert!(CommentId::generate().is_ok());
        for refused in ["", "7", "00000000-0000-0000-0000-000000000000"] {
            assert!(CommentId::try_new(refused).is_err(), "{refused}");
        }
    }
}
