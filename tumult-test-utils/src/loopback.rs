//! Loopback addresses for a program that must be told its port.

use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// The loopback address of this test process: one of `127.0.0.0/8` made
/// from its process id. Only Linux has the whole block on its loopback; on
/// another system it is `127.0.0.1`.
fn own_ip() -> Ipv4Addr {
    if !cfg!(target_os = "linux") {
        return Ipv4Addr::LOCALHOST;
    }
    let [_, high, middle, low] = std::process::id().to_be_bytes();
    // From 127.64.0.0 on: far from the addresses a test writes out.
    Ipv4Addr::new(127, 64 | (high & 0x3f), middle, low)
}

/// How long a closed port may still answer.
const CLOSED_WITHIN: Duration = Duration::from_secs(10);

/// Waits until nobody answers on `addr`, whose listener this process closed.
///
/// # Panics
///
/// When something still answers after [`CLOSED_WITHIN`].
fn wait_until_closed(addr: SocketAddr) {
    let start = Instant::now();
    while TcpStream::connect(addr).is_ok() {
        assert!(
            start.elapsed() < CLOSED_WITHIN,
            "{addr} still answers after its listener was closed"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// An address that nobody listens on, for a program that has to be told its
/// port and cannot say which one it got.
///
/// The port was free a moment ago. On `127.0.0.1` any other process can get
/// it from the system before the program binds it, and on a busy machine one
/// does. On Linux the address belongs to this test process alone, so no
/// other process gets a port of it.
///
/// A child that another thread starts has a copy of every open socket until
/// it runs its program. So the port can stay open for a moment after it is
/// closed here, and this waits for that to end.
///
/// Prefer to bind port 0 in the program and to read the port it got.
///
/// # Panics
///
/// When no port can be bound, or when the port stays open.
#[must_use]
pub fn unused_addr() -> SocketAddr {
    let addr = TcpListener::bind((own_ip(), 0))
        .and_then(|listener| listener.local_addr())
        .expect("bind a loopback port");
    wait_until_closed(addr);
    addr
}

/// A port of `127.0.0.1` that refuses each connection, and that the system
/// gives to no other program while this is held.
///
/// It is the port of the client of an open connection. A port that is only
/// bound refuses a connection on Linux, and on macOS says nothing, so that a
/// caller waits until its timeout.
///
/// On Linux nobody else can bind the port. On macOS a program that asks for
/// this very port and sets `SO_REUSEADDR` gets it: its kernel then looks only
/// for sockets that are not connected. One that asks for any free port, as
/// the tests do, never gets this one there either.
pub struct RefusingPort {
    client: TcpStream,
    _server: TcpStream,
}

impl RefusingPort {
    /// Take a port that refuses.
    ///
    /// # Panics
    ///
    /// When no connection can be made on `127.0.0.1`.
    #[must_use]
    #[allow(clippy::new_without_default)] // it takes a port of the system
    pub fn new() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind a loopback port");
        let server = listener.local_addr().expect("the address of the server");
        let client = TcpStream::connect(server).expect("a connection to this process");
        let (server, _) = listener.accept().expect("the connection of this process");
        Self {
            client,
            _server: server,
        }
    }

    /// The address that refuses.
    ///
    /// # Panics
    ///
    /// When the system does not tell the address.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.client.local_addr().expect("the address of the client")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_port_refuses_each_connection_and_is_not_free() {
        let closed = RefusingPort::new();

        for _ in 0..3 {
            let error = TcpStream::connect(closed.addr()).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
        }
        // `bind` sets SO_REUSEADDR, with which macOS gives the port of a
        // connected socket to who asks for it: see `RefusingPort`.
        #[cfg(target_os = "linux")]
        assert!(TcpListener::bind(closed.addr()).is_err());
    }

    #[test]
    fn an_unused_address_is_a_loopback_address_that_refuses_a_connection_and_can_be_bound() {
        let addr = unused_addr();

        assert!(addr.ip().is_loopback(), "{addr}");
        assert!(TcpStream::connect(addr).is_err(), "{addr}");
        assert_eq!(TcpListener::bind(addr).unwrap().local_addr().unwrap(), addr);
    }

    #[test]
    fn a_port_that_a_starting_child_still_holds_is_waited_for() {
        let listener = TcpListener::bind((own_ip(), 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        // The copy stands for the one a child has between fork and exec.
        let copy = listener.try_clone().unwrap();
        drop(listener);
        let child = std::thread::spawn(move || {
            // sleep: the time a starting child holds its copy, the thing under test.
            std::thread::sleep(Duration::from_millis(200));
            drop(copy);
        });

        wait_until_closed(addr);

        assert!(TcpStream::connect(addr).is_err(), "{addr}");
        child.join().unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_unused_address_is_not_the_one_that_other_processes_take_ports_of() {
        assert_ne!(unused_addr().ip(), Ipv4Addr::LOCALHOST);
    }
}
