use muster_domain::coordination::{
    FoundIssue, IssueUrl, TeamKey, TrackedIssue, TrackerFailure, TrackerIssueId,
};
use typed_builder::TypedBuilder;

/// Why an issue described out of form is refused.
pub(crate) const ODD_ISSUE: &str = "it described the issue in a form muster does not read";

/// An issue as a tracker describes it, before it is known to be in form.
#[derive(TypedBuilder)]
pub(crate) struct DescribedIssue {
    /// The tracker's own id for it.
    id: String,
    /// Where people open it.
    url: String,
    /// The team it belongs to.
    team: String,
}

impl TryFrom<DescribedIssue> for TrackedIssue {
    type Error = TrackerFailure;

    /// Refuses an id, an address or a team out of form.
    fn try_from(described: DescribedIssue) -> Result<Self, TrackerFailure> {
        match (
            TrackerIssueId::try_new(described.id),
            IssueUrl::try_new(described.url),
            TeamKey::try_new(described.team),
        ) {
            (Ok(id), Ok(url), Ok(team)) => Ok(Self::builder()
                .found(FoundIssue::builder().id(id).url(url).build())
                .team(team)
                .build()),
            _ => Err(TrackerFailure::Refused(ODD_ISSUE.to_string())),
        }
    }
}
