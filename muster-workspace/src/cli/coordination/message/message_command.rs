use std::path::PathBuf;

use clap::Subcommand;
use muster_client::PageSize;
use muster_domain::{
    coordination::{ImageFormat, MAIL_IMAGE_MAX_MIB, MESSAGE_RETENTION},
    value::{ONE_DAY, whole},
};

use super::message_words::MessageWords;

/// Message actions under `muster message`. Absent, the messages kept are
/// listed.
#[derive(Subcommand)]
pub enum MessageCommand {
    /// Send an agent a message, which its hooks show it.
    ///
    /// It arrives on the agent's next tool call, prompt or stop, credited
    /// to the muster CLI, which anyone on this machine can run.
    Send {
        /// The agent's name, as `muster message agents` lists it.
        to: String,
        /// What to tell it.
        body: String,
        /// An image to go with it, which muster copies.
        #[arg(long, value_name = "FILE", help = Self::image_help())]
        image: Option<PathBuf>,
    },
    /// Send every agent seen lately in the project a message.
    ///
    /// Each gets a copy, marked as a broadcast to answer only when it
    /// concerns that agent. Unlike the rest of `muster message` it takes
    /// --project, whose agents it is for.
    Broadcast {
        /// What to tell them.
        body: String,
        /// An image to go with it, which muster copies.
        #[arg(long, value_name = "FILE", help = Self::image_help())]
        image: Option<PathBuf>,
    },
    /// List the agents seen lately, the most recently seen first.
    Agents {
        /// Agents listed.
        #[arg(long, default_value_t)]
        limit: PageSize,
    },
}

impl MessageCommand {
    /// The long help of `muster message`: its summary, then how far messages
    /// reach and how long they are kept, from [`MESSAGE_RETENTION`].
    pub fn long_help() -> String {
        format!(
            "List the messages agents sent each other, or send one.\n\n{} {} {}",
            MessageWords::Reach,
            whole(MESSAGE_RETENTION, ONE_DAY),
            MessageWords::Days
        )
    }

    /// The help of `--image`: what an image may be.
    fn image_help() -> String {
        format!(
            "An image to go with it: a {} file of at most {MAIL_IMAGE_MAX_MIB} MiB, copied",
            ImageFormat::names()
        )
    }
}
