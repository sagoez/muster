use unicode_width::UnicodeWidthStr;

/// Gap between two table columns, and between a project's name and folder.
pub(crate) const COLUMN_GAP: &str = "  ";
/// Shown in a table cell with nothing to show.
pub(crate) const EMPTY_CELL: &str = "-";

/// Rows of cells, aligned in columns by display width, so names with wide or
/// combining characters line up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextTable(Vec<Vec<String>>);

impl TextTable {
    /// The table of `rows`, each with as many cells as the first.
    pub fn new(rows: Vec<Vec<String>>) -> Self {
        Self(rows)
    }

    /// `value`, or the empty-cell marker.
    pub fn cell(value: Option<String>) -> String {
        value.unwrap_or_else(|| EMPTY_CELL.to_string())
    }

    /// Each row as one line, its cells separated by [`COLUMN_GAP`].
    pub fn lines(&self) -> Vec<String> {
        let widths = self.widths();
        self.0
            .iter()
            .map(|row| {
                let line = row
                    .iter()
                    .zip(&widths)
                    .map(|(value, width)| {
                        let pad = width - UnicodeWidthStr::width(value.as_str());
                        format!("{value}{}", " ".repeat(pad))
                    })
                    .collect::<Vec<_>>()
                    .join(COLUMN_GAP);
                line.trim_end().to_string()
            })
            .collect()
    }

    /// The whole table, each line indented by `indent`.
    pub fn indented(&self, indent: &str) -> String {
        self.lines()
            .iter()
            .map(|line| format!("{indent}{line}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The display width of each column's widest cell.
    fn widths(&self) -> Vec<usize> {
        (0..self.0.first().map_or(0, Vec::len))
            .map(|column| {
                self.0
                    .iter()
                    .map(|row| UnicodeWidthStr::width(row[column].as_str()))
                    .max()
                    .unwrap_or(0)
            })
            .collect()
    }
}
