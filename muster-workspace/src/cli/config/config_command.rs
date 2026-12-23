//! `muster config`: list, read and change the settings.

use std::fmt::{self, Display, Formatter};

use muster_client::SettingView;
use muster_domain::{
    config::{SettingChange, SettingKey},
    coordination::Author,
    settings::Settings,
};
use strum::IntoEnumIterator;
use unicode_width::UnicodeWidthStr;

use crate::cli::{
    command_line::{CommandName, invocation::Invocation},
    failure::error::CliError,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::COLUMN_GAP,
};

/// Between a key and its new value in the `set` line.
const ASSIGNS: &str = " = ";

impl Invocation<'_> {
    /// Every setting.
    ///
    /// # Errors
    /// Returns the [`CliError`] of settings that cannot be read.
    pub fn settings(&self) -> Result<Settings, CliError> {
        Ok(self.store()?.load()?)
    }

    /// Changes the setting `key` to `raw`, read as `config get` prints it, and
    /// tells a running service.
    ///
    /// # Errors
    /// Returns the [`CliError::Config`] of a value the setting does not accept,
    /// or of settings that cannot be written.
    pub fn set_setting(&self, key: SettingKey, raw: &str) -> Result<SettingView, CliError> {
        let change = SettingChange::parse(key, raw)?;
        let store = self.store()?;
        let settings = self
            .editor(store.as_ref())
            .configure(&change, &Author::human())?;
        Ok(SettingView::of(&settings, key))
    }
}

/// The `config list` table: one `key  value` line per setting, aligned.
pub struct SettingsTable<'a>(pub &'a Settings);

impl Display for SettingsTable<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let width = SettingKey::iter()
            .map(|key| UnicodeWidthStr::width(key.to_string().as_str()))
            .max()
            .unwrap_or(0);
        let lines: Vec<String> = SettingKey::iter()
            .map(|key| {
                format!(
                    "{:width$}{COLUMN_GAP}{}",
                    key.to_string(),
                    self.0.value_text(key)
                )
            })
            .collect();
        f.write_str(&lines.join("\n"))
    }
}

/// The framed line `config set` prints: `detach-key = ctrl-]`.
impl From<&SettingView> for Report {
    fn from(view: &SettingView) -> Self {
        Self::new(CommandName::Config.invocation(), vec![Row::unlabeled(
            RowKind::Ok,
            format!("{}{ASSIGNS}{}", view.key(), view.value()),
        )])
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use muster_client::SettingsView;
    use muster_domain::{
        color_scheme::ColorScheme,
        config::McpStackEdits,
        coordination::MailTrust,
        process::{RestartPolicy, StopSignal},
        pty::PtySize,
        value::{DetachKey, LogMaxSize, ScrollbackLines, StopGrace},
    };

    use super::*;

    /// Settings as the initial migration seeds them.
    fn seeded() -> Settings {
        Settings::builder()
            .desktop_notifications(true)
            .default_size(PtySize::try_new(24, 80).unwrap())
            .detach_key(DetachKey::try_new("ctrl-\\").unwrap())
            .log_max_size("10MiB".parse::<LogMaxSize>().unwrap())
            .scrollback(ScrollbackLines::try_new(1000).unwrap())
            .color_scheme(ColorScheme::Dark)
            .default_autostart(false)
            .default_restart(RestartPolicy::Never)
            .default_stop_signal(StopSignal::Terminate)
            .default_stop_grace(StopGrace::try_new(Duration::from_secs(5)).unwrap())
            .mcp_stack_edits(McpStackEdits::Allow)
            .idle_stop("30m".parse().unwrap())
            .mail_trust(MailTrust::Information)
            .build()
    }

    /// The list is one aligned line per setting, each value in the form
    /// `config set` reads back.
    #[test]
    fn the_list_has_one_aligned_line_per_setting() {
        let table = SettingsTable(&seeded()).to_string();

        assert_eq!(table.lines().count(), SettingKey::iter().count());
        assert!(table.contains("detach-key             ctrl-\\"), "{table}");
        assert!(table.contains("default-stop-grace     5s"), "{table}");
    }

    /// The JSON lists every setting under snake_case object keys, each by
    /// its kebab-case key with the value `config set` reads back.
    #[test]
    fn the_json_lists_each_setting_by_key() {
        let value = serde_json::to_value(SettingsView::from(&seeded())).unwrap();
        let settings = value["settings"].as_array().unwrap();

        assert_eq!(settings.len(), SettingKey::iter().count());
        assert!(settings.contains(&serde_json::json!({"key": "detach-key", "value": "ctrl-\\"})));
        assert!(
            settings.contains(&serde_json::json!({"key": "default-stop-grace", "value": "5s"}))
        );
    }
}
