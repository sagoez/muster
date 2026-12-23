use strum::{Display, EnumIter, EnumString};

/// Who a message was written for: its recipient alone, or every agent of a
/// project, each of whom gets a copy. The one that asks more of its
/// recipient comes first.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Display, EnumString, EnumIter,
)]
#[strum(serialize_all = "kebab-case")]
pub enum Audience {
    /// The recipient alone.
    One,
    /// Every agent seen lately in one project, the recipient's.
    Project,
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    /// Every audience round-trips through the text its column stores.
    #[test]
    fn audiences_round_trip_as_kebab_case() {
        for audience in Audience::iter() {
            assert_eq!(audience.to_string().parse::<Audience>(), Ok(audience));
        }
    }
}
