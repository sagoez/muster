use std::{convert::Infallible, io, path::PathBuf, thread, time::Duration};

use muster_client::ClientError;
use muster_domain::value::{OutputCursor, ProcessName};
use typed_builder::TypedBuilder;

use super::{
    followed_output::FollowedOutput, log_follower::LogFollower, unrendered_lines::UnrenderedLines,
};
use crate::cli::failure::error::CliError;

/// Pause between reads of a followed log.
const FOLLOW_POLL: Duration = Duration::from_millis(200);

/// The output a process's log held when a command began to follow it.
#[derive(Clone, Debug, TypedBuilder)]
pub struct KeptLog {
    /// The process.
    name: ProcessName,
    /// Its live log file.
    path: PathBuf,
    /// Where the kept output starts.
    start: OutputCursor,
    /// The kept output, the older generation first.
    bytes: Vec<u8>,
}

impl KeptLog {
    /// Writes it into `out`, then follows the live log from where it ends
    /// until the command is interrupted. The first time rendering drops a
    /// line, a warning goes to stderr, once.
    ///
    /// # Errors
    /// Returns a [`CliError`] when the log cannot be read or written out.
    pub fn follow(&self, out: &mut dyn FollowedOutput) -> Result<Infallible, CliError> {
        out.write_all(&self.bytes).map_err(CliError::Output)?;
        let mut follower = LogFollower::new(
            self.path.clone(),
            self.start.advanced(self.bytes.len() as u64),
        );
        let mut warned = false;
        loop {
            if !warned {
                warned = UnrenderedLines::builder()
                    .process(&self.name)
                    .count(out.take_faults())
                    .build()
                    .warn();
            }
            follower.pump(out).map_err(|source| match source.kind() {
                io::ErrorKind::BrokenPipe => CliError::Output(source),
                _ => ClientError::log(&self.path, source).into(),
            })?;
            out.flush().map_err(CliError::Output)?;
            thread::sleep(FOLLOW_POLL);
        }
    }
}
