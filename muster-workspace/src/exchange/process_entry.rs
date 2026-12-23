use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use getset::Getters;
use muster_domain::{
    config::{DeclaredPorts, Environment, ProcessSpec, RepeatedPort, StartAfter, stays_under_root},
    process::{ProcessIcon, ReadyCheck, RestartPolicy, StopPolicy},
    value::{
        COMMAND_MAX_CHARS, CommandLine, CommandLineError, DESCRIPTION_MAX_CHARS, Description,
        DescriptionError, EnvName, EnvValue, LocalPort, ProcessName, ProjectRoot, StopGrace,
    },
};
use serde::{Deserialize, Serialize};
use typed_builder::TypedBuilder;

use super::{EntryError, ReadyEntry, StopEntry};

/// The key of an entry's command.
const COMMAND_KEY: &str = "command";
/// The key of an entry's description.
const DESCRIPTION_KEY: &str = "description";

/// One process of a stack file. Optional keys are written only when set, and
/// a variable whose value is `None` is the export's placeholder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Getters, TypedBuilder)]
#[serde(deny_unknown_fields)]
#[getset(get = "pub")]
pub struct ProcessEntry {
    /// The process's name.
    name: String,
    /// The shell command it runs.
    command: String,
    /// Its working directory, relative to the project root and under it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    working_dir: Option<PathBuf>,
    /// Its one-line description.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    description: Option<String>,
    /// The name of its icon in `muster view`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    icon: Option<String>,
    /// Its variables, sorted by name; a null value is an unfilled placeholder.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    environment: Option<BTreeMap<String, Option<String>>>,
    /// Whether `muster up` starts it.
    autostart: bool,
    /// Its restart policy.
    #[serde(with = "muster_protocol::wire::form")]
    restart: RestartPolicy,
    /// How it is stopped.
    stop: StopEntry,
    /// What each run waits for before it counts as ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    ready: Option<ReadyEntry>,
    /// The TCP ports it listens on, ascending; left out when it declares none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    ports: Option<Vec<u16>>,
    /// The processes it starts after, in order; left out when it waits on
    /// none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    after: Option<Vec<String>>,
}

impl ProcessEntry {
    /// This entry with its working directory written as an import of it into
    /// `root` reads it: relative to `root`, and left out when it is `root`.
    ///
    /// # Errors
    /// Returns the [`EntryError`] an import would refuse the directory with,
    /// such as one outside `root`.
    pub fn relative_to(self, root: &ProjectRoot) -> Result<Self, EntryError> {
        let working_dir = match self.working_dir {
            Some(dir) if dir.is_absolute() => match root.relative(&dir) {
                Some(inside) if inside.as_os_str().is_empty() => None,
                Some(inside) => Some(Self::read_working_dir(inside)?),
                None => return Err(EntryError::WorkingDirOutsideRoot { dir }),
            },
            Some(dir) => Some(Self::read_working_dir(dir)?),
            None => None,
        };
        Ok(Self {
            working_dir,
            ..self
        })
    }

    /// This entry with every variable's value replaced by the placeholder.
    pub fn without_env_values(self) -> Self {
        Self {
            environment: self
                .environment
                .map(|vars| vars.into_keys().map(|name| (name, None)).collect()),
            ..self
        }
    }

    /// Reads the entry's start order, refusing a name no process could have and
    /// one listed twice; whether each names a process is the import's to check.
    ///
    /// # Errors
    /// Returns [`EntryError::InvalidAfter`] for a name no process could have,
    /// and [`EntryError::StartOrder`] for a repeat or a list past its cap.
    fn read_after(raw: Vec<String>) -> Result<StartAfter, EntryError> {
        let names = raw
            .into_iter()
            .map(|target| {
                ProcessName::try_new(target).map_err(|error| EntryError::InvalidAfter(error.into()))
            })
            .collect::<Result<Vec<_>, EntryError>>()?;
        StartAfter::listed(names).map_err(|error| EntryError::StartOrder(Box::new(error)))
    }

    /// Reads the entry's ports, refusing zero, a port listed twice and more than
    /// a process may declare.
    fn read_ports(raw: Vec<u16>) -> Result<DeclaredPorts, EntryError> {
        let mut seen = BTreeSet::new();
        for port in raw {
            let port = LocalPort::try_new(port).map_err(|_| EntryError::InvalidPort { port })?;
            if !seen.insert(port) {
                return Err(RepeatedPort::builder().port(port).build().into());
            }
        }
        Ok(DeclaredPorts::of(seen)?)
    }

    /// Reads the entry's name, refusing a blank one and one holding a control
    /// character each for its own reason.
    fn read_name(raw: String) -> Result<ProcessName, EntryError> {
        ProcessName::try_new(raw).map_err(|error| EntryError::InvalidName(error.into()))
    }

    /// Reads the entry's command, refusing a blank one and one past
    /// [`COMMAND_MAX_CHARS`].
    fn read_command(raw: String) -> Result<CommandLine, EntryError> {
        let found = raw.trim().chars().count();
        CommandLine::try_new(raw).map_err(|error| match error {
            CommandLineError::NotEmptyViolated => EntryError::EmptyCommand,
            CommandLineError::LenCharMaxViolated => EntryError::TooLong {
                field: COMMAND_KEY,
                max: COMMAND_MAX_CHARS,
                found,
            },
        })
    }

    /// Reads the entry's description, refusing a blank one and one past
    /// [`DESCRIPTION_MAX_CHARS`].
    fn read_description(raw: String) -> Result<Description, EntryError> {
        let found = raw.trim().chars().count();
        Description::try_new(raw).map_err(|error| match error {
            DescriptionError::NotEmptyViolated => EntryError::EmptyDescription,
            DescriptionError::LenCharMaxViolated => EntryError::TooLong {
                field: DESCRIPTION_KEY,
                max: DESCRIPTION_MAX_CHARS,
                found,
            },
        })
    }

    /// Reads the entry's icon, refusing a name muster has no mark for.
    fn read_icon(raw: String) -> Result<ProcessIcon, EntryError> {
        raw.parse()
            .map_err(|_| EntryError::UnknownIcon { icon: raw })
    }

    /// Reads the entry's working directory: a non-empty folder given relative to
    /// the project root that never climbs above it.
    fn read_working_dir(dir: PathBuf) -> Result<PathBuf, EntryError> {
        if dir.as_os_str().is_empty() {
            return Err(EntryError::EmptyWorkingDir);
        }
        if !stays_under_root(&dir) {
            return Err(EntryError::WorkingDirOutsideRoot { dir });
        }
        Ok(dir)
    }

    /// Reads one variable, refusing an unfilled placeholder. The caps are held
    /// by the import that writes it, so a file exported from a stack stored past
    /// them still reads.
    fn read_variable(
        raw: String,
        value: Option<String>,
    ) -> Result<(EnvName, EnvValue), EntryError> {
        let name = EnvName::try_new(raw.clone())
            .map_err(|_| EntryError::InvalidEnvName { name: raw.clone() })?;
        let value = value.ok_or_else(|| EntryError::MissingEnvValue { name: raw.clone() })?;
        let value =
            EnvValue::try_new(value).map_err(|_| EntryError::InvalidEnvValue { name: raw })?;
        Ok((name, value))
    }
}

impl From<&ProcessSpec> for ProcessEntry {
    /// The entry exporting `spec`, values included.
    fn from(spec: &ProcessSpec) -> Self {
        let vars = spec.environment().vars();
        Self {
            name: spec.name().to_string(),
            command: spec.command().to_string(),
            working_dir: spec.working_dir().clone(),
            description: spec.description().as_ref().map(ToString::to_string),
            icon: spec.icon().as_ref().map(ToString::to_string),
            environment: (!vars.is_empty()).then(|| {
                vars.iter()
                    .map(|(name, value)| (name.to_string(), Some(value.to_string())))
                    .collect()
            }),
            autostart: *spec.autostart(),
            restart: *spec.restart(),
            stop: StopEntry::builder()
                .signal(*spec.stop().signal())
                .grace_period(spec.stop().grace_period().into_inner())
                .build(),
            ready: spec.ready().as_ref().map(ReadyEntry::from),
            ports: (!spec.ports().is_empty())
                .then(|| spec.ports().iter().map(|port| port.into_inner()).collect()),
            after: (!spec.after().is_empty())
                .then(|| spec.after().iter().map(ToString::to_string).collect()),
        }
    }
}

impl TryFrom<ProcessEntry> for ProcessSpec {
    type Error = EntryError;

    /// The definition `entry` describes.
    ///
    /// # Errors
    /// Returns the [`EntryError`] naming the first invalid field.
    fn try_from(entry: ProcessEntry) -> Result<Self, Self::Error> {
        let environment = Environment::of(
            entry
                .environment
                .unwrap_or_default()
                .into_iter()
                .map(|(name, value)| ProcessEntry::read_variable(name, value))
                .collect::<Result<Vec<_>, EntryError>>()?,
        );
        Ok(ProcessSpec::builder()
            .name(ProcessEntry::read_name(entry.name)?)
            .command(ProcessEntry::read_command(entry.command)?)
            .working_dir(
                entry
                    .working_dir
                    .map(ProcessEntry::read_working_dir)
                    .transpose()?,
            )
            .description(
                entry
                    .description
                    .map(ProcessEntry::read_description)
                    .transpose()?,
            )
            .icon(entry.icon.map(ProcessEntry::read_icon).transpose()?)
            .environment(environment)
            .autostart(entry.autostart)
            .restart(entry.restart)
            .stop(
                StopPolicy::builder()
                    .signal(*entry.stop.signal())
                    .grace_period(
                        StopGrace::try_new(*entry.stop.grace_period())
                            .map_err(|_| EntryError::GraceOutOfRange)?,
                    )
                    .build(),
            )
            .ready(entry.ready.map(ReadyCheck::try_from).transpose()?)
            .ports(ProcessEntry::read_ports(entry.ports.unwrap_or_default())?)
            .after(ProcessEntry::read_after(entry.after.unwrap_or_default())?)
            .build())
    }
}
