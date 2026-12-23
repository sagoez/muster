//! Jira Cloud, over its REST API:
//! <https://developer.atlassian.com/cloud/jira/platform/rest/v3>.

mod answer;
mod client;
mod document;

pub(crate) use client::Jira;
