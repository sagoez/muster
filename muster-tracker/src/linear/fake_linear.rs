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

/// A stand-in for Linear on this machine, giving its one request a fixed
/// answer.
pub(super) struct FakeLinear {
    /// The port it listens on.
    port: u16,
    /// The request, once it came.
    requests: Receiver<FakeRequest>,
}

/// A request the stand-in got.
pub(super) struct FakeRequest {
    /// Its request line and headers.
    head: String,
    /// Its body.
    body: Value,
}

impl FakeRequest {
    /// Its request line and headers.
    pub(super) fn head(&self) -> &str {
        &self.head
    }

    /// Its body.
    pub(super) fn body(&self) -> &Value {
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
            body: serde_json::from_slice(&body).unwrap(),
        }
    }
}

impl FakeLinear {
    /// A stand-in that answers `status` and `body`.
    pub(super) fn answering(status: u16, body: &str) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sent, requests) = channel();
        let answer = format!(
            "HTTP/1.1 {status} Answer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = sent.send(FakeRequest::read(&stream));
            let _ = stream.write_all(answer.as_bytes());
        });
        Self { port, requests }
    }

    /// Where it answers.
    pub(super) fn endpoint(&self) -> String {
        format!("http://{}:{}/graphql", Ipv4Addr::LOCALHOST, self.port)
    }

    /// The request it got.
    pub(super) fn request(&self) -> FakeRequest {
        self.requests.recv_timeout(REQUEST_WAIT).unwrap()
    }

    /// Whether it got a request by now.
    pub(super) fn was_asked(&self) -> bool {
        self.requests.try_recv().is_ok()
    }
}
