use std::iter;

use muster_client::{LedgerPage, PageSize};
use muster_domain::{
    coordination::{AgentId, LedgerEntry, LedgerKind, LedgerQuery, TodoId},
    port::Ledger,
    value::ProjectRoot,
};
use muster_protocol::wire::WireForm;
use strum::IntoEnumIterator;
use typed_builder::TypedBuilder;

use crate::cli::{
    coordination::{ledger_words::LedgerWords, page_cursor::PageCursor},
    failure::error::CliError,
    rows::{answer::Answer, row::Row, row_kind::RowKind},
};

/// One `muster ledger` run: the filters and page of a listing, and the
/// ledger and project it reads.
#[derive(TypedBuilder)]
pub struct LedgerRun<'a> {
    /// Only the entries of this todo, as given.
    todo: Option<&'a str>,
    /// Only the entries this agent wrote, as given.
    agent: Option<&'a str>,
    /// Only entries of this kind, as given.
    kind: Option<&'a str>,
    /// How many entries one page lists.
    limit: PageSize,
    /// The cursor an earlier page printed, to read on after.
    cursor: Option<&'a str>,
    /// What agents recorded.
    ledger: &'a dyn Ledger,
    /// The project whose ledger is listed.
    project: &'a ProjectRoot,
}

impl LedgerRun<'_> {
    /// Lists one page of the project's ledger, oldest first, as `agent kind`
    /// over its detail; its JSON is `ledger_read`'s.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidArgument`] for an agent, todo or kind out of form,
    /// [`CliError::InvalidCursor`] for a cursor no page printed, and
    /// [`CliError`] for a store that cannot be read.
    pub fn run(self) -> Result<Answer, CliError> {
        let query = LedgerQuery::builder()
            .project(self.project.clone())
            .todo(self.todo.map(Self::parse_todo).transpose()?)
            .agent(self.agent.map(Self::parse_agent).transpose()?)
            .kind(self.kind.map(Self::parse_kind).transpose()?)
            .build();
        let after = self
            .cursor
            .map(|raw| PageCursor(raw).position())
            .transpose()?;
        let page = self
            .ledger
            .entries(&query, after, self.limit.into_inner())?;
        let mut rows: Vec<Row> = page.entries().iter().flat_map(Self::entry_rows).collect();
        if page.entries().is_empty() && after.is_none() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                LedgerWords::NoEntries.to_string(),
            ));
        }
        if let Some(next) = page.next() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                self.read_on(&next.to_string()),
            ));
        }
        Answer::of(rows, &LedgerPage::of(&page))
    }

    /// The thread typed as `raw`.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidArgument`] for a blank or overlong id.
    fn parse_todo(raw: &str) -> Result<TodoId, CliError> {
        TodoId::try_new(raw.to_string())
            .map_err(|error| CliError::InvalidArgument(error.to_string()))
    }

    /// The agent typed as `raw`, exactly as typed.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidArgument`] for a name no agent could have.
    fn parse_agent(raw: &str) -> Result<AgentId, CliError> {
        AgentId::exactly(raw)
            .ok_or_else(|| CliError::InvalidArgument(format!("{} {raw}", LedgerWords::NotAnAgent)))
    }

    /// The kind typed as `raw`.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidArgument`] for a kind no entry has, naming the kinds.
    fn parse_kind(raw: &str) -> Result<LedgerKind, CliError> {
        raw.trim().parse().map_err(|_| {
            let kinds: Vec<String> = LedgerKind::iter().map(|kind| kind.to_string()).collect();
            CliError::InvalidArgument(format!(
                "{} {raw} ({})",
                LedgerWords::NotAKind,
                kinds.join("|")
            ))
        })
    }

    /// The rows of one entry: its writer, kind, thread and time over its detail.
    fn entry_rows(entry: &LedgerEntry) -> Vec<Row> {
        let thread = entry
            .todo()
            .as_ref()
            .map(|todo| format!(" [{todo}]"))
            .unwrap_or_default();
        let head = Row::labeled(
            RowKind::Plain,
            format!("{} {}{thread}", entry.agent(), entry.kind()),
            entry.at().to_wire(),
        );
        iter::once(head)
            .chain(
                entry
                    .detail()
                    .lines()
                    .map(|line| Row::unlabeled(RowKind::Plain, line.to_string())),
            )
            .collect()
    }

    /// The hint that reads on from `next`, keeping the listing's filters and
    /// page size.
    fn read_on(&self, next: &str) -> String {
        let options = [
            (LedgerWords::TodoOption, self.todo.map(str::to_string)),
            (LedgerWords::AgentOption, self.agent.map(str::to_string)),
            (LedgerWords::KindOption, self.kind.map(str::to_string)),
            (LedgerWords::LimitOption, Some(self.limit.to_string())),
            (LedgerWords::CursorOption, Some(next.to_string())),
        ];
        let given: String = options
            .into_iter()
            .filter_map(|(option, value)| value.map(|value| format!(" {option} {value}")))
            .collect();
        format!("{}{given}`", LedgerWords::MoreFollow)
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        coordination::{Author, LedgerDetail, NewLedgerEntry},
        port::StackStore,
    };
    use muster_store::{
        SqliteStore,
        test_support::{fresh_store, spec},
    };

    use super::*;

    /// The agent the tests record as.
    const AGENT: &str = "alice";

    /// A store holding one registered project, and that project.
    fn registered() -> (SqliteStore, tempfile::TempDir, ProjectRoot) {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        std::fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        (store, scratch, root)
    }

    /// Records `detail` of `kind` in `root` as the test agent.
    fn record(store: &SqliteStore, root: &ProjectRoot, kind: LedgerKind, detail: &str) {
        store
            .record(
                &NewLedgerEntry::builder()
                    .agent(AgentId::exactly(AGENT).unwrap())
                    .project(root.clone())
                    .todo(None)
                    .kind(kind)
                    .detail(LedgerDetail::try_new(detail).unwrap())
                    .build(),
            )
            .unwrap();
    }

    /// A run over `store` and `root` with the given filters and page.
    fn listing<'a>(
        store: &'a SqliteStore,
        root: &'a ProjectRoot,
        kind: Option<&'a str>,
        limit: usize,
    ) -> LedgerRun<'a> {
        LedgerRun::builder()
            .todo(None)
            .agent(None)
            .kind(kind)
            .limit(PageSize::try_new(limit).unwrap())
            .cursor(None)
            .ledger(store)
            .project(root)
            .build()
    }

    /// A listing shows each entry's rows and the JSON of `ledger_read`,
    /// narrows by kind, and prints a hint that keeps its filters.
    #[test]
    fn a_listing_shows_narrows_and_reads_on() {
        let (store, _scratch, root) = registered();
        record(&store, &root, LedgerKind::Intent, "port it");
        record(&store, &root, LedgerKind::Status, "halfway\nand more");
        record(&store, &root, LedgerKind::Status, "done");

        let page = listing(&store, &root, Some("status"), 1).run().unwrap();
        let none = listing(&store, &root, Some("decision"), 5).run().unwrap();

        assert!(page.shown().contains("alice status"), "{}", page.shown());
        assert!(page.shown().contains("halfway"), "{}", page.shown());
        assert!(
            page.shown().contains("--kind status --limit 1 --cursor"),
            "{}",
            page.shown()
        );
        assert_eq!(page.json()["more"], true);
        assert!(none.shown().contains("no ledger entries"));
    }

    /// A kind, agent or cursor out of form is refused before the store is
    /// read.
    #[test]
    fn a_filter_out_of_form_is_refused() {
        let (store, _scratch, root) = registered();

        let bad_kind = listing(&store, &root, Some("plan"), 5).run();
        let bad_agent = LedgerRun::builder()
            .todo(None)
            .agent(Some("Not An Agent"))
            .kind(None)
            .limit(PageSize::default())
            .cursor(None)
            .ledger(&store)
            .project(&root)
            .build()
            .run();
        let bad_cursor = LedgerRun::builder()
            .todo(None)
            .agent(None)
            .kind(None)
            .limit(PageSize::default())
            .cursor(Some("nowhere"))
            .ledger(&store)
            .project(&root)
            .build()
            .run();

        assert!(matches!(bad_kind, Err(CliError::InvalidArgument(_))));
        assert!(matches!(bad_agent, Err(CliError::InvalidArgument(_))));
        assert!(matches!(bad_cursor, Err(CliError::InvalidCursor(_))));
    }
}
