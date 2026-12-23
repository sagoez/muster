//! Reading the rows a statement selects.

use muster_domain::config::ConfigError;
use rusqlite::{Connection, Params, Row};

use crate::store_error::StoreError;

/// A value one row holds.
pub(crate) trait FromRow: Sized {
    /// Reads `row`, whose statement selects the columns this names.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if a column does not read or holds a value
    /// out of form.
    fn from_row(row: &Row) -> Result<Self, ConfigError>;
}

/// Runs a statement and reads all it selects.
pub(crate) trait ReadRows {
    /// Every row `sql` selects with `values`, mapped with `map`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when SQLite fails or `map` does.
    fn read_rows<T>(
        &self,
        sql: &str,
        values: impl Params,
        map: impl Fn(&Row) -> Result<T, ConfigError>,
    ) -> Result<Vec<T>, ConfigError>;
}

impl ReadRows for Connection {
    fn read_rows<T>(
        &self,
        sql: &str,
        values: impl Params,
        map: impl Fn(&Row) -> Result<T, ConfigError>,
    ) -> Result<Vec<T>, ConfigError> {
        let mut statement = self.prepare(sql).map_err(StoreError::sqlite)?;
        let mut rows = statement.query(values).map_err(StoreError::sqlite)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(StoreError::sqlite)? {
            out.push(map(row)?);
        }
        Ok(out)
    }
}
