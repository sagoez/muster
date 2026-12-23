use strum::{Display, EnumDiscriminants, EnumIter, EnumMessage, EnumString};

use crate::coordination::{JiraSite, TrackerRefusal};

/// An issue tracker a project's ledger can be sent to, and where it answers.
/// A [`TrackerKind`] says which it is, and its message is the name people know
/// it by.
#[derive(Clone, Debug, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(TrackerKind),
    vis(pub),
    derive(Hash, Display, EnumString, EnumIter, EnumMessage),
    strum(serialize_all = "kebab-case")
)]
pub enum Tracker {
    /// Linear, which has one address.
    #[strum_discriminants(strum(message = "Linear"))]
    Linear,
    /// Jira Cloud, at one site.
    #[strum_discriminants(strum(message = "Jira"))]
    Jira(JiraSite),
}

impl Tracker {
    /// The tracker of `kind` at `site`.
    ///
    /// # Errors
    /// Returns a [`TrackerRefusal`] when Jira is given no site, or Linear
    /// one.
    pub fn at(kind: TrackerKind, site: Option<JiraSite>) -> Result<Self, TrackerRefusal> {
        match (kind, site) {
            (TrackerKind::Linear, None) => Ok(Self::Linear),
            (TrackerKind::Jira, Some(site)) => Ok(Self::Jira(site)),
            (TrackerKind::Linear, Some(_)) => Err(TrackerRefusal::TakesNoSite(kind)),
            (TrackerKind::Jira, None) => Err(TrackerRefusal::NeedsSite(kind)),
        }
    }

    /// Which tracker it is.
    pub fn kind(&self) -> TrackerKind {
        self.into()
    }

    /// The site it answers at, for one that has several.
    pub fn site(&self) -> Option<&JiraSite> {
        match self {
            Self::Linear => None,
            Self::Jira(site) => Some(site),
        }
    }
}

impl TrackerKind {
    /// The name people know it by.
    pub fn name(self) -> &'static str {
        self.get_message().unwrap_or_default()
    }
}
