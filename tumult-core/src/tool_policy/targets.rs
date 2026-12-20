//! The targets a step of a service may reach.
//!
//! An argument of a script plugin or a native plugin may name a target: a
//! host, a host with a port, an address, a list of addresses, a container
//! or a URL. Its manifest says which kind. On a service (the daemon or
//! MCP) such an argument must match an entry of `targets` in the tool
//! policy; a URL must match `http_hosts`, as an HTTP step does. On the CLI
//! the user owns the host, so any target may be named, but never a
//! link-local or cloud metadata address, unless an entry of `targets`
//! names that exact address.

use std::net::IpAddr;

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
}

/// One entry of `targets`: a host or an address with a port or none, a
/// range of addresses such as `10.0.0.0/8`, or a container prefix such as
/// `demo-*`. An entry without a port holds every port; a host entry is
/// also the exact name of a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetPattern {
    form: Form,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Form {
    /// A host or an address, the text as written, and a port or none.
    Host {
        host: Host<String>,
        written: String,
        port: Option<u16>,
    },
    /// The addresses whose first `bits` bits are those of `address`.
    Range { address: IpAddr, bits: u8 },
    /// The containers whose name starts with this text.
    Prefix(String),
}

impl TargetPattern {
    /// Parse one entry of `targets`: `name`, `name:port`, an IPv4 address,
    /// an IPv6 address (in brackets with a port), `address/bits`, or the
    /// start of a container name and `*`.
    ///
    /// # Errors
    ///
    /// Returns the reason when the entry is not one of these.
    pub fn parse(entry: &str) -> Result<Self, String> {
        Self::form_of(entry)
            .map(|form| Self { form })
            .ok_or_else(|| {
                format!(
                    "the targets entry `{entry}` is not a host, an address, a range or a \
                     container"
                )
            })
    }

    fn form_of(entry: &str) -> Option<Form> {
        if let Some(prefix) = entry.strip_suffix('*') {
            return is_a_name(prefix).then(|| Form::Prefix(prefix.to_string()));
        }
        if let Some((address, bits)) = entry.split_once('/') {
            let address: IpAddr = address.parse().ok()?;
            let bits: u8 = bits.parse().ok()?;
            let most = if address.is_ipv4() { 32 } else { 128 };
            return (bits <= most).then_some(Form::Range { address, bits });
        }
        let (host, port) = match entry.parse::<IpAddr>() {
            Ok(_) => (entry, None),
            Err(_) => super::http::split_port(entry)?,
        };
        Some(Form::Host {
            host: host_of(host)?,
            written: host.to_string(),
            port,
        })
    }

    /// Whether the entry holds the address `address`: an entry of that
    /// address without a port, or a range that holds it.
    fn holds_address(&self, address: IpAddr) -> bool {
        match &self.form {
            Form::Host { host, port, .. } => port.is_none() && *host == host_of_address(address),
            Form::Range {
                address: start,
                bits,
            } => in_range(*start, *bits, address),
            Form::Prefix(_) => false,
        }
    }

    /// Whether the entry holds `host` at `port`, or without a port when
    /// `port` is `None`.
    fn holds_host(&self, host: &Host<String>, port: Option<u16>) -> bool {
        match (&self.form, host) {
            (
                Form::Host {
                    host: own,
                    port: own_port,
                    ..
                },
                _,
            ) => own == host && own_port.is_none_or(|own_port| Some(own_port) == port),
            (Form::Range { address, bits }, Host::Ipv4(v4)) => {
                in_range(*address, *bits, IpAddr::V4(*v4))
            }
            (Form::Range { address, bits }, Host::Ipv6(v6)) => {
                in_range(*address, *bits, IpAddr::V6(*v6))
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
            _ => false,
        }
    }

    /// Whether the entry names the address `address` exactly, at any port.
    fn names_exactly(&self, address: IpAddr) -> bool {
        matches!(&self.form, Form::Host { host, .. } if *host == host_of_address(address))
    }
}

/// Whether `text` is a name of a host or a container: letters, digits,
/// `_`, `.` and `-`, starting with a letter, a digit or `_`.
fn is_a_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// The host `text` names: an IPv6 address in brackets, an IPv4 address, or
/// a name in lower case.
fn host_of(text: &str) -> Option<Host<String>> {
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        return inner.parse::<IpAddr>().ok().map(host_of_address);
    }
    if let Ok(address) = text.parse::<IpAddr>() {
        return Some(host_of_address(address));
    }
    is_a_name(text).then(|| Host::Domain(text.to_ascii_lowercase()))
}

/// `address` as a host, an IPv4-mapped address as IPv4.
fn host_of_address(address: IpAddr) -> Host<String> {
    super::http::canonical_host(match address {
        IpAddr::V4(v4) => Host::Ipv4(v4),
        IpAddr::V6(v6) => Host::Ipv6(v6),
    })
}

/// Whether `address` has the first `bits` bits of `start`.
fn in_range(start: IpAddr, bits: u8, address: IpAddr) -> bool {
    let address = match (start, host_of_address(address)) {
        (IpAddr::V4(_), Host::Ipv4(v4)) => IpAddr::V4(v4),
        (IpAddr::V6(_), Host::Ipv6(v6)) => IpAddr::V6(v6),
        _ => return false,
    };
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

/// The address that one item of a target names, if it names one: the
/// item, or the host of `host:port`.
fn address_in(item: &str) -> Option<IpAddr> {
    if let Ok(address) = item.parse::<IpAddr>() {
        return Some(address);
    }
    let (host, _) = super::http::split_port(item)?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.parse().ok()
}

/// The items of a value of `kind`: a list is split at its commas.
fn items(kind: TargetKind, value: &str) -> Vec<&str> {
    match kind {
        TargetKind::HostPort | TargetKind::AddressList => value.split(',').map(str::trim).collect(),
        _ => vec![value],
    }
}

/// Each value of the argument `name` in `arguments`, in any case of the
/// name, as text: a number as its digits, and `None` for a value that is
/// not text or a number.
fn value_of<'a>(
    arguments: &'a std::collections::HashMap<String, serde_json::Value>,
    name: &str,
) -> Vec<Option<std::borrow::Cow<'a, str>>> {
    arguments
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| match value {
            serde_json::Value::String(text) => Some(std::borrow::Cow::Borrowed(text.as_str())),
            serde_json::Value::Number(number) => Some(std::borrow::Cow::Owned(number.to_string())),
            _ => None,
        })
        .collect()
}

impl super::ToolPolicy {
    /// The verdict on the target arguments `targets` of a step with
    /// `arguments`.
    pub(super) fn judge_targets(
        &self,
        targets: &[TargetArgument],
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> super::Verdict {
        let patterns: Vec<TargetPattern> = self
            .file
            .targets
            .iter()
            .filter_map(|entry| TargetPattern::parse(entry).ok())
            .collect();
        // A step that names a container reaches its other targets from
        // inside that container: a default host is not judged then.
        let in_a_container = targets.iter().any(|target| {
            target.kind == TargetKind::Container && !value_of(arguments, &target.name).is_empty()
        });
        for target in targets {
            let mut values = value_of(arguments, &target.name);
            if values.is_empty() {
                let Some(default) = &target.default else {
                    continue;
                };
                if in_a_container && target.kind != TargetKind::Container {
                    continue;
                }
                values.push(Some(std::borrow::Cow::Borrowed(default.as_str())));
            }
            for value in values {
                if let Err(rule) = self.judge_target(&patterns, target, value.as_deref()) {
                    return super::Verdict::Refused { rule };
                }
            }
        }
        super::Verdict::Cleared { admin: None }
    }

    /// The verdict on one value of the target argument `target`.
    fn judge_target(
        &self,
        patterns: &[TargetPattern],
        target: &TargetArgument,
        value: Option<&str>,
    ) -> Result<(), super::Rule> {
        let service = self.seat == super::Seat::Service;
        let not_listed = || super::Rule::TargetNotListed {
            argument: target.name.clone(),
        };
        let Some(value) = value else {
            return if service { Err(not_listed()) } else { Ok(()) };
        };
        if target.kind == TargetKind::Url {
            return self
                .http_rules()
                .judge_url(value, false)
                .map(drop)
                .map_err(super::Rule::Http);
        }
        for item in items(target.kind, value) {
            let metadata = address_in(item).filter(|address| {
                super::http::forms_of(*address)
                    .into_iter()
                    .any(super::http::is_metadata)
            });
            if let Some(address) = metadata {
                if !patterns.iter().any(|entry| entry.names_exactly(address)) {
                    return Err(super::Rule::TargetMetadata {
                        argument: target.name.clone(),
                    });
                }
            }
            if service && !patterns.iter().any(|entry| holds(entry, target.kind, item)) {
                return Err(not_listed());
            }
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

/// Whether `entry` holds the item `item` of a value of `kind`.
fn holds(entry: &TargetPattern, kind: TargetKind, item: &str) -> bool {
    match kind {
        TargetKind::Host => host_of(item).is_some_and(|host| entry.holds_host(&host, None)),
        TargetKind::HostPort => super::http::split_port(item)
            .and_then(|(host, port)| Some((host_of(host)?, port?)))
            .is_some_and(|(host, port)| entry.holds_host(&host, Some(port))),
        TargetKind::Address | TargetKind::AddressList => item
            .parse::<IpAddr>()
            .is_ok_and(|address| entry.holds_address(address)),
        TargetKind::Container => entry.holds_container(item),
        TargetKind::Url => false,
    }
}

#[cfg(test)]
mod tests;
