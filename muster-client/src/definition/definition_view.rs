use std::path::PathBuf;

use getset::{CopyGetters, Getters};
use muster_domain::{
    config::ProcessSpec,
    process::{ProcessIcon, RestartPolicy},
    value::{CommandLine, Description, ProcessName},
};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::{environment_view::EnvironmentView, ready_view::ReadyView, stop_view::StopView};

/// One process's stored definition, as `--json` and MCP show it.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct DefinitionView {
    /// Its name within its project.
    #[getset(get = "pub")]
    name: ProcessName,
    /// The shell command it runs.
    #[getset(get = "pub")]
    command: CommandLine,
    /// Its working directory: relative to the project root, or absolute;
    /// none for the root itself.
    #[getset(get = "pub")]
    working_dir: Option<PathBuf>,
    /// Its one-line description.
    #[getset(get = "pub")]
    description: Option<Description>,
    /// Its icon in `muster view`; none resolves one.
    #[getset(get_copy = "pub")]
    #[serde(with = "muster_protocol::wire::optional_form")]
    icon: Option<ProcessIcon>,
    /// The variables it is given, by name: with values for the user, names
    /// alone for an agent.
    #[getset(get = "pub")]
    environment: EnvironmentView,
    /// Whether `muster up` starts it.
    #[getset(get_copy = "pub")]
    autostart: bool,
    /// What happens when its child exits.
    #[getset(get_copy = "pub")]
    #[serde(with = "muster_protocol::wire::form")]
    restart: RestartPolicy,
    /// How it is stopped.
    #[getset(get = "pub")]
    stop: StopView,
    /// What each run waits for before it counts as ready.
    #[getset(get = "pub")]
    ready: Option<ReadyView>,
    /// The TCP ports it declares it listens on, ascending.
    #[getset(get = "pub")]
    ports: Vec<u16>,
    /// The processes it starts after, in the order they were listed.
    #[getset(get = "pub")]
    after: Vec<ProcessName>,
}

impl From<&ProcessSpec> for DefinitionView {
    /// The definition as the user sees it, environment values included.
    fn from(spec: &ProcessSpec) -> Self {
        Self::showing(spec, EnvironmentView::for_values(spec.environment()))
    }
}

impl DefinitionView {
    /// The definition as an agent sees it: its environment by name alone, so
    /// no secret a variable holds reaches the agent.
    pub fn for_agent(spec: &ProcessSpec) -> Self {
        Self::showing(spec, EnvironmentView::for_names(spec.environment()))
    }

    /// `spec`'s definition showing its environment as `environment`.
    fn showing(spec: &ProcessSpec, environment: EnvironmentView) -> Self {
        Self {
            name: spec.name().clone(),
            command: spec.command().clone(),
            working_dir: spec.working_dir().clone(),
            description: spec.description().clone(),
            icon: *spec.icon(),
            environment,
            autostart: *spec.autostart(),
            restart: *spec.restart(),
            stop: StopView::from(spec.stop()),
            ready: spec.ready().as_ref().map(ReadyView::from),
            ports: spec.ports().iter().map(|port| port.into_inner()).collect(),
            after: spec.after().names().clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use muster_domain::{
        config::{DeclaredPorts, Environment},
        process::{ReadyCheck, ReadyProbe, StopPolicy, StopSignal},
        value::{EnvName, EnvValue, LocalPort, PositiveDuration, StopGrace},
    };

    use super::*;

    /// The definition reads as the documented JSON: snake_case keys,
    /// kebab-case values and the grace and readiness timeout in seconds.
    #[test]
    fn a_definition_reads_as_documented() {
        let spec = ProcessSpec::builder()
            .name(ProcessName::try_new("web").unwrap())
            .command(CommandLine::try_new("npm run dev").unwrap())
            .working_dir(Some(PathBuf::from("frontend")))
            .environment(Environment::empty().with_var(
                EnvName::try_new("PORT").unwrap(),
                EnvValue::try_new("5173").unwrap(),
            ))
            .autostart(true)
            .restart(RestartPolicy::OnFailure)
            .stop(
                StopPolicy::builder()
                    .signal(StopSignal::Terminate)
                    .grace_period(StopGrace::try_new(Duration::from_millis(5_500)).unwrap())
                    .build(),
            )
            .ports(
                DeclaredPorts::of(
                    [8080, 3000]
                        .into_iter()
                        .map(|port| LocalPort::try_new(port).unwrap()),
                )
                .unwrap(),
            )
            .build();

        assert_eq!(
            serde_json::to_value(DefinitionView::from(&spec)).unwrap(),
            serde_json::json!({
                "name": "web", "command": "npm run dev", "working_dir": "frontend",
                "description": null, "icon": null, "environment": {"PORT": "5173"},
                "autostart": true, "restart": "on-failure",
                "stop": {"signal": "terminate", "grace": 5.5},
                "ready": null, "ports": [3000, 8080], "after": []
            })
        );
        let vite = spec.clone().with_icon(Some(ProcessIcon::Vite));
        assert_eq!(
            serde_json::to_value(DefinitionView::from(&vite)).unwrap()["icon"],
            serde_json::json!("vite")
        );
        let regex = spec.with_ready(Some(
            ReadyCheck::builder()
                .probe(ReadyProbe::from_stored("regex", r"ready in \d+ms").unwrap())
                .timeout(PositiveDuration::try_new(Duration::from_secs(90)).unwrap())
                .build(),
        ));
        assert_eq!(
            serde_json::to_value(DefinitionView::from(&regex)).unwrap()["ready"],
            serde_json::json!({"log": r"ready in \d+ms", "regex": true, "timeout": 90.0})
        );
        let agent = serde_json::to_value(DefinitionView::for_agent(&regex)).unwrap();
        assert_eq!(agent["environment"], serde_json::json!(["PORT"]));
        assert!(!agent.to_string().contains("5173"), "{agent}");
    }
}
