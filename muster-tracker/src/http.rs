//! How every tracker is asked: over HTTPS alone, following no redirect, so a
//! token goes nowhere else, bounded in time and in what is read.

use std::time::Duration;

use getset::Getters;
use muster_domain::{coordination::TrackerFailure, value::printable};
use serde::Deserialize;
use serde_json::Value;
use typed_builder::TypedBuilder;
use ureq::{
    Agent, Body, Error as HttpError,
    http::{
        Response,
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER},
    },
};

/// The status of a token that is not accepted.
const UNAUTHORIZED: u16 = 401;
/// The status of one request too many.
const TOO_MANY_REQUESTS: u16 = 429;
/// The status of a tracker that is down for now.
const UNAVAILABLE: u16 = 503;
/// The first status that is not a success.
const NOT_SUCCESS: u16 = 300;
/// Most characters kept of what a tracker says about a failure.
const MESSAGE_MAX_CHARS: usize = 200;
/// Why an answer that is not the JSON asked for is no answer.
pub(crate) const UNREADABLE: &str = "its answer could not be read";
/// What every body is, sent or answered.
const JSON: &str = "application/json";
/// Longest one request may take, its answer read.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Why a request that got no answer failed, when nothing more is known.
const NO_ANSWER: &str = "the request failed";

/// What sends the requests.
pub(crate) struct HttpClient {
    /// The client.
    agent: Agent,
    /// The most bytes read of an answer.
    answer_max: u64,
}

/// What a tracker answered: its status, how long it asked to be left alone
/// and its body.
#[derive(Getters, TypedBuilder)]
#[getset(get = "pub(crate)")]
pub(crate) struct RawAnswer {
    /// The HTTP status.
    status: u16,
    /// What `Retry-After` said, in seconds.
    retry_after: Option<Duration>,
    /// The body.
    body: Vec<u8>,
}

/// What a request may travel over.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    /// HTTPS and nothing else.
    HttpsOnly,
    /// Plain HTTP too, for a stand-in on this machine.
    #[cfg(test)]
    Loopback,
}

impl HttpClient {
    /// A client reading at most `answer_max` bytes of an answer.
    pub(crate) fn new(answer_max: u64) -> Self {
        Self::over(Transport::HttpsOnly, answer_max)
    }

    /// A client that may ask a stand-in on this machine.
    #[cfg(test)]
    pub(crate) fn loopback(answer_max: u64) -> Self {
        Self::over(Transport::Loopback, answer_max)
    }

    /// A client over `transport`.
    fn over(transport: Transport, answer_max: u64) -> Self {
        let agent = Agent::config_builder()
            .https_only(transport == Transport::HttpsOnly)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into();
        Self { agent, answer_max }
    }

    /// What `url` answers a read authorized by `authorization`.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::Unanswered`], quoting nothing of the
    /// request, when it is not answered in full.
    pub(crate) fn get(&self, url: &str, authorization: &str) -> Result<RawAnswer, TrackerFailure> {
        self.read(
            self.agent
                .get(url)
                .header(AUTHORIZATION, authorization)
                .header(ACCEPT, JSON)
                .call(),
        )
    }

    /// What `url` answers `body`, authorized by `authorization`.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::Unanswered`], quoting nothing of the
    /// request, when it is not answered in full: it may have been carried
    /// out.
    pub(crate) fn post(
        &self,
        url: &str,
        authorization: &str,
        body: &Value,
    ) -> Result<RawAnswer, TrackerFailure> {
        self.read(
            self.agent
                .post(url)
                .header(AUTHORIZATION, authorization)
                .header(ACCEPT, JSON)
                .header(CONTENT_TYPE, JSON)
                .send(body.to_string()),
        )
    }

    /// Reads the whole of `answered`.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::Unanswered`] when it failed or is cut short.
    fn read(
        &self,
        answered: Result<Response<Body>, HttpError>,
    ) -> Result<RawAnswer, TrackerFailure> {
        let mut answer = answered.map_err(|error| unanswered(&error))?;
        let body = answer
            .body_mut()
            .with_config()
            .limit(self.answer_max)
            .read_to_vec()
            .map_err(|error| unanswered(&error))?;
        let retry_after = answer
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|seconds| seconds.trim().parse().ok())
            .map(Duration::from_secs);
        Ok(RawAnswer::builder()
            .status(answer.status().as_u16())
            .retry_after(retry_after)
            .body(body)
            .build())
    }
}

impl RawAnswer {
    /// Nothing, unless the token was not accepted or the tracker asks to be
    /// left alone, which every tracker says by the same statuses.
    ///
    /// # Errors
    /// Returns the [`TrackerFailure`] the status means.
    pub(crate) fn admitted(&self) -> Result<(), TrackerFailure> {
        match self.status {
            UNAUTHORIZED => Err(TrackerFailure::TokenRejected),
            TOO_MANY_REQUESTS => Err(self.rate_limited()),
            UNAVAILABLE if self.retry_after.is_some() => Err(self.rate_limited()),
            _ => Ok(()),
        }
    }

    /// Whether the status is a success.
    pub(crate) fn is_success(&self) -> bool {
        self.status < NOT_SUCCESS
    }

    /// The body as the JSON it should be.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::Unanswered`] when it does not read.
    pub(crate) fn json<T: for<'de> Deserialize<'de>>(&self) -> Result<T, TrackerFailure> {
        serde_json::from_slice(&self.body)
            .map_err(|_| TrackerFailure::Unanswered(UNREADABLE.to_string()))
    }

    /// One request too many, and how long to wait.
    pub(crate) fn rate_limited(&self) -> TrackerFailure {
        TrackerFailure::RateLimited {
            retry_after: self.retry_after,
        }
    }

    /// An answer that says nothing but its status, which may come from
    /// anything in between.
    pub(crate) fn unexplained(&self) -> TrackerFailure {
        TrackerFailure::Unanswered(format!("status {}", self.status))
    }
}

/// What a tracker said, made printable and short.
pub(crate) fn said(message: &str) -> String {
    printable(&message.chars().take(MESSAGE_MAX_CHARS).collect::<String>())
}

/// The failure of a request that met `error`, in words that quote nothing of
/// the request.
fn unanswered(error: &HttpError) -> TrackerFailure {
    let why = match error {
        HttpError::Timeout(_) => "it took too long",
        HttpError::HostNotFound => "its address was not found",
        HttpError::ConnectionFailed | HttpError::Io(_) => "the connection failed",
        HttpError::Tls(_) | HttpError::Rustls(_) => "the connection could not be secured",
        HttpError::BodyExceedsLimit(_) => "its answer was too long",
        _ => NO_ANSWER,
    };
    TrackerFailure::Unanswered(why.to_string())
}
