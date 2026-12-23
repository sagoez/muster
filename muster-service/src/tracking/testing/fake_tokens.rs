use std::sync::Mutex;

use muster_domain::{
    coordination::{TokenCommand, TrackerToken},
    port::TokenSource,
};
use muster_os::locked::Locked;

/// Prints given tokens in turn, then none.
pub(in crate::tracking) struct FakeTokens {
    /// What each run prints, first to last.
    tokens: Vec<TrackerToken>,
    /// How often it was run.
    asked: Mutex<usize>,
}

impl FakeTokens {
    /// A command printing `tokens`, one each run.
    pub(in crate::tracking) fn printing(tokens: &[&str]) -> Self {
        Self {
            tokens: tokens
                .iter()
                .map(|token| TrackerToken::try_new(*token).unwrap())
                .collect(),
            asked: Mutex::new(0),
        }
    }

    /// How often it was run.
    pub(in crate::tracking) fn asked(&self) -> usize {
        *self.asked.locked()
    }
}

impl TokenSource for FakeTokens {
    fn token(&self, _command: &TokenCommand) -> Option<TrackerToken> {
        let mut asked = self.asked.locked();
        *asked += 1;
        self.tokens.get(*asked - 1).cloned()
    }
}
