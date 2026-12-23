use crate::coordination::{JiraSite, TrackerKind, TrackerRefusal};

/// An issue tracker and where it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tracker {
    /// Linear, which has one address.
    Linear,
    /// Jira Cloud, at one site.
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
        match self {
            Self::Linear => TrackerKind::Linear,
            Self::Jira(_) => TrackerKind::Jira,
        }
    }

    /// The site it answers at, for one that has several.
    pub fn site(&self) -> Option<&JiraSite> {
        match self {
            Self::Linear => None,
            Self::Jira(site) => Some(site),
        }
    }
}
