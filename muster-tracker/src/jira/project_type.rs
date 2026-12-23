use strum::EnumString;

/// The type Jira gives a project none of whose issues its customers read. A
/// project of any other type is refused, one Jira adds later included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString)]
pub(super) enum InternalProjectType {
    /// A software project.
    #[strum(serialize = "software")]
    Software,
    /// A business project.
    #[strum(serialize = "business")]
    Business,
    /// A product discovery project.
    #[strum(serialize = "product_discovery")]
    ProductDiscovery,
}
