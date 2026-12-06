//! Webhook URL policy (SSRF guard) and payload signing — see the parent
//! module docs for the delivery semantics.

use hmac::{Hmac, KeyInit, Mac};

pub(super) fn env_flag(key: &str) -> bool {
    std::env::var(key).is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// The reason given when the address rule refuses a webhook.
pub(super) const LOCAL_REFUSED: &str =
    "loopback, private and link-local addresses are not allowed (TUMULTD_WEBHOOK_ALLOW_LOCAL=1 permits them)";

/// Validate a webhook URL against the SSRF policy (env-flag driven; see the
/// module docs). This checks the URL as written: the scheme, an address in
/// the URL and the `localhost` names. Other names are checked when a
/// delivery looks them up.
///
/// # Errors
/// Returns a human-readable reason when the URL is not acceptable.
pub fn validate_webhook_url(url: &str) -> Result<(), String> {
    validate_url_with(
        url,
        env_flag("TUMULTD_WEBHOOK_ALLOW_INSECURE"),
        env_flag("TUMULTD_WEBHOOK_ALLOW_LOCAL"),
    )
}

fn validate_url_with(url: &str, allow_insecure: bool, allow_local: bool) -> Result<(), String> {
    if url.chars().count() > 2_000 {
        return Err("url too long".into());
    }
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("invalid url: {e}"))?;
    match parsed.scheme() {
        "https" => {}
        "http" if allow_insecure => {}
        other => {
            return Err(format!(
                "scheme {other:?} not allowed: webhooks must be https (TUMULTD_WEBHOOK_ALLOW_INSECURE=1 permits http)"
            ));
        }
    }
    let host = parsed.host_str().ok_or("url must name a host")?;
    // url::Url keeps IPv6 brackets in host_str ("[::1]"); strip them before
    // the IP-literal check or v6 literals sail through as "hostnames".
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        if !allow_local && is_local(ip) {
            return Err(LOCAL_REFUSED.into());
        }
    }
    if !allow_local && is_localhost_name(bare) {
        return Err(LOCAL_REFUSED.into());
    }
    Ok(())
}

/// `localhost` and the names under it always mean this machine (RFC 6761).
/// The URL parser has lowercased the name already.
fn is_localhost_name(host: &str) -> bool {
    let name = host.strip_suffix('.').unwrap_or(host);
    name == "localhost" || name.ends_with(".localhost")
}

/// Loopback, unspecified, private, or link-local address.
pub(super) fn is_local(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_loopback() || v4.is_unspecified() || v4.is_private() || v4.is_link_local()
        }
        std::net::IpAddr::V6(v6) => {
            // An IPv4 address written as IPv6 (::ffff:a.b.c.d) is checked
            // as the IPv4 address it is.
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local(std::net::IpAddr::V4(v4));
            }
            if v6.is_loopback() || v6.is_unspecified() {
                return true;
            }
            let seg = v6.segments()[0];
            // fe80::/10 link-local; fc00::/7 unique-local.
            (seg & 0xffc0) == 0xfe80 || (seg & 0xfe00) == 0xfc00
        }
    }
}

/// Lowercase hex HMAC-SHA256 of `msg` under `key` — the value behind
/// `X-Tumult-Signature: sha256=<hex>`.
#[must_use]
pub fn hmac_sha256_hex(key: &str, msg: &str) -> String {
    let mut mac = <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(key.as_bytes())
        .expect("HMAC accepts any key length");
    mac.update(msg.as_bytes());
    let digest = mac.finalize().into_bytes();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(char::from(b"0123456789abcdef"[usize::from(b >> 4)]));
        out.push(char::from(b"0123456789abcdef"[usize::from(b & 0x0f)]));
    }
    out
}

/// Recommended receiver-side replay window for [`verify_v2`]: ±5 minutes,
/// which tolerates ordinary clock skew between daemon and receiver while
/// bounding how long a captured delivery can be replayed.
pub const REPLAY_TOLERANCE_S: u64 = 300;

/// Verify a timestamped delivery (the opt-in replay check behind
/// `X-Tumult-Timestamp` + `X-Tumult-Signature-V2`): `signature_v2` must
/// equal `sha256=<hmac-sha256(secret, "{timestamp_s}.{body}")>` and
/// `timestamp_s` must lie within [`REPLAY_TOLERANCE_S`] of `now_s`. A
/// tampered timestamp breaks the signature; a replayed delivery with a
/// stale timestamp fails the freshness check. Receivers that only verify
/// the body-only `X-Tumult-Signature` keep working unchanged.
#[must_use]
pub fn verify_v2(
    secret: &str,
    body: &str,
    timestamp_s: i64,
    signature_v2: &str,
    now_s: i64,
) -> bool {
    if timestamp_s.abs_diff(now_s) > REPLAY_TOLERANCE_S {
        return false;
    }
    let expected = format!(
        "sha256={}",
        hmac_sha256_hex(secret, &format!("{timestamp_s}.{body}"))
    );
    expected == signature_v2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_policy() {
        // https hostnames are always fine.
        assert!(validate_url_with("https://hooks.example.com/x", false, false).is_ok());
        // http needs the insecure opt-in.
        assert!(validate_url_with("http://hooks.example.com/x", false, false).is_err());
        assert!(validate_url_with("http://hooks.example.com/x", true, false).is_ok());
        // Other schemes are never allowed.
        assert!(validate_url_with("ftp://example.com/x", true, true).is_err());
        // Local IPs need the local opt-in.
        for local in [
            "https://127.0.0.1:8080/x",
            "https://[::1]/x",
            "https://169.254.169.254/latest",
            "https://192.168.1.10/x",
            "https://10.0.0.4/x",
            "https://[fe80::1]/x",
            "https://[fd00::1]/x",
        ] {
            assert!(validate_url_with(local, false, false).is_err(), "{local}");
            assert!(validate_url_with(local, false, true).is_ok(), "{local}");
        }
        // Garbage is rejected.
        assert!(validate_url_with("not-a-url", false, false).is_err());
    }

    #[test]
    fn the_localhost_names_are_refused_without_the_local_setting() {
        for url in [
            "https://localhost/x",
            "https://localhost./x",
            "https://LOCALHOST:8443/x",
            "https://hooks.localhost/x",
        ] {
            assert_eq!(
                validate_url_with(url, false, false),
                Err(LOCAL_REFUSED.to_string()),
                "{url}"
            );
            assert!(validate_url_with(url, false, true).is_ok(), "{url}");
        }
        // A name that only holds the word is an ordinary name.
        assert!(validate_url_with("https://localhost.example.com/x", false, false).is_ok());
        assert!(validate_url_with("https://mylocalhost.example/x", false, false).is_ok());
    }

    #[test]
    fn an_ipv4_address_written_as_ipv6_is_checked_as_ipv4() {
        for url in [
            "https://[::ffff:127.0.0.1]/x",
            "https://[::ffff:7f00:1]/x",
            "https://[::ffff:0.0.0.0]/x",
            "https://[::ffff:10.0.0.4]/x",
            "https://[::ffff:172.16.0.1]/x",
            "https://[::ffff:192.168.1.10]/x",
            "https://[::ffff:169.254.169.254]/x",
        ] {
            assert_eq!(
                validate_url_with(url, false, false),
                Err(LOCAL_REFUSED.to_string()),
                "{url}"
            );
            assert!(validate_url_with(url, false, true).is_ok(), "{url}");
        }
        // A public IPv4 address written as IPv6 stays allowed.
        assert!(validate_url_with("https://[::ffff:203.0.113.7]/x", false, false).is_ok());
    }

    #[test]
    fn hmac_matches_rfc4231_case2() {
        // RFC 4231 test case 2.
        assert_eq!(
            hmac_sha256_hex("Jefe", "what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn v2_verification_accepts_fresh_and_rejects_tampered_or_stale() {
        let body = "{\"event\":\"enqueued\"}";
        let now: i64 = 1_700_000_000;
        let sign = |ts: i64| format!("sha256={}", hmac_sha256_hex("s", &format!("{ts}.{body}")));

        // A fresh, correctly signed delivery verifies; small clock skew is
        // inside the window.
        assert!(verify_v2("s", body, now, &sign(now), now));
        let skewed = now - 299;
        assert!(verify_v2("s", body, skewed, &sign(skewed), now));

        // A tampered timestamp no longer matches the signature.
        assert!(!verify_v2("s", body, now + 1, &sign(now), now));
        // A replay outside the window fails freshness even when the
        // signature itself is genuine.
        let stale = now - REPLAY_TOLERANCE_S as i64 - 1;
        assert!(!verify_v2("s", body, stale, &sign(stale), now));
        // The wrong secret never verifies.
        assert!(!verify_v2("other", body, now, &sign(now), now));
    }
}
