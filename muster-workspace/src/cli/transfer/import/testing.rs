use std::{path::PathBuf, time::Duration};

use muster_domain::{
    config::{Environment, ProcessSpec},
    process::{RestartPolicy, StopPolicy, StopSignal},
    value::{CommandLine, ProcessName, StopGrace},
};

/// The process name `raw`.
pub fn name(raw: &str) -> ProcessName {
    ProcessName::try_new(raw).unwrap()
}

/// A process `raw` running `command` in `dir`.
pub fn spec(raw: &str, command: &str, dir: Option<&str>) -> ProcessSpec {
    ProcessSpec::builder()
        .name(name(raw))
        .command(CommandLine::try_new(command).unwrap())
        .working_dir(dir.map(PathBuf::from))
        .environment(Environment::empty())
        .autostart(true)
        .restart(RestartPolicy::Never)
        .stop(
            StopPolicy::builder()
                .signal(StopSignal::Terminate)
                .grace_period(StopGrace::try_new(Duration::from_secs(5)).unwrap())
                .build(),
        )
        .build()
}
