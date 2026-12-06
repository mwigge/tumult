//! The address rule at connect time. The delivery client's resolver looks
//! up each name once, checks every address it gets, and gives the client
//! only addresses that passed. The client connects to one of them: there
//! is no second lookup between the check and the connection.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;

use super::policy::{is_local, LOCAL_REFUSED};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Looks up the addresses of a host name. The daemon asks the system
/// resolver. A test passes a fixed table, so it asks no name server.
pub trait HostLookup: Send + Sync {
    /// The addresses `host` points at.
    ///
    /// # Errors
    /// The lookup failed, for example for an unknown name.
    fn lookup(&self, host: &str) -> std::io::Result<Vec<IpAddr>>;
}

/// The system resolver, the one reqwest uses when it is not told otherwise.
pub(super) struct SystemLookup;

impl HostLookup for SystemLookup {
    fn lookup(&self, host: &str) -> std::io::Result<Vec<IpAddr>> {
        Ok((host, 0).to_socket_addrs()?.map(|addr| addr.ip()).collect())
    }
}

/// A delivery stopped by the address rule. Its text is the reason the
/// dispatcher records.
#[derive(Debug)]
struct AddressRefused(String);

impl std::fmt::Display for AddressRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AddressRefused {}

/// The addresses of `host`, each one checked against the address rule
/// unless `allow_local` is set. One refused address refuses the name, so
/// the client cannot try it whatever order it tries the addresses in.
fn checked_addresses(
    host: &str,
    lookup: &dyn HostLookup,
    allow_local: bool,
) -> Result<Vec<SocketAddr>, BoxError> {
    let ips = lookup.lookup(host)?;
    if let Some(ip) = ips.iter().find(|ip| !allow_local && is_local(**ip)) {
        return Err(Box::new(AddressRefused(format!(
            "host name {host} points at {ip}: {LOCAL_REFUSED}"
        ))));
    }
    Ok(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)).collect())
}

/// The resolver of the delivery client (see the module docs).
pub(super) struct GuardedResolver {
    pub(super) lookup: Arc<dyn HostLookup>,
    pub(super) allow_local: bool,
}

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let lookup = Arc::clone(&self.lookup);
        let allow_local = self.allow_local;
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = tokio::task::spawn_blocking(move || {
                checked_addresses(&host, lookup.as_ref(), allow_local)
            })
            .await??;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// The reason of the address rule, when the rule is what stopped `err`.
pub(super) fn refusal_reason(err: &(dyn std::error::Error + 'static)) -> Option<String> {
    std::iter::successors(Some(err), |e| e.source())
        .find_map(|e| e.downcast_ref::<AddressRefused>())
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers every name with the same addresses, or with an error when
    /// it holds none.
    struct Fixed(Vec<IpAddr>);

    impl HostLookup for Fixed {
        fn lookup(&self, host: &str) -> std::io::Result<Vec<IpAddr>> {
            if self.0.is_empty() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("unknown name {host}"),
                ));
            }
            Ok(self.0.clone())
        }
    }

    fn fixed(addresses: &[&str]) -> Fixed {
        Fixed(addresses.iter().map(|a| a.parse().unwrap()).collect())
    }

    #[test]
    fn a_name_passes_when_every_address_is_allowed() {
        let lookup = fixed(&["203.0.113.7", "2001:db8::7"]);
        let addrs = checked_addresses("hooks.example.test", &lookup, false).unwrap();
        let expected: Vec<SocketAddr> = vec![
            "203.0.113.7:0".parse().unwrap(),
            "[2001:db8::7]:0".parse().unwrap(),
        ];
        assert_eq!(addrs, expected);
    }

    #[test]
    fn one_refused_address_refuses_the_name() {
        for local in [
            "127.0.0.1",
            "0.0.0.0",
            "10.0.0.4",
            "172.16.0.1",
            "192.168.1.10",
            "169.254.169.254",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.4",
        ] {
            let lookup = fixed(&["203.0.113.7", local]);
            let err = checked_addresses("hooks.example.test", &lookup, false).unwrap_err();
            let reason = err.to_string();
            assert!(
                err.downcast_ref::<AddressRefused>().is_some(),
                "{local}: {reason}"
            );
            assert_eq!(
                reason,
                format!("host name hooks.example.test points at {local}: {LOCAL_REFUSED}")
            );
        }
    }

    #[test]
    fn the_local_setting_lets_every_address_through() {
        let lookup = fixed(&["127.0.0.1", "fd00::1"]);
        let addrs = checked_addresses("hooks.example.test", &lookup, true).unwrap();
        let expected: Vec<SocketAddr> = vec![
            "127.0.0.1:0".parse().unwrap(),
            "[fd00::1]:0".parse().unwrap(),
        ];
        assert_eq!(addrs, expected);
    }

    #[test]
    fn a_failed_lookup_is_an_error_but_not_a_refusal() {
        let err = checked_addresses("hooks.example.test", &Fixed(Vec::new()), false).unwrap_err();
        assert!(err.downcast_ref::<AddressRefused>().is_none());
        assert_eq!(err.to_string(), "unknown name hooks.example.test");
    }

    #[test]
    fn the_system_lookup_reads_an_address_without_a_name_server() {
        let ips = SystemLookup.lookup("127.0.0.1").unwrap();
        assert_eq!(ips, vec![IpAddr::from([127, 0, 0, 1])]);
    }
}
