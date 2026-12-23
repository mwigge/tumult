//! Loopback addresses for a program that must be told its port.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};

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

/// An address that nobody listens on, for a program that has to be told its
/// port and cannot say which one it got.
///
/// The port was free a moment ago. On `127.0.0.1` any other process can get
/// it from the system before the program binds it, and on a busy machine one
/// does. On Linux the address belongs to this test process alone, so no
/// other process gets a port of it.
///
/// Prefer to bind port 0 in the program and to read the port it got.
///
/// # Panics
///
/// When no port can be bound.
#[must_use]
pub fn unused_addr() -> SocketAddr {
    TcpListener::bind((own_ip(), 0))
        .and_then(|listener| listener.local_addr())
        .expect("bind a loopback port")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unused_address_is_a_loopback_address_that_refuses_a_connection_and_can_be_bound() {
        let addr = unused_addr();

        assert!(addr.ip().is_loopback(), "{addr}");
        assert!(std::net::TcpStream::connect(addr).is_err(), "{addr}");
        assert_eq!(TcpListener::bind(addr).unwrap().local_addr().unwrap(), addr);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_unused_address_is_not_the_one_that_other_processes_take_ports_of() {
        assert_ne!(unused_addr().ip(), Ipv4Addr::LOCALHOST);
    }
}
