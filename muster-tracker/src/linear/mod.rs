//! Linear, over its GraphQL API: <https://linear.app/developers/graphql>.

mod answer;
mod client;
mod error_type;
#[cfg(test)]
mod fake_linear;
mod markdown;

pub use client::Linear;
