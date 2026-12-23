use std::{str::FromStr, time::Duration};

use bytesize::ByteSize as RawByteSize;
use muster_domain::{
    config::{AppliedSettings, ConfigError, SettingChange, StackEdit},
    coordination::Author,
    port::{SettingsReader, SettingsStore},
    pty::PtySize,
    settings::Settings,
    value::{ByteSize, DetachKey, IdleStop, LogMaxSize, PositiveDuration, ScrollbackLines},
};
use rusqlite::{Connection, Row, types::FromSql};

use crate::{
    history::edit_log_rows::record_edit_everywhere,
    sql::{ColumnForm, RowValues, SqlList},
    sqlite_store::{
        SqliteStore, column_integer, db_error, duration_millis, grace_from_millis, refused,
    },
    state::{
        idle_stop_kind::IdleStopKind, idle_stop_refusal::IdleStopRefusal, refusal::Refusal,
        settings_column::SettingsColumn, settings_row::SettingsRow,
    },
    store_error::StoreError,
};

/// The table holding the settings.
const SETTINGS: &str = "settings";
/// Finds the one settings row the initial migration seeds.
const ONLY_ROW: &str = "id = 1";
/// An idle stop, as its errors name it.
const IDLE_STOP: &str = "idle stop";
/// What the stored mail trust is called in a refusal.
const MAIL_TRUST: &str = "mail trust";
/// What the stored log size is called in a refusal.
const LOG_SIZE: &str = "log size";
/// What the stored scrollback is called in a refusal.
const SCROLLBACK: &str = "scrollback";

/// The `idle_stop_kind` and `idle_stop_ms` columns `idle_stop` is stored as,
/// in the settings row and a project's row alike.
///
/// # Errors
/// Returns [`ConfigError::TooLarge`] for a duration too long to store.
pub(super) fn idle_stop_columns(
    idle_stop: &IdleStop,
) -> Result<(IdleStopKind, Option<i64>), ConfigError> {
    match idle_stop {
        IdleStop::After(duration) => Ok((
            IdleStopKind::After,
            Some(duration_millis(IDLE_STOP, duration.into_inner())?),
        )),
        IdleStop::Never => Ok((IdleStopKind::Never, None)),
    }
}

/// The idle stop the `idle_stop_kind` and `idle_stop_ms` columns hold.
///
/// # Errors
/// Returns [`IdleStopRefusal::Mismatched`] for an unknown kind or milliseconds
/// that do not match the kind, and [`IdleStopRefusal::NotPositive`] for a
/// duration that is not positive.
pub(super) fn idle_stop_from_columns(
    kind: &str,
    millis: Option<i64>,
) -> Result<IdleStop, IdleStopRefusal> {
    let kind = kind
        .parse::<IdleStopKind>()
        .map_err(|_| IdleStopRefusal::Mismatched)?;
    match (kind, millis) {
        (IdleStopKind::After, Some(millis)) => u64::try_from(millis)
            .ok()
            .and_then(|millis| PositiveDuration::try_new(Duration::from_millis(millis)).ok())
            .map(IdleStop::After)
            .ok_or(IdleStopRefusal::NotPositive),
        (IdleStopKind::Never, None) => Ok(IdleStop::Never),
        _ => Err(IdleStopRefusal::Mismatched),
    }
}

/// The value `row` holds in `column`.
///
/// # Errors
/// Returns the [`ConfigError`] of a value of another type.
fn stored<T: FromSql>(row: &Row, column: SettingsColumn) -> Result<T, ConfigError> {
    row.get(column.as_ref()).map_err(db_error)
}

/// The value the text in `column` of `row` names, called `what` in a
/// refusal.
///
/// # Errors
/// Returns the [`ConfigError`] of a column that is no text, or text that
/// names no such value.
fn parsed<T>(row: &Row, column: SettingsColumn, what: &str) -> Result<T, ConfigError>
where
    T: FromStr<Err: Refusal>,
{
    stored::<String>(row, column)?
        .parse()
        .map_err(|error| refused(what, &error))
}

/// The terminal size the default rows and columns of `row` make.
///
/// # Errors
/// Returns [`ConfigError::InvalidDefaultSize`] for one no terminal has, and
/// the [`ConfigError`] of a column of another type.
fn default_size(row: &Row) -> Result<PtySize, ConfigError> {
    PtySize::try_new(
        stored(row, SettingsColumn::DefaultRows)?,
        stored(row, SettingsColumn::DefaultCols)?,
    )
    .map_err(|source| ConfigError::InvalidDefaultSize { source })
}

/// The log size `row` holds.
///
/// # Errors
/// Returns the [`ConfigError`] of a size out of bounds or of another type.
fn log_max_size(row: &Row) -> Result<LogMaxSize, ConfigError> {
    u64::try_from(stored::<i64>(row, SettingsColumn::LogMaxSizeBytes)?)
        .map_err(|error| refused(LOG_SIZE, &error))
        .and_then(|bytes| {
            ByteSize::try_new(RawByteSize::b(bytes)).map_err(|error| refused(LOG_SIZE, &error))
        })
        .and_then(|size| LogMaxSize::try_new(size).map_err(|error| refused(LOG_SIZE, &error)))
}

/// The scrollback `row` holds.
///
/// # Errors
/// Returns the [`ConfigError`] of a line count out of bounds or of another
/// type.
fn scrollback(row: &Row) -> Result<ScrollbackLines, ConfigError> {
    usize::try_from(stored::<i64>(row, SettingsColumn::ScrollbackLines)?)
        .map_err(|error| refused(SCROLLBACK, &error))
        .and_then(|lines| {
            ScrollbackLines::try_new(lines).map_err(|error| refused(SCROLLBACK, &error))
        })
}

/// Reads a row [`load_settings`] selects, validating each value through the domain
/// so a hand edit cannot smuggle in a value a write would refuse.
fn settings_from_row(row: &Row) -> Result<Settings, ConfigError> {
    let detach_key: String = stored(row, SettingsColumn::DetachKey)?;
    let idle_stop_kind: String = stored(row, SettingsColumn::IdleStopKind)?;
    Ok(Settings::builder()
        .desktop_notifications(stored(row, SettingsColumn::DesktopNotifications)?)
        .default_size(default_size(row)?)
        .detach_key(DetachKey::try_new(detach_key).map_err(|error| refused("detach key", &error))?)
        .log_max_size(log_max_size(row)?)
        .scrollback(scrollback(row)?)
        .color_scheme(parsed(row, SettingsColumn::ColorScheme, "color scheme")?)
        .default_autostart(stored(row, SettingsColumn::DefaultAutostart)?)
        .default_restart(parsed(
            row,
            SettingsColumn::DefaultRestart,
            "default restart policy",
        )?)
        .default_stop_signal(parsed(
            row,
            SettingsColumn::DefaultStopSignal,
            "default stop signal",
        )?)
        .default_stop_grace(grace_from_millis(
            "default stop grace",
            stored(row, SettingsColumn::DefaultStopGraceMs)?,
        )?)
        .mcp_stack_edits(parsed(
            row,
            SettingsColumn::McpStackEdits,
            "MCP stack edits",
        )?)
        .idle_stop(
            idle_stop_from_columns(&idle_stop_kind, stored(row, SettingsColumn::IdleStopMs)?)
                .map_err(|error| refused(IDLE_STOP, &error))?,
        )
        .mail_trust(parsed(row, SettingsColumn::MailTrust, MAIL_TRUST)?)
        .build())
}

/// Reads the one settings row the initial migration seeds.
fn load_settings(conn: &Connection) -> Result<Settings, ConfigError> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT {} FROM {SETTINGS} WHERE {ONLY_ROW}",
            SettingsColumn::all().written(ColumnForm::Name, SqlList::Commas)
        ))
        .map_err(db_error)?;
    let mut rows = statement.query([]).map_err(db_error)?;
    match rows.next().map_err(db_error)? {
        Some(row) => settings_from_row(row),
        None => Err(StoreError::MissingSettings.into()),
    }
}

/// Overwrites the settings row with `settings`.
fn store_settings(conn: &Connection, settings: &Settings) -> Result<(), ConfigError> {
    let (idle_stop_kind, idle_stop_ms) = idle_stop_columns(settings.idle_stop())?;
    let row = SettingsRow::builder()
        .desktop_notifications(*settings.desktop_notifications())
        .default_rows(settings.default_size().rows().into_inner())
        .default_cols(settings.default_size().cols().into_inner())
        .detach_key(settings.detach_key().as_ref().to_string())
        .log_max_size_bytes(column_integer("log size", settings.log_max_size().bytes())?)
        .scrollback_lines(column_integer(
            "scrollback",
            settings.scrollback().into_inner(),
        )?)
        .color_scheme(settings.color_scheme().to_string())
        .default_autostart(*settings.default_autostart())
        .default_restart(settings.default_restart().to_string())
        .default_stop_signal(settings.default_stop_signal().to_string())
        .default_stop_grace_ms(duration_millis(
            "default stop grace",
            settings.default_stop_grace().into_inner(),
        )?)
        .mcp_stack_edits(settings.mcp_stack_edits().to_string())
        .idle_stop_kind(idle_stop_kind.to_string())
        .idle_stop_ms(idle_stop_ms)
        .mail_trust(settings.mail_trust().to_string())
        .build();
    let columns = SettingsColumn::all();
    conn.execute(
        &format!(
            "UPDATE {SETTINGS} SET {} WHERE {ONLY_ROW}",
            columns.written(ColumnForm::Equals, SqlList::Commas)
        ),
        RowValues::of(&columns, &row).params().as_slice(),
    )
    .map_err(db_error)?;
    Ok(())
}

impl SettingsReader for SqliteStore {
    fn load(&self) -> Result<Settings, ConfigError> {
        self.read(load_settings)
    }
}

impl SettingsStore for SqliteStore {
    fn apply(
        &self,
        change: &SettingChange,
        author: &Author,
    ) -> Result<AppliedSettings, ConfigError> {
        self.write(|conn| {
            let before = load_settings(conn)?;
            store_settings(conn, &before.clone().with_change(change))?;
            let stored = load_settings(conn)?;
            let changed = stored != before;
            if changed {
                let key = change.key();
                record_edit_everywhere(conn, &StackEdit::Configured {
                    author: author.clone(),
                    key,
                    value: stored.value_text(key),
                })?;
            }
            Ok(AppliedSettings::builder()
                .settings(stored)
                .changed(changed)
                .build())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use muster_domain::{
        color_scheme::ColorScheme,
        config::{McpStackEdits, SettingKey},
        coordination::MailTrust,
        port::{StackEditLog, StackStore},
        process::{RestartPolicy, StopSignal},
        value::ProjectRoot,
    };

    use super::*;
    use crate::test_support::{database, fresh_store, spec};

    /// The change setting `key` to `raw`.
    fn parsed(key: SettingKey, raw: &str) -> SettingChange {
        SettingChange::parse(key, raw).unwrap()
    }

    /// The migration seeds the documented defaults.
    #[test]
    fn a_fresh_database_holds_the_default_settings() {
        let (store, _scratch) = fresh_store();

        let settings = store.load().unwrap();

        assert!(*settings.desktop_notifications());
        assert_eq!(settings.default_size().to_string(), "24x80");
        assert_eq!(settings.detach_key().as_ref(), "ctrl-\\");
        assert_eq!(settings.log_max_size().bytes(), 10 * 1024 * 1024);
        assert_eq!(settings.scrollback().into_inner(), 1000);
        assert_eq!(*settings.color_scheme(), ColorScheme::Dark);
        assert!(!*settings.default_autostart());
        assert_eq!(*settings.default_restart(), RestartPolicy::Never);
        assert_eq!(*settings.default_stop_signal(), StopSignal::Terminate);
        assert_eq!(settings.default_stop_grace().to_string(), "5s");
        assert_eq!(*settings.mcp_stack_edits(), McpStackEdits::Allow);
        assert_eq!(settings.idle_stop().to_string(), "30m");
        assert_eq!(*settings.mail_trust(), MailTrust::Information);
    }

    /// `never` and a duration are each stored and read back, through another
    /// connection too.
    #[test]
    fn idle_stop_never_and_a_duration_round_trip_through_settings() {
        let (store, scratch) = fresh_store();

        for raw in ["never", "1h 30m", "250ms"] {
            let change = parsed(SettingKey::IdleStop, raw);
            store.apply(&change, &Author::human()).unwrap();

            let reopened = SqliteStore::open(&database(&scratch)).unwrap();
            assert_eq!(
                reopened.load().unwrap().value_text(SettingKey::IdleStop),
                raw
            );
        }
    }

    /// A hand edit that leaves the idle stop's kind and milliseconds at odds,
    /// or its duration zero, is refused by the schema, in the settings row
    /// and in a project's.
    #[test]
    fn a_hand_edited_idle_stop_kind_without_ms_is_refused_by_the_schema() {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        let edit = |sql: &str| store.write(|conn| conn.execute(sql, []).map_err(db_error));

        for refused in [
            "UPDATE settings SET idle_stop_ms = NULL",
            "UPDATE settings SET idle_stop_kind = 'never'",
            "UPDATE settings SET idle_stop_ms = 0",
            "UPDATE settings SET idle_stop_kind = 'soon'",
            "UPDATE projects SET idle_stop_kind = 'after'",
            "UPDATE projects SET idle_stop_ms = 5000",
            "UPDATE projects SET idle_stop_kind = 'never', idle_stop_ms = 5000",
            "UPDATE projects SET idle_stop_kind = 'after', idle_stop_ms = 0",
        ] {
            assert!(edit(refused).is_err(), "{refused}");
        }
        for accepted in [
            "UPDATE settings SET idle_stop_kind = 'never', idle_stop_ms = NULL",
            "UPDATE projects SET idle_stop_kind = 'never'",
            "UPDATE projects SET idle_stop_kind = 'after', idle_stop_ms = 5000",
        ] {
            assert!(edit(accepted).is_ok(), "{accepted}");
        }
        assert_eq!(*store.load().unwrap().idle_stop(), IdleStop::Never);
    }

    /// Idle-stop columns the schema checks were bypassed for are refused on
    /// read with a sentence naming the rule, never the stored text.
    #[test]
    fn a_hand_edited_idle_stop_past_the_schema_names_the_rule() {
        for (columns, reason) in [
            (
                "idle_stop_kind = 'soon' || char(27), idle_stop_ms = NULL",
                "it names a kind muster does not know, or milliseconds that kind does not take",
            ),
            (
                "idle_stop_kind = 'after', idle_stop_ms = -1",
                "it is not a positive whole number of milliseconds",
            ),
        ] {
            let (store, _scratch) = fresh_store();
            store
                .write(|conn| {
                    conn.execute_batch(&format!(
                        "PRAGMA ignore_check_constraints = ON;
                         UPDATE settings SET {columns};
                         PRAGMA ignore_check_constraints = OFF;"
                    ))
                    .map_err(db_error)
                })
                .unwrap();

            assert_eq!(
                store.load().unwrap_err().to_string(),
                format!("stored idle stop is invalid: {reason}"),
                "{columns}"
            );
        }
    }

    /// Every setting written reads back, through another connection too.
    #[test]
    fn every_setting_round_trips() {
        let (store, scratch) = fresh_store();
        let changes = [
            parsed(SettingKey::DesktopNotifications, "false"),
            parsed(SettingKey::DefaultSize, "30x120"),
            parsed(SettingKey::DetachKey, "ctrl-]"),
            parsed(SettingKey::LogMaxSize, "2MiB"),
            parsed(SettingKey::Scrollback, "0"),
            parsed(SettingKey::ColorScheme, "light"),
            parsed(SettingKey::DefaultAutostart, "true"),
            parsed(SettingKey::DefaultRestart, "on-failure"),
            parsed(SettingKey::DefaultStopSignal, "interrupt"),
            parsed(SettingKey::DefaultStopGrace, "1m 30s"),
            parsed(SettingKey::McpStackEdits, "read-only"),
            parsed(SettingKey::IdleStop, "never"),
        ];

        let mut expected = store.load().unwrap();
        for change in &changes {
            expected = expected.with_change(change);
            assert_eq!(
                store.apply(change, &Author::human()).unwrap().settings(),
                &expected,
                "{}",
                change.key()
            );
        }

        assert_eq!(store.load().unwrap(), expected);
        let reopened = SqliteStore::open(&database(&scratch)).unwrap();
        assert_eq!(reopened.load().unwrap(), expected);
    }

    /// A default size edited outside the PTY bounds by hand is refused as
    /// it is read, so no settings can hold one.
    #[test]
    fn a_hand_edited_size_outside_the_bounds_is_refused() {
        let (store, scratch) = fresh_store();
        Connection::open(database(&scratch))
            .unwrap()
            .execute("UPDATE settings SET default_rows = 0", [])
            .unwrap();

        let error = store.load().unwrap_err();

        assert!(matches!(error, ConfigError::InvalidDefaultSize { .. }));
    }

    /// A hand-edited row the domain refuses fails to load rather than
    /// reaching a launch.
    #[test]
    fn a_hand_edited_invalid_row_is_refused() {
        let (store, _scratch) = fresh_store();
        store
            .write(|conn| {
                conn.execute("UPDATE settings SET detach_key = 'alt-x'", [])
                    .map_err(db_error)
            })
            .unwrap();

        assert!(matches!(store.load(), Err(ConfigError::CorruptRow { .. })));
    }

    /// A hand-edited value past a setting's bound is refused on read, as a
    /// write would refuse it.
    #[test]
    fn a_hand_edited_value_out_of_bounds_is_refused() {
        for edit in [
            "scrollback_lines = 100001",
            "log_max_size_bytes = 1024",
            "log_max_size_bytes = 2147483648",
            "default_stop_grace_ms = 3600001",
        ] {
            let (store, _scratch) = fresh_store();
            store
                .write(|conn| {
                    conn.execute(&format!("UPDATE settings SET {edit}"), [])
                        .map_err(db_error)
                })
                .unwrap();

            assert!(
                matches!(store.load(), Err(ConfigError::CorruptRow { .. })),
                "{edit}"
            );
        }
    }

    /// A change answers with the value the database holds, which is the
    /// value given, since a grace is whole milliseconds.
    #[test]
    fn a_change_answers_with_the_stored_value() {
        let (store, _scratch) = fresh_store();

        let applied = store
            .apply(
                &parsed(SettingKey::DefaultStopGrace, "1500ms"),
                &Author::human(),
            )
            .unwrap();

        assert!(applied.changed());
        let settings = applied.settings();
        assert_eq!(
            settings.value_text(SettingKey::DefaultStopGrace),
            "1s 500ms"
        );
        assert_eq!(settings, &store.load().unwrap());
    }

    /// An agent's change to the value already stored, even one written in
    /// another form that stores the same, changes and logs nothing.
    #[test]
    fn a_change_to_the_stored_value_is_not_logged() {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        let agent = Author::agent("claude");

        for raw in ["never", "never"] {
            let applied = store
                .apply(&parsed(SettingKey::DefaultRestart, raw), &agent)
                .unwrap();
            assert!(!applied.changed());
        }
        let first = store
            .apply(&parsed(SettingKey::DefaultStopGrace, "1500ms"), &agent)
            .unwrap();
        let again = store
            .apply(&parsed(SettingKey::DefaultStopGrace, "1s 500ms"), &agent)
            .unwrap();

        assert!(first.changed());
        assert!(!again.changed());
        assert_eq!(store.edits(&root).unwrap().len(), 1);
    }

    /// An agent's change is kept, with the value stored, in every project's
    /// edit log under no process; the human's is not.
    #[test]
    fn an_agents_change_is_logged_in_every_project() {
        let (store, scratch) = fresh_store();
        let roots: Vec<ProjectRoot> = ["shop", "blog"]
            .iter()
            .map(|folder| {
                let dir = scratch.path().join(folder);
                fs::create_dir_all(&dir).unwrap();
                let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
                store
                    .add_process(&root, &spec("web", "true"), &Author::human())
                    .unwrap();
                root
            })
            .collect();

        store
            .apply(
                &parsed(SettingKey::DefaultRestart, "always"),
                &Author::human(),
            )
            .unwrap();
        store
            .apply(
                &parsed(SettingKey::DefaultStopGrace, "2ms"),
                &Author::agent("claude"),
            )
            .unwrap();

        for root in &roots {
            let edits = store.edits(root).unwrap();
            assert_eq!(edits.len(), 1, "{edits:?}");
            assert_eq!(edits[0].process(), &None);
            assert_eq!(
                edits[0].message(),
                "agent claude set default-stop-grace to 2ms"
            );
        }
    }
}
