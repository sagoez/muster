use thiserror::Error;

use super::ledger_detail::LEDGER_DETAIL_MAX_BYTES;

/// Why a ledger entry's detail is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LedgerDetailError {
    /// Nothing but whitespace.
    #[error("a ledger entry needs something to say")]
    Blank,
    /// Past [`LEDGER_DETAIL_MAX_BYTES`].
    #[error("a ledger entry holds at most {LEDGER_DETAIL_MAX_BYTES} bytes")]
    TooLong,
}
