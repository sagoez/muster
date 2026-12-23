use std::{ffi::OsString, path::PathBuf, time::Duration};

use muster_domain::{
    port::PaneOccupant,
    terminal_workspace::{AgentSessionId, PaneAddress, PaneOccupancy},
};

use super::{
    herdr_call::call, herdr_workspace::herdr_program, pane_verb::PaneVerb, reply::PaneReply,
};

/// How long the one herdr call of a hook may take: a local socket answers
/// at once, and a hook's watchdog ends it at three seconds.
pub const OCCUPANT_CALL_TIMEOUT: Duration = Duration::from_millis(300);

/// A [`PaneOccupant`] that asks the herdr server a pane belongs to which
/// agent session runs in it.
pub struct HerdrPaneOccupant {
    /// The herdr binary.
    program: PathBuf,
    /// How long one call may take.
    timeout: Duration,
}

impl HerdrPaneOccupant {
    /// An occupant check on the herdr binary `env` names.
    pub fn from_env(env: impl Fn(&str) -> Option<OsString>) -> Self {
        Self {
            program: herdr_program(env),
            timeout: OCCUPANT_CALL_TIMEOUT,
        }
    }

    /// A check on `program`, bounded by `timeout`.
    #[cfg(test)]
    pub(crate) fn with(program: PathBuf, timeout: Duration) -> Self {
        Self { program, timeout }
    }
}

impl PaneOccupant for HerdrPaneOccupant {
    /// The session herdr names in the pane; unreported when herdr names
    /// none, unreachable when it cannot be asked or its answer cannot be
    /// read.
    fn occupancy(&self, address: &PaneAddress) -> PaneOccupancy {
        let args = PaneVerb::Get.args(&[address.pane().as_ref()]);
        let Ok(answer) = call(&self.program, &args, Some(address.server()), self.timeout) else {
            return PaneOccupancy::Unreachable;
        };
        let Ok(reply) = serde_json::from_str::<PaneReply>(&answer) else {
            return PaneOccupancy::Unreachable;
        };
        reply
            .session()
            .and_then(|session| AgentSessionId::try_new(session).ok())
            .map_or(PaneOccupancy::Unreported, PaneOccupancy::Session)
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::value::WorkspacePaneId;

    use super::*;
    use crate::fake_herdr::FakeHerdr;

    /// A timeout no fake call comes near.
    const AMPLE: Duration = Duration::from_secs(20);
    /// The pane asked about.
    const PANE: &str = "w2:p1";
    /// The socket of the herdr server it belongs to.
    const SERVER: &str = "/run/user/herdr-second.sock";
    /// The session running in it.
    const SESSION: &str = "019a7c2e-5b1d-7f3a-9e4c-6b73f9b0d2a1";

    /// The pane's address.
    fn address() -> PaneAddress {
        PaneAddress::builder()
            .pane(WorkspacePaneId::try_new(PANE).unwrap())
            .server(PathBuf::from(SERVER))
            .build()
    }

    /// herdr's description of the pane with `fields` beside its id.
    fn described(fields: &str) -> String {
        format!(
            r#"{{"id":"1","result":{{"type":"pane_info","pane":{{"pane_id":"{PANE}"{fields}}}}}}}"#
        )
    }

    /// The occupancy `herdr`'s answer to `pane get` reports.
    fn asked(herdr: &FakeHerdr) -> PaneOccupancy {
        HerdrPaneOccupant::with(herdr.program(), AMPLE).occupancy(&address())
    }

    /// The session herdr names in the pane is the occupant, asked of the
    /// pane's own server.
    #[test]
    fn the_session_herdr_names_is_the_occupant() {
        let herdr = FakeHerdr::new();
        herdr.answer(
            "get",
            &described(&format!(
                r#","agent_session":{{"kind":"id","value":"{SESSION}"}}"#
            )),
        );

        assert_eq!(
            asked(&herdr),
            PaneOccupancy::Session(AgentSessionId::try_new(SESSION).unwrap())
        );
        assert_eq!(herdr.socket("get"), SERVER);
    }

    /// A session herdr gives as anything but an id cannot be told from the
    /// session an agent hands its hooks, so it is unreported, not another
    /// agent's.
    #[test]
    fn a_session_that_is_no_id_is_unreported() {
        let herdr = FakeHerdr::new();
        herdr.answer(
            "get",
            &described(r#","agent_session":{"kind":"path","value":"/tmp/x"}"#),
        );

        assert_eq!(asked(&herdr), PaneOccupancy::Unreported);
    }

    /// A pane whose agent reported no session is unreported, so its name
    /// is not refused on a guess.
    #[test]
    fn a_pane_without_a_session_is_unreported() {
        let herdr = FakeHerdr::new();
        herdr.answer("get", &described(""));

        assert_eq!(asked(&herdr), PaneOccupancy::Unreported);
    }

    /// A herdr that refuses, or answers what cannot be read, is unreachable.
    #[test]
    fn a_herdr_that_cannot_say_is_unreachable() {
        let refusing = FakeHerdr::new();
        refusing.refuse("get", "no server", 1);
        let garbled = FakeHerdr::new();
        garbled.answer("get", "not json");

        assert_eq!(asked(&refusing), PaneOccupancy::Unreachable);
        assert_eq!(asked(&garbled), PaneOccupancy::Unreachable);
    }
}
