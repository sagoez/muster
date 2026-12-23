use std::path::Path;

use muster_domain::value::{OutputCursor, printable};
use muster_protocol::holder::{LineFilter, LineLimit, LogQuery, ProcessLog};
use typed_builder::TypedBuilder;

/// How many of a run's newest lines are searched for its last non-empty one.
const REASON_LOOKBACK_LINES: usize = 20;
/// The most of a run's newest output a reason is read from, so a run that
/// ends in megabytes of output that renders to nothing costs no more.
const REASON_WINDOW_BYTES: u64 = 64 * 1024;

/// What one run of a process logged.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub(super) struct RunOutput<'a> {
    /// The process's log.
    log: &'a Path,
    /// Where the run's output starts in it.
    start: OutputCursor,
}

impl RunOutput<'_> {
    /// The run's last non-empty line, read through the same rendered read
    /// `muster logs -n` uses from at most [`REASON_WINDOW_BYTES`] back from
    /// the log's end and made printable; `None` when the run logged nothing
    /// or the log cannot be read.
    pub(super) fn last_line(&self) -> Option<String> {
        let end = ProcessLog::at(self.log).end().ok()?;
        let from = self.start.max(OutputCursor::new(
            end.offset().saturating_sub(REASON_WINDOW_BYTES),
        ));
        let query = LogQuery::builder()
            .since(Some(from))
            .lines(LineLimit::try_new(REASON_LOOKBACK_LINES).ok()?)
            .filter(LineFilter::All)
            .build();
        let slice = ProcessLog::at(self.log).slice(&query).ok()?;
        slice
            .lines()
            .iter()
            .rev()
            .map(|line| printable(line.trim()))
            .find(|line| !line.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        time::{Duration, Instant},
    };

    use tempfile::TempDir;

    use super::*;

    /// How long the reason read of a log of many megabytes may take, far
    /// below what reading it whole costs.
    const BOUNDED_READ: Duration = Duration::from_secs(2);
    /// The size of the output that renders to no line after a log's reason.
    const FILLER_BYTES: usize = 32 * 1024 * 1024;

    /// Where a log's output starts.
    fn log_start() -> OutputCursor {
        OutputCursor::new(0)
    }

    /// A log holding `bytes`, in a scratch folder kept alive with it.
    fn log_of(bytes: &[u8]) -> (TempDir, PathBuf) {
        let scratch = TempDir::new().unwrap();
        let log = scratch.path().join("api.log");
        fs::write(&log, bytes).unwrap();
        (scratch, log)
    }

    /// The last line with text the run that began at `start` logged at `log`.
    fn reason_in(log: &Path, start: OutputCursor) -> Option<String> {
        RunOutput::builder()
            .log(log)
            .start(start)
            .build()
            .last_line()
    }

    /// The reason is the last line with text, past trailing blank ones.
    #[test]
    fn the_reason_is_the_last_line_with_text() {
        let (_scratch, log) = log_of(b"starting\nError: port in use\n\n   \n");
        assert_eq!(
            reason_in(&log, log_start()).as_deref(),
            Some("Error: port in use")
        );
    }

    /// Only the failed run's output counts: a run that logged nothing gives
    /// no reason, never the line an earlier run left.
    #[test]
    fn an_earlier_runs_line_is_never_the_reason() {
        let earlier = b"Listening on :3000\n";
        let (_scratch, log) = log_of(earlier);
        let run_start = log_start().advanced(earlier.len() as u64);
        assert_eq!(reason_in(&log, run_start), None);
        assert_eq!(
            reason_in(&log, log_start()).as_deref(),
            Some("Listening on :3000")
        );
    }

    /// A log ending in CSI and OSC sequences gives a reason with no escape
    /// left in it.
    #[test]
    fn a_reason_never_carries_an_escape() {
        let (_scratch, log) =
            log_of(b"\x1b[31mError: boom\x1b[0m\n\x1b]0;pwned\x07\x1b[2J\x1b[H\n\x1b[1A");
        let reason = reason_in(&log, log_start()).unwrap();
        assert!(!reason.chars().any(char::is_control), "{reason:?}");
        assert_eq!(reason, "Error: boom");
    }

    /// The read is bounded in bytes: a run that ends in many megabytes of
    /// carriage returns, or of OSC sequences, which render to no line, is
    /// read only at its tail, so the line before them is out of reach and
    /// the read stays quick.
    #[test]
    fn the_read_is_bounded_in_bytes() {
        for filler in [&b"\r"[..], b"\x1b]0;t\x07"] {
            let mut bytes = b"the real reason\n".to_vec();
            bytes.extend(filler.iter().copied().cycle().take(FILLER_BYTES));
            let (_scratch, log) = log_of(&bytes);
            let started = Instant::now();
            assert_eq!(reason_in(&log, log_start()), None);
            assert!(started.elapsed() < BOUNDED_READ, "{:?}", started.elapsed());
        }
        let (empty_dir, empty) = log_of(b"");
        assert_eq!(reason_in(&empty, log_start()), None);
        assert_eq!(
            reason_in(&empty_dir.path().join("none.log"), log_start()),
            None
        );
    }
}
