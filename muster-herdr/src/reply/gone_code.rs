use strum::EnumString;

/// The refusal codes herdr answers with for a pane or server that is no
/// longer there, as when an agent left with its pane. herdr names its codes
/// in snake case, so each is spelled out as herdr prints it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString)]
pub enum GoneCode {
    /// No pane has the id asked about.
    #[strum(serialize = "pane_not_found")]
    PaneNotFound,
    /// No herdr server listens on the socket asked through.
    #[strum(serialize = "server_not_running")]
    ServerNotRunning,
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    /// Only the codes for a pane or server gone read as gone.
    #[test]
    fn only_a_pane_or_server_gone_reads_as_gone() {
        assert_eq!(
            GoneCode::from_str("pane_not_found"),
            Ok(GoneCode::PaneNotFound)
        );
        assert_eq!(
            GoneCode::from_str("server_not_running"),
            Ok(GoneCode::ServerNotRunning)
        );
        assert!(GoneCode::from_str("agent_blocked").is_err());
    }
}
