use std::time::{Instant, SystemTime};

use crossbeam_channel::Sender;
use muster_domain::{
    coordination::{Message, Scratchpad},
    value::ProjectRoot,
};

use super::subscription::Subscription;
use crate::floor::{
    EventsReading, LedgerReading, LocatedLog, LogReading, LogWatch, ProjectsReading, StatusReading,
};

/// What reaches the hub, the one owner of the floor: a reading from a
/// poller, or an ask from a connection with where to send the answer.
pub enum HubEvent {
    /// What reading the projects found.
    Projects(ProjectsReading),
    /// What asking the service for status found.
    Status {
        /// The answer.
        reading: StatusReading,
        /// When it was asked for.
        now: Instant,
        /// When it was asked for, by the clock.
        wall: SystemTime,
    },
    /// A page of the service's events, read after a cursor, or a gap
    /// standing for events lost while it could not be read.
    Events(EventsReading),
    /// The newest messages agents sent each other, newest first.
    Mail(Vec<Message>),
    /// One project's notes.
    Notes {
        /// The project's folder.
        root: ProjectRoot,
        /// Its notes, with their bodies.
        notes: Vec<Scratchpad>,
    },
    /// One project's ledger.
    Ledger(LedgerReading),
    /// The watched logs' stats.
    Logs {
        /// When they were statted.
        now: Instant,
        /// Each watched log's stat.
        readings: Vec<LogReading>,
    },
    /// A page asks to stream; answered with its stream, or none when too
    /// many are open.
    Subscribe(Sender<Option<Subscription>>),
    /// A connection asks where a process's log is, by the names its request
    /// wrote; none unless the process is on the floor.
    LocateLog {
        /// The project's name, as written.
        project: String,
        /// The process's name, as written.
        name: String,
        /// Where the answer goes.
        reply: Sender<Option<LocatedLog>>,
    },
    /// The logs poller asks which logs to stat.
    LogWatches(Sender<Vec<LogWatch>>),
    /// The view is ending.
    Stop,
}
