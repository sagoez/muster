use std::sync::Mutex;

use muster_domain::{
    coordination::{TokenCommand, TrackerToken},
    port::TokenSource,
};
use muster_os::locked::Locked;

use super::Meanwhile;

/// Prints given tokens in turn, then none.
pub(in crate::tracking) struct FakeTokens {
    /// What each run prints, first to last.
    tokens: Vec<TrackerToken>,
    /// How often it was run.
    asked: Mutex<usize>,
    /// What happens during the next run.
    on_run: Mutex<Option<Meanwhile>>,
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
            on_run: Mutex::new(None),
        }
    }

    /// Has `happens` happen during the next run.
    pub(in crate::tracking) fn during_run(&self, happens: Meanwhile) {
        *self.on_run.locked() = Some(happens);
    }

    /// How often it was run.
    pub(in crate::tracking) fn asked(&self) -> usize {
        *self.asked.locked()
    }
}

impl TokenSource for FakeTokens {
    fn token(&self, _command: &TokenCommand) -> Option<TrackerToken> {
        if let Some(happens) = self.on_run.locked().take() {
            happens();
        }
        let mut asked = self.asked.locked();
        *asked += 1;
        self.tokens.get(*asked - 1).cloned()
    }
}
