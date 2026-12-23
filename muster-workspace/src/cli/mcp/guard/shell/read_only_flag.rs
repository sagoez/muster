use std::str::FromStr;

use strum::EnumString;

/// A flag that makes any guarded git or gh command only try or describe
/// what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString)]
pub enum ReadOnlyFlag {
    /// A dry run.
    #[strum(serialize = "--dry-run")]
    DryRun,
    /// A help request.
    #[strum(serialize = "-h", serialize = "--help")]
    Help,
}

impl ReadOnlyFlag {
    /// Whether `args` hold one.
    pub fn is_among(args: &[String]) -> bool {
        args.iter().any(|word| Self::from_str(word).is_ok())
    }
}
