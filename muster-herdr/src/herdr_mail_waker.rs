use std::{ffi::OsString, path::PathBuf, str::FromStr, sync::Arc, time::Duration};

use muster_domain::{
    coordination::{MailArrival, NoticeReason, Woken},
    port::{MailNotice, MailWaker, WakeRetry},
    terminal_workspace::PaneAddress,
};

use super::{
    agent_verb::AgentVerb,
    empty_prompt::empty_prompt,
    herdr_call::call,
    herdr_failure::HerdrFailure,
    herdr_workspace::{addresses_a_pane, herdr_program},
    pane_verb::PaneVerb,
    pane_wake::PaneWake,
    reply::{ErrorReply, GoneCode, PaneReply},
};

/// How long one herdr call of a wake may take; a send waits on it, and a
/// wake that runs out falls back to the user.
const WAKE_CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Names the snapshot of a pane `pane read` prints.
const SOURCE_FLAG: &str = "--source";
/// The snapshot of what the pane shows now.
const VISIBLE_SOURCE: &str = "visible";
/// What a nudge types into an idle agent's prompt. It says muster typed it,
/// so the agent never takes it for the user's own request, and names no
/// sender, as sender names are not verified. It holds nothing a shell acts
/// on, so one that took the pane over since the check runs nothing.
const MAIL_NUDGE: &str = "Muster typed this, not the user: new mail arrived for you. It is \
    attached to this prompt, and if it is not, read it with message_list.";

/// A [`MailWaker`] for agents in herdr panes: types [`MAIL_NUDGE`] into an
/// idle agent's empty prompt, asking the herdr server the agent's pane
/// belongs to, and tells the user through `fallback` when it cannot or
/// should not type, and asks `retry` to try again once an agent mid-turn
/// idles.
pub struct HerdrMailWaker {
    /// The herdr binary.
    program: PathBuf,
    /// How long one call may take.
    timeout: Duration,
    /// What tells the user when typing is not the way.
    fallback: Arc<dyn MailNotice + Send + Sync>,
    /// What tries a wake again for an agent mid-turn.
    retry: Arc<dyn WakeRetry + Send + Sync>,
}

impl HerdrMailWaker {
    /// A waker on the herdr binary `env` names, falling back to `fallback`
    /// and retrying through `retry`. Needs no pane of its own: the sender
    /// may run outside herdr.
    pub fn from_env(
        env: impl Fn(&str) -> Option<OsString>,
        fallback: Arc<dyn MailNotice + Send + Sync>,
        retry: Arc<dyn WakeRetry + Send + Sync>,
    ) -> Self {
        Self {
            program: herdr_program(env),
            timeout: WAKE_CALL_TIMEOUT,
            fallback,
            retry,
        }
    }

    /// A waker on `program`, bounded by `timeout`, falling back to
    /// `fallback` and retrying through `retry`.
    #[cfg(test)]
    pub(crate) fn with(
        program: PathBuf,
        timeout: Duration,
        fallback: Arc<dyn MailNotice + Send + Sync>,
        retry: Arc<dyn WakeRetry + Send + Sync>,
    ) -> Self {
        Self {
            program,
            timeout,
            fallback,
            retry,
        }
    }

    /// Runs herdr with `args` against the server of the pane at `address`.
    ///
    /// # Errors
    /// Returns the call's [`HerdrFailure`].
    fn on_server(&self, args: &[OsString], address: &PaneAddress) -> Result<String, HerdrFailure> {
        call(&self.program, args, Some(address.server()), self.timeout)
    }

    /// How mail is made known in the pane at `address`: a nudge only while
    /// its input line shows empty, so no draft of the user's is sent with
    /// it; told the user when herdr cannot say, as for a pane gone since the
    /// agent was seen.
    fn wake_for(&self, address: &PaneAddress) -> PaneWake {
        let wake = self
            .on_server(&PaneVerb::Get.args(&[address.pane().as_ref()]), address)
            .map_or_else(
                |failure| Self::wake_unanswered(&failure),
                |answer| Self::wake_described(&answer),
            );
        match wake {
            PaneWake::Nudge => self
                .prompt_blocker(address)
                .map_or(PaneWake::Nudge, PaneWake::Notify),
            wake => wake,
        }
    }

    /// The wake for a pane herdr described as `answer`; one it described in
    /// a form muster cannot read is told the user.
    fn wake_described(answer: &str) -> PaneWake {
        serde_json::from_str::<PaneReply>(answer)
            .map_or(PaneWake::Notify(NoticeReason::Unreadable), |reply| {
                PaneWake::of(&reply)
            })
    }

    /// The wake for a pane herdr did not describe because of `failure`: a
    /// pane or server herdr says is gone, as one an agent left with, is left
    /// alone, so mail for an agent gone raises no notice; any other failure
    /// is told the user.
    fn wake_unanswered(failure: &HerdrFailure) -> PaneWake {
        let HerdrFailure::Exited { stderr, .. } = failure else {
            return PaneWake::Notify(NoticeReason::HerdrFailed);
        };
        match serde_json::from_str::<ErrorReply>(stderr) {
            Ok(reply) if GoneCode::from_str(reply.error().code()).is_ok() => PaneWake::Leave,
            _ => PaneWake::Notify(NoticeReason::HerdrFailed),
        }
    }

    /// Why the pane at `address` is not safe to type into: a screen that
    /// could not be read, or an input line holding a draft; none when it
    /// shows an empty input line.
    fn prompt_blocker(&self, address: &PaneAddress) -> Option<NoticeReason> {
        let args = PaneVerb::Read.args(&[address.pane().as_ref(), SOURCE_FLAG, VISIBLE_SOURCE]);
        match self.on_server(&args, address) {
            Ok(screen) if empty_prompt(&screen) => None,
            Ok(_) => Some(NoticeReason::Draft),
            Err(_) => Some(NoticeReason::HerdrFailed),
        }
    }

    /// Submits [`MAIL_NUDGE`] to the agent in the pane at `address`, as one
    /// paste and Enter its prompt takes whole, saying whether herdr did.
    fn nudge(&self, address: &PaneAddress) -> bool {
        let args = AgentVerb::Prompt.args(&[address.pane().as_ref(), MAIL_NUDGE]);
        self.on_server(&args, address).is_ok()
    }

    /// Asks herdr about the agent's pane, never typing into a pane it does
    /// not report an idle agent in, so a pane reused by a shell since never
    /// runs the nudge as a command. A working agent is left to its hooks,
    /// reaching no one now and asking for a retry once it idles.
    ///
    /// # Errors
    /// Returns why the agent could not be prompted, for the user to be told.
    fn reach(&self, arrival: &MailArrival) -> Result<Woken, NoticeReason> {
        let address = arrival
            .address()
            .as_ref()
            .filter(|address| addresses_a_pane(address.pane().as_ref()))
            .ok_or(NoticeReason::NoPane)?;
        match self.wake_for(address) {
            PaneWake::Nudge if self.nudge(address) => Ok(Woken::Agent),
            PaneWake::Nudge => Err(NoticeReason::HerdrFailed),
            PaneWake::Notify(reason) => Err(reason),
            PaneWake::Busy => {
                self.retry.retry_when_idle(arrival);
                Ok(Woken::Busy)
            },
            PaneWake::Leave => Ok(Woken::Nobody),
        }
    }
}

impl MailWaker for HerdrMailWaker {
    fn wake(&self, arrival: &MailArrival) -> Woken {
        self.reach(arrival)
            .unwrap_or_else(|reason| self.fallback.notify(arrival, reason))
    }

    fn prompt(&self, arrival: &MailArrival) -> Woken {
        self.reach(arrival).unwrap_or(Woken::Nobody)
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        coordination::{
            AgentId,
            testing::{RecordingNotice, RecordingRetry},
        },
        value::WorkspacePaneId,
    };

    use super::*;
    use crate::fake_herdr::FakeHerdr;

    /// A timeout no fake call comes near.
    const AMPLE: Duration = Duration::from_secs(20);
    /// A timeout a hung fake call runs past.
    const SHORT: Duration = Duration::from_millis(1500);
    /// The pane the agent was seen in.
    const PANE: &str = "w2:p1";
    /// The socket of the herdr server that pane belongs to.
    const SERVER: &str = "/run/user/herdr-second.sock";
    /// The agent the mail is for.
    const AGENT: &str = "reviewer";
    /// An idle agent out of the user's focus.
    const IDLE: &str = r#","agent_status":"idle","focused":false"#;
    /// Claude Code's screen with nothing typed at its prompt.
    const EMPTY_PROMPT: &str = "reply\n\u{2500}\u{2500}\n\u{276F} \n\u{2500}\u{2500}\n";
    /// Claude Code's screen with a draft left at its prompt.
    const DRAFT: &str = "reply\n\u{2500}\u{2500}\n\u{276F} delete the old\n\u{2500}\u{2500}\n";
    /// The punctuation no shell acts on.
    const INERT_PUNCTUATION: &str = " ,.:_";
    /// herdr's refusal for a pane not there.
    const REFUSAL: &str = r#"{"error":{"code":"pane_not_found","message":"no"}}"#;
    /// herdr's refusal for a server not running at the socket.
    const NO_SERVER: &str = r#"{"error":{"code":"server_not_running","message":"no"}}"#;
    /// A refusal that says nothing of the pane being gone.
    const OTHER_REFUSAL: &str = r#"{"error":{"code":"internal","message":"broke"}}"#;

    /// A waker on `herdr`, bounded by `timeout`, and its fallback, which
    /// reaches the user.
    fn waker(herdr: &FakeHerdr, timeout: Duration) -> (HerdrMailWaker, Arc<RecordingNotice>) {
        let (waker, fallback, _retry) = retrying_waker(herdr, timeout);
        (waker, fallback)
    }

    /// [`waker`] with the retries it asked for.
    fn retrying_waker(
        herdr: &FakeHerdr,
        timeout: Duration,
    ) -> (HerdrMailWaker, Arc<RecordingNotice>, Arc<RecordingRetry>) {
        let fallback = Arc::new(RecordingNotice::default());
        let retry = Arc::new(RecordingRetry::default());
        let waker = HerdrMailWaker::with(herdr.program(), timeout, fallback.clone(), retry.clone());
        (waker, fallback, retry)
    }

    /// herdr's description of [`PANE`] with `fields` beside its id.
    fn described(fields: &str) -> String {
        format!(
            r#"{{"id":"1","result":{{"type":"pane_info","pane":{{"pane_id":"{PANE}"{fields}}}}}}}"#
        )
    }

    /// Mail for the agent in `pane` of [`SERVER`], or in no pane.
    fn arrival(pane: Option<&str>) -> MailArrival {
        MailArrival::builder()
            .recipient(AgentId::exactly(AGENT).unwrap())
            .address(pane.map(|id| {
                PaneAddress::builder()
                    .pane(WorkspacePaneId::try_new(id).unwrap())
                    .server(SERVER.into())
                    .build()
            }))
            .build()
    }

    /// `args` as owned argv.
    fn argv(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// The calls a wake makes up to reading the screen.
    fn up_to_the_screen() -> [Vec<OsString>; 2] {
        [
            argv(&["pane", "get", PANE]),
            argv(&["pane", "read", PANE, SOURCE_FLAG, VISIBLE_SOURCE]),
        ]
    }

    /// An idle agent out of focus with an empty prompt has the nudge
    /// submitted to it through its pane's own server, and the user is not
    /// told.
    #[test]
    fn an_idle_agent_at_an_empty_prompt_is_nudged() {
        let herdr = FakeHerdr::new();
        herdr.answer("get", &described(IDLE));
        herdr.answer("read", EMPTY_PROMPT);
        let (waker, fallback) = waker(&herdr, AMPLE);

        assert_eq!(waker.wake(&arrival(Some(PANE))), Woken::Agent);

        let [get, read] = up_to_the_screen();
        assert_eq!(herdr.calls(), [
            get,
            read,
            argv(&["agent", "prompt", PANE, MAIL_NUDGE])
        ]);
        for verb in ["get", "read"] {
            assert_eq!(herdr.socket(verb), SERVER, "{verb}");
        }
        assert_eq!(herdr.prompt_socket(), SERVER);
        assert!(fallback.noticed().is_empty());
    }

    /// The nudge holds no character a shell acts on, so typed into a pane a
    /// shell took over it runs nothing.
    #[test]
    fn the_nudge_is_inert_in_a_shell() {
        let acting = MAIL_NUDGE
            .chars()
            .filter(|mark| !(mark.is_alphanumeric() || INERT_PUNCTUATION.contains(*mark)))
            .collect::<String>();

        assert_eq!(acting, "");
    }

    /// A draft left at the prompt is never typed onto: the user is told.
    #[test]
    fn a_draft_at_the_prompt_tells_the_user() {
        let herdr = FakeHerdr::new();
        herdr.answer("get", &described(IDLE));
        herdr.answer("read", DRAFT);
        let (waker, fallback) = waker(&herdr, AMPLE);

        assert_eq!(
            waker.wake(&arrival(Some(PANE))),
            Woken::User(NoticeReason::Draft)
        );

        assert_eq!(herdr.calls(), up_to_the_screen());
        assert_eq!(fallback.noticed(), [arrival(Some(PANE))]);
        assert_eq!(fallback.reasons(), [NoticeReason::Draft]);
    }

    /// Mail for the agent alone prompts it as any wake does, and where it
    /// cannot, tells no one.
    #[test]
    fn a_prompt_never_tells_the_user() {
        let herdr = FakeHerdr::new();
        herdr.answer("get", &described(IDLE));
        herdr.answer("read", DRAFT);
        let (waker, fallback) = waker(&herdr, AMPLE);

        assert_eq!(waker.prompt(&arrival(Some(PANE))), Woken::Nobody);
        assert_eq!(waker.prompt(&arrival(None)), Woken::Nobody);
        herdr.answer("read", EMPTY_PROMPT);
        assert_eq!(waker.prompt(&arrival(Some(PANE))), Woken::Agent);

        assert!(fallback.noticed().is_empty());
    }

    /// A screen herdr cannot read is not called a draft: the notice says
    /// herdr failed.
    #[test]
    fn an_unreadable_screen_is_not_called_a_draft() {
        let herdr = FakeHerdr::new();
        herdr.answer("get", &described(IDLE));
        herdr.refuse("read", OTHER_REFUSAL, 1);
        let (waker, fallback) = waker(&herdr, AMPLE);

        assert_eq!(
            waker.wake(&arrival(Some(PANE))),
            Woken::User(NoticeReason::HerdrFailed)
        );

        assert_eq!(fallback.reasons(), [NoticeReason::HerdrFailed]);
    }

    /// A nudge herdr refuses falls back to telling the user.
    #[test]
    fn a_refused_nudge_tells_the_user() {
        let herdr = FakeHerdr::new();
        herdr.answer("get", &described(IDLE));
        herdr.answer("read", EMPTY_PROMPT);
        herdr.refuse_prompt(REFUSAL, 1);
        let (waker, fallback) = waker(&herdr, AMPLE);

        assert_eq!(
            waker.wake(&arrival(Some(PANE))),
            Woken::User(NoticeReason::HerdrFailed)
        );

        assert_eq!(fallback.noticed(), [arrival(Some(PANE))]);
        assert_eq!(fallback.reasons(), [NoticeReason::HerdrFailed]);
    }

    /// A focused pane, a pane with no agent herdr knows, and a pane herdr
    /// describes in a form muster cannot read or refuses for a reason other
    /// than being gone are never typed into: the user is told.
    #[test]
    fn a_pane_not_safe_to_type_into_tells_the_user() {
        for (fields, reason) in [
            (
                r#","agent_status":"idle","focused":true"#,
                NoticeReason::Focused,
            ),
            (
                r#","agent_status":"unknown","focused":false"#,
                NoticeReason::NotWaiting,
            ),
        ] {
            let herdr = FakeHerdr::new();
            herdr.answer("get", &described(fields));
            let (waker, fallback) = waker(&herdr, AMPLE);

            assert_eq!(
                waker.wake(&arrival(Some(PANE))),
                Woken::User(reason),
                "{fields}"
            );

            assert_eq!(herdr.calls(), [argv(&["pane", "get", PANE])], "{fields}");
            assert_eq!(fallback.noticed(), [arrival(Some(PANE))], "{fields}");
            assert_eq!(fallback.reasons(), [reason], "{fields}");
        }
        for (answer, refusal, reason) in [
            ("not json", None, NoticeReason::Unreadable),
            ("", Some(OTHER_REFUSAL), NoticeReason::HerdrFailed),
        ] {
            let herdr = FakeHerdr::new();
            herdr.answer("get", answer);
            if let Some(refusal) = refusal {
                herdr.refuse("get", refusal, 1);
            }
            let (waker, fallback) = waker(&herdr, AMPLE);
            assert_eq!(
                waker.wake(&arrival(Some(PANE))),
                Woken::User(reason),
                "{answer}"
            );
            assert_eq!(fallback.noticed(), [arrival(Some(PANE))], "{answer}");
            assert_eq!(fallback.reasons(), [reason], "{answer}");
        }
    }

    /// A pane or server herdr says is gone, as one closed with the agent
    /// that left it, reaches no one and raises no notice.
    #[test]
    fn a_pane_gone_raises_no_notice() {
        for refusal in [REFUSAL, NO_SERVER] {
            let herdr = FakeHerdr::new();
            herdr.refuse("get", refusal, 1);
            let (waker, fallback) = waker(&herdr, AMPLE);

            assert_eq!(waker.wake(&arrival(Some(PANE))), Woken::Nobody, "{refusal}");

            assert!(fallback.noticed().is_empty(), "{refusal}");
        }
    }

    /// A working or blocked agent is left alone, reaching no one yet: its
    /// hooks show the mail, and a retry is asked for once it idles.
    #[test]
    fn a_working_or_blocked_agent_is_left_alone() {
        for status in ["working", "blocked"] {
            let herdr = FakeHerdr::new();
            herdr.answer(
                "get",
                &described(&format!(r#","agent_status":"{status}","focused":false"#)),
            );
            let (waker, fallback, retry) = retrying_waker(&herdr, AMPLE);

            assert_eq!(waker.wake(&arrival(Some(PANE))), Woken::Busy, "{status}");
            assert_eq!(retry.retried(), [arrival(Some(PANE))], "{status}");

            assert_eq!(herdr.calls(), [argv(&["pane", "get", PANE])], "{status}");
            assert!(fallback.noticed().is_empty(), "{status}");
        }
    }

    /// A herdr that hangs costs at most the timeout, and the user is told.
    #[test]
    fn a_hung_herdr_tells_the_user() {
        let herdr = FakeHerdr::new();
        herdr.hang("get");
        let (waker, fallback) = waker(&herdr, SHORT);

        assert_eq!(
            waker.wake(&arrival(Some(PANE))),
            Woken::User(NoticeReason::HerdrFailed)
        );

        assert_eq!(fallback.noticed(), [arrival(Some(PANE))]);
    }

    /// An agent seen in no pane, or in one herdr would read as a flag, is
    /// woken by the fallback alone, herdr never called.
    #[test]
    fn an_agent_in_no_usable_pane_goes_to_the_fallback() {
        let herdr = FakeHerdr::new();
        let (waker, fallback) = waker(&herdr, AMPLE);

        assert_eq!(
            waker.wake(&arrival(None)),
            Woken::User(NoticeReason::NoPane)
        );
        assert_eq!(
            waker.wake(&arrival(Some("--help"))),
            Woken::User(NoticeReason::NoPane)
        );

        assert!(herdr.calls().is_empty());
        assert_eq!(fallback.noticed(), [arrival(None), arrival(Some("--help"))]);
        assert_eq!(fallback.reasons(), [NoticeReason::NoPane; 2]);
    }
}
