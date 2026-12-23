//! Who a connection writes as, and which project each call acts on.

pub(crate) mod identity;
pub(crate) mod scope;
pub(crate) mod served_agent;

pub use scope::*;
pub use served_agent::*;
