//! The probe of the directories the service is reached through.

use muster_client::{ClientError, SocketDirCheck};
use muster_domain::value::printable;

use crate::cli::{
    diagnose::{doctor_check::DoctorCheck, probe::Probe},
    failure::error_chain::ErrorChain,
};

/// The socket probe when every directory the service is reached through is
/// private.
const SOCKET_OK: &str = "private to you";
/// Opens the socket probe's warning about a published socket it passes
/// over; why follows.
const PUBLISHED_PASSED_OVER: &str = "the socket a service published is passed over: ";

impl Probe {
    /// Whether the directories this user's service and its holders are reached
    /// through are private: this client's own, or the holder sockets'
    /// folder, fails, since no request or launch goes there, and a published
    /// one that is not private warns, since it is passed over.
    pub fn of_socket(check: &Result<SocketDirCheck, ClientError>) -> Probe {
        let check = match check {
            Ok(check) => check,
            Err(error) => {
                return Self::fail(DoctorCheck::Socket, ErrorChain(error).to_string());
            },
        };
        let refused = check
            .own()
            .as_ref()
            .map(ToString::to_string)
            .or_else(|| check.holders().as_ref().map(ToString::to_string));
        if let Some(refused) = refused {
            return Self::fail(DoctorCheck::Socket, printable(&refused));
        }
        match check.published() {
            Some(published) => Self::warn(
                DoctorCheck::Socket,
                printable(&format!("{PUBLISHED_PASSED_OVER}{published}")),
            ),
            None => Self::ok(DoctorCheck::Socket, SOCKET_OK),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{io, path::PathBuf};

    use muster_os::dir_refusal::DirRefusal;
    use muster_protocol::holder::HolderError;

    use super::*;
    use crate::cli::diagnose::probe_outcome::ProbeOutcome;

    /// A holder sockets' folder another user made.
    const SQUATTED_HOLDER_FOLDER: &str = "/tmp/muster-1000/0123456789abcdef";

    /// The uid of the user who made it.
    const SQUATTER_UID: u32 = 1001;

    /// The socket probe fails on a squatted own socket directory, warns
    /// naming a published one it passes over, and is fine otherwise.
    #[test]
    fn the_socket_probe_names_a_squatted_directory() {
        let squat = |dir: &str| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("the socket directory {dir} is not a directory owned by you"),
            )
        };
        let checked = |published, own| {
            Ok(SocketDirCheck::builder()
                .published(published)
                .own(own)
                .holders(None)
                .build())
        };

        let own = Probe::of_socket(&checked(None, Some(squat("/tmp/muster-1000"))));
        let published = Probe::of_socket(&checked(Some(squat("/old/run/muster")), None));
        let fine = Probe::of_socket(&checked(None, None));

        assert_eq!(own.outcome(), ProbeOutcome::Fail);
        assert!(
            own.detail().contains("/tmp/muster-1000"),
            "{}",
            own.detail()
        );
        assert_eq!(published.outcome(), ProbeOutcome::Warn);
        assert!(
            published.detail().contains("passed over")
                && published.detail().contains("/old/run/muster"),
            "{}",
            published.detail()
        );
        assert_eq!(fine.outcome(), ProbeOutcome::Ok);
    }

    /// The socket probe fails naming a holder sockets' folder that
    /// is not private, since no holder can be launched there.
    #[test]
    fn the_socket_probe_names_a_squatted_holder_folder() {
        let folder = PathBuf::from(SQUATTED_HOLDER_FOLDER);
        let check = SocketDirCheck::builder()
            .published(None)
            .own(None)
            .holders(Some(HolderError::InsecureSocketDir {
                dir: folder,
                owner: Some(SQUATTER_UID),
                refusal: DirRefusal::ForeignInTmp,
            }))
            .build();

        let refused = Probe::of_socket(&Ok(check));

        assert_eq!(refused.outcome(), ProbeOutcome::Fail);
        assert!(
            refused.detail().contains(SQUATTED_HOLDER_FOLDER)
                && refused.detail().contains(&SQUATTER_UID.to_string()),
            "{}",
            refused.detail()
        );
    }
}
