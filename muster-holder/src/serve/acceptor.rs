use std::{
    fs::{self, Permissions},
    io,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crossbeam_channel::Sender;
use muster_protocol::{
    holder::{
        ClientMessage, HolderError, SOCKET_CHECK_INTERVAL, ensure_private_dir,
        ensure_socket_folder, folder_of,
    },
    ipc,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::{clients::client_id::ClientId, serve::holder_event::HolderEvent};

/// Mode of the socket: owner read and write only.
const PRIVATE_SOCKET_MODE: u32 = 0o600;

/// Accepts the holder's clients on a thread of its own, and binds the socket
/// again when something deletes it, as a tmp cleaner may, so the holder is
/// never out of reach for long. Connections already open are not touched.
pub(super) struct Acceptor {
    /// Where the socket lives.
    path: PathBuf,
    /// The bound socket.
    listener: UnixListener,
    /// Set once the holder ends, before its socket is removed.
    closing: Arc<AtomicBool>,
    /// The holder loop's inbox.
    events: Sender<HolderEvent>,
}

impl Acceptor {
    /// Binds the socket at `path`, for clients handed to `events`.
    ///
    /// # Errors
    /// As [`bind_private`].
    pub(super) fn bind(path: &Path, events: Sender<HolderEvent>) -> Result<Self, HolderError> {
        Ok(Self {
            path: path.to_path_buf(),
            listener: bind_private(path)?,
            closing: Arc::default(),
            events,
        })
    }

    /// The flag that ends the accepting once set.
    pub(super) fn closing(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.closing)
    }

    /// Starts accepting, on a thread that ends with the holder.
    pub(super) fn start(self) {
        thread::spawn(move || self.accept());
    }

    /// Accepts connections until the holder closes, giving each a reader
    /// thread that forwards its messages to the holder loop, and looks after
    /// the socket whenever none has come for [`SOCKET_CHECK_INTERVAL`].
    fn accept(mut self) {
        let mut next = 0;
        loop {
            let is_waiting = self.is_client_waiting();
            if self.is_closing() {
                return;
            }
            if !is_waiting {
                self.keep_bound();
                continue;
            }
            let Ok((stream, _)) = self.listener.accept() else {
                continue;
            };
            let Ok(reader) = stream.try_clone() else {
                continue;
            };
            let client = ClientId::new(next);
            next += 1;
            if self
                .events
                .send(HolderEvent::Connected { client, stream })
                .is_err()
            {
                return;
            }
            spawn_reader(client, reader, self.events.clone());
        }
    }

    /// Whether the holder is ending.
    fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// Waits up to [`SOCKET_CHECK_INTERVAL`] for a client to connect.
    fn is_client_waiting(&self) -> bool {
        let mut ready = [PollFd::new(&self.listener, PollFlags::IN)];
        let timeout = Timespec::try_from(SOCKET_CHECK_INTERVAL).ok();
        poll(&mut ready, timeout.as_ref()).is_ok_and(|count| count > 0)
    }

    /// Binds the socket again when nothing is at its path. One that cannot be
    /// bound is tried again at the next look, since a detached holder has
    /// nowhere to report it. The holder may end meanwhile and find no socket
    /// to remove, so one bound as it ends is removed here.
    fn keep_bound(&mut self) {
        if !is_absent(&self.path) || self.is_closing() {
            return;
        }
        if let Ok(listener) = bind_again(&self.path) {
            self.listener = listener;
            if self.is_closing() {
                ipc::unlink(&self.path);
            }
        }
    }
}

/// Whether nothing at all is at `path`.
fn is_absent(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// Binds the holder's socket at `path` anew, making its folder and the one
/// holding it again when they went too: that one sits in `/tmp`, where another
/// user may have taken its name.
///
/// # Errors
/// As [`bind_private`], for either folder.
fn bind_again(path: &Path) -> Result<UnixListener, HolderError> {
    if let Some(folder) = folder_of(path) {
        ensure_socket_folder(folder)?;
    }
    bind_private(path)
}

/// Binds the holder socket so only its owner can reach it: the directory is
/// created owner-only and refused when other users can enter it, and the
/// socket itself is owner read and write only.
///
/// # Errors
/// Returns [`HolderError::InsecureSocketDir`] when the directory is shared,
/// [`HolderError::SocketWithoutFolder`] when the path names none, or the I/O
/// error from creating or binding it.
fn bind_private(path: &Path) -> Result<UnixListener, HolderError> {
    let parent =
        folder_of(path).ok_or_else(|| HolderError::SocketWithoutFolder(path.to_path_buf()))?;
    ensure_private_dir(parent)?;
    let listener = ipc::bind(path)?;
    if let Err(error) = fs::set_permissions(path, Permissions::from_mode(PRIVATE_SOCKET_MODE)) {
        ipc::unlink(path);
        return Err(error.into());
    }
    Ok(listener)
}

/// Forwards one client's messages to the holder loop until the connection
/// closes or sends something unreadable, then reports the disconnect.
fn spawn_reader(client: ClientId, mut stream: UnixStream, events: Sender<HolderEvent>) {
    thread::spawn(move || {
        while let Ok(message) = ClientMessage::read_from(&mut stream) {
            if events
                .send(HolderEvent::Message { client, message })
                .is_err()
            {
                return;
            }
        }
        let _ = events.send(HolderEvent::Disconnected { client });
    });
}
