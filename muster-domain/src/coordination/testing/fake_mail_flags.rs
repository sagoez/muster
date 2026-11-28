use std::{
    collections::HashSet,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use super::guarded::lock;
use crate::{coordination::AgentId, port::MailFlags};

/// Mail flags in memory, keeping the rules the files keep.
#[derive(Debug, Default)]
pub struct FakeMailFlags {
    /// The agents whose flag is raised.
    raised: Mutex<HashSet<AgentId>>,
    /// Whether every raise fails, as a flag folder others may enter does.
    refusing: AtomicBool,
}

impl FakeMailFlags {
    /// Makes every later raise fail.
    pub fn refuse_raises(&self) {
        self.refusing.store(true, Ordering::SeqCst);
    }
}

impl MailFlags for FakeMailFlags {
    fn raise(&self, agent: &AgentId) -> bool {
        !self.refusing.load(Ordering::SeqCst) && {
            lock(&self.raised).insert(agent.clone());
            true
        }
    }

    fn lower(&self, agent: &AgentId) -> bool {
        lock(&self.raised).remove(agent)
    }

    fn is_raised(&self, agent: &AgentId) -> bool {
        lock(&self.raised).contains(agent)
    }
}
