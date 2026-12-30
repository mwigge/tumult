//! Where an HTTP step of `tumult-http` may go.
//!
//! On the CLI a request that carries no value from a secret or from a
//! configuration value of type env may go to any host, but never to a
//! link-local or cloud metadata address. On a service (the daemon or MCP)
//! every request goes only to a host in `http_hosts` of the tool policy,
//! and never to a loopback, unspecified or site-local address: there the
//! caller does not own the host. A request that carries such a value goes
//! only to a host in `http_hosts`, on both. An exact entry of `http_hosts`
//! may be reached at any address; a name under a wildcard entry is judged
//! by its address as if it were not listed, and never reaches a loopback
//! address either. An IPv6 address that holds an IPv4 address is judged
//! by both.
//!
//! The judge reads the URL as written in the filled plan. The tool judges
//! again each address that a name resolves to, and connects only to an
//! address it judged.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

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

/// The metadata addresses of the clouds that are not link-local: Alibaba
/// Cloud, Oracle Cloud and the host agent of Azure.
const METADATA_V4: [Ipv4Addr; 3] = [
    Ipv4Addr::new(100, 100, 100, 200),
    Ipv4Addr::new(192, 0, 0, 192),
    Ipv4Addr::new(168, 63, 129, 16),
];

/// The longest pattern of `body_regex`, in bytes.
pub const BODY_REGEX_CAP: usize = 1024;

/// The largest compiled size of a `body_regex`, in bytes. The time of a
/// match grows with this size times the length of the text, so both are
/// bounded: the worst pattern found that compiles takes about 0.1 s on
/// [`BODY_REGEX_WINDOW`] bytes in a debug build of the workspace, whose
/// dependencies build at `opt-level` 2.
pub const BODY_REGEX_SIZE: usize = 4096;

/// The part of a body that `body_regex` sees: its first 64 KiB.
pub const BODY_REGEX_WINDOW: usize = 64 * 1024;

/// The request headers the client sets itself: a step may not set them.
/// Every header that starts with `proxy-` is one too.
const CLIENT_HEADERS: [&str; 8] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "upgrade",
    "te",
    "trailer",
    "keep-alive",
];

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
    /// A link-local or cloud metadata address, with its host not an exact
    /// entry of `http_hosts`.
    MetadataAddress,
    /// A loopback, unspecified or site-local address on a service or
    /// under a wildcard entry, with its host not an exact entry of
    /// `http_hosts`.
    LocalAddress,
    /// A request that carries a server value, to a host not in
    /// `http_hosts`.
    HostNotListed,
    /// A request on a service, to a host not in `http_hosts`.
    ServiceHostNotListed,
    /// A request header that the client sets itself.
    HeaderNotAllowed,
    /// A request header name that is not an HTTP token.
    HeaderNameNotValid,
    /// A `body_regex` that is not a regular expression, is too long, or
    /// compiles past [`BODY_REGEX_SIZE`].
    BodyRegexNotValid,
    /// A redirect of a request that carries a server value, to another
    /// host.
    RedirectCarries,
}

/// The words of the rule for a step with no name ([`HttpRule::words`]).
impl std::fmt::Display for HttpRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.words().of("the step"))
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
        let two_labels =
            matches!(&host, Host::Domain(name) if name.contains('.') && !name.ends_with('.'));
        if wildcard && !two_labels {
            return Err(invalid());
        }
        Ok(Self {
            host: canonical_host(host),
            wildcard,
            port,
        })
    }

    /// Whether the entry holds every port of a name of this machine.
    #[must_use]
    pub fn names_every_port_of_this_machine(&self) -> bool {
        if self.port.is_some() {
            return false;
        }
        match &self.host {
            Host::Domain(suffix) if self.wildcard => super::targets::holds_this_machine(suffix),
            host => super::targets::is_this_machine(host),
        }
    }

    /// The refusal of a service for an entry that holds every port of a
    /// name of this machine: an entry of this machine names one port, as
    /// one of `targets` does.
    pub(super) fn service_refusal(entry: &str) -> Option<String> {
        let pattern = Self::parse(entry).ok()?;
        pattern.names_every_port_of_this_machine().then(|| {
            format!(
                "the http_hosts entry `{entry}` names every port of this machine: a daemon or an \
                 MCP server takes it with the one port a step calls, such as localhost:8080"
            )
        })
    }

    /// How the entry holds `host` at `port`.
    fn holds(&self, host: &Host<String>, port: u16) -> Listing {
        if self.port.is_some_and(|own| own != port) {
            return Listing::No;
        }
        if matches!(host, Host::Domain(name) if has_an_empty_label(name)) {
            return Listing::No;
        }
        let held = match (&self.host, host) {
            (Host::Domain(own), Host::Domain(name)) if self.wildcard => name
                .strip_suffix(own.as_str())
                .and_then(|head| head.strip_suffix('.'))
                .is_some(),
            _ => !self.wildcard && self.host == *host,
        };
        match (held, self.wildcard) {
            (false, _) => Listing::No,
            (true, true) => Listing::Wildcard,
            (true, false) => Listing::Exact,
        }
    }
}

/// Whether `name` has an empty label, such as `a..lab.test`. A final dot
/// is not one.
fn has_an_empty_label(name: &str) -> bool {
    name.strip_suffix('.')
        .unwrap_or(name)
        .split('.')
        .any(str::is_empty)
}

/// How `http_hosts` holds a host. An exact entry beats a wildcard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Listing {
    No,
    Wildcard,
    Exact,
}

/// The host and the port of an entry. A port that is there is in its
/// plain form, 1 to 65535 with no sign and no leading zero; an IPv6
/// address needs its brackets.
pub(super) fn split_port(entry: &str) -> Option<(&str, Option<u16>)> {
    if entry.starts_with('[') {
        let end = entry.find(']')?;
        let (host, rest) = entry.split_at(end + 1);
        return match rest.strip_prefix(':') {
            Some(port) => Some((host, Some(super::targets::plain_port(port)?))),
            None if rest.is_empty() => Some((host, None)),
            None => None,
        };
    }
    match entry.rsplit_once(':') {
        Some((host, port)) => Some((host, Some(super::targets::plain_port(port)?))),
        None => Some((entry, None)),
    }
}

/// Whether the URL `text` has `://` after its scheme. A URL parser takes
/// `http:host` and `http:/host` as `http://host`; the judge does not.
fn has_its_slashes(text: &str) -> bool {
    text.split_once(':')
        .is_some_and(|(_, rest)| rest.starts_with("//"))
}

/// Whether the port written in the URL `text`, if any, is in its plain
/// form. A URL parser takes `080` as port 80; the judge does not.
fn has_a_plain_port(text: &str) -> bool {
    let Some((_, rest)) = text.split_once("://") else {
        return true;
    };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, after)| after);
    let port = if host_port.starts_with('[') {
        host_port
            .split_once(']')
            .and_then(|(_, after)| after.strip_prefix(':'))
    } else {
        host_port.rsplit_once(':').map(|(_, port)| port)
    };
    port.is_none_or(|port| super::targets::plain_port(port).is_some())
}

/// `host` with an IPv4-mapped IPv6 address as its IPv4 address, so both
/// forms are one host.
pub(super) fn canonical_host(host: Host<String>) -> Host<String> {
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
    /// On a service an entry that holds every port of this machine holds
    /// nothing: the service reader refuses the file that has one.
    pub fn new(hosts: &[String], seat: Seat) -> Self {
        Self {
            hosts: hosts
                .iter()
                .filter_map(|entry| HostPattern::parse(entry).ok())
                .filter(|pattern| seat == Seat::Cli || !pattern.names_every_port_of_this_machine())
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
        if !has_a_plain_port(text) || !has_its_slashes(text) {
            return Err(HttpRule::UrlNotValid);
        }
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
        let listing = self.listing(&host, port);
        if carries && listing == Listing::No {
            return Err(HttpRule::HostNotListed);
        }
        match host {
            Host::Ipv4(v4) => self.judge_ip(IpAddr::V4(v4), listing)?,
            Host::Ipv6(v6) => self.judge_ip(IpAddr::V6(v6), listing)?,
            Host::Domain(_) => {}
        }
        if self.seat == Seat::Service && listing == Listing::No {
            return Err(HttpRule::ServiceHostNotListed);
        }
        Ok(())
    }

    /// Whether the request to `url` may connect to `address`, one of the
    /// addresses its host resolves to.
    ///
    /// # Errors
    ///
    /// Returns the rule that refuses the address.
    pub fn judge_address(&self, url: &Url, address: IpAddr) -> Result<(), HttpRule> {
        let (host, port) = host_and_port(url).ok_or(HttpRule::UrlNotValid)?;
        self.judge_ip(address, self.listing(&host, port))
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

    fn listing(&self, host: &Host<String>, port: u16) -> Listing {
        self.hosts
            .iter()
            .map(|entry| entry.holds(host, port))
            .max()
            .unwrap_or(Listing::No)
    }

    fn judge_ip(&self, address: IpAddr, listing: Listing) -> Result<(), HttpRule> {
        if listing == Listing::Exact {
            return Ok(());
        }
        let forms = forms_of(address);
        if forms.iter().copied().any(is_metadata) {
            return Err(HttpRule::MetadataAddress);
        }
        let local_is_refused = self.seat == Seat::Service || listing == Listing::Wildcard;
        if local_is_refused && forms.iter().copied().any(is_local) {
            return Err(HttpRule::LocalAddress);
        }
        Ok(())
    }
}

/// `pattern` compiled as a `body_regex`, within [`BODY_REGEX_CAP`] and
/// [`BODY_REGEX_SIZE`].
///
/// # Errors
///
/// Returns [`HttpRule::BodyRegexNotValid`] when it is not one.
pub fn body_regex(pattern: &str) -> Result<regex_lite::Regex, HttpRule> {
    if pattern.len() > BODY_REGEX_CAP {
        return Err(HttpRule::BodyRegexNotValid);
    }
    regex_lite::RegexBuilder::new(pattern)
        .size_limit(BODY_REGEX_SIZE)
        .build()
        .map_err(|_| HttpRule::BodyRegexNotValid)
}

/// The part of `body` that a `body_regex` sees: its first
/// [`BODY_REGEX_WINDOW`] bytes.
#[must_use]
pub fn body_regex_window(body: &[u8]) -> &[u8] {
    &body[..body.len().min(BODY_REGEX_WINDOW)]
}

/// Whether `name` is an HTTP token, as a header name must be.
#[must_use]
pub fn is_a_header_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

/// Whether a step may set the request header `name`.
#[must_use]
pub fn is_a_client_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    CLIENT_HEADERS.contains(&name.as_str()) || name.starts_with("proxy-")
}

/// `address`, and each IPv4 address an IPv6 address holds: mapped
/// (`::ffff:0:0/96`), compatible (`::/96`), NAT64 (`64:ff9b::/96`), 6to4
/// (`2002::/16`), and the server and the client of Teredo (`2001::/32`).
pub(super) fn forms_of(address: IpAddr) -> Vec<IpAddr> {
    let IpAddr::V6(v6) = address else {
        return vec![address];
    };
    let s = v6.segments();
    let v4 = |high: u16, low: u16| {
        let [first, second] = high.to_be_bytes();
        let [third, fourth] = low.to_be_bytes();
        IpAddr::V4(Ipv4Addr::new(first, second, third, fourth))
    };
    let mut forms = vec![address];
    if let Some(mapped) = v6.to_ipv4_mapped() {
        forms.push(IpAddr::V4(mapped));
    }
    match s {
        // Compatible, NAT64, SIIT (the IPv4-translated form) and 6to4.
        [0, 0, 0, 0, 0 | 0xffff, 0, high, low]
        | [0x64, 0xff9b, 0, 0, 0, 0, high, low]
        | [0x2002, high, low, ..] => forms.push(v4(high, low)),
        // The NAT64 prefix of local use, as a /96 and as a /48 that skips
        // the octet at bits 64 to 71.
        [0x64, 0xff9b, 1, ..] => {
            let octets = v6.octets();
            forms.push(v4(s[6], s[7]));
            forms.push(IpAddr::V4(Ipv4Addr::new(
                octets[6], octets[7], octets[9], octets[10],
            )));
        }
        [0x2001, 0, high, low, _, _, client_high, client_low] => {
            forms.push(v4(high, low));
            forms.push(v4(!client_high, !client_low));
        }
        _ => {}
    }
    forms
}

/// The host of `url`, an IPv4-mapped address as IPv4, and its port or the
/// port of its scheme.
fn host_and_port(url: &Url) -> Option<(Host<String>, u16)> {
    let host = canonical_host(url.host()?.to_owned());
    Some((host, url.port_or_known_default()?))
}

/// A link-local address, or a cloud metadata address.
pub(super) fn is_metadata(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_link_local() || METADATA_V4.contains(&v4),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80 || v6 == AWS_METADATA_V6,
    }
}

/// A loopback address, an address of no host (`0.0.0.0/8` and `::`), or
/// a site-local address (`fec0::/10`). [`forms_of`] reads `::1` and `::`
/// as the compatible forms of `0.0.0.1` and `0.0.0.0`, so an IPv6
/// address is local here only for its site-local prefix.
pub(super) fn is_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_loopback() || v4.octets()[0] == 0,
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfec0,
    }
}

/// Where an address leads, for a request that goes only to one host an
/// operator wrote down. A later kind is the stricter one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AddressKind {
    /// An address of the internet.
    Public,
    /// This machine or a network of the operator.
    Private,
    /// An address of no single host: `0.0.0.0/8`, `::`, a multicast or a
    /// broadcast address.
    NoHost,
    /// A link-local or cloud metadata address.
    Metadata,
}

/// The kind of `address`. An IPv6 address that holds an IPv4 address has the
/// stricter kind of the two.
#[must_use]
pub fn address_kind(address: IpAddr) -> AddressKind {
    if address == IpAddr::V6(Ipv6Addr::LOCALHOST) {
        return AddressKind::Private;
    }
    forms_of(address)
        .into_iter()
        .map(kind_of_form)
        .max()
        .unwrap_or(AddressKind::NoHost)
}

fn kind_of_form(address: IpAddr) -> AddressKind {
    if is_metadata(address) {
        return AddressKind::Metadata;
    }
    let (no_host, private) = match address {
        IpAddr::V4(v4) => (
            v4.octets()[0] == 0 || v4.is_multicast() || v4.is_broadcast(),
            v4.is_loopback() || v4.is_private() || is_a_reserved_network(v4),
        ),
        IpAddr::V6(v6) => (v6.is_multicast(), v6.is_unique_local() || is_local(address)),
    };
    if no_host {
        return AddressKind::NoHost;
    }
    if private {
        return AddressKind::Private;
    }
    AddressKind::Public
}

/// A network that the internet does not route: the shared one of a carrier
/// (`100.64.0.0/10`), `192.0.0.0/24`, the one for load tests
/// (`198.18.0.0/15`) and `240.0.0.0/4`.
fn is_a_reserved_network(address: Ipv4Addr) -> bool {
    match address.octets() {
        [100, second, ..] => (64..128).contains(&second),
        [198, second, ..] => (18..20).contains(&second),
        [192, 0, 0, _] | [240..=255, ..] => true,
        _ => false,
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
