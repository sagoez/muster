use strum::EnumProperty;

/// The property naming one of a noun.
const ONE: &str = "one";
/// The property naming any other number of it.
const MANY: &str = "many";

/// What doctor counts in the folder an earlier muster bound holder sockets
/// in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumProperty)]
pub(super) enum LegacyNoun {
    /// Anything the folder lists.
    #[strum(props(one = "entry", many = "entries"))]
    Entry,
    /// A holder's socket or handover file.
    #[strum(props(one = "file", many = "files"))]
    File,
    /// A holder's socket.
    #[strum(props(one = "socket", many = "sockets"))]
    Socket,
}

impl LegacyNoun {
    /// `count` of it, as a person writes it.
    pub(super) fn counted(self, count: usize) -> String {
        let number = if count == 1 { ONE } else { MANY };
        format!("{count} {}", self.get_str(number).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A count of one takes the singular, any other the plural.
    #[test]
    fn a_count_takes_its_number() {
        assert_eq!(LegacyNoun::File.counted(1), "1 file");
        assert_eq!(LegacyNoun::File.counted(2), "2 files");
        assert_eq!(LegacyNoun::Entry.counted(0), "0 entries");
    }
}
