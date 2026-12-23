use std::fmt::{self, Display, Formatter};

/// The line `muster logs -f` prints where this many bytes were rotated away
/// before they were read.
#[derive(Clone, Copy, Debug)]
pub struct RotatedAway(pub u64);

impl Display for RotatedAway {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[muster: {} bytes of output were rotated away before they were read]",
            self.0
        )
    }
}
