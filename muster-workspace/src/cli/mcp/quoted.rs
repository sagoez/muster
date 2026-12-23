//! Shared text as muster shows it to an agent, in the session context and
//! in the guard's refusals: quoted and escaped within a bound, and credited
//! to its writer.

use std::fmt::{self, Display, Formatter};

use muster_domain::coordination::Author;

use crate::cli::mcp::context::rendering::Rendering;

/// Follows a quoted text cut short.
pub const SHORTENED: &str = "...";
/// The most bytes an agent's label takes as shown.
pub const LABEL_MAX_BYTES: usize = 80;
/// The most bytes a project's name takes as shown.
pub const PROJECT_NAME_MAX_BYTES: usize = 200;
/// The most bytes a folder takes as shown.
pub const ROOT_MAX_BYTES: usize = 600;
/// Credits an agent, before its label.
const BY: &str = "by";
/// Credits a write made through the CLI, which names no one.
const VIA_CLI: &str = "via muster CLI";

/// A piece of shared text, to show quoted.
#[derive(Clone, Copy, Debug)]
pub struct Quoted<'a>(pub &'a str);

impl Quoted<'_> {
    /// It quoted within `max` bytes, or as much of it as fits with
    /// [`SHORTENED`] after it, rendered in one pass.
    pub fn within(self, max: usize) -> String {
        let (start, cut) = Rendering::Quoted.fitted(self.0, max, SHORTENED.len());
        if cut == 0 {
            start
        } else {
            format!("{start}{SHORTENED}")
        }
    }
}

/// How a writer is credited: a write through the CLI, which names no one,
/// as made via muster's CLI, and an agent by its own label, quoted.
#[derive(Clone, Copy, Debug)]
pub struct Credit<'a>(pub &'a Author);

impl Display for Credit<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.0.is_human() {
            f.write_str(VIA_CLI)
        } else {
            write!(f, "{BY} {}", Quoted(self.0.label()).within(LABEL_MAX_BYTES))
        }
    }
}
