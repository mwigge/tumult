//! Where an HTTP step of `tumult-http` may go.
//!
//! A request that carries no value from a secret or from a configuration
//! value of type env may go to any host, but never to a link-local or
//! cloud metadata address. On a service (the daemon or MCP) it may not go
//! to a loopback or an unspecified address either: there the caller does
//! not own the host. A request that carries such a value goes only to a
//! host in `http_hosts` of the tool policy. A host in `http_hosts` may be
//! reached at any address.
//!
//! The judge reads the URL as written in the filled plan. The tool judges
//! again each address that a name resolves to, and connects only to an
//! address it judged.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};

use url::{Host, Url};

/// The native plugin that makes HTTP requests.
pub const HTTP_PLUGIN: &str = "tumult-http";

/// The argument that the fill of a run sets to `true` on an HTTP step
/// whose arguments take a value from a secret or from a configuration
/// value of type env. Only Tumult sets it: the fill removes a value that an
/// experiment writes.
pub const CARRIES_SERVER_VALUE: &str = "carries_server_value";

/// The one cloud metadata address that is not link-local: the IPv6
/// address of the AWS instance metadata service.
const AWS_METADATA_V6: Ipv6Addr = Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254);

/// Who runs the step, which decides whether it may reach this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    /// The CLI: its user owns the host, so a step may reach loopback.
    Cli,
    /// The daemon or MCP: the caller does not own the host.
    Service,
}

/// Why an HTTP step may not make its request. The words name no value of
/// the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpRule {
    /// The `url` is missing, does not parse, is not `http` or `https`, or
    /// holds a user or a password.
    UrlNotValid,
    /// A link-local or cloud metadata address, with its host not in
    /// `http_hosts`.
    MetadataAddress,
    /// A loopback or unspecified address on a service, with its host not
    /// in `http_hosts`.
    LocalAddress,
    /// A request that carries a server value, to a host not in
    /// `http_hosts`.
    HostNotListed,
    /// A redirect of a request that carries a server value, to another
    /// host.
    RedirectCarries,
}

impl std::fmt::Display for HttpRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UrlNotValid => {
                "an HTTP step needs a url with http or https, a host, and no user or password"
            }
            Self::MetadataAddress => {
                "an HTTP step may not reach a link-local or cloud metadata address unless its \
                 host is in http_hosts of the tool policy"
            }
            Self::LocalAddress => {
                "an HTTP step on a server may not reach a loopback or unspecified address unless \
                 its host is in http_hosts of the tool policy"
            }
            Self::HostNotListed => {
                "an HTTP step that carries a secret or a configuration value of type env goes \
                 only to a host in http_hosts of the tool policy"
            }
            Self::RedirectCarries => {
                "an HTTP step that carries a secret or a configuration value of type env does \
                 not follow a redirect to another host"
            }
        })
    }
}

/// One entry of `http_hosts`: a host, or `*.` and a suffix, with a port or
/// none. Without a port it holds every port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPattern {
    host: Host<String>,
    /// Whether the entry is `*.` and a suffix: it holds each name that
    /// ends in `.` and the suffix, not the suffix itself.
    wildcard: bool,
    port: Option<u16>,
}

impl HostPattern {
    /// Parse one entry of `http_hosts`: `name`, `name:port`, `*.suffix`,
    /// `*.suffix:port`, an IPv4 address, or an IPv6 address in brackets,
    /// each with a port or none.
    ///
    /// # Errors
    ///
    /// Returns the reason when the entry is not one of these.
    pub fn parse(entry: &str) -> Result<Self, String> {
        let invalid =
            || format!("the http_hosts entry `{entry}` is not a host with an optional port");
        let (host, port) = split_port(entry).ok_or_else(invalid)?;
        let (wildcard, host) = match host.strip_prefix("*.") {
            Some(suffix) => (true, suffix),
            None => (false, host),
        };
        let host = Host::parse(host).map_err(|_| invalid())?;
        if wildcard && !matches!(host, Host::Domain(_)) {
            return Err(invalid());
        }
        Ok(Self {
            host: canonical_host(host),
            wildcard,
            port,
        })
    }

    /// Whether the entry holds `host` at `port`.
    fn holds(&self, host: &Host<String>, port: u16) -> bool {
        if self.port.is_some_and(|own| own != port) {
            return false;
        }
        match (&self.host, host) {
            (Host::Domain(own), Host::Domain(name)) if self.wildcard => name
                .strip_suffix(own.as_str())
                .and_then(|head| head.strip_suffix('.'))
                .is_some_and(|label| !label.is_empty()),
            _ => !self.wildcard && self.host == *host,
        }
    }
}

/// The host and the port of an entry. A port that is there must be a
/// number; an IPv6 address needs its brackets.
fn split_port(entry: &str) -> Option<(&str, Option<u16>)> {
    if entry.starts_with('[') {
        let end = entry.find(']')?;
        let (host, rest) = entry.split_at(end + 1);
        return match rest.strip_prefix(':') {
            Some(port) => Some((host, Some(port.parse().ok()?))),
            None if rest.is_empty() => Some((host, None)),
            None => None,
        };
    }
    match entry.rsplit_once(':') {
        Some((host, port)) => Some((host, Some(port.parse().ok()?))),
        None => Some((entry, None)),
    }
}

/// `host` with an IPv4-mapped IPv6 address as its IPv4 address, so both
/// forms are one host.
fn canonical_host(host: Host<String>) -> Host<String> {
    match host {
        Host::Ipv6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => Host::Ipv4(v4),
            None => Host::Ipv6(v6),
        },
        other => other,
    }
}

/// The rules of the tool policy for HTTP steps: the hosts of
/// `http_hosts`, and who runs the step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRules {
    hosts: Vec<HostPattern>,
    seat: Seat,
}

impl HttpRules {
    /// The rules of `hosts`, for `seat`. An entry that does not parse holds
    /// no host: the loader refuses a policy file that has one.
    #[must_use]
    pub fn new(hosts: &[String], seat: Seat) -> Self {
        Self {
            hosts: hosts
                .iter()
                .filter_map(|entry| HostPattern::parse(entry).ok())
                .collect(),
            seat,
        }
    }

    /// The strictest rules: a service with no `http_hosts`.
    #[must_use]
    pub fn strict() -> Self {
        Self::new(&[], Seat::Service)
    }

    /// The URL `text` of a request, parsed once, if it may be asked for: it
    /// is `http` or `https`, has a host and no user or password, and, when
    /// the request `carries` a server value, its host is listed. A host
    /// that is an address, in any form, is judged as that address.
    ///
    /// # Errors
    ///
    /// Returns the rule that refuses the request.
    pub fn judge_url(&self, text: &str, carries: bool) -> Result<Url, HttpRule> {
        let url = Url::parse(text).map_err(|_| HttpRule::UrlNotValid)?;
        self.judge_parsed(&url, carries)?;
        Ok(url)
    }

    /// [`HttpRules::judge_url`] on a URL that is parsed already, such as
    /// the target of a redirect.
    ///
    /// # Errors
    ///
    /// Returns the rule that refuses the request.
    pub fn judge_parsed(&self, url: &Url, carries: bool) -> Result<(), HttpRule> {
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(HttpRule::UrlNotValid);
        }
        let (host, port) = host_and_port(url).ok_or(HttpRule::UrlNotValid)?;
        let listed = self.listed(&host, port);
        if carries && !listed {
            return Err(HttpRule::HostNotListed);
        }
        match host {
            Host::Ipv4(v4) => self.judge_ip(IpAddr::V4(v4), listed),
            Host::Ipv6(v6) => self.judge_ip(IpAddr::V6(v6), listed),
            Host::Domain(_) => Ok(()),
        }
    }

    /// Whether the request to `url` may connect to `address`, one of the
    /// addresses its host resolves to.
    ///
    /// # Errors
    ///
    /// Returns the rule that refuses the address.
    pub fn judge_address(&self, url: &Url, address: IpAddr) -> Result<(), HttpRule> {
        let (host, port) = host_and_port(url).ok_or(HttpRule::UrlNotValid)?;
        self.judge_ip(address, self.listed(&host, port))
    }

    /// Whether a redirect from `from` to `to` may be followed: `to` is
    /// judged as a request of its own, and a request that carries a server
    /// value stays on its origin.
    ///
    /// # Errors
    ///
    /// Returns the rule that refuses the redirect.
    pub fn judge_redirect(&self, from: &Url, to: &Url, carries: bool) -> Result<(), HttpRule> {
        if carries && from.origin() != to.origin() {
            return Err(HttpRule::RedirectCarries);
        }
        self.judge_parsed(to, carries)
    }

    fn listed(&self, host: &Host<String>, port: u16) -> bool {
        self.hosts.iter().any(|entry| entry.holds(host, port))
    }

    fn judge_ip(&self, address: IpAddr, listed: bool) -> Result<(), HttpRule> {
        if listed {
            return Ok(());
        }
        let address = match address {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(address, IpAddr::V4),
            IpAddr::V4(_) => address,
        };
        if is_metadata(address) {
            return Err(HttpRule::MetadataAddress);
        }
        if self.seat == Seat::Service && is_local(address) {
            return Err(HttpRule::LocalAddress);
        }
        Ok(())
    }
}

/// The host of `url`, an IPv4-mapped address as IPv4, and its port or the
/// port of its scheme.
fn host_and_port(url: &Url) -> Option<(Host<String>, u16)> {
    let host = canonical_host(url.host()?.to_owned());
    Some((host, url.port_or_known_default()?))
}

/// A link-local address, or a cloud metadata address.
fn is_metadata(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80 || v6 == AWS_METADATA_V6,
    }
}

/// A loopback address, or an address of no host: `0.0.0.0/8` and `::`.
fn is_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_loopback() || v4.octets()[0] == 0,
        IpAddr::V6(v6) => v6.is_loopback() || v6 == Ipv6Addr::UNSPECIFIED,
    }
}

/// Whether the arguments of an HTTP step carry a server value, as the
/// fill of the run marked them.
#[must_use]
pub fn carries_server_value<S: std::hash::BuildHasher>(
    arguments: &HashMap<String, serde_json::Value, S>,
) -> bool {
    arguments.get(CARRIES_SERVER_VALUE) == Some(&serde_json::Value::Bool(true))
}

#[cfg(test)]
mod tests;
