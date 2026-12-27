//! A small HTTP server on `127.0.0.1` and a port of the system, for tests
//! of HTTP steps. It answers each request with the reply its route gives,
//! and keeps each request it got, so a test can see what reached it.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The answer to one request.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// How long the server waits before it answers.
    pub delay: Duration,
    /// The length the head gives, when it is not the length of the body:
    /// a longer one makes a body that ends too soon.
    pub length: Option<usize>,
}

impl Reply {
    /// An answer with `status` and the text `body`.
    #[must_use]
    pub fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
            delay: Duration::ZERO,
            length: None,
        }
    }

    /// An answer with `status` and the JSON `body`.
    #[must_use]
    pub fn json(status: u16, body: &str) -> Self {
        Self::text(status, body).with_header("content-type", "application/json")
    }

    /// The same answer with the header `name: value`.
    #[must_use]
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    /// The same answer, with a head that gives `length` as the length of
    /// the body. The server closes the connection after the body it has.
    #[must_use]
    pub fn claiming_length(mut self, length: usize) -> Self {
        self.length = Some(length);
        self
    }

    /// The same answer, sent after `delay`.
    #[must_use]
    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

type Route = dyn Fn(&str) -> Reply + Send + Sync;

/// A running server. It stops when dropped.
pub struct HttpStub {
    address: SocketAddr,
    seen: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
}

impl HttpStub {
    /// Start a server that answers each request with `route`, given the
    /// request line, such as `GET /health HTTP/1.1`.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn start(route: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        Self::start_on_requests(move |request| route(request.lines().next().unwrap_or_default()))
    }

    /// Start a server that answers each request with `route`, given the
    /// whole request: its head and its body.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn start_on_requests(route: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1 on port 0");
        let address = listener.local_addr().expect("the address of the server");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let route: Arc<Route> = Arc::new(route);
        let (seen_by, stopped) = (Arc::clone(&seen), Arc::clone(&stop));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let (route, seen) = (Arc::clone(&route), Arc::clone(&seen_by));
                std::thread::spawn(move || answer(stream, &*route, &seen));
            }
        });
        Self {
            address,
            seen,
            stop,
        }
    }

    /// The URL of `path` on this server.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    /// The port of the server.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// Every request the server got so far, each as its head and body.
    ///
    /// # Panics
    ///
    /// Panics when a thread of the server panicked.
    #[must_use]
    pub fn requests(&self) -> Vec<String> {
        self.seen.lock().expect("the requests").clone()
    }
}

impl Drop for HttpStub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the loop that waits for the next connection.
        drop(TcpStream::connect(self.address));
    }
}

/// Read one request from `stream`, keep it, and answer it.
fn answer(mut stream: TcpStream, route: &Route, seen: &Mutex<Vec<String>>) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    seen.lock().expect("the requests").push(request.clone());
    let reply = route(&request);
    std::thread::sleep(reply.delay);
    let mut head = format!(
        "HTTP/1.1 {} Stub\r\ncontent-length: {}\r\nconnection: close\r\n",
        reply.status,
        reply.length.unwrap_or(reply.body.len())
    );
    for (name, value) in &reply.headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    // The client may have gone, after a timeout: nothing to do then.
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&reply.body);
}

/// The head and the body of one request, or `None` when the connection
/// ends first.
fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        if let Some(end) = find(&bytes, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if bytes.len() >= end + 4 + length {
                return Some(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
