use std::fmt::{self, Display, Formatter};

/// A word of a command line, written quoted for a shell when it needs it.
#[derive(Clone, Copy, Debug)]
pub struct ShellWord<'a>(pub &'a str);

impl Display for ShellWord<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match shlex::try_quote(self.0) {
            Ok(quoted) => f.write_str(&quoted),
            Err(_) => f.write_str(self.0),
        }
    }
}
