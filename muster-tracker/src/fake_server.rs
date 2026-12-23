use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::mpsc::{Receiver, channel},
    thread,
    time::Duration,
};

use serde_json::Value;

/// Longest a test waits for the request it made.
const REQUEST_WAIT: Duration = Duration::from_secs(5);
/// The header that says how long a request's body is.
const CONTENT_LENGTH: &str = "content-length:";

/// A stand-in for a tracker on this machine, giving each request in turn a
/// fixed answer.
pub(crate) struct FakeServer {
    /// The port it listens on.
    port: u16,
    /// The requests, as they come.
    requests: Receiver<FakeRequest>,
}

/// What the stand-in answers one request.
#[derive(Clone)]
pub(crate) struct FakeAnswer {
    /// The status.
    status: u16,
    /// The body.
    body: String,
}

impl FakeAnswer {
    /// An answer of `status` and `body`.
    pub(crate) fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into(),
        }
    }
}

/// A request the stand-in got.
pub(crate) struct FakeRequest {
    /// Its request line and headers.
    head: String,
    /// Its body, null when it has none.
    body: Value,
}

impl FakeRequest {
    /// Its request line and headers.
    pub(crate) fn head(&self) -> &str {
        &self.head
    }

    /// Its body.
    pub(crate) fn body(&self) -> &Value {
        &self.body
    }

    /// Reads a request off `stream`.
    fn read(stream: &TcpStream) -> Self {
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert!(
                reader.read_line(&mut head).unwrap() > 0,
                "cut short: {head}"
            );
        }
        let length = head
            .to_lowercase()
            .lines()
            .find_map(|line| line.strip_prefix(CONTENT_LENGTH)?.trim().parse().ok())
            .unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        Self {
            head,
            body: serde_json::from_slice(&body).unwrap_or_default(),
        }
    }
}

impl FakeServer {
    /// A stand-in that answers its one request `status` and `body`.
    pub(crate) fn answering(status: u16, body: &str) -> Self {
        Self::answering_each(&[FakeAnswer::new(status, body)])
    }

    /// A stand-in that gives each request in turn one of `answers`.
    pub(crate) fn answering_each(answers: &[FakeAnswer]) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sent, requests) = channel();
        let answers: Vec<String> = answers
            .iter()
            .map(|FakeAnswer { status, body }| {
                format!(
                    "HTTP/1.1 {status} Answer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            })
            .collect();
        thread::spawn(move || {
            for answer in answers {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let _ = sent.send(FakeRequest::read(&stream));
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        Self { port, requests }
    }

    /// Where it answers.
    pub(crate) fn endpoint(&self) -> String {
        format!("http://{}:{}", Ipv4Addr::LOCALHOST, self.port)
    }

    /// The request it got.
    pub(crate) fn request(&self) -> FakeRequest {
        self.requests.recv_timeout(REQUEST_WAIT).unwrap()
    }

    /// Whether it got a request by now.
    pub(crate) fn was_asked(&self) -> bool {
        self.requests.try_recv().is_ok()
    }
}
