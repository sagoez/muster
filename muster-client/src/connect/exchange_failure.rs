use std::{io, path::PathBuf};

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::failure::client_error::ClientError;

/// One exchange with the service that failed, with the socket it was
/// resolved to, so the failure names that socket without resolving it again.
#[derive(Debug, Getters, TypedBuilder)]
#[getset(get = "pub(super)")]
pub(super) struct ExchangeFailure {
    /// The socket the exchange went to, or would have.
    socket: PathBuf,
    /// Why it failed.
    source: io::Error,
}

impl ExchangeFailure {
    /// The failure, taken apart into its socket and why.
    pub(super) fn into_parts(self) -> (PathBuf, io::Error) {
        (self.socket, self.source)
    }

    /// Whether nothing listens at the socket.
    pub(super) fn is_not_listening(&self) -> bool {
        matches!(
            self.source.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
        )
    }

    /// Whether the service closed the connection without answering, as one
    /// exiting does.
    pub(super) fn is_gone(&self) -> bool {
        matches!(
            self.source.kind(),
            io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::BrokenPipe
        )
    }
}

impl From<ExchangeFailure> for ClientError {
    /// The client's failure, naming the socket the exchange went to.
    fn from(failure: ExchangeFailure) -> Self {
        let (socket, source) = failure.into_parts();
        Self::ServiceIo { socket, source }
    }
}
