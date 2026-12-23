use muster_domain::text::{ListForm, ValueList};
use strum::{EnumIter, EnumProperty, EnumString, IntoEnumIterator, IntoStaticStr};

/// The property marking a memory type every agent should read.
const SHARED: &str = "shared";

/// The type a Claude Code memory file declares. A fact about the work is
/// shared: every agent should read it, so it belongs in a muster note. The
/// rest are about how to work with the user, which that agent's memory
/// keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, EnumIter, EnumProperty, IntoStaticStr)]
#[strum(serialize_all = "kebab-case", ascii_case_insensitive)]
pub enum MemoryType {
    /// Who the user is.
    User,
    /// How the user wants the work done.
    Feedback,
    /// Ongoing work, decisions and constraints of a project.
    #[strum(props(shared = true))]
    Project,
    /// Where something lives outside the code: tickets, dashboards, URLs.
    #[strum(props(shared = true))]
    Reference,
}

impl MemoryType {
    /// Whether every agent should read a memory of this type.
    pub fn shared(self) -> bool {
        self.get_bool(SHARED).unwrap_or_default()
    }

    /// The names of the two types an agent's own memory keeps, joined as a
    /// sentence lists them: `user and feedback`.
    pub fn kept_names() -> String {
        ValueList::of_values(
            Self::iter()
                .filter(|kind| !kind.shared())
                .map(<&'static str>::from),
        )
        .written(ListForm::All)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Memory keeps the types that are not shared, named as a sentence does.
    #[test]
    fn memory_keeps_user_and_feedback() {
        assert_eq!(MemoryType::kept_names(), "user and feedback");
    }
}
