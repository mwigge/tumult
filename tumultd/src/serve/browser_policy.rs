//! What the daemon tells a browser about its answers: which scripts and
//! styles a page may use, who may frame it, and that no type is guessed.
//!
//! The pages of the web UI hold one inline script each, the start of
//! `SvelteKit`. A page names it by its SHA-256. The hash is taken from the
//! embedded page as it is served, not from the build of the UI: the
//! policy can not name another build than the one the binary holds, and
//! the policy is a header, since a `meta` element can not forbid framing.

use axum::http::header::{
    CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use sha2::{Digest, Sha256};

/// The policy of a page that is not of the web UI: a report, which holds
/// text of journals. It is styles and drawings in one file, so no script
/// runs and nothing is loaded. Krönika shows it in a frame.
const REPORT_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; \
     base-uri 'none'; form-action 'none'; frame-ancestors 'self'; sandbox";

/// The policy of `page`, a page of the web UI: its own scripts, and calls
/// to this daemon only. Charts write `style` attributes, so those are
/// allowed; a `style` element is not. A browser that does not know
/// `style-src-elem` falls back to `style-src`.
pub(super) fn of_ui_page(page: &[u8]) -> HeaderValue {
    let hashes: String = inline_scripts(&String::from_utf8_lossy(page))
        .into_iter()
        .map(|script| {
            let digest = Sha256::digest(script.as_bytes());
            format!(" 'sha256-{}'", STANDARD.encode(digest))
        })
        .collect();
    let policy = format!(
        "default-src 'none'; script-src 'self'{hashes}; \
         style-src 'self' 'unsafe-inline'; style-src-elem 'self'; \
         img-src 'self'; connect-src 'self'; frame-src 'self'; \
         form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
    );
    HeaderValue::from_str(&policy).expect("a policy is words, quotes and base64")
}

/// The text of each script of `page` that is in the page itself.
fn inline_scripts(page: &str) -> Vec<&str> {
    page.split("<script")
        .skip(1)
        .filter_map(|rest| {
            let (attributes, rest) = rest.split_once('>')?;
            let (script, _) = rest.split_once("</script>")?;
            (!attributes.contains("src=")).then_some(script)
        })
        .collect()
}

/// Add to `response` what every answer tells a browser. A page with no
/// policy of its own gets the one of a report: the strict one is the
/// default.
pub(super) async fn tell_the_browser(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if !is_page(headers) {
        return response;
    }
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    headers
        .entry(CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(REPORT_POLICY));
    response
}

/// Whether the answer with `headers` is HTML.
fn is_page(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"text/html"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_script_in_the_page_itself_is_an_inline_script() {
        let page = "<script src=\"/a.js\"></script><p>x</p>\
                    <script>one()</script><script type=\"module\">two()</script>";

        assert_eq!(inline_scripts(page), ["one()", "two()"]);
    }

    /// The digest of `alert('Hello, world.');` is the example of the CSP
    /// standard.
    #[test]
    fn the_policy_names_a_script_as_the_standard_does() {
        let policy = of_ui_page(b"<script>alert('Hello, world.');</script>");

        assert!(
            policy.to_str().unwrap().contains(
                "script-src 'self' 'sha256-qznLcsROx4GACP2dm0UCKCzCG+HiZ1guq6ZZDob/Tng=';"
            ),
            "{policy:?}"
        );
    }
}
