//! `muster init`: processes found in the files a folder already has, offered
//! to add. Detection only reads files; what is chosen is added in one
//! transaction, registering the folder.

mod init_edit;
mod init_offer;
mod init_view;
#[cfg(test)]
mod testing;

pub use init_edit::*;
pub use init_offer::*;
pub use init_view::*;
