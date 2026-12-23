//! Reads the fields an agent passes to the stack-editing tools into domain
//! values, naming the field and the accepted form on a refusal.

use std::{collections::BTreeMap, path::PathBuf};

use muster_client::WorkingDirPlace;
use muster_domain::{
    config::{ConfigError, DeclaredPorts, Environment, StartAfter},
    value::{
        COMMAND_MAX_CHARS, CommandLine, CommandLineError, DESCRIPTION_MAX_CHARS, Description,
        DescriptionError, EnvName, EnvValue, LocalPort, PORT_FORM, ProcessName, ProjectRoot,
        refused_name,
    },
};
use serde_json::Number;

use crate::{result::tool_error::ToolError, runtime::arg_field::ArgField};

/// The form a working directory is written in.
const WORKING_DIR_FORM: &str = "an existing directory inside the project root";
/// The form a description is written in.
const DESCRIPTION_FORM: &str = "non-blank text";
/// The form each process an `after` list names is written in.
const AFTER_FORM: &str = "the name of a process in this project";
/// The form an environment variable name is written in.
const ENV_NAME_FORM: &str = "a non-empty name without '=' that does not start with MUSTER_";
/// The form an environment variable value is written in.
const ENV_VALUE_FORM: &str = "text without NUL bytes";

/// The process name an agent typed as `raw`.
///
/// # Errors
/// Returns [`ToolError::InvalidName`] for a blank name or one holding a
/// control character.
pub(crate) fn process_name(raw: &str) -> Result<ProcessName, ToolError> {
    ProcessName::try_new(raw.to_string()).map_err(|error| ToolError::InvalidName {
        name: refused_name(raw),
        problem: error.into(),
    })
}

/// The command an agent typed as `raw`.
///
/// # Errors
/// Returns [`ToolError::EmptyCommand`] for a blank command, or the refusal of
/// one past [`COMMAND_MAX_CHARS`].
pub(super) fn command(raw: &str) -> Result<CommandLine, ToolError> {
    CommandLine::try_new(raw.to_string()).map_err(|error| match error {
        CommandLineError::NotEmptyViolated => ToolError::EmptyCommand,
        CommandLineError::LenCharMaxViolated => {
            ArgField::Command.too_long(COMMAND_MAX_CHARS, raw.trim())
        },
    })
}

/// The description an agent typed as `raw`.
///
/// # Errors
/// Returns the refusal of a blank description, or of one past
/// [`DESCRIPTION_MAX_CHARS`].
pub(super) fn description(raw: &str) -> Result<Description, ToolError> {
    Description::try_new(raw.to_string()).map_err(|error| match error {
        DescriptionError::NotEmptyViolated => ArgField::Description.invalid(DESCRIPTION_FORM, raw),
        DescriptionError::LenCharMaxViolated => {
            ArgField::Description.too_long(DESCRIPTION_MAX_CHARS, raw.trim())
        },
    })
}

/// The ports an agent declared as `raw`.
///
/// # Errors
/// Returns the refusal naming [`ArgField::Ports`] of a value that is not a port
/// from 1 to 65535, and the refusals of [`DeclaredPorts::listed`].
pub(super) fn ports(raw: &[Number]) -> Result<DeclaredPorts, ToolError> {
    let ports = raw
        .iter()
        .map(|number| {
            number
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .and_then(|port| LocalPort::try_new(port).ok())
                .ok_or_else(|| ArgField::Ports.invalid(PORT_FORM, &number.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(DeclaredPorts::listed(ports)?)
}

/// The processes an agent listed as `raw` for one to start after.
///
/// # Errors
/// Returns the refusal naming [`ArgField::After`] of a name no process could
/// have, and the start order refusal of one listed twice.
pub(super) fn start_after(raw: &[String]) -> Result<StartAfter, ToolError> {
    let names = raw
        .iter()
        .map(|target| {
            ProcessName::try_new(target)
                .map_err(|_| ArgField::After.invalid(AFTER_FORM, &refused_name(target)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(StartAfter::listed(names).map_err(ConfigError::from)?)
}

/// Where a process of the project at `root` runs when an agent typed `raw`,
/// read relative to the root: placed as the CLI places a folder, and confined
/// to the project, so a folder outside it, or a link out of it, is refused.
///
/// # Errors
/// Returns the refusal of a path that is not an existing directory, or of
/// one outside the project root.
pub(super) fn working_dir(root: &ProjectRoot, raw: &str) -> Result<Option<PathBuf>, ToolError> {
    let place = WorkingDirPlace::of(root, &root.as_ref().join(raw))
        .map_err(|_| ArgField::WorkingDir.invalid(WORKING_DIR_FORM, raw))?;
    match place {
        WorkingDirPlace::Outside(dir) => Err(ToolError::WorkingDirOutsideProject {
            dir,
            root: root.as_ref().clone(),
        }),
        WorkingDirPlace::Root | WorkingDirPlace::Inside(_) => Ok(place.stored()),
    }
}

impl ArgField {
    /// The environment variable name an agent typed as `raw` in `field`.
    ///
    /// # Errors
    /// Returns the refusal of a name the environment cannot hold or muster
    /// reserves.
    pub(crate) fn env_name(self, raw: &str) -> Result<EnvName, ToolError> {
        EnvName::try_new(raw.to_string()).map_err(|_| self.invalid(ENV_NAME_FORM, raw))
    }

    /// The variables an agent passed as `vars` in `field`, in name order. Their
    /// caps are held by the write that stores them, which names the variable.
    ///
    /// # Errors
    /// Returns the refusal of the first name or value the environment cannot
    /// hold.
    pub(crate) fn env_vars(
        self,
        vars: &BTreeMap<String, String>,
    ) -> Result<Vec<(EnvName, EnvValue)>, ToolError> {
        vars.iter()
            .map(|(name, value)| {
                let value = EnvValue::try_new(value.clone())
                    .map_err(|_| self.invalid(ENV_VALUE_FORM, value))?;
                Ok((self.env_name(name)?, value))
            })
            .collect()
    }

    /// The environment an agent passed as `vars` in `field`.
    ///
    /// # Errors
    /// Returns the refusals of [`env_vars`].
    pub(crate) fn environment(
        self,
        vars: &BTreeMap<String, String>,
    ) -> Result<Environment, ToolError> {
        Ok(Environment::of(self.env_vars(vars)?))
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink, time::Duration};

    use muster_domain::{process::RestartPolicy, value::MAX_STOP_GRACE};
    use tempfile::TempDir;

    use super::*;
    use crate::process::definition::seconds_arg::SecondsArg;

    /// The canonical root of a fresh project folder with a `frontend` folder
    /// inside it, held alive by the returned directory.
    fn project() -> (TempDir, ProjectRoot) {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("frontend")).unwrap();
        let root = ProjectRoot::try_new(fs::canonicalize(dir.path()).unwrap()).unwrap();
        (dir, root)
    }

    /// A folder under the root is stored relative to it, the root itself as
    /// none, and a missing folder is refused naming the field.
    #[test]
    fn a_working_dir_is_stored_relative_to_the_root() {
        let (_dir, root) = project();

        assert_eq!(
            working_dir(&root, "frontend").unwrap(),
            Some(PathBuf::from("frontend"))
        );
        assert_eq!(working_dir(&root, ".").unwrap(), None);
        assert_eq!(working_dir(&root, "frontend/..").unwrap(), None);
        let missing = working_dir(&root, "nowhere").unwrap_err().to_string();
        assert!(missing.starts_with("invalid working_dir:"), "{missing}");
    }

    /// A folder outside the root is refused, whether typed absolute, climbed
    /// to with `..`, or reached through a symlink inside the project; an
    /// absolute folder inside it is stored relative.
    #[test]
    fn a_working_dir_outside_the_root_is_refused() {
        let (_dir, root) = project();
        let (_other, elsewhere) = project();
        symlink(elsewhere.as_ref(), root.as_ref().join("escape")).unwrap();

        for raw in [
            elsewhere.as_ref().display().to_string(),
            "..".to_string(),
            "escape".to_string(),
            "/".to_string(),
        ] {
            assert!(
                matches!(
                    working_dir(&root, &raw),
                    Err(ToolError::WorkingDirOutsideProject { .. })
                ),
                "{raw}"
            );
        }
        assert_eq!(
            working_dir(&root, &root.as_ref().join("frontend").display().to_string()).unwrap(),
            Some(PathBuf::from("frontend"))
        );
    }

    /// An enumerated field accepts its kebab-case names and lists them on a
    /// refusal.
    #[test]
    fn a_choice_lists_the_accepted_names() {
        assert_eq!(
            ArgField::Restart
                .choice::<RestartPolicy>("on-failure")
                .unwrap(),
            RestartPolicy::OnFailure
        );
        assert_eq!(
            ArgField::Restart
                .choice::<RestartPolicy>("sometimes")
                .unwrap_err()
                .to_string(),
            "invalid restart: expected never, on-failure, always, got 'sometimes'"
        );
    }

    /// A reserved or malformed variable name is refused naming the field.
    #[test]
    fn a_reserved_variable_name_is_refused() {
        let vars = BTreeMap::from([("MUSTER_PROJECT".to_string(), "x".to_string())]);

        let refused = ArgField::Environment
            .env_vars(&vars)
            .unwrap_err()
            .to_string();

        assert!(refused.starts_with("invalid environment:"), "{refused}");
        assert!(refused.contains("MUSTER_PROJECT"), "{refused}");
    }

    /// A grace period reads as seconds and refuses zero, a negative number,
    /// more than the maximum or a fraction of a millisecond, naming the rule.
    #[test]
    fn a_stop_grace_must_be_positive() {
        let seconds = |json| serde_json::from_value::<SecondsArg>(json).unwrap();

        assert_eq!(
            seconds(serde_json::json!(10))
                .stop_grace()
                .unwrap()
                .to_string(),
            "10s"
        );
        assert_eq!(
            seconds(serde_json::json!(0.5))
                .stop_grace()
                .unwrap()
                .to_string(),
            "500ms"
        );
        assert_eq!(
            seconds(serde_json::json!(1.001))
                .stop_grace()
                .unwrap()
                .into_inner(),
            Duration::from_millis(1_001)
        );
        for refused in [0.0, -1.0, 7200.0, 1e300, 0.0004, 1.0007] {
            let refused = seconds(serde_json::json!(refused))
                .stop_grace()
                .unwrap_err();
            assert!(
                matches!(refused, ToolError::InvalidField {
                    field: ArgField::StopGrace,
                    ..
                }),
                "{refused}"
            );
            let named = format!("whole milliseconds up to {}", MAX_STOP_GRACE.as_secs());
            assert!(refused.to_string().contains(&named), "{refused}");
        }
    }
}
