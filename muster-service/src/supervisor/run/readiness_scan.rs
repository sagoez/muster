use muster_domain::value::OutputCursor;
use muster_protocol::holder::{LineMatcher, LogScan};
use typed_builder::TypedBuilder;

use crate::supervisor::log_read::log_ask::LogAsk;

/// The scan of an adopted run's log that settles a log readiness check whose
/// timeout passed before this service took the run over.
#[derive(TypedBuilder)]
pub(crate) struct ReadinessScan {
    /// Its key among the things asked of log reads.
    key: u64,
    /// Where the run began.
    from: OutputCursor,
    /// Where its output stood when it was adopted.
    until: OutputCursor,
    /// The check's pattern.
    matcher: LineMatcher,
    /// The read asked for it, once one was.
    #[builder(default)]
    read: Option<u64>,
}

impl ReadinessScan {
    /// Its key among the things asked of log reads.
    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// Whether the log read `read` was asked for it.
    pub(crate) fn is_on(&self, read: u64) -> bool {
        self.read == Some(read)
    }

    /// What the log read `read` is to scan for; none once a read was asked.
    pub(crate) fn ask_of(&mut self, read: u64) -> Option<LogAsk> {
        if self.read.is_some() {
            return None;
        }
        self.read = Some(read);
        Some(LogAsk::Scan {
            since: self.from,
            until: self.until,
            matcher: self.matcher.clone(),
        })
    }

    /// Whether `found` shows the run never printed its ready line: the whole
    /// run was read and nothing matched. A log that rotated since may
    /// have held the line, so it shows nothing.
    pub(crate) fn rules_out(&self, found: &LogScan) -> bool {
        found.matched().is_none() && found.from() <= self.from
    }
}
