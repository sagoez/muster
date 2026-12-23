use std::collections::BTreeMap;

use getset::Getters;
use muster_domain::{
    config::{Environment, ProcessDraft},
    value::ProjectRoot,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Number;
use typed_builder::TypedBuilder;

use super::{
    process_fields::{command, description, ports, process_name, start_after, working_dir},
    ready_arg::ReadyArg,
    seconds_arg::SecondsArg,
};
use crate::{result::tool_error::ToolError, runtime::arg_field::ArgField};

/// A process to add to the project's stack. Fields left out take the
/// `default_*` settings.
#[derive(Debug, Deserialize, JsonSchema, Getters, TypedBuilder)]
#[serde(deny_unknown_fields)]
#[getset(get = "pub")]
pub struct ProcessAddArg {
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory, or that directory itself,
    /// which this registers.
    #[builder(default)]
    project: Option<String>,
    /// The process's name, unique in this project, at most
    /// <process-name-max-chars> characters. A project holds at most
    /// <processes-max> processes.
    name: String,
    /// The shell command it runs, at most <command-max-chars> characters.
    command: String,
    /// Where it runs, relative to the project root. Defaults to the root.
    #[builder(default)]
    working_dir: Option<String>,
    /// A one-line note about it, at most <description-max-chars> characters.
    #[builder(default)]
    description: Option<String>,
    /// The icon `muster view` draws it with, one of <process-icons>. Left out, none is
    /// stored and `muster view` shows one picked from its command.
    #[builder(default)]
    icon: Option<String>,
    /// Environment variables it runs with, by name: at most <env-vars-max>,
    /// each name at most <env-name-max-chars> characters and each value at
    /// most <env-value-max-chars>.
    #[builder(default)]
    environment: Option<BTreeMap<String, String>>,
    /// Whether `muster up` starts it.
    #[builder(default)]
    autostart: Option<bool>,
    /// <restart-policy-choices>.
    #[builder(default)]
    restart: Option<String>,
    /// <stop-signal-choices>.
    #[builder(default)]
    stop_signal: Option<String>,
    /// Seconds a stop waits before it kills, such as 5, at most
    /// <max-stop-grace-s>.
    #[builder(default)]
    stop_grace: Option<SecondsArg>,
    /// A readiness check, its timeout in seconds, such as {"log": "Listening
    /// on", "timeout": 60}, {"port": 3000, "timeout": 30} or {"http":
    /// "http://localhost:3000/health", "timeout": 30}.
    #[builder(default)]
    ready: Option<ReadyArg>,
    /// The TCP ports it listens on, such as [3000, 5173], each once and
    /// at most <declared-ports-max>. A start is refused, naming who holds
    /// it, while one of them is taken.
    #[builder(default)]
    #[schemars(with = "Option<Vec<u16>>")]
    ports: Option<Vec<Number>>,
    /// Processes of this stack that must be up before it starts, such as
    /// ["db"], each once and at most <start-after-max>: ready when they have
    /// a readiness check, else running.
    /// Starting it starts them too, and it waits, shown waiting, until they
    /// are up.
    #[builder(default)]
    after: Option<Vec<String>>,
}

impl ProcessAddArg {
    /// The draft these fields describe for the project at `root`.
    ///
    /// # Errors
    /// Returns the refusal of the first field that does not read as its
    /// value.
    pub fn draft(&self, root: &ProjectRoot) -> Result<ProcessDraft, ToolError> {
        let environment = match &self.environment {
            Some(vars) => ArgField::Environment.environment(vars)?,
            None => Environment::empty(),
        };
        Ok(ProcessDraft::builder()
            .name(process_name(&self.name)?)
            .command(command(&self.command)?)
            .working_dir(match &self.working_dir {
                Some(raw) => working_dir(root, raw)?,
                None => None,
            })
            .description(self.description.as_deref().map(description).transpose()?)
            .icon(
                self.icon
                    .as_deref()
                    .map(|raw| ArgField::Icon.choice(raw))
                    .transpose()?,
            )
            .environment(environment)
            .autostart(self.autostart)
            .restart(
                self.restart
                    .as_deref()
                    .map(|raw| ArgField::Restart.choice(raw))
                    .transpose()?,
            )
            .stop_signal(
                self.stop_signal
                    .as_deref()
                    .map(|raw| ArgField::StopSignal.choice(raw))
                    .transpose()?,
            )
            .stop_grace(
                self.stop_grace
                    .as_ref()
                    .map(SecondsArg::stop_grace)
                    .transpose()?,
            )
            .ready(self.ready.as_ref().map(ReadyArg::check).transpose()?)
            .ports(
                self.ports
                    .as_deref()
                    .map(ports)
                    .transpose()?
                    .unwrap_or_default(),
            )
            .after(
                self.after
                    .as_deref()
                    .map(start_after)
                    .transpose()?
                    .unwrap_or_default(),
            )
            .build())
    }
}
