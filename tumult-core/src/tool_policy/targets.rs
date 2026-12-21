//! The targets a step of a service may reach.
//!
//! An argument of a script plugin or a native plugin may name a target: a
//! host, a host with a port, an address, a list of addresses, a container,
//! a URL or a Kubernetes namespace. Its manifest says which kind. On a
//! service (the daemon or MCP) such an argument must match an entry of
//! `targets` in the tool policy; a URL must match `http_hosts`, as an HTTP
//! step does. On the CLI the user owns the host, so any target may be
//! named, but never a link-local or cloud metadata address, unless an
//! entry of `targets` names that exact address. On every seat a host or an
//! address must be written in its plain form. Tumult does not resolve
//! names: a name that resolves to an internal address is caught only on a
//! service, where only listed names pass.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use url::Host;

/// The kind of target an argument names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A host name or an address, without a port.
    Host,
    /// `host:port`, or several of them with commas.
    HostPort,
    /// An IPv4 or IPv6 address, without a port.
    Address,
    /// Addresses with commas between them.
    AddressList,
    /// The name of a container.
    Container,
    /// An `http` or `https` URL.
    Url,
    /// A Kubernetes namespace.
    Namespace,
}

/// One argument of a function that names a target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetArgument {
    /// The name of the argument, as a step writes it.
    pub name: String,
    /// The kind of target it names.
    pub kind: TargetKind,
    /// What the function takes when a step gives no value.
    pub default: Option<String>,
    /// Whether the function reaches this target from inside the container
    /// a step names, and not from the host of the service. Only then is it
    /// not judged when a container is named: the container is.
    pub inside_container: bool,
    /// The argument that holds the port of this host, when the function
    /// takes one apart from it.
    pub port: Option<PortArgument>,
    /// Whether the function reaches every address when a step gives no
    /// value, such as a network fault on the whole interface.
    pub absent_all: bool,
}

/// The argument that holds the port of a host argument, and what the
/// function takes when a step gives none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortArgument {
    /// The name of the argument, as a step writes it.
    pub name: String,
    /// What the function takes when a step gives no port.
    pub default: Option<String>,
}

/// The text before the name of a namespace in an entry of `targets`.
const NAMESPACE_ENTRY: &str = "namespace:";

/// The text before `<plugin>/<function>` in an entry of `targets` that
/// lets that function reach every address when a step leaves out its
/// target.
const ANY_ADDRESS_ENTRY: &str = "any-address:";

/// The shortest range of IPv4 addresses an entry may name.
const SHORTEST_V4_RANGE: u8 = 8;

/// The shortest range of IPv6 addresses an entry may name.
const SHORTEST_V6_RANGE: u8 = 32;

/// One entry of `targets`: a host or an address with a port or none, a
/// range of addresses such as `10.0.0.0/8`, a container name, a container
/// prefix such as `demo-*`, or `namespace:<name>`. An entry without a port
/// holds every port; a host entry is also the exact name of a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetPattern {
    form: Form,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Form {
    /// A host or an address in its plain form, the text as written, and a
    /// port or none.
    Host {
        host: Host<String>,
        written: String,
        port: Option<u16>,
    },
    /// The exact name of a container that is no host name, such as
    /// `demo_db`.
    Container(String),
    /// The addresses whose first `bits` bits are those of `address`.
    Range { address: IpAddr, bits: u8 },
    /// The containers whose name starts with this text.
    Prefix(String),
    /// One Kubernetes namespace.
    Namespace(String),
    /// Every address, for the function `<plugin>/<function>` when a step
    /// leaves out its target.
    AnyAddress(String),
}

impl TargetPattern {
    /// Parse one entry of `targets`: `name`, `name:port`, an IPv4 address,
    /// an IPv6 address (in brackets with a port), `address/bits` of /8 or
    /// longer for IPv4 and /32 or longer for IPv6, a container name, the
    /// start of a container name and `*`, or `namespace:<name>`.
    ///
    /// # Errors
    ///
    /// Returns the reason when the entry is not one of these.
    pub fn parse(entry: &str) -> Result<Self, String> {
        if let Some(reason) = too_wide(entry) {
            return Err(reason);
        }
        if entry
            .strip_prefix(ANY_ADDRESS_ENTRY)
            .is_some_and(|call| !is_a_call(call))
        {
            return Err(format!(
                "the targets entry `{entry}` names no function whose target, left out, means \
                 every address; those are {}",
                ANY_ADDRESS_FUNCTIONS.join(", ")
            ));
        }
        let form = Self::form_of(entry).ok_or_else(|| {
            format!(
                "the targets entry `{entry}` is not a host, an address, a range, a container \
                 or a namespace"
            )
        })?;
        if matches!(&form, Form::Host { host, port: None, .. } if is_this_machine(host)) {
            return Err(format!(
                "the targets entry `{entry}` names every port of this machine: give the one \
                 port a step reaches, such as localhost:5432"
            ));
        }
        Ok(Self { form })
    }

    fn form_of(entry: &str) -> Option<Form> {
        if let Some(name) = entry.strip_prefix(NAMESPACE_ENTRY) {
            return is_a_namespace(name).then(|| Form::Namespace(name.to_string()));
        }
        if let Some(call) = entry.strip_prefix(ANY_ADDRESS_ENTRY) {
            return is_a_call(call).then(|| Form::AnyAddress(call.to_string()));
        }
        if let Some(prefix) = entry.strip_suffix('*') {
            return is_a_name(prefix).then(|| Form::Prefix(prefix.to_string()));
        }
        if let Some((address, bits)) = entry.split_once('/') {
            let address = plain_address(address)?;
            let bits = plain_number(bits)?;
            let most = if address.is_ipv4() { 32 } else { 128 };
            return (bits <= most).then_some(Form::Range { address, bits });
        }
        let (host, port) = host_and_port(entry, true)?;
        if let Some(plain) = canonical_host(host) {
            return Some(Form::Host {
                host: plain,
                written: host.to_string(),
                port,
            });
        }
        // A text of digits and dots reads as an address, not as a name.
        let numeric = host.contains('.') && host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        (port.is_none() && is_a_name(host) && !numeric).then(|| Form::Container(host.to_string()))
    }

    /// Whether the entry holds `host` at `port`, or without a port when
    /// `port` is `None`. A range never holds a loopback, unspecified,
    /// site-local, link-local or metadata address: those need an exact
    /// entry.
    fn holds_host(&self, host: &Host<String>, port: Option<u16>) -> bool {
        match (&self.form, address_of(host)) {
            (
                Form::Host {
                    host: own,
                    port: own_port,
                    ..
                },
                _,
            ) => own == host && own_port.is_none_or(|own_port| Some(own_port) == port),
            (Form::Range { address, bits }, Some(held)) => {
                !is_special(held) && in_range(*address, *bits, held)
            }
            _ => false,
        }
    }

    /// Whether the entry holds the container `name`: its exact name, or a
    /// prefix of it.
    fn holds_container(&self, name: &str) -> bool {
        match &self.form {
            Form::Prefix(prefix) => name.starts_with(prefix.as_str()) && is_a_name(name),
            Form::Host {
                written,
                port: None,
                ..
            } => written == name,
            Form::Container(own) => own == name,
            _ => false,
        }
    }

    /// Whether the entry holds the namespace `name`: only an entry of that
    /// exact namespace does.
    fn holds_namespace(&self, name: &str) -> bool {
        matches!(&self.form, Form::Namespace(own) if own == name)
    }

    /// Whether the entry lets the function `call`, as
    /// `<plugin>/<function>`, reach every address.
    fn holds_any_address(&self, call: &str) -> bool {
        matches!(&self.form, Form::AnyAddress(own) if own == call)
    }

    /// Whether the entry can clear no target on a service: a range of
    /// addresses that a range never holds, such as `127.0.0.0/8`.
    #[must_use]
    pub fn clears_nothing_on_a_service(&self) -> bool {
        let Form::Range { address, bits } = self.form else {
            return false;
        };
        match address {
            IpAddr::V4(v4) => v4_clears_nothing(v4, bits),
            IpAddr::V6(v6) => {
                let top = v6.segments()[0] & 0xffc0;
                // An address of `::/96` holds an IPv4 address in its last
                // 32 bits, `::1` the loopback among them.
                let [.., a, b, c, d] = v6.octets();
                let in_v4 = u128::from(v6) >> 32 == 0
                    && bits >= 96
                    && v4_clears_nothing(Ipv4Addr::new(a, b, c, d), bits - 96);
                in_v4 || (bits >= 10 && matches!(top, 0xfe80 | 0xfec0))
            }
        }
    }

    /// Whether the entry names the address `address` exactly, at any port.
    fn names_exactly(&self, address: IpAddr) -> bool {
        matches!(&self.form, Form::Host { host, .. } if *host == host_of_address(address))
    }
}

/// Whether the IPv4 range of `start` and `bits` holds only addresses that a
/// range never holds: in `0.0.0.0/8`, `127.0.0.0/8` or `169.254.0.0/16`.
fn v4_clears_nothing(start: Ipv4Addr, bits: u8) -> bool {
    let [first, second, ..] = start.octets();
    (bits >= 8 && matches!(first, 0 | 127)) || (bits >= 16 && first == 169 && second == 254)
}

/// The reason to refuse the range `entry` when it names too many
/// addresses: a prefix length shorter than /8 for IPv4 or /32 for IPv6, a
/// length of 0 among them.
fn too_wide(entry: &str) -> Option<String> {
    let (address, bits) = entry.split_once('/')?;
    let address = plain_address(address)?;
    let bits = plain_number(bits)?;
    let least = if address.is_ipv4() {
        SHORTEST_V4_RANGE
    } else {
        SHORTEST_V6_RANGE
    };
    (bits < least).then(|| {
        format!(
            "the targets entry `{entry}` names too many addresses: a range is /{least} or \
             longer"
        )
    })
}

/// The number `text` written as decimal digits only.
fn plain_number(text: &str) -> Option<u8> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The host and the port of `entry`. An IPv6 address is in brackets when
/// a port follows; without brackets it is taken, with no port, only when
/// `bare_v6`. A port is in its plain form.
fn host_and_port(entry: &str, bare_v6: bool) -> Option<(&str, Option<u16>)> {
    if entry.starts_with('[') {
        let close = entry.find(']')?;
        let (host, rest) = entry.split_at(close + 1);
        if rest.is_empty() {
            return Some((host, None));
        }
        return Some((host, Some(plain_port(rest.strip_prefix(':')?)?)));
    }
    if entry.matches(':').count() > 1 {
        return bare_v6.then_some((entry, None));
    }
    match entry.split_once(':') {
        Some((host, port)) => Some((host, Some(plain_port(port)?))),
        None => Some((entry, None)),
    }
}

/// The port `text` names in its plain form: decimal digits of 1 to 65535,
/// with no sign and no leading zero.
pub(super) fn plain_port(text: &str) -> Option<u16> {
    if text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The names other than `localhost` that systems and container runtimes
/// give this machine.
const THIS_MACHINE_NAMES: [&str; 7] = [
    "ip6-localhost",
    "ip6-loopback",
    "localhost.localdomain",
    "host.docker.internal",
    "host.containers.internal",
    "gateway.docker.internal",
    "kubernetes.docker.internal",
];

/// Whether `host` is this machine: `localhost`, a name of
/// [`THIS_MACHINE_NAMES`], or a loopback or unspecified address in any of
/// its forms.
pub(super) fn is_this_machine(host: &Host<String>) -> bool {
    match host {
        Host::Domain(name) => {
            let name = name.strip_suffix('.').unwrap_or(name);
            name == "localhost"
                || name.ends_with(".localhost")
                || THIS_MACHINE_NAMES.contains(&name)
        }
        Host::Ipv4(_) | Host::Ipv6(_) => address_of(host).is_some_and(|address| {
            super::http::forms_of(address)
                .into_iter()
                .chain([address])
                .any(|form| {
                    // An IPv6 unspecified address reads as `0.0.0.0` here.
                    form.is_loopback() || matches!(form, IpAddr::V4(v4) if v4.octets()[0] == 0)
                })
        }),
    }
}

/// Whether a wildcard entry `*.` and `suffix` holds a name of this
/// machine: a name under `localhost`, or one of [`THIS_MACHINE_NAMES`].
pub(super) fn holds_this_machine(suffix: &str) -> bool {
    let suffix = suffix.strip_suffix('.').unwrap_or(suffix);
    let under = format!(".{suffix}");
    suffix == "localhost"
        || suffix.ends_with(".localhost")
        || THIS_MACHINE_NAMES.iter().any(|name| name.ends_with(&under))
}

/// The functions whose target, left out, means every address: the only
/// ones an `any-address:` entry can name. A test of tumult-exec holds that
/// these are the bundled and native functions with such a target.
pub const ANY_ADDRESS_FUNCTIONS: [&str; 3] = [
    "tumult-network/add-latency",
    "tumult-network/block-dns",
    "tumult-windows/network_blackhole",
];

/// Whether `text` names a function of [`ANY_ADDRESS_FUNCTIONS`].
fn is_a_call(text: &str) -> bool {
    ANY_ADDRESS_FUNCTIONS.contains(&text)
}

/// Whether `text` is a name of a container: letters, digits, `_`, `.`
/// and `-`, starting with a letter, a digit or `_`.
fn is_a_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Whether `text` is the name of a Kubernetes namespace: 1 to 63 lower
/// case letters, digits and `-`, starting and ending with a letter or a
/// digit.
fn is_a_namespace(text: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    (1..=63).contains(&text.len())
        && text.chars().next().is_some_and(plain)
        && text.chars().last().is_some_and(plain)
        && text.chars().all(|c| plain(c) || c == '-')
}

/// Hosts written as a number in a form other than the plain one, which a
/// resolver reads as an address: [`canonical_host`] takes none of them,
/// and the pattern of no host argument of a bundled plugin may take one.
pub const NUMERIC_HOST_FORMS: [&str; 9] = [
    "0x7f.1",
    "010.0.0.1",
    "0x7f000001",
    "2130706433",
    "017700000001",
    "127.1",
    "0177.0.0.1",
    "169.254.43518",
    "0xa9.0xfe.0xa9.0xfe",
];

/// The plain form of the host `text`, or `None` when it is not written in
/// one: an IPv4 address as four decimal parts without leading zeros, an
/// IPv6 address in its standard text form, in brackets or not (one that
/// holds an IPv4 address as mapped is that IPv4 address), or a host name
/// of letters, digits, `-` and `.` whose last label is no number. A number
/// in another form, such as `2852039166`, `0xa9fea9fe` or `169.254.43518`,
/// is no host here, as a resolver would read it as an address.
#[must_use]
pub fn canonical_host(text: &str) -> Option<Host<String>> {
    let inner = text
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(text);
    if inner.contains(':') {
        return inner
            .parse::<Ipv6Addr>()
            .ok()
            .map(|v6| host_of_address(IpAddr::V6(v6)));
    }
    if inner.len() != text.len() {
        return None;
    }
    if let Some(v4) = dotted_quad(text) {
        return Some(Host::Ipv4(v4));
    }
    is_a_host_name(text).then(|| Host::Domain(text.to_ascii_lowercase()))
}

/// `text` as an address in its plain form, or `None`.
fn plain_address(text: &str) -> Option<IpAddr> {
    canonical_host(text).as_ref().and_then(address_of)
}

/// `text` as four decimal parts of 0 to 255 without leading zeros.
fn dotted_quad(text: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0_u8; 4];
    for (octet, part) in octets.iter_mut().zip(parts) {
        if part.len() > 1 && part.starts_with('0') {
            return None;
        }
        *octet = plain_number(part)?;
    }
    Some(Ipv4Addr::from(octets))
}

/// Whether `text` is a host name: labels of letters, digits and `-` (not
/// at either end) with one `.` between them, at most 253 characters, and a
/// last label that holds a letter and is no hexadecimal number.
fn is_a_host_name(text: &str) -> bool {
    if text.is_empty() || text.len() > 253 {
        return false;
    }
    let well_formed = text.split('.').all(|label| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    let last = text.rsplit('.').next().unwrap_or_default();
    let hexadecimal = last.len() >= 2
        && last[..2].eq_ignore_ascii_case("0x")
        && last[2..].bytes().all(|b| b.is_ascii_hexdigit());
    well_formed && last.bytes().any(|b| b.is_ascii_alphabetic()) && !hexadecimal
}

/// `address` as a host, an IPv4-mapped address as IPv4.
fn host_of_address(address: IpAddr) -> Host<String> {
    super::http::canonical_host(match address {
        IpAddr::V4(v4) => Host::Ipv4(v4),
        IpAddr::V6(v6) => Host::Ipv6(v6),
    })
}

/// The address of `host`, when it is one.
fn address_of(host: &Host<String>) -> Option<IpAddr> {
    match host {
        Host::Ipv4(v4) => Some(IpAddr::V4(*v4)),
        Host::Ipv6(v6) => Some(IpAddr::V6(*v6)),
        Host::Domain(_) => None,
    }
}

/// A loopback, unspecified or site-local address, in any form an IPv6
/// address holds it: a range does not hold one. A link-local or metadata
/// address is refused before, unless an entry names it exactly.
fn is_special(address: IpAddr) -> bool {
    super::http::forms_of(address)
        .into_iter()
        .any(super::http::is_local)
}

/// Whether `address` has the first `bits` bits of `start`.
fn in_range(start: IpAddr, bits: u8, address: IpAddr) -> bool {
    match (start, address) {
        (IpAddr::V4(start), IpAddr::V4(address)) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0);
            u32::from(start) & mask == u32::from(address) & mask
        }
        (IpAddr::V6(start), IpAddr::V6(address)) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(bits)).unwrap_or(0);
            u128::from(start) & mask == u128::from(address) & mask
        }
        _ => false,
    }
}

/// The host and the port that one item of a value of `kind` names, in
/// their plain form; `None` when the item is not written as one. An
/// address kind takes an address only.
fn host_in(kind: TargetKind, item: &str) -> Option<(Host<String>, Option<u16>)> {
    match kind {
        TargetKind::HostPort => {
            let (host, port) = host_and_port(item, false)?;
            if host.starts_with('[') && port.is_none() {
                return None;
            }
            Some((canonical_host(host)?, port))
        }
        TargetKind::Address | TargetKind::AddressList => {
            Some((host_of_address(plain_address(item)?), None))
        }
        _ => Some((canonical_host(item)?, None)),
    }
}

/// `value` of a target argument of `kind` in the plain form the judge
/// reads: a name in lower case, an IPv4-mapped address as IPv4, an IPv6
/// address in its standard text (in brackets before a port), a list with
/// one `,` between its items. `None` for a container, a namespace, a URL,
/// or a value not written as its kind.
#[must_use]
pub fn plain_target(kind: TargetKind, value: &str) -> Option<String> {
    if matches!(
        kind,
        TargetKind::Container | TargetKind::Namespace | TargetKind::Url
    ) {
        return None;
    }
    let plain: Option<Vec<String>> = items(kind, value)
        .into_iter()
        .map(|item| {
            let (host, port) = host_in(kind, item)?;
            Some(match (host, port) {
                (Host::Ipv6(v6), Some(port)) => format!("[{v6}]:{port}"),
                (host, Some(port)) => format!("{host}:{port}"),
                (Host::Ipv6(v6), None) => v6.to_string(),
                (host, None) => host.to_string(),
            })
        })
        .collect();
    plain.map(|items| items.join(","))
}

/// The items of a value of `kind`: a list is split at its commas.
fn items(kind: TargetKind, value: &str) -> Vec<&str> {
    match kind {
        TargetKind::HostPort | TargetKind::AddressList => value.split(',').map(str::trim).collect(),
        _ => vec![value],
    }
}

/// The port that the argument `port` of a step with `arguments` names, or
/// its default; `None` when there is neither.
fn port_of(
    port: &PortArgument,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> Result<Option<u16>, super::Rule> {
    let given = value_of(arguments, &port.name).into_iter().next();
    let text = match given {
        Some(value) => value,
        None => match &port.default {
            Some(default) => Some(std::borrow::Cow::Borrowed(default.as_str())),
            None => return Ok(None),
        },
    };
    text.as_deref()
        .and_then(plain_port)
        .map(Some)
        .ok_or_else(|| super::Rule::TargetNotAPort {
            argument: port.name.clone(),
        })
}

/// The value of the argument `name` in `arguments`, by its exact name, as
/// text: a number as its digits, and `None` for a value that is not text
/// or a number. An empty text is no value: a script reads it as one not
/// given. The tool reads the same name: the judge refuses a step that
/// gives a name in another case.
fn value_of<'a>(
    arguments: &'a std::collections::HashMap<String, serde_json::Value>,
    name: &str,
) -> Vec<Option<std::borrow::Cow<'a, str>>> {
    arguments
        .get(name)
        .filter(|value| value.as_str() != Some(""))
        .into_iter()
        .map(|value| match value {
            serde_json::Value::String(text) => Some(std::borrow::Cow::Borrowed(text.as_str())),
            serde_json::Value::Number(number) => Some(std::borrow::Cow::Owned(number.to_string())),
            _ => None,
        })
        .collect()
}

impl super::ToolPolicy {
    /// The verdict on the target arguments `targets` of a step with
    /// `arguments`. Each one is judged, by its default when the step gives
    /// none, except one that the function reaches from inside the
    /// container the step names.
    pub(super) fn judge_targets(
        &self,
        call: &str,
        targets: &[TargetArgument],
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> super::Verdict {
        let patterns: Vec<TargetPattern> = self
            .file
            .targets
            .iter()
            .filter_map(|entry| TargetPattern::parse(entry).ok())
            .collect();
        let container_named = targets.iter().any(|target| {
            target.kind == TargetKind::Container && !value_of(arguments, &target.name).is_empty()
        });
        for target in targets {
            if let Err(rule) = self.judge_one(&patterns, call, target, arguments, container_named) {
                return super::Verdict::Refused { rule };
            }
        }
        super::Verdict::Cleared { admin: None }
    }

    /// The verdict on the target argument `target` of a step of `call`
    /// with `arguments`.
    fn judge_one(
        &self,
        patterns: &[TargetPattern],
        call: &str,
        target: &TargetArgument,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
        container_named: bool,
    ) -> Result<(), super::Rule> {
        let inside = target.inside_container && container_named;
        let port = match &target.port {
            Some(port) => port_of(port, arguments)?,
            None => None,
        };
        let mut values = value_of(arguments, &target.name);
        if values.is_empty() {
            match (&target.default, target.kind) {
                (Some(default), _) => {
                    values.push(Some(std::borrow::Cow::Borrowed(default.as_str())));
                }
                // A call with no namespace reaches every namespace.
                (None, TargetKind::Namespace) => values.push(None),
                (None, _) if target.absent_all => {
                    return self.judge_every_address(patterns, call, target)
                }
                (None, _) => return Ok(()),
            }
        }
        values.into_iter().try_for_each(|value| {
            self.judge_target(patterns, target, value.as_deref(), port, inside)
        })
    }

    /// The verdict on a step of `call` that leaves out `target`, whose
    /// absence reaches every address: on a service it needs the entry
    /// `any-address:<call>`.
    fn judge_every_address(
        &self,
        patterns: &[TargetPattern],
        call: &str,
        target: &TargetArgument,
    ) -> Result<(), super::Rule> {
        if self.seat != super::Seat::Service
            || patterns.iter().any(|entry| entry.holds_any_address(call))
        {
            return Ok(());
        }
        Err(super::Rule::TargetEveryAddress {
            argument: target.name.clone(),
            function: call.to_string(),
        })
    }

    /// The verdict on one value of the target argument `target`.
    fn judge_target(
        &self,
        patterns: &[TargetPattern],
        target: &TargetArgument,
        value: Option<&str>,
        port: Option<u16>,
        inside: bool,
    ) -> Result<(), super::Rule> {
        let service = self.seat == super::Seat::Service && !inside;
        let not_listed = || super::Rule::TargetNotListed {
            argument: target.name.clone(),
        };
        let held = |holds: &dyn Fn(&TargetPattern) -> bool| {
            if service && !patterns.iter().any(holds) {
                Err(not_listed())
            } else {
                Ok(())
            }
        };
        let Some(value) = value else {
            return held(&|_| false);
        };
        match target.kind {
            TargetKind::Url => self
                .http_rules()
                .judge_url(value, false)
                .map(drop)
                .map_err(super::Rule::Http),
            TargetKind::Container => held(&|entry| entry.holds_container(value)),
            TargetKind::Namespace => held(&|entry| entry.holds_namespace(value)),
            kind => items(kind, value)
                .into_iter()
                .try_for_each(|item| self.judge_host(patterns, target, item, port, inside)),
        }
    }

    /// The verdict on one host or address `item` of the argument `target`,
    /// at the port `paired` of its own port argument, if it has one. An
    /// argument reached `inside` the named container keeps the rules of
    /// the plain form and of metadata addresses, but no entry need list it:
    /// the container is judged, and its loopback is the container itself.
    fn judge_host(
        &self,
        patterns: &[TargetPattern],
        target: &TargetArgument,
        item: &str,
        paired: Option<u16>,
        inside: bool,
    ) -> Result<(), super::Rule> {
        let argument = || target.name.clone();
        let Some((host, port)) = host_in(target.kind, item) else {
            return Err(super::Rule::TargetNotAHost {
                argument: argument(),
            });
        };
        let metadata = address_of(&host).filter(|address| {
            super::http::forms_of(*address)
                .into_iter()
                .any(super::http::is_metadata)
        });
        if let Some(address) = metadata {
            if !patterns.iter().any(|entry| entry.names_exactly(address)) {
                return Err(super::Rule::TargetMetadata {
                    argument: argument(),
                });
            }
        }
        let port = port.or(paired);
        let held = patterns.iter().any(|entry| entry.holds_host(&host, port));
        if self.seat == super::Seat::Service && !inside && !held {
            return Err(super::Rule::TargetNotListed {
                argument: argument(),
            });
        }
        Ok(())
    }
}

impl super::ToolPolicy {
    /// The verdict on what a load reaches: the URL of an `oha` load
    /// follows the host rules of an HTTP step. A `k6` script is judged by
    /// [`super::ToolPolicy::load_script`].
    #[must_use]
    pub fn judge_load_target(&self, load: &crate::types::LoadConfig) -> super::Verdict {
        if load.tool != crate::types::LoadTool::Oha {
            return super::Verdict::Cleared { admin: None };
        }
        let url = load.script.to_string_lossy();
        match self.http_rules().judge_url(&url, false) {
            Ok(_) => super::Verdict::Cleared { admin: None },
            Err(rule) => super::Verdict::Refused {
                rule: super::Rule::Http(rule),
            },
        }
    }
}

#[cfg(test)]
mod tests;
