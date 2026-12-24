//! A server over a scratch database whose service is never reached unless a
//! test hands it a scratch one, so no test touches the user's real state,
//! service socket or terminal workspace.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use getset::{Getters, MutGetters};
use muster_client::{fake_service::FakeService, recording_notifier::RecordingNotifier};
use muster_domain::{
    coordination::testing::{FakeMailFlags, FakeMailImages, RecordingWaker},
    port::{StackEditLog, TerminalWorkspace},
    value::ProjectRoot,
};
use muster_store::SqliteStore;
use rmcp::{
    ErrorData,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, Tool},
};
use schemars::{JsonSchema, schema_for};
use serde_json::Value;
use tempfile::TempDir;
use tokio::runtime::{Builder, Runtime};

use crate::{
    caller::scope::Scope,
    process::definition::process_add_arg::ProcessAddArg,
    result::tool_failure::ToolFailure,
    runtime::{ToolName, mcp_deps::McpDeps, recorders::Recorders, server::MusterMcp},
};

/// The database file each test's store opens.
const DATABASE: &str = "muster.db";
/// The project folder each test serves, inside its temporary directory.
const PROJECT_DIR: &str = "shop";
/// Key of a JSON schema's properties.
const PROPERTIES: &str = "properties";
/// The `--as` name each test server writes under.
pub const AGENT: &str = "test";
/// The stand-in muster binary each test server's panes would run, inside
/// its temporary directory.
const BINARY: &str = "muster";

/// A server started in a folder no project claims yet, with the store and
/// notifier it writes through.
#[derive(Getters, MutGetters)]
pub struct Fixture {
    /// Holds the scratch directory for the fixture's life.
    _dir: TempDir,
    /// The folder the server was started in.
    #[getset(get = "pub", get_mut = "pub")]
    root: ProjectRoot,
    /// The database.
    #[getset(get = "pub", get_mut = "pub")]
    store: SqliteStore,
    /// What the server told about its edits.
    #[getset(get = "pub", get_mut = "pub")]
    notifier: Arc<RecordingNotifier>,
    /// The server.
    #[getset(get = "pub", get_mut = "pub")]
    server: MusterMcp,
    /// The binary the server reads at each open, which a test may change.
    binary: Arc<Mutex<PathBuf>>,
    /// What the server's mail waker was asked to wake.
    #[getset(get = "pub")]
    waker: Arc<RecordingWaker>,
}

impl Fixture {
    /// The database the fixture's store keeps.
    pub fn database(&self) -> PathBuf {
        self._dir.path().join(DATABASE)
    }

    /// The binary the server's next open reads.
    pub fn binary(&self) -> PathBuf {
        self.binary.lock().unwrap().clone()
    }

    /// Makes the server's next open read `binary`.
    pub fn use_binary(&self, binary: PathBuf) {
        *self.binary.lock().unwrap() = binary;
    }

    /// The recorders the fixture's servers write to.
    fn recorders(&self) -> Recorders {
        Recorders::builder()
            .notifier(self.notifier.clone())
            .waker(self.waker.clone())
            .build()
    }

    /// The tool `name` as the server lists it, failing the test when it
    /// serves no such tool.
    pub fn tool(&self, name: ToolName) -> Tool {
        self.server
            .tool_router
            .get(name.as_ref())
            .cloned()
            .unwrap_or_else(|| panic!("{name} is not served"))
    }
}

/// A [`Fixture`] whose folder, holding a `frontend` folder, is not yet a
/// project, and whose server reaches no service and runs in no terminal
/// workspace.
pub fn fixture() -> Fixture {
    fixture_with(FakeService::default(), None)
}

/// A [`Fixture`] as [`fixture`] makes it, whose server drives `service` and
/// runs in `workspace`, if any; its panes would run a stand-in binary that
/// exists.
pub fn fixture_with(
    service: FakeService,
    workspace: Option<Arc<dyn TerminalWorkspace>>,
) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(PROJECT_DIR);
    fs::create_dir_all(folder.join("frontend")).unwrap();
    let root = ProjectRoot::try_new(fs::canonicalize(&folder).unwrap()).unwrap();
    let store = SqliteStore::open(&dir.path().join(DATABASE)).unwrap();
    let binary_path = dir.path().join(BINARY);
    fs::write(&binary_path, "").unwrap();
    let binary = Arc::new(Mutex::new(binary_path));
    let recorders = Recorders::builder()
        .notifier(Arc::new(RecordingNotifier::default()))
        .waker(Arc::new(RecordingWaker::default()))
        .build();
    let server = serving(
        &root, &store, &recorders, AGENT, service, workspace, &binary,
    );
    Fixture {
        _dir: dir,
        root,
        store,
        notifier: recorders.notifier().clone(),
        server,
        binary,
        waker: recorders.waker().clone(),
    }
}

/// A second server in `fixture`'s folder and database, writing as `agent`
/// to the fixture's recorders, reaching no service and running in no
/// terminal workspace.
pub fn server_as(fixture: &Fixture, agent: &str) -> MusterMcp {
    serving(
        &fixture.root,
        &fixture.store,
        &fixture.recorders(),
        agent,
        FakeService::default(),
        None,
        &fixture.binary,
    )
}

/// A server started in `root` over `store`, telling `recorders` of its
/// edits and wakes, writing as `agent`, driving `service`, running in
/// `workspace` and reading its binary from `binary` at each open.
fn serving(
    root: &ProjectRoot,
    store: &SqliteStore,
    recorders: &Recorders,
    agent: &str,
    service: FakeService,
    workspace: Option<Arc<dyn TerminalWorkspace>>,
    binary: &Arc<Mutex<PathBuf>>,
) -> MusterMcp {
    let binary = binary.clone();
    let deps = McpDeps::builder()
        .scope(
            Scope::builder()
                .cwd(root.as_ref().clone())
                .base(root.as_ref().clone())
                .home(root.as_ref().parent().map(Path::to_path_buf))
                .build(),
        )
        .agent(Some(agent.to_string()))
        .service(Arc::new(service))
        .projects(Arc::new(store.clone()))
        .coordination(Arc::new(store.clone()))
        .mailbox(Arc::new(store.clone()))
        .ledger(Arc::new(store.clone()))
        .trackers(Arc::new(store.clone()))
        .mail_flags(Arc::new(FakeMailFlags::default()))
        .mail_images(Arc::new(FakeMailImages::new()))
        .mail_waker(recorders.waker().clone())
        .stacks(Arc::new(store.clone()))
        .settings(Arc::new(store.clone()))
        .edits(Arc::new(store.clone()))
        .notifier(recorders.notifier().clone())
        .terminal_workspace(workspace)
        .served(None)
        .binary(Arc::new(move || binary.lock().unwrap().clone()))
        .build();
    MusterMcp::new(deps)
}

/// Each agent edit the fixture's project log keeps, as the user reads it,
/// oldest first.
pub fn edits(fixture: &Fixture) -> Vec<String> {
    fixture
        .store
        .edits(&fixture.root)
        .unwrap()
        .iter()
        .map(|edit| edit.message().clone())
        .collect()
}

/// `process_add` arguments for `name` running `command`.
pub fn add(name: &str, command: &str) -> ProcessAddArg {
    ProcessAddArg::builder()
        .name(name.to_string())
        .command(command.to_string())
        .build()
}

/// Registers the fixture's folder by adding a `web` process to it.
pub fn register(fixture: &Fixture) {
    runtime().block_on(async {
        content(
            fixture
                .server
                .process_add(Parameters(add("web", "npm run dev")))
                .await,
        );
    });
}

/// The top-level property names of the JSON schema `schema`.
pub fn properties_of(schema: &Value) -> BTreeSet<String> {
    schema
        .get(PROPERTIES)
        .and_then(Value::as_object)
        .map(|properties| properties.keys().cloned().collect())
        .unwrap_or_default()
}

/// The argument names an agent may give as a `T`.
pub fn arguments_of<T: JsonSchema>() -> BTreeSet<String> {
    properties_of(&serde_json::to_value(schema_for!(T)).unwrap())
}

/// The argument names `tool` takes.
pub fn arguments_of_tool(tool: &Tool) -> BTreeSet<String> {
    properties_of(&Value::Object(tool.input_schema.as_ref().clone()))
}

/// Builds a single-threaded runtime for the async tool calls.
pub fn runtime() -> Runtime {
    Builder::new_current_thread().enable_time().build().unwrap()
}

/// The text of a tool result's first content block.
pub fn result_text(result: &CallToolResult) -> String {
    match &result.content[0] {
        ContentBlock::Text(text) => text.text.clone(),
        other => panic!("expected text content, got {other:?}"),
    }
}

/// What the agent receives for `result`.
pub fn answered(result: Result<CallToolResult, ToolFailure>) -> Result<CallToolResult, ErrorData> {
    result.or_else(ToolFailure::answer)
}

/// The text of the error result an agent receives for `result`.
pub fn refusal(result: Result<CallToolResult, ToolFailure>) -> String {
    let answer = answered(result).expect("a result, not a protocol error");
    assert_eq!(answer.is_error, Some(true));
    result_text(&answer)
}

/// The structured content of the successful result `result`.
pub fn content(result: Result<CallToolResult, ToolFailure>) -> Value {
    let answer = answered(result).expect("a result, not a protocol error");
    assert_ne!(answer.is_error, Some(true), "{:?}", answer.content);
    answer.structured_content.expect("structured content")
}
