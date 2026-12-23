use getset::Getters;
use muster_domain::coordination::WakeRecord;
use muster_protocol::wire::WireForm;
use serde::Serialize;
use typed_builder::TypedBuilder;

/// One wake as `muster wakes --json` shows it.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct WakeEntry {
    /// When it was tried.
    at: String,
    /// The agent whose mail it was for.
    recipient: String,
    /// How far it got.
    reach: String,
    /// Why the user was told instead, when that is how far it got.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// Which try it was.
    attempt: String,
}

/// The newest wakes, as `muster wakes --json` shows them.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct WakeLog {
    /// Each wake, newest first.
    wakes: Vec<WakeEntry>,
}

impl WakeLog {
    /// The log `wakes` make.
    pub fn of(wakes: &[WakeRecord]) -> Self {
        Self::builder()
            .wakes(
                wakes
                    .iter()
                    .map(|wake| {
                        WakeEntry::builder()
                            .at(wake.at().to_wire())
                            .recipient(wake.recipient().to_string())
                            .reach(wake.reach().kind().to_string())
                            .reason(wake.reach().reason().map(|reason| reason.to_string()))
                            .attempt(wake.attempt().to_string())
                            .build()
                    })
                    .collect(),
            )
            .build()
    }
}
