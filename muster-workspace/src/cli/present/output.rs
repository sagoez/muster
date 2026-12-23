//! Every write a command makes to stdout, and how it ends: a reader that
//! went away, as `| head` does, ends the command quietly with the code its
//! outcome already set; any other failure to write is reported and fails.

use std::io::{self, Write};

use super::or_end::OrEnd;

/// What a command writes to stdout.
#[derive(Clone, Copy, Debug)]
pub enum Output<'a> {
    /// Bytes as they are, with no styling stripped or added.
    Raw(&'a [u8]),
    /// Text and a line break, its styling stripped where it cannot show.
    Line(&'a str),
}

impl Output<'_> {
    /// Writes it at once, or ends the command.
    pub fn emit(self) {
        match self {
            Self::Raw(bytes) => {
                let mut stdout = io::stdout().lock();
                stdout.write_all(bytes).and_then(|()| stdout.flush())
            },
            Self::Line(text) => {
                let mut stdout = anstream::stdout();
                stdout
                    .write_all(format!("{text}\n").as_bytes())
                    .and_then(|()| stdout.flush())
            },
        }
        .or_end();
    }
}
