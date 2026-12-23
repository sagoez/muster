//! Whether the guard refuses a call, and the reason it gives: pure, from
//! the todos and locks the call's projects hold, or, for a fact bound for
//! Claude Code's memory, the project whose notes should hold it.

use muster_domain::{
    constants::{APP_NAME, MCP_SUBCOMMAND},
    coordination::{
        AgentId, Author, ClaimState, LOCK_NOTE_MAX_CHARS, LOCK_TTL_MAX, Lock, MUSTER_AGENT_ENV,
        TODO_LEASE_MAX, Todo, TodoStatus,
    },
    project::Project,
    text::{ListForm, Mark, ValueList},
    value::EpochSeconds,
};
use muster_mcp::ToolName;
use typed_builder::TypedBuilder;

use crate::cli::mcp::{
    guard::{
        checkout_scope::CheckoutScope, memory::memory_type::MemoryType, todo_scope::TodoScope,
        tool_call::ToolCall,
    },
    quoted::{Credit, PROJECT_NAME_MAX_BYTES, Quoted, ROOT_MAX_BYTES},
};

/// The most bytes a todo id takes in a refusal.
const ID_MAX_BYTES: usize = 80;
/// Opens every refusal: why the guard holds the call.
const DENY_LEAD: &str = "muster's plugin holds this call until the work is announced, so every \
    agent sees who is doing what and no two agents change one checkout.";
/// Closes every refusal: how a person goes past it.
const DENY_TAIL: &str = "A person who wants this done anyway can run it themselves, which no \
    hook checks.";
/// Opens the way out of a refusal that outlives a claim, before the id the
/// hook sees.
const OTHER_ID_LEAD: &str = "If you already hold the todo asked for and are still refused, this \
    hook sees you as";
/// Says why the server may write under another id, before the names it
/// may be given of its own.
const OTHER_ID_CAUSE: &str = "while muster's MCP server writes under another id: one run \
    through a wrapper rather than straight from the agent, a second muster server, one given";
/// The MCP server's flag naming the agent it writes as.
const AS_FLAG: &str = "--as";
/// Ends the causes and says what the user changes.
const OTHER_ID_TAIL: &str = "after the agent was named, or one whose first call could not mark \
    the agent. Stop and ask the user to make";
/// Follows the command the agent's MCP server should run.
const OTHER_ID_RESTART: &str = "the agent's one muster MCP server, run straight from it, and to \
    restart the session.";
/// Separates the sentences of a refusal.
const SENTENCE_BREAK: &str = " ";
/// Says no todo of this agent's is in progress, before the project's name.
const NO_TODO: &str = "No todo is in progress under you in the muster project";
/// Asks for the todo of the work, before the call claiming it.
const CLAIM_THE_ONE: &str = "Claim the one for this work:";
/// Offers adding the todo, before the call adding it.
const OR_ADD: &str = "Or add it:";
/// Joins adding a todo to claiming it.
const THEN: &str = ", then";
/// Opens a lapsed claim, before the todo's id.
const LAPSED_LEAD: &str = "Your claim on the todo";
/// Between the todo's id and its project's name.
const IN_PROJECT: &str = "in the muster project";
/// Says the claim lapsed, before the call taking it again.
const LAPSED_TAIL: &str = "lapsed. Claim it again:";
/// Opens a sentence about a checkout, before its root.
const THE_CHECKOUT: &str = "The checkout";
/// Says the checkout's lock is free, before the call taking it.
const NEEDS_LOCK: &str = "needs its lock before git changes or publishes it:";
/// Follows the call taking a lock.
const RELEASE_LATER: &str = "lock_release frees it when you are done.";
/// Says another agent holds the checkout, before its holder's credit.
const HELD: &str = "is held";
/// Follows what the holder's lease has left.
const LEFT: &str = "left,";
/// Before the id of the holder's in-progress todo.
const ON_TODO: &str = "on the todo";
/// Where the holder's todo is read in full.
const SEE_TODO_LIST: &str = "(todo_list shows it).";
/// Said when the holder has no todo in progress.
const NO_HOLDER_TODO: &str = "with no todo in progress.";
/// How to proceed while another agent holds the checkout.
const WORK_ELSEWHERE: &str = "Work in a worktree of your own (git worktree add) or wait; if \
    that agent is gone, ask the user to free its lock.";
/// Ends a sentence that ends with a call.
const FULL_STOP: &str = ".";
/// The argument naming a project.
const PROJECT_ARG: &str = "project";
/// The argument naming a note.
const KEY_ARG: &str = "key";
/// The argument giving a note's body.
const BODY_ARG: &str = "body";
/// The argument naming a todo.
const ID_ARG: &str = "id";
/// The argument giving a todo's lease.
const LEASE_ARG: &str = "lease_s";
/// The argument giving a todo's title.
const TITLE_ARG: &str = "title";
/// The argument naming a lock.
const NAME_ARG: &str = "name";
/// The argument giving a lock's note.
const NOTE_ARG: &str = "note";
/// The argument giving a lock's time-to-live.
const TTL_ARG: &str = "ttl_s";
/// Stands for the id of a todo `todo_list` shows.
const LISTED_ID: &str = "<its id from todo_list>";
/// Stands for the id `todo_add` returns.
const ADDED_ID: &str = "<the id todo_add returned>";
/// Stands for the title of a new todo.
const NEW_TITLE: &str = "<the repo, the branch and what you are doing>";
/// Why a fact about the work leaves Claude Code's memory, before the call
/// writing it to a note.
const MEMORY_LEAD: &str = "This memory file holds a fact about the work, which only Claude Code \
    reads. muster's notes are the memory every agent shares, Claude Code, Codex or any other, \
    so the next one can read what you learned and carry on. Write it as a note instead, \
    leaving out secrets such as tokens, keys and signed links, since anyone on this machine \
    reads notes:";
/// Where a fact about another repository goes, and how an old memory file
/// of this kind is cleared.
const MEMORY_ELSEWHERE: &str = "When it is about another repository, pass that project \
    instead; project_list names them all. To clear an old memory file of this kind, move what \
    it holds to a note and delete the file.";
/// What Claude Code's memory keeps, before the names of its types.
const MEMORY_KEEPS: &str = "Keep Claude Code's memory for how to work with this user, its types";
/// Stands for a new note's key.
const NOTE_KEY_PLACEHOLDER: &str = "<a short kebab-case key>";
/// Stands for a new note's body.
const NOTE_BODY_PLACEHOLDER: &str = "<the fact, with why it holds>";

/// The refusals of a call one agent makes, judged at one moment.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct Refusal<'a> {
    /// The agent calling.
    me: &'a AgentId,
    /// The moment its claims and locks are read at.
    now: EpochSeconds,
}

impl Refusal<'_> {
    /// The reason to refuse writing a fact about the work into Claude Code's
    /// memory, with the call writing it to a note of `project` instead.
    pub fn for_memory(project: &Project) -> String {
        let write = ToolCall::of(ToolName::NoteWrite)
            .arg(PROJECT_ARG, &Self::root_of(project))
            .arg(KEY_ARG, NOTE_KEY_PLACEHOLDER)
            .arg(BODY_ARG, NOTE_BODY_PLACEHOLDER);
        let kept = MemoryType::kept_names();
        format!(
            "{MEMORY_LEAD} {write}{FULL_STOP} {MEMORY_ELSEWHERE} {MEMORY_KEEPS} {kept}{FULL_STOP}"
        )
    }

    /// The reason to refuse the call, or none to let it run. It needs a todo
    /// the agent holds in progress in each of `todo_scopes`, and the lock of
    /// each of `checkouts`. Every missing piece is named with the call that
    /// supplies it; a lock another agent holds names that agent and the id
    /// of its in-progress todo, never anything it wrote.
    pub fn of(&self, todo_scopes: &[TodoScope], checkouts: &[CheckoutScope]) -> Option<String> {
        let mut fixes: Vec<String> = todo_scopes
            .iter()
            .filter_map(|scope| self.todo_fix(scope))
            .collect();
        if !fixes.is_empty() {
            let id = Quoted(self.me.as_ref()).within(ID_MAX_BYTES);
            let command = Mark::Code.around(format!("{APP_NAME} {MCP_SUBCOMMAND}"));
            let namers = ValueList::of_values([AS_FLAG, MUSTER_AGENT_ENV])
                .marked(Mark::Code)
                .written(ListForm::Either);
            fixes.push(format!(
                "{OTHER_ID_LEAD} {id} {OTHER_ID_CAUSE} {namers} {OTHER_ID_TAIL} {command} \
                 {OTHER_ID_RESTART}"
            ));
        }
        fixes.extend(
            checkouts
                .iter()
                .filter_map(|checkout| self.checkout_fix(checkout)),
        );
        if fixes.is_empty() {
            return None;
        }
        Some(
            [DENY_LEAD.to_owned()]
                .into_iter()
                .chain(fixes)
                .chain([DENY_TAIL.to_owned()])
                .collect::<Vec<_>>()
                .join(SENTENCE_BREAK),
        )
    }

    /// How the agent gets a todo in progress in `scope`'s project: claim
    /// again one whose claim lapsed, or claim or add one; none when it holds
    /// one.
    fn todo_fix(&self, scope: &TodoScope) -> Option<String> {
        let project = scope.project();
        if self
            .held_todo(scope.todos(), |owner| self.me.is(owner))
            .is_some()
        {
            return None;
        }
        let root = Self::root_of(project);
        let name = Quoted(project.name().as_ref()).within(PROJECT_NAME_MAX_BYTES);
        let lease = TODO_LEASE_MAX.as_secs().to_string();
        let lapsed = scope
            .todos()
            .iter()
            .find(|todo| matches!(todo.claim_state(self.now), ClaimState::Stale { owner } if self.me.is(owner)));
        if let Some(todo) = lapsed {
            let id = Quoted(todo.id().as_ref()).within(ID_MAX_BYTES);
            let claim = ToolCall::of(ToolName::TodoClaim)
                .arg(PROJECT_ARG, &root)
                .arg(ID_ARG, &id)
                .arg(LEASE_ARG, &lease);
            return Some(format!(
                "{LAPSED_LEAD} {id} {IN_PROJECT} {name} {LAPSED_TAIL} {claim}{FULL_STOP}"
            ));
        }
        let claim = ToolCall::of(ToolName::TodoClaim)
            .arg(PROJECT_ARG, &root)
            .arg(ID_ARG, LISTED_ID)
            .arg(LEASE_ARG, &lease);
        let add = ToolCall::of(ToolName::TodoAdd)
            .arg(PROJECT_ARG, &root)
            .arg(TITLE_ARG, NEW_TITLE);
        let claim_added = ToolCall::of(ToolName::TodoClaim)
            .arg(PROJECT_ARG, &root)
            .arg(ID_ARG, ADDED_ID)
            .arg(LEASE_ARG, &lease);
        Some(format!(
            "{NO_TODO} {name}. {CLAIM_THE_ONE} {claim}. {OR_ADD} {add}{THEN} {claim_added}{FULL_STOP}"
        ))
    }

    /// What keeps the agent out of `checkout`: its free lock, with the call
    /// taking it, or the agent holding it; none when the agent holds it itself.
    fn checkout_fix(&self, checkout: &CheckoutScope) -> Option<String> {
        let folder = Quoted(&checkout.root().display().to_string()).within(ROOT_MAX_BYTES);
        match checkout
            .locks()
            .iter()
            .find(|lock| lock.name() == checkout.lock())
        {
            Some(lock) if self.me.is(lock.owner()) => None,
            Some(lock) => Some(self.held_by(checkout, lock, &folder)),
            None => {
                let note =
                    Quoted(&checkout.root().display().to_string()).within(LOCK_NOTE_MAX_CHARS);
                let acquire = ToolCall::of(ToolName::LockAcquire)
                    .arg(PROJECT_ARG, &Self::root_of(checkout.project()))
                    .arg(
                        NAME_ARG,
                        &Quoted(checkout.lock().as_ref()).within(ROOT_MAX_BYTES),
                    )
                    .arg(NOTE_ARG, &note)
                    .arg(TTL_ARG, &LOCK_TTL_MAX.as_secs().to_string());
                Some(format!(
                    "{THE_CHECKOUT} {folder} {NEEDS_LOCK} {acquire}{FULL_STOP} {RELEASE_LATER}"
                ))
            },
        }
    }

    /// Who holds `checkout` through `lock`, for how long and on which
    /// todo, and how to proceed.
    fn held_by(&self, checkout: &CheckoutScope, lock: &Lock, folder: &str) -> String {
        let holder = AgentId::of(lock.owner());
        let doing = self
            .held_todo(checkout.todos(), |owner| {
                holder.as_ref().is_some_and(|holder| holder.is(owner))
            })
            .map_or_else(
                || NO_HOLDER_TODO.to_owned(),
                |todo| {
                    format!(
                        "{ON_TODO} {} {SEE_TODO_LIST}",
                        Quoted(todo.id().as_ref()).within(ID_MAX_BYTES)
                    )
                },
            );
        format!(
            "{THE_CHECKOUT} {folder} {HELD} {}, {} {LEFT} {doing} {WORK_ELSEWHERE}",
            Credit(lock.owner()),
            humantime::format_duration(lock.expires_in(self.now)),
        )
    }

    /// The first of `todos` in progress whose live claim's owner
    /// `is_owner` accepts.
    fn held_todo<'t>(
        &self,
        todos: &'t [Todo],
        is_owner: impl Fn(&Author) -> bool,
    ) -> Option<&'t Todo> {
        todos.iter().find(|todo| {
            todo.effective_status(self.now) == TodoStatus::InProgress
                && matches!(todo.claim_state(self.now), ClaimState::Held { owner, .. } if is_owner(owner))
        })
    }

    /// `project`'s root, quoted.
    fn root_of(project: &Project) -> String {
        Quoted(&project.root().as_ref().display().to_string()).within(ROOT_MAX_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        path::{Path, PathBuf},
        slice,
    };

    use muster_domain::{
        coordination::{TodoClaim, TodoId, TodoLease, TodoTitle},
        value::{ProjectName, ProjectRoot},
    };

    use super::*;

    /// The id of the agent calling in these tests.
    const ME: &str = "worker-1";
    /// The label another agent writes under.
    const OTHER: &str = "claude-code@herdr-pane-2";
    /// The session's project folder.
    const SHOP: &str = "/work/shop";
    /// Another project's folder, holding its own checkout.
    const API: &str = "/work/api";
    /// The moment every test runs at.
    const NOW: u64 = 1_000_000;
    /// Seconds a lapsed claim ran out before [`NOW`].
    const LAPSED_FOR: u64 = 60;

    /// The calling agent.
    fn me() -> AgentId {
        AgentId::named(Some(ME), &|_| None).unwrap()
    }

    /// The moment every test runs at.
    fn now() -> EpochSeconds {
        EpochSeconds::new(NOW)
    }

    /// The project `name` rooted at `root`.
    fn project(name: &str, root: &str) -> Project {
        Project::builder()
            .root(ProjectRoot::try_new(PathBuf::from(root)).unwrap())
            .name(ProjectName::try_new(name).unwrap())
            .build()
    }

    /// The todo `id` claimed by `label` until `until` seconds past the
    /// epoch.
    fn claimed(id: &str, label: &str, until: u64) -> Todo {
        let owner = Author::agent(label);
        let taken_at = EpochSeconds::new(until - TodoLease::DEFAULT.as_ref().as_secs());
        Todo::builder()
            .id(TodoId::try_new(id).unwrap())
            .title(TodoTitle::try_new(format!("work {id}")).unwrap())
            .status(TodoStatus::InProgress)
            .deps(Vec::new())
            .claim(Some(TodoClaim::fresh(&owner, TodoLease::DEFAULT, taken_at)))
            .author(owner)
            .updated_at(taken_at)
            .build()
    }

    /// The todo `id` claimed by `label`, live at [`now`].
    fn live(id: &str, label: &str) -> Todo {
        claimed(id, label, NOW + LAPSED_FOR)
    }

    /// `project`'s todos to need one of.
    fn scope(project: Project, todos: Vec<Todo>) -> TodoScope {
        TodoScope::builder().project(project).todos(todos).build()
    }

    /// The checkout at `root`, its lock living in `project`, held by
    /// `holder` when one is named, with `todos` in that project.
    fn checkout(
        root: &str,
        project: Project,
        holder: Option<&str>,
        todos: Vec<Todo>,
    ) -> CheckoutScope {
        let lock = CheckoutScope::lock_of(Path::new(root)).unwrap();
        let locks = holder
            .map(|label| {
                Lock::builder()
                    .name(lock.clone())
                    .owner(Author::agent(label))
                    .note(None)
                    .expires_at(EpochSeconds::new(NOW + LAPSED_FOR))
                    .build()
            })
            .into_iter()
            .collect();
        CheckoutScope::builder()
            .root(PathBuf::from(root))
            .lock(lock)
            .project(project)
            .locks(locks)
            .todos(todos)
            .build()
    }

    /// The refusal of a call with `todo_scopes` and `checkouts`, failing
    /// when there is none.
    fn refused(todo_scopes: &[TodoScope], checkouts: &[CheckoutScope]) -> String {
        Refusal::builder()
            .me(&me())
            .now(now())
            .build()
            .of(todo_scopes, checkouts)
            .unwrap_or_else(|| panic!("not refused"))
    }

    /// A fact bound for Claude Code's memory is sent to a note of the
    /// session's project, by the call writing it, without secrets; an old
    /// memory file is moved and deleted; and memory is left for the user
    /// and feedback types.
    #[test]
    fn a_memory_fact_is_sent_to_a_note() {
        let reason = Refusal::for_memory(&project("shop", SHOP));
        for expected in [
            format!("note_write(project=\"{SHOP}\", key="),
            "Codex".to_owned(),
            "leaving out secrets".to_owned(),
            "project_list".to_owned(),
            "delete the file".to_owned(),
            "its types user and feedback.".to_owned(),
        ] {
            assert!(reason.contains(&expected), "{expected}: {reason}");
        }
        insta::assert_snapshot!(reason);
    }

    /// Without a todo of its own in progress a call is refused with the
    /// calls that announce it, at the longest lease; another agent's todo
    /// does not count, and an own todo under another client name does.
    #[test]
    fn a_call_needs_an_own_todo_in_progress() {
        let reason = refused(&[scope(project("shop", SHOP), vec![live("t1", OTHER)])], &[
        ]);
        let lease = TODO_LEASE_MAX.as_secs();
        for expected in [
            format!("todo_claim(project=\"{SHOP}\", id=<its id from todo_list>, lease_s={lease})"),
            format!("todo_add(project=\"{SHOP}\", title="),
            "the muster project \"shop\"".to_owned(),
            format!("this hook sees you as \"{ME}\""),
            "make `muster mcp` the agent's one muster MCP server".to_owned(),
        ] {
            assert!(reason.contains(&expected), "{expected}: {reason}");
        }
        assert!(reason.ends_with(DENY_TAIL), "{reason}");
        let two = refused(
            &[
                scope(project("shop", SHOP), Vec::new()),
                scope(project("api", API), Vec::new()),
            ],
            &[],
        );
        assert_eq!(two.matches(OTHER_ID_LEAD).count(), 1, "said once: {two}");

        let mine = scope(project("shop", SHOP), vec![live(
            "t1",
            &format!("codex@{ME}"),
        )]);
        assert_eq!(
            Refusal::builder()
                .me(&me())
                .now(now())
                .build()
                .of(&[mine], &[]),
            None
        );
    }

    /// A claim that lapsed is named, with the call taking it again.
    #[test]
    fn a_lapsed_claim_is_named_with_the_call_renewing_it() {
        let lapsed = claimed("t9", ME, NOW - LAPSED_FOR);
        let reason = refused(&[scope(project("shop", SHOP), vec![lapsed])], &[]);
        assert!(reason.contains("Your claim on the todo \"t9\""), "{reason}");
        assert!(
            reason.contains(&format!(
                "todo_claim(project=\"{SHOP}\", id=\"t9\", lease_s={})",
                TODO_LEASE_MAX.as_secs()
            )),
            "{reason}"
        );
        assert!(!reason.contains("todo_add("), "{reason}");
    }

    /// A free checkout is refused with the exact lock_acquire in the
    /// project its lock lives in; one this agent holds needs nothing more.
    #[test]
    fn a_free_checkout_needs_its_lock_in_its_own_project() {
        let todos = scope(project("shop", SHOP), vec![live("t1", ME)]);
        let api = checkout(API, project("api", API), None, Vec::new());
        let reason = refused(slice::from_ref(&todos), slice::from_ref(&api));
        let acquire = format!(
            "lock_acquire(project=\"{API}\", name=\"{}\", note=\"{API}\", ttl_s={})",
            api.lock(),
            LOCK_TTL_MAX.as_secs()
        );
        assert!(reason.contains(&acquire), "{reason}");
        assert!(!reason.contains("todo_claim("), "{reason}");
        insta::assert_snapshot!(reason);

        let held = checkout(
            API,
            project("api", API),
            Some(&format!("codex@{ME}")),
            Vec::new(),
        );
        assert_eq!(
            Refusal::builder()
                .me(&me())
                .now(now())
                .build()
                .of(&[todos], &[held]),
            None
        );
    }

    /// A checkout another agent holds is refused naming that agent, the
    /// time left and only the id of its todo, never its title; a missing
    /// own todo is named too.
    #[test]
    fn a_checkout_another_holds_names_them_and_their_todo_id() {
        let theirs = live("t2", "codex@herdr-pane-2");
        let api = checkout(API, project("api", API), Some(OTHER), vec![theirs]);
        let reason = refused(&[scope(project("shop", SHOP), Vec::new())], &[api]);
        assert!(
            reason.contains(&format!("is held by \"{OTHER}\", ")),
            "{reason}"
        );
        assert!(
            reason.contains(" left, on the todo \"t2\" (todo_list shows it)."),
            "{reason}"
        );
        assert!(!reason.contains("work t2"), "{reason}");
        assert!(!reason.contains("lock_acquire("), "{reason}");
        assert!(!reason.contains("muster lock release"), "{reason}");
        assert!(reason.contains("todo_add("), "{reason}");
    }

    /// Every checkout of a call is checked, not only the first.
    #[test]
    fn every_checkout_is_checked() {
        let todos = scope(project("shop", SHOP), vec![live("t1", ME)]);
        let mine = checkout(SHOP, project("shop", SHOP), Some(ME), Vec::new());
        let theirs = checkout(API, project("api", API), Some(OTHER), Vec::new());
        let reason = refused(&[todos], &[mine, theirs]);
        assert!(reason.contains(&format!("\"{API}\" is held")), "{reason}");
        assert!(!reason.contains(&format!("\"{SHOP}\" is held")), "{reason}");
    }

    /// The suggested lock note fits a lock note's bound however long the
    /// root.
    #[test]
    fn the_suggested_note_fits_a_lock_note() {
        let long = format!("/work/{}", "x".repeat(LOCK_NOTE_MAX_CHARS * 2));
        let todos = scope(project("shop", SHOP), vec![live("t1", ME)]);
        let reason = refused(&[todos], &[checkout(
            &long,
            project("api", API),
            None,
            Vec::new(),
        )]);
        let note = reason
            .split("note=")
            .nth(1)
            .and_then(|rest| rest.split(", ttl_s=").next())
            .unwrap();
        assert!(note.chars().count() <= LOCK_NOTE_MAX_CHARS, "{note}");
    }
}
