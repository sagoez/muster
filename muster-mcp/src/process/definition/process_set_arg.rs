use std::{collections::BTreeMap, path::PathBuf};

use getset::Getters;
use muster_domain::{
    config::{FieldEdit, ProcessChange},
    process::{ProcessIcon, ReadyCheck},
    value::{Description, ProjectRoot},
};
use schemars::JsonSchema;
use serde::{
    Deserialize, Deserializer,
    de::{DeserializeOwned, Error as DeError},
};
use serde_json::{Map, Number, Value};
use typed_builder::TypedBuilder;

use super::{
    process_fields::{command, description, ports, start_after, working_dir},
    ready_arg::ReadyArg,
    seconds_arg::SecondsArg,
};
use crate::{
    result::tool_error::ToolError,
    runtime::arg_field::{ArgField, PROCESS_SET_FIELDS},
};

/// The changes to make to one process of the project's stack. Fields left
/// out keep their value; `working_dir`, `description`, `icon` and `ready` also take
/// `null`, which clears them, so they are read by hand.
#[derive(Debug, JsonSchema, Getters, TypedBuilder)]
#[serde(deny_unknown_fields)]
#[getset(get = "pub")]
pub struct ProcessSetArg {
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory.
    #[builder(default)]
    project: Option<String>,
    /// The process's name.
    name: String,
    /// The new shell command, at most <command-max-chars> characters.
    #[builder(default)]
    command: Option<String>,
    /// Where it runs, relative to the project root; null runs it in the root.
    #[builder(default)]
    working_dir: Option<Option<String>>,
    /// A one-line note about it, at most <description-max-chars> characters;
    /// null removes it.
    #[builder(default)]
    description: Option<Option<String>>,
    /// The icon `muster view` draws it with, one of <process-icons>; null removes it,
    /// and `muster view` then shows one picked from its command.
    #[builder(default)]
    icon: Option<Option<String>>,
    /// Environment variables to add or replace, by name; the process keeps
    /// at most <env-vars-max>, each name at most <env-name-max-chars>
    /// characters and each value at most <env-value-max-chars>.
    #[builder(default)]
    environment_set: Option<BTreeMap<String, String>>,
    /// Names of environment variables to remove.
    #[builder(default)]
    environment_unset: Option<Vec<String>>,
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
    /// A readiness check as process_add takes; null removes it.
    #[builder(default)]
    ready: Option<Option<ReadyArg>>,
    /// The TCP ports it listens on, replacing the ones declared, each once
    /// and at most <declared-ports-max>; [] clears them.
    #[builder(default)]
    #[schemars(with = "Option<Vec<u16>>")]
    ports: Option<Vec<Number>>,
    /// The processes it starts after, as process_add takes them, replacing
    /// the ones listed; [] clears them.
    #[builder(default)]
    after: Option<Vec<String>>,
}

impl<'de> Deserialize<'de> for ProcessSetArg {
    /// Reads the arguments object field by field: an absent field keeps its
    /// value, and a nullable one given as `null` clears it. A field this
    /// struct does not name is refused.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut fields = Map::<String, Value>::deserialize(deserializer)?;
        let arg = Self {
            project: given(&mut fields, ArgField::Project)?,
            name: given(&mut fields, ArgField::Name)?
                .ok_or_else(|| D::Error::missing_field(ArgField::Name.into()))?,
            command: given(&mut fields, ArgField::Command)?,
            working_dir: nullable(&mut fields, ArgField::WorkingDir)?,
            description: nullable(&mut fields, ArgField::Description)?,
            icon: nullable(&mut fields, ArgField::Icon)?,
            environment_set: given(&mut fields, ArgField::EnvironmentSet)?,
            environment_unset: given(&mut fields, ArgField::EnvironmentUnset)?,
            autostart: given(&mut fields, ArgField::Autostart)?,
            restart: given(&mut fields, ArgField::Restart)?,
            stop_signal: given(&mut fields, ArgField::StopSignal)?,
            stop_grace: given(&mut fields, ArgField::StopGrace)?,
            ready: nullable(&mut fields, ArgField::Ready)?,
            ports: given(&mut fields, ArgField::Ports)?,
            after: given(&mut fields, ArgField::After)?,
        };
        match fields.keys().next() {
            Some(unknown) => Err(D::Error::unknown_field(unknown, &PROCESS_SET_FIELDS)),
            None => Ok(arg),
        }
    }
}

/// The value of `field`, taken out of `fields`: none when it is absent or
/// `null`.
///
/// # Errors
/// Returns the error of a value that is not a `T`.
fn given<T: DeserializeOwned, E: DeError>(
    fields: &mut Map<String, Value>,
    field: ArgField,
) -> Result<Option<T>, E> {
    Ok(nullable(fields, field)?.flatten())
}

/// The value of `field`, taken out of `fields`: none when it is absent, and
/// `Some(None)` when it is `null`.
///
/// # Errors
/// Returns the error of a value that is not a `T`.
fn nullable<T: DeserializeOwned, E: DeError>(
    fields: &mut Map<String, Value>,
    field: ArgField,
) -> Result<Option<Option<T>>, E> {
    fields
        .remove(field.as_ref())
        .map(|value| {
            serde_json::from_value(value).map_err(|error| E::custom(format!("{field}: {error}")))
        })
        .transpose()
}

impl ProcessSetArg {
    /// The change these fields describe for a process of the project at
    /// `root`.
    ///
    /// # Errors
    /// Returns the refusal of the first field that does not read as its
    /// value.
    pub fn change(&self, root: &ProjectRoot) -> Result<ProcessChange, ToolError> {
        let unset_env = self
            .environment_unset
            .iter()
            .flatten()
            .map(|name| ArgField::EnvironmentUnset.env_name(name))
            .collect::<Result<Vec<_>, _>>()?;
        let set_env = match &self.environment_set {
            Some(vars) => ArgField::EnvironmentSet.env_vars(vars)?,
            None => Vec::new(),
        };
        Ok(ProcessChange::builder()
            .command(self.command.as_deref().map(command).transpose()?)
            .working_dir(self.working_dir_edit(root)?)
            .description(self.description_edit()?)
            .icon(self.icon_edit()?)
            .set_env(set_env)
            .unset_env(unset_env)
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
            .ready(self.ready_edit()?)
            .ports(self.ports.as_deref().map(ports).transpose()?)
            .after(self.after.as_deref().map(start_after).transpose()?)
            .build())
    }

    /// The edit `working_dir` asks for; a folder that is the root clears it.
    ///
    /// # Errors
    /// Returns the refusal of a path that is not an existing directory.
    fn working_dir_edit(&self, root: &ProjectRoot) -> Result<FieldEdit<PathBuf>, ToolError> {
        Ok(match &self.working_dir {
            None => FieldEdit::Keep,
            Some(None) => FieldEdit::Clear,
            Some(Some(raw)) => match working_dir(root, raw)? {
                Some(dir) => FieldEdit::Set(dir),
                None => FieldEdit::Clear,
            },
        })
    }

    /// The edit `ready` asks for.
    ///
    /// # Errors
    /// Returns the refusal of a readiness check out of form.
    fn ready_edit(&self) -> Result<FieldEdit<ReadyCheck>, ToolError> {
        Ok(match &self.ready {
            None => FieldEdit::Keep,
            Some(None) => FieldEdit::Clear,
            Some(Some(ready)) => FieldEdit::Set(ready.check()?),
        })
    }

    /// The edit `icon` asks for.
    ///
    /// # Errors
    /// Returns the refusal of a name that is not a known icon.
    fn icon_edit(&self) -> Result<FieldEdit<ProcessIcon>, ToolError> {
        Ok(match &self.icon {
            None => FieldEdit::Keep,
            Some(None) => FieldEdit::Clear,
            Some(Some(raw)) => FieldEdit::Set(ArgField::Icon.choice(raw)?),
        })
    }

    /// The edit `description` asks for.
    ///
    /// # Errors
    /// Returns the refusal of a blank description.
    fn description_edit(&self) -> Result<FieldEdit<Description>, ToolError> {
        Ok(match &self.description {
            None => FieldEdit::Keep,
            Some(None) => FieldEdit::Clear,
            Some(Some(raw)) => FieldEdit::Set(description(raw)?),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// The arguments an agent sends as `json`.
    fn arg(json: Value) -> ProcessSetArg {
        serde_json::from_value(json).unwrap()
    }

    /// An absent field keeps its value, `null` clears it and a string sets it.
    #[test]
    fn absent_null_and_a_value_are_three_edits() {
        let kept = arg(serde_json::json!({ "name": "web" }));
        let cleared = arg(serde_json::json!({ "name": "web", "description": null }));
        let set = arg(serde_json::json!({ "name": "web", "description": "the dev server" }));

        assert_eq!(kept.description_edit().unwrap(), FieldEdit::Keep);
        assert_eq!(cleared.description_edit().unwrap(), FieldEdit::Clear);
        assert_eq!(
            set.description_edit().unwrap(),
            FieldEdit::Set(Description::try_new("the dev server").unwrap())
        );
    }

    /// `ready` absent keeps the check, null clears it and an object sets it.
    #[test]
    fn ready_absent_null_and_a_check_are_three_edits() {
        let kept = arg(serde_json::json!({ "name": "web" }));
        let cleared = arg(serde_json::json!({ "name": "web", "ready": null }));
        let set = arg(serde_json::json!({
            "name": "web",
            "ready": { "port": 3000, "timeout": 30 },
        }));

        assert_eq!(kept.ready_edit().unwrap(), FieldEdit::Keep);
        assert_eq!(cleared.ready_edit().unwrap(), FieldEdit::Clear);
        assert!(matches!(set.ready_edit().unwrap(), FieldEdit::Set(_)));
    }

    /// A field the tool does not take is refused rather than ignored, so a
    /// misspelt field never reads as no change.
    #[test]
    fn an_unknown_field_is_refused() {
        let refused = serde_json::from_value::<ProcessSetArg>(
            serde_json::json!({ "name": "web", "cwd": "frontend" }),
        );

        assert!(refused.unwrap_err().to_string().contains("cwd"));
    }

    /// The name is required, a value of the wrong type is refused naming
    /// its field, and a plain field given as null keeps its value.
    #[test]
    fn a_missing_name_and_a_mistyped_field_are_refused() {
        let nameless = serde_json::from_value::<ProcessSetArg>(serde_json::json!({}));
        let mistyped = serde_json::from_value::<ProcessSetArg>(
            serde_json::json!({ "name": "web", "autostart": "yes" }),
        );

        assert!(
            nameless
                .unwrap_err()
                .to_string()
                .contains(ArgField::Name.as_ref())
        );
        assert!(
            mistyped
                .unwrap_err()
                .to_string()
                .contains(ArgField::Autostart.as_ref())
        );
        assert_eq!(
            *arg(serde_json::json!({ "name": "web", "command": null })).command(),
            None
        );
    }
}
