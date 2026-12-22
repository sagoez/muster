use std::path::PathBuf;

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{coordination::HERDR_PANE_ENV, value::WorkspacePaneId};

/// The environment variable herdr sets to the socket of the server a pane
/// belongs to.
pub const HERDR_SOCKET_ENV: &str = "HERDR_SOCKET_PATH";

/// Where a pane is reached: its id, which only names it within its server,
/// and that server's socket, so a pane of another workspace instance that
/// holds the same id is never taken for it.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct PaneAddress {
    /// The pane, as its server names it.
    pane: WorkspacePaneId,
    /// The socket of the server the pane belongs to.
    server: PathBuf,
}

impl PaneAddress {
    /// The pane `pane` at the server socket `server`; none unless the socket
    /// path is absolute, as a relative one would name another server from
    /// the folder it is read in.
    pub fn at(pane: WorkspacePaneId, server: PathBuf) -> Option<Self> {
        server.is_absolute().then_some(Self { pane, server })
    }

    /// The herdr pane `env` names, with its server's socket; none unless
    /// the pane is not blank and the socket path is absolute.
    pub fn from_env(env: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let pane = WorkspacePaneId::try_new(env(HERDR_PANE_ENV)?).ok()?;
        Self::at(pane, PathBuf::from(env(HERDR_SOCKET_ENV)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The environment holding exactly `pairs`.
    fn env_of<'a>(pairs: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_string())
        }
    }

    /// A pane is addressed only with its server, and a blank one not at all.
    #[test]
    fn a_pane_needs_its_server() {
        let pane = (HERDR_PANE_ENV, "w1:p2");
        let server = (HERDR_SOCKET_ENV, "/run/herdr.sock");

        let address = PaneAddress::from_env(env_of(&[pane, server])).unwrap();

        assert_eq!(address.pane().as_ref(), "w1:p2");
        assert_eq!(address.server(), &PathBuf::from("/run/herdr.sock"));
        assert_eq!(PaneAddress::from_env(env_of(&[pane])), None);
        assert_eq!(PaneAddress::from_env(env_of(&[server])), None);
        assert_eq!(
            PaneAddress::from_env(env_of(&[(HERDR_PANE_ENV, " "), server])),
            None
        );
        assert_eq!(
            PaneAddress::from_env(env_of(&[pane, (HERDR_SOCKET_ENV, "")])),
            None
        );
        assert_eq!(
            PaneAddress::from_env(env_of(&[pane, (HERDR_SOCKET_ENV, "herdr.sock")])),
            None
        );
    }
}
