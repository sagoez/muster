use strum::{EnumProperty, IntoStaticStr};

/// What a command counts, with its word for one and for any other count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumProperty)]
pub(crate) enum Noun {
    /// A row warning of something.
    #[strum(props(one = "hint", many = "hints"))]
    Hint,
    /// A coordination note.
    #[strum(props(one = "note", many = "notes"))]
    Note,
    /// A process.
    #[strum(props(one = "process", many = "processes"))]
    Process,
    /// A process's restart.
    #[strum(props(one = "restart", many = "restarts"))]
    Restart,
    /// A coordination todo.
    #[strum(props(one = "todo", many = "todos"))]
    Todo,
    /// A key-value entry.
    #[strum(props(one = "value", many = "values"))]
    Value,
}

/// Which of a noun's words a count takes.
#[derive(Clone, Copy, Debug, IntoStaticStr)]
#[strum(serialize_all = "kebab-case")]
enum Number {
    /// The word for one.
    One,
    /// The word for any other count.
    Many,
}

impl Noun {
    /// `count` of it, as a person writes it.
    pub(crate) fn counted(self, count: usize) -> String {
        let number = if count == 1 {
            Number::One
        } else {
            Number::Many
        };
        format!(
            "{count} {}",
            self.get_str(number.into()).unwrap_or_default()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A count of one takes the singular, any other the plural.
    #[test]
    fn a_count_takes_its_number() {
        assert_eq!(Noun::Process.counted(1), "1 process");
        assert_eq!(Noun::Process.counted(2), "2 processes");
        assert_eq!(Noun::Hint.counted(0), "0 hints");
    }
}
