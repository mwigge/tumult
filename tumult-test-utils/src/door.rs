//! A TCP port on loopback that counts the connections made to it and
//! closes each at once. A test points an SSH step at it to see whether a
//! step got as far as a connection.

use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// A loopback port that counts the connections made to it.
pub struct Door {
    port: u16,
    knocks: Arc<AtomicUsize>,
}

impl Door {
    /// Open a door on a free loopback port.
    ///
    /// # Panics
    ///
    /// Panics when no loopback port can be bound.
    #[must_use]
    pub fn open() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let port = listener.local_addr().expect("the bound address").port();
        let knocks = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&knocks);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                counted.fetch_add(1, Ordering::SeqCst);
                drop(stream);
            }
        });
        Self { port, knocks }
    }

    /// The port of the door.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// How many connections were made to the door so far.
    #[must_use]
    pub fn knocks(&self) -> usize {
        self.knocks.load(Ordering::SeqCst)
    }
}
