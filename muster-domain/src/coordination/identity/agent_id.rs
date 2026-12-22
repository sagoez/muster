use std::fmt;

use uuid::Uuid;

use crate::coordination::{Author, HUMAN_LABEL};

/// The flag-free environment variable naming an agent explicitly.
pub const MUSTER_AGENT_ENV: &str = "MUSTER_AGENT";
/// The environment variable herdr sets to the pane an agent runs in.
pub const HERDR_PANE_ENV: &str = "HERDR_PANE_ID";
/// The variables herdr sets to name the one pane, tab and workspace a shell
/// runs in. A process muster starts outlives that pane and must not claim
/// it, so no launch carries them.
pub const PANE_IDENTITY_ENV: [&str; 4] = [
    HERDR_PANE_ENV,
    "HERDR_PANE_RUNTIME_ID",
    "HERDR_TAB_ID",
    "HERDR_WORKSPACE_ID",
];
/// Prefix of an identity derived from a herdr pane id.
const HERDR_PANE_PREFIX: &str = "herdr-pane-";
/// Prefix of the random identity an unnamed MCP server falls back to.
const SESSION_PREFIX: &str = "session-";
/// Prefix of an identity derived from an agent's own session id.
const AGENT_SESSION_PREFIX: &str = "agent-";
/// Characters of an agent's session id its identity keeps: the last ones,
/// since a time-ordered id such as a UUIDv7 differs least at its head.
const AGENT_SESSION_CHARS: usize = 12;
/// Hex digits of the random session identity, which an unnamed agent keeps
/// for its whole life, so two agents never draw the same.
const SESSION_HEX_DIGITS: usize = 12;
/// Joins the client name to the identity in the stored label.
const CLIENT_SEPARATOR: char = '@';
/// Stands in for every character an identity part may not hold.
const SLUG_FILL: char = '-';
/// Longest identity part kept, in characters, so a label stays bounded.
const PART_MAX_CHARS: usize = 64;
/// Punctuation an identity part may hold besides ASCII letters and digits.
const PART_PUNCTUATION: &[char] = &['.', '_', '-', ':'];

/// The owner label an MCP connection writes coordination entries under:
/// `<client>@<id>`, or `<id>` when the client gave no usable name. Every part
/// is reduced to letters, digits and `._-:`, so a label is bounded, printable
/// and can never read as the human.
///
/// Hand-written rather than `nutype`: every input is slugged into a valid
/// label, so construction never fails and a fallible constructor would only
/// add an unreachable error.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgentId(String);

impl AgentId {
    /// A random `session-<hex>` id, unique per MCP server process.
    #[must_use]
    pub fn random() -> Self {
        Self(session_id())
    }

    /// This id under `client`, the MCP `clientInfo.name`, prefixed when it
    /// slugs to something; the id alone otherwise.
    #[must_use]
    pub fn with_client(&self, client: Option<&str>) -> Self {
        match client.and_then(slug) {
            Some(client) => Self(format!("{client}{CLIENT_SEPARATOR}{}", self.0)),
            None => self.clone(),
        }
    }

    /// The id an agent names itself by, first match wins: `flag` (`--as`),
    /// [`MUSTER_AGENT_ENV`], then `herdr-pane-<HERDR_PANE_ID>`; none when
    /// nothing names it, as a random id no other process can reproduce. The
    /// pane step is the environment's word alone: an agent whose hooks name
    /// it takes the pane's name only once herdr agrees.
    #[must_use]
    pub fn named(flag: Option<&str>, env: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        Self::declared(flag, env).or_else(|| Self::of_pane(env))
    }

    /// The id the agent was told to use: `flag` (`--as`), else
    /// [`MUSTER_AGENT_ENV`], unless it starts as a name muster gives (a
    /// pane's, a session's or a random one's), which is then ignored.
    /// Unlike a pane's, it is never taken from an
    /// environment the agent merely inherited.
    #[must_use]
    pub fn declared(flag: Option<&str>, env: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        flag.and_then(slug)
            .filter(|name| !Self::is_reserved(name))
            .or_else(|| {
                env(MUSTER_AGENT_ENV)
                    .as_deref()
                    .and_then(slug)
                    .filter(|name| !Self::is_reserved(name))
            })
            .map(Self)
    }

    /// Whether `name` is one muster gives: a herdr pane's, or the exact shape
    /// of a session's or a random one's. A declared name there could deny
    /// the agent muster would give it, or merge two agents; one that merely
    /// starts like them is the user's.
    fn is_reserved(name: &str) -> bool {
        name.starts_with(HERDR_PANE_PREFIX) || Self::is_made_up(name)
    }

    /// Whether `name` is `agent-` or `session-` and exactly the characters
    /// muster makes up after it.
    fn is_made_up(name: &str) -> bool {
        [AGENT_SESSION_PREFIX, SESSION_PREFIX]
            .iter()
            .filter_map(|prefix| name.strip_prefix(prefix))
            .any(|tail| {
                tail.len() == AGENT_SESSION_CHARS
                    && tail
                        .chars()
                        .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
            })
    }

    /// `herdr-pane-<HERDR_PANE_ID>`, as `env` names the pane. The variable
    /// only shows where a process was started from, so an agent takes the
    /// name only once herdr says the pane runs it.
    #[must_use]
    pub fn of_pane(env: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        herdr_pane_id(env).map(Self)
    }

    /// Whether muster made this id up for the agent, from its session or at
    /// random, instead of the agent or its pane naming it.
    #[must_use]
    pub fn is_inferred(&self) -> bool {
        Self::is_made_up(&self.0)
    }

    /// The id an agent's hooks derive from `session`, the session id the
    /// agent hands each hook, so it survives a resume: `agent-` and the
    /// last [`AGENT_SESSION_CHARS`] letters and digits, lowercased. None
    /// when the session id holds fewer, as a short id such as `default` is
    /// one many agents could share.
    #[must_use]
    pub fn of_session(session: &str) -> Option<Self> {
        let mut kept: Vec<char> = session
            .chars()
            .rev()
            .filter(char::is_ascii_alphanumeric)
            .take(AGENT_SESSION_CHARS)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        kept.reverse();
        let tail: String = kept.into_iter().collect();
        (tail.len() == AGENT_SESSION_CHARS).then(|| Self(format!("{AGENT_SESSION_PREFIX}{tail}")))
    }

    /// `raw` as an id, reduced as every id part is; none when nothing usable
    /// is left or it would read as the human.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        slug(raw).map(Self)
    }

    /// `raw` as an id only when it already is one exactly as written, so a
    /// name the id rules would reduce to another agent's never reads as it.
    #[must_use]
    pub fn exactly(raw: &str) -> Option<Self> {
        Self::parse(raw).filter(|id| id.0 == raw)
    }

    /// The id `author` writes under, without its client name; none for the
    /// human.
    #[must_use]
    pub fn of(author: &Author) -> Option<Self> {
        (!author.is_human())
            .then(|| author.label().rsplit(CLIENT_SEPARATOR).next())
            .flatten()
            .map(|id| Self(id.to_owned()))
    }

    /// Whether `author` is this id under any client name: an agent whose
    /// label is this id, or ends with it after the client separator.
    #[must_use]
    pub fn is(&self, author: &Author) -> bool {
        Self::of(author).as_ref() == Some(self)
    }

    /// The author this identity writes coordination entries as.
    #[must_use]
    pub fn author(&self) -> Author {
        Author::agent(&self.0)
    }
}

impl AsRef<str> for AgentId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether `c` may stay in an identity part.
fn is_part_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || PART_PUNCTUATION.contains(&c)
}

/// `raw` reduced to an identity part: disallowed characters become
/// [`SLUG_FILL`], the result is cut to [`PART_MAX_CHARS`] and trimmed of fill.
/// `None` when nothing is left or it would read as the human.
fn slug(raw: &str) -> Option<String> {
    let filled: String = raw
        .trim()
        .chars()
        .take(PART_MAX_CHARS)
        .map(|c| if is_part_char(c) { c } else { SLUG_FILL })
        .collect();
    let part = filled.trim_matches(SLUG_FILL);
    (!part.is_empty() && !part.eq_ignore_ascii_case(HUMAN_LABEL)).then(|| part.to_string())
}

/// `herdr-pane-<HERDR_PANE_ID>`, bounded as a whole as every id part is;
/// none when `env` names no usable pane.
fn herdr_pane_id(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let pane = env(HERDR_PANE_ENV).as_deref().and_then(slug)?;
    slug(&format!("{HERDR_PANE_PREFIX}{pane}"))
}

/// A random `session-<hex>` identity, unique per MCP server process.
fn session_id() -> String {
    let hex = Uuid::new_v4().simple().to_string();
    format!("{SESSION_PREFIX}{}", &hex[..SESSION_HEX_DIGITS])
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// An environment lookup over `vars`.
    fn env_of(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |name| vars.get(name).cloned()
    }

    /// A pane id long enough to fill an id part names an agent within the
    /// bound, so the name reads back as itself.
    #[test]
    fn a_long_pane_name_reads_back_as_itself() {
        let pane = "p".repeat(PART_MAX_CHARS);
        let named = AgentId::named(None, &env_of(&[(HERDR_PANE_ENV, &pane)])).unwrap();

        assert_eq!(named.as_ref().chars().count(), PART_MAX_CHARS);
        assert_eq!(AgentId::parse(named.as_ref()), Some(named));
    }

    /// The flag beats the environment, which beats the herdr pane.
    #[test]
    fn the_first_source_wins() {
        let env = env_of(&[(MUSTER_AGENT_ENV, "reviewer"), (HERDR_PANE_ENV, "3")]);
        assert_eq!(AgentId::named(Some("lead"), &env).unwrap().as_ref(), "lead");
        assert_eq!(AgentId::named(None, &env).unwrap().as_ref(), "reviewer");
        let herdr = env_of(&[(HERDR_PANE_ENV, "3")]);
        assert_eq!(
            AgentId::named(None, &herdr).unwrap().as_ref(),
            "herdr-pane-3"
        );
    }

    /// With nothing to go on, the identity is a random session id.
    #[test]
    fn without_a_source_a_session_id_is_minted() {
        let one = AgentId::random();
        let two = AgentId::random();
        assert!(one.as_ref().starts_with(SESSION_PREFIX));
        assert_eq!(
            one.as_ref().len(),
            SESSION_PREFIX.len() + SESSION_HEX_DIGITS
        );
        assert_ne!(one, two);
    }

    /// The herdr pane names an id, and with no source nothing does, where a
    /// connection takes a random id.
    #[test]
    fn a_named_id_skips_the_session_fallback() {
        let herdr = env_of(&[(HERDR_PANE_ENV, "3")]);
        assert_eq!(
            AgentId::named(None, &herdr).map(|id| id.to_string()),
            Some("herdr-pane-3".to_owned())
        );
        assert_eq!(AgentId::named(None, &env_of(&[])), None);
    }

    /// An id is the author of its own label under any client name, and
    /// never of another id's, one it only ends, or the human's.
    #[test]
    fn an_id_knows_its_own_labels() {
        let id = AgentId::named(Some("lead"), &env_of(&[])).unwrap();
        assert!(id.is(&Author::agent("lead")));
        assert!(id.is(&Author::agent("claude-code@lead")));
        assert!(!id.is(&Author::agent("claude-code@misled")));
        assert!(!id.is(&Author::agent("leader")));
        assert!(!id.is(&Author::human()));
        assert_eq!(AgentId::of(&Author::agent("codex@lead")), Some(id));
        assert_eq!(AgentId::of(&Author::human()), None);
    }

    /// The client name prefixes the identity.
    #[test]
    fn the_client_prefixes_the_label() {
        let env = env_of(&[(HERDR_PANE_ENV, "3")]);
        assert_eq!(
            AgentId::named(None, &env)
                .unwrap()
                .with_client(Some("claude-code"))
                .as_ref(),
            "claude-code@herdr-pane-3"
        );
    }

    /// Spaces, control characters and `@` are slugged; a blank or human source
    /// is skipped for the next one.
    #[test]
    fn untrusted_parts_are_slugged_or_skipped() {
        let env = env_of(&[(MUSTER_AGENT_ENV, "  "), (HERDR_PANE_ENV, "7")]);
        assert_eq!(
            AgentId::named(Some("Human"), &env)
                .unwrap()
                .with_client(Some("Claude Desktop\u{1b}[31m"))
                .as_ref(),
            "Claude-Desktop--31m@herdr-pane-7"
        );
        assert_eq!(
            AgentId::named(Some("a@b"), &env)
                .unwrap()
                .with_client(Some("@@"))
                .as_ref(),
            "a-b"
        );
    }

    /// A long part is cut, so the label stays bounded.
    #[test]
    fn a_long_part_is_cut() {
        let long = "x".repeat(PART_MAX_CHARS * 2);
        let id = AgentId::named(Some(&long), &env_of(&[]))
            .unwrap()
            .with_client(Some(&long));
        assert_eq!(id.as_ref().len(), PART_MAX_CHARS * 2 + 1);
    }

    /// A session id names the agent by its last letters and digits, so the
    /// random tail of a time-ordered id tells sessions apart; a session id
    /// with fewer than that, which many agents could share, names nothing.
    #[test]
    fn a_session_id_names_the_agent_by_its_tail() {
        assert_eq!(
            AgentId::of_session("019a7c2e-5b1d-7f3a-9e4c-6B73F9B0d2a1").map(|id| id.to_string()),
            Some("agent-6b73f9b0d2a1".to_owned())
        );
        assert_eq!(
            AgentId::of_session("a-b-c-d-e-f-g-h-i-j-k-l").map(|id| id.to_string()),
            Some("agent-abcdefghijkl".to_owned())
        );
        assert_eq!(
            AgentId::of_session("a-b-c-d-e-f-g-h-i-j-k").map(|id| id.to_string()),
            None
        );
        assert_eq!(AgentId::of_session("default"), None);
        assert_eq!(AgentId::of_session("--"), None);
    }

    /// A parsed id is slugged as every part is, and the human is none.
    #[test]
    fn a_parsed_id_is_slugged() {
        assert_eq!(
            AgentId::parse(" agent 1 ").map(|id| id.to_string()),
            Some("agent-1".to_owned())
        );
        assert_eq!(AgentId::parse("human"), None);
    }

    /// Only a name that already is an id reads exactly: one the rules would
    /// reduce, to a slug or another agent's id, does not.
    #[test]
    fn only_an_id_as_written_reads_exactly() {
        assert_eq!(
            AgentId::exactly("herdr-pane-3").map(|id| id.to_string()),
            Some("herdr-pane-3".to_owned())
        );
        assert_eq!(AgentId::exactly(" herdr-pane-3"), None);
        assert_eq!(AgentId::exactly("Bob Smith"), None);
        assert_eq!(AgentId::exactly("human"), None);
    }

    /// The author is an agent carrying the label, never the human.
    #[test]
    fn the_author_is_the_label() {
        let id = AgentId::named(Some("lead"), &env_of(&[]))
            .unwrap()
            .with_client(Some("codex"));
        assert_eq!(id.author(), Author::agent("codex@lead"));
        assert!(!id.author().is_human());
    }

    /// A declared name never comes from the pane, which only shows where an
    /// agent was started from; the pane's name is its own accessor.
    #[test]
    fn a_declared_name_is_never_the_pane_s() {
        let herdr = env_of(&[(HERDR_PANE_ENV, "3")]);
        let both = env_of(&[(MUSTER_AGENT_ENV, "designer"), (HERDR_PANE_ENV, "3")]);

        assert_eq!(AgentId::declared(None, &herdr), None);
        assert_eq!(AgentId::declared(None, &both).unwrap().as_ref(), "designer");
        assert_eq!(AgentId::of_pane(&herdr).unwrap().as_ref(), "herdr-pane-3");
        assert_eq!(AgentId::declared(Some("herdr-pane-3"), &env_of(&[])), None);
        assert_eq!(
            AgentId::declared(Some("agent-6b73f9b0d2a1"), &env_of(&[])),
            None
        );
        assert_eq!(
            AgentId::declared(Some("agent-reviewer"), &env_of(&[]))
                .unwrap()
                .as_ref(),
            "agent-reviewer"
        );
        assert_eq!(
            AgentId::declared(Some("session-lead"), &env_of(&[]))
                .unwrap()
                .as_ref(),
            "session-lead"
        );
        assert_eq!(
            AgentId::declared(None, &env_of(&[(MUSTER_AGENT_ENV, "herdr-pane-9")])),
            None
        );
        assert_eq!(AgentId::of_pane(&env_of(&[])), None);
    }

    /// An id made up from a session or at random reads as inferred; one an
    /// agent or its pane gave does not.
    #[test]
    fn only_made_up_ids_are_inferred() {
        assert!(
            AgentId::of_session("019a7c2e-5b1d-7f3a-9e4c-6b73f9b0d2a1")
                .unwrap()
                .is_inferred()
        );
        assert!(AgentId::random().is_inferred());
        assert!(!AgentId::parse("designer").unwrap().is_inferred());
        assert!(!AgentId::parse("agent-reviewer").unwrap().is_inferred());
        assert!(!AgentId::parse("herdr-pane-3").unwrap().is_inferred());
    }
}
