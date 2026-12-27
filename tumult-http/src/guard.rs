//! A client that connects only to an address its caller judged. A step of
//! `tumult-http` and a connector to another tool use the same code, each
//! with its own rules on addresses.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use url::{Host, Url};

/// Looks a name up. A test gives its own, so no test reaches a real name
/// server.
#[async_trait::async_trait]
pub trait Resolve: Send + Sync {
    /// The addresses of `host`.
    ///
    /// # Errors
    ///
    /// Returns the error of the lookup.
    async fn lookup(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>>;
}

/// The resolver of the system.
pub struct SystemResolver;

#[async_trait::async_trait]
impl Resolve for SystemResolver {
    async fn lookup(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
        let found = tokio::net::lookup_host((host, port)).await?;
        Ok(found.map(|address| address.ip()).collect())
    }
}

/// Why there is no client for a URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoClient<R> {
    /// The rules of the caller refuse an address of the host.
    Refused(R),
    /// The URL has no host or no port.
    UrlNotValid,
    /// The name of the host could not be looked up.
    NameNotFound,
    /// The name of the host has no address.
    NoAddress,
    /// The client could not be made.
    NotMade,
}

/// A client that connects to the host of `url` only at the addresses that
/// `judge` takes: the host is looked up once here, every address is judged,
/// and the client looks up no name itself. One refused address refuses the
/// request. The client uses no proxy and follows no redirect; `builder`
/// holds its time limits.
///
/// # Errors
///
/// Returns why there is no client.
pub async fn client_at_judged<R: Send>(
    url: &Url,
    builder: reqwest::ClientBuilder,
    resolver: &dyn Resolve,
    judge: impl Fn(IpAddr) -> Result<(), R> + Send + Sync,
) -> Result<reqwest::Client, NoClient<R>> {
    let port = url.port_or_known_default().ok_or(NoClient::UrlNotValid)?;
    let mut builder = builder
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(NoLookup));
    match url.host() {
        Some(Host::Domain(name)) => {
            let addresses = judged_addresses(name, port, resolver, judge).await?;
            builder = builder.resolve_to_addrs(name, &addresses);
        }
        Some(Host::Ipv4(v4)) => judge(IpAddr::V4(v4)).map_err(NoClient::Refused)?,
        Some(Host::Ipv6(v6)) => judge(IpAddr::V6(v6)).map_err(NoClient::Refused)?,
        None => return Err(NoClient::UrlNotValid),
    }
    builder.build().map_err(|_| NoClient::NotMade)
}

/// The addresses of `name`, looked up once, each judged.
async fn judged_addresses<R: Send>(
    name: &str,
    port: u16,
    resolver: &dyn Resolve,
    judge: impl Fn(IpAddr) -> Result<(), R> + Send + Sync,
) -> Result<Vec<SocketAddr>, NoClient<R>> {
    let found = resolver
        .lookup(name, port)
        .await
        .map_err(|_| NoClient::NameNotFound)?;
    if found.is_empty() {
        return Err(NoClient::NoAddress);
    }
    for address in &found {
        judge(*address).map_err(NoClient::Refused)?;
    }
    Ok(found
        .into_iter()
        .map(|address| SocketAddr::new(address, port))
        .collect())
}

/// At most the first `cap` bytes of the body of `response`.
///
/// # Errors
///
/// Returns the error of a body that ends too soon or comes too late.
pub async fn read_at_most(
    response: &mut reqwest::Response,
    cap: usize,
) -> Result<Vec<u8>, reqwest::Error> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        let room = cap - body.len();
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if body.len() == cap {
            break;
        }
    }
    Ok(body)
}

/// The resolver of the client: it looks up nothing, so the client
/// connects only to the addresses it was given.
struct NoLookup;

impl reqwest::dns::Resolve for NoLookup {
    fn resolve(&self, _name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async {
            Err::<reqwest::dns::Addrs, _>("a name is looked up once, before the request".into())
        })
    }
}
