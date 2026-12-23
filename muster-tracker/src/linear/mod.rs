//! Linear, over its GraphQL API: <https://linear.app/developers/graphql>.

mod answer;
mod client;
mod error_type;
mod markdown;

pub(crate) use client::Linear;
