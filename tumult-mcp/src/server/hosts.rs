//! The names a client may call the server by over HTTP.

use std::io::{Error, ErrorKind, Result};
use std::net::Ipv6Addr;
use std::sync::Arc;

use axum::http::{header::HOST, uri::Authority, HeaderMap, Uri};

/// The setting that names more hosts the server is called by, separated by
/// commas.
pub(super) const ALLOWED_HOSTS_ENV: &str = "TUMULT_MCP_ALLOWED_HOSTS";

/// The names of the machine itself.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// The names the server answers to. Only the name counts, not the port: a
/// web page that points its own name at the server can pick any port.
#[derive(Clone)]
pub(super) struct AllowedHosts(Arc<[String]>);

impl AllowedHosts {
    /// The loopback names, the address the server binds, the hosts of the
    /// allowed `origins`, and those the operator `named` in the setting.
    ///
    /// # Errors
    ///
    /// Returns an error that names the first entry that is not a host name.
    pub(super) fn new(bind: &str, origins: &[String], named: &str) -> Result<Self> {
        let mut hosts = LOOPBACK.map(str::to_owned).to_vec();
        hosts.push(bare(bind));
        let origins = origins.iter().filter_map(|origin| origin.parse().ok());
        hosts.extend(origins.filter_map(|origin: Uri| origin.host().map(bare)));
        for entry in named.split(',').map(str::trim) {
            if !entry.is_empty() {
                hosts.push(named_host(entry)?);
            }
        }
        Ok(Self(hosts.into()))
    }

    /// The host to refuse, or `None` when the request may go on.
    pub(super) fn refused(&self, uri: &Uri, headers: &HeaderMap) -> Option<String> {
        let asked = asked_host(uri, headers);
        let name = asked.parse().ok().map(|host: Authority| bare(host.host()));
        if name.is_some_and(|name| self.0.contains(&name)) {
            return None;
        }
        Some(asked)
    }
}

/// The host a request asks for, as its client wrote it. HTTP/2 has no `Host`
/// header: there the host is in the URI.
fn asked_host(uri: &Uri, headers: &HeaderMap) -> String {
    if let Some(host) = headers.get(HOST) {
        return String::from_utf8_lossy(host.as_bytes()).into_owned();
    }
    uri.authority().map(ToString::to_string).unwrap_or_default()
}

/// A host in the one form names are compared in: lower case, and an IPv6
/// address without its brackets.
fn bare(host: &str) -> String {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

/// The host of one entry of the setting, which may have a port.
fn named_host(entry: &str) -> Result<String> {
    if entry.parse::<Ipv6Addr>().is_ok() {
        return Ok(bare(entry));
    }
    let host = entry.parse().ok().map(|host: Authority| bare(host.host()));
    host.filter(|host| !host.is_empty() && !entry.contains(['*', '@']))
        .ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "{ALLOWED_HOSTS_ENV}: {entry:?} is not a host name, \
                     such as mcp.example.org (there is no wildcard)"
                ),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::{AllowedHosts, ALLOWED_HOSTS_ENV};
    use axum::http::{header::HOST, HeaderMap, HeaderValue, Uri};

    /// What the server bound to `bind` says to the host `host`.
    fn refused(bind: &str, named: &str, host: &str) -> Option<String> {
        let hosts = AllowedHosts::new(bind, &[], named).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_str(host).unwrap());
        hosts.refused(&Uri::from_static("/mcp"), &headers)
    }

    #[test]
    fn the_address_the_server_binds_is_a_name_of_the_server() {
        for (bind, host) in [
            ("tumult.example.test", "Tumult.example.test:3100"),
            ("192.0.2.7", "192.0.2.7:3100"),
            ("fd00::5", "[fd00::5]:3100"),
            ("[fd00::5]", "[fd00::5]:3100"),
        ] {
            assert_eq!(refused(bind, "", host), None, "{bind}");
            assert_eq!(refused("0.0.0.0", "", host), Some(host.into()), "{bind}");
        }
    }

    #[test]
    fn an_ipv6_address_is_named_with_or_without_brackets() {
        for named in ["fd00::5", "[fd00::5]", "[fd00::5]:8443"] {
            assert_eq!(refused("127.0.0.1", named, "[fd00::5]:3100"), None);
        }
    }

    #[test]
    fn a_request_without_a_valid_host_is_refused() {
        for host in ["", "a b", "http://localhost"] {
            assert_eq!(refused("127.0.0.1", "", host), Some(host.into()));
        }
        let hosts = AllowedHosts::new("127.0.0.1", &[], "").unwrap();
        let none = HeaderMap::new();
        let refused = hosts.refused(&Uri::from_static("/mcp"), &none);
        assert_eq!(refused, Some(String::new()));
    }

    #[test]
    fn a_request_without_the_header_is_judged_by_the_host_of_its_uri() {
        let hosts = AllowedHosts::new("127.0.0.1", &[], "").unwrap();
        let refused = |uri| hosts.refused(&Uri::from_static(uri), &HeaderMap::new());
        assert_eq!(refused("http://localhost:3100/mcp"), None);
        assert_eq!(
            refused("http://other.example.test/mcp"),
            Some("other.example.test".into())
        );
    }

    #[test]
    fn an_entry_that_is_not_a_host_name_is_an_error_that_names_it() {
        for entry in [
            "https://mcp.example.test",
            "*.example.test",
            "*",
            "me@mcp.example.test",
            "a b",
            ":3100",
        ] {
            let named = format!("tumult-mcp,{entry}");
            let Err(error) = AllowedHosts::new("127.0.0.1", &[], &named) else {
                panic!("{entry:?} was taken");
            };
            let said = error.to_string();
            assert!(said.contains(ALLOWED_HOSTS_ENV), "{said}");
            assert!(said.contains(&format!("{entry:?}")), "{said}");
        }
    }
}
