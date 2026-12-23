use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use muster_protocol::ipc;

/// Stops the accept loop and removes the socket when the holder ends.
pub(super) struct SocketGuard {
    pub(super) path: PathBuf,
    pub(super) closing: Arc<AtomicBool>,
}

impl Drop for SocketGuard {
    /// Flags the acceptor, which looks at its flag every
    /// `SOCKET_CHECK_INTERVAL`, and unlinks the socket so no client can reach
    /// a holder that has stopped serving.
    fn drop(&mut self) {
        self.closing.store(true, Ordering::SeqCst);
        ipc::unlink(&self.path);
    }
}
