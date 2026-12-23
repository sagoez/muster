use std::path::Path;

use getset::CopyGetters;
use typed_builder::TypedBuilder;

use crate::common::session::start_source::StartSource;

/// The SessionStart an agent hands its hook: the session it runs and why it
/// started.
#[derive(Clone, Debug, CopyGetters, TypedBuilder)]
pub struct SessionStart<'a> {
    /// The session id the hook is handed.
    #[getset(get_copy = "pub")]
    session: &'a str,
    /// Why the session started.
    #[getset(get_copy = "pub")]
    source: StartSource,
}

impl<'a> SessionStart<'a> {
    /// A new agent process's start in `session`.
    pub fn startup(session: &'a str) -> Self {
        Self::builder()
            .session(session)
            .source(StartSource::Startup)
            .build()
    }

    /// The hook's JSON input, as the agent sends it from `cwd`.
    pub fn input(&self, cwd: &Path) -> String {
        serde_json::json!({
            "session_id": self.session,
            "hook_event_name": "SessionStart",
            "source": self.source.to_string(),
            "cwd": cwd,
        })
        .to_string()
    }
}
