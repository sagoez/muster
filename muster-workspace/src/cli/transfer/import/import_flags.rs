use muster_domain::config::ImportMode;
use typed_builder::TypedBuilder;

/// The flags of `muster import` that pick its mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, TypedBuilder)]
pub struct ImportFlags {
    /// Whether `--merge` was given.
    merge: bool,
    /// Whether `--replace` was given.
    replace: bool,
}

impl From<ImportFlags> for ImportMode {
    fn from(flags: ImportFlags) -> Self {
        match (flags.merge, flags.replace) {
            (true, _) => Self::Merge,
            (false, true) => Self::Replace,
            (false, false) => Self::Strict,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mode `--merge` and `--replace` ask for.
    fn import_mode(merge: bool, replace: bool) -> ImportMode {
        ImportFlags::builder()
            .merge(merge)
            .replace(replace)
            .build()
            .into()
    }

    /// The flags pick the mode; neither is strict.
    #[test]
    fn the_flags_pick_the_mode() {
        assert_eq!(import_mode(false, false), ImportMode::Strict);
        assert_eq!(import_mode(true, false), ImportMode::Merge);
        assert_eq!(import_mode(false, true), ImportMode::Replace);
    }
}
