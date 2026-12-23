use std::{
    error::Error,
    fmt::{self, Display, Formatter},
};

/// Between the messages of an error and its sources.
pub(crate) const CHAIN_SEPARATOR: &str = ": ";

/// An error with each of its sources it does not already show, joined.
#[derive(Clone, Copy, Debug)]
pub struct ErrorChain<'a>(pub &'a dyn Error);

impl Display for ErrorChain<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let mut report = self.0.to_string();
        let mut source = self.0.source();
        while let Some(cause) = source {
            let text = cause.to_string();
            if !report.contains(&text) {
                report.push_str(CHAIN_SEPARATOR);
                report.push_str(&text);
            }
            source = cause.source();
        }
        f.write_str(&report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::failure::{embedding::Embedding, wrapped::Wrapped};

    /// A source the message already shows is not repeated.
    #[test]
    fn the_error_chain_skips_sources_already_shown() {
        assert_eq!(
            ErrorChain(&Embedding::new(Wrapped)).to_string(),
            "could not open: locked"
        );
    }
}
