use std::path::PathBuf;

use muster_domain::{
    coordination::{AgentId, MailArrival},
    terminal_workspace::PaneAddress,
    value::WorkspacePaneId,
};
use serde::{Deserialize, Serialize};

use crate::wire::WireForm;

/// Why a pane whose server socket is not an absolute path is refused.
const RELATIVE_SERVER: &str = "the server socket is not an absolute path";

/// What a [`MailArrival`] travels as: the agent and the pane its session
/// runs in, if any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailArrivalWire {
    /// The agent the mail is for, as its id reads.
    recipient: String,
    /// The pane its session runs in, with the socket of its server.
    pane: Option<PaneWire>,
}

/// A pane and the socket of the server it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneWire {
    /// The pane, as its server names it.
    id: String,
    /// The socket of its server.
    server: PathBuf,
}

impl WireForm for MailArrival {
    type Wire = MailArrivalWire;

    /// The arrival as its recipient's id and pane.
    fn to_wire(&self) -> MailArrivalWire {
        MailArrivalWire {
            recipient: self.recipient().to_string(),
            pane: self.address().as_ref().map(|address| PaneWire {
                id: address.pane().to_string(),
                server: address.server().clone(),
            }),
        }
    }

    /// The arrival a DTO carries.
    ///
    /// # Errors
    /// Returns why the recipient is no agent id exactly as written, or the
    /// pane is blank.
    fn from_wire(wire: MailArrivalWire) -> Result<Self, String> {
        let recipient = AgentId::exactly(&wire.recipient)
            .ok_or_else(|| format!("not an agent id: {}", wire.recipient))?;
        let address = wire
            .pane
            .map(|pane| {
                let id = WorkspacePaneId::try_new(pane.id).map_err(|error| error.to_string())?;
                PaneAddress::at(id, pane.server).ok_or_else(|| RELATIVE_SERVER.to_string())
            })
            .transpose()?;
        Ok(Self::builder()
            .recipient(recipient)
            .address(address)
            .build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An arrival with and without a pane round-trips, and a recipient no
    /// agent has is refused.
    #[test]
    fn an_arrival_round_trips_and_a_bad_recipient_is_refused() {
        let pane = PaneAddress::builder()
            .pane(WorkspacePaneId::try_new("w1:p2").unwrap())
            .server(PathBuf::from("/run/herdr.sock"))
            .build();
        for address in [Some(pane), None] {
            let arrival = MailArrival::builder()
                .recipient(AgentId::exactly("reviewer").unwrap())
                .address(address)
                .build();
            assert_eq!(MailArrival::from_wire(arrival.to_wire()).unwrap(), arrival);
        }

        let bad = MailArrivalWire {
            recipient: "Not An Agent".to_string(),
            pane: None,
        };
        assert!(MailArrival::from_wire(bad).is_err());
        for server in ["rel/herdr.sock", ""] {
            let relative = MailArrivalWire {
                recipient: "reviewer".to_string(),
                pane: Some(PaneWire {
                    id: "w1:p2".to_string(),
                    server: PathBuf::from(server),
                }),
            };
            assert!(MailArrival::from_wire(relative).is_err(), "{server}");
        }
    }
}
