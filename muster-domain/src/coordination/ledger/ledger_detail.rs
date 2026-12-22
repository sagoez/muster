use nutype::nutype;

use super::ledger_detail_error::LedgerDetailError;

/// Most bytes a ledger entry's detail holds, so the entries of a thread
/// fit what an agent keeps of a session's context.
pub const LEDGER_DETAIL_MAX_BYTES: usize = 2_000;

/// What a ledger entry says: trimmed, not blank, and at most
/// [`LEDGER_DETAIL_MAX_BYTES`] long, the bound counted in bytes.
#[nutype(
    sanitize(trim),
    validate(with = fitting_detail, error = LedgerDetailError),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Deref, Display)
)]
pub struct LedgerDetail(String);

/// Whether a trimmed `detail` may be recorded.
///
/// # Errors
/// Returns [`LedgerDetailError::Blank`] for a blank detail and
/// [`LedgerDetailError::TooLong`] for one past the bound.
fn fitting_detail(detail: &str) -> Result<(), LedgerDetailError> {
    if detail.is_empty() {
        Err(LedgerDetailError::Blank)
    } else if detail.len() > LEDGER_DETAIL_MAX_BYTES {
        Err(LedgerDetailError::TooLong)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A detail up to the bound in bytes is kept, trimmed; one byte past
    /// it, or a blank one, is refused.
    #[test]
    fn a_detail_is_bounded_in_bytes_and_never_blank() {
        let wide = "é".repeat(LEDGER_DETAIL_MAX_BYTES / 2);
        assert_eq!(LedgerDetail::try_new(wide.clone()).unwrap().as_ref(), wide);
        assert_eq!(
            LedgerDetail::try_new(format!("{wide}x")),
            Err(LedgerDetailError::TooLong)
        );
        assert_eq!(
            LedgerDetail::try_new(" \n\t"),
            Err(LedgerDetailError::Blank)
        );
        assert_eq!(LedgerDetail::try_new("  hi  ").unwrap().as_ref(), "hi");
    }
}
