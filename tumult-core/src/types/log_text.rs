//! The bound on text that reaches a log from outside the process: a
//! tool's stderr, an error a remote end worded, a name from telemetry.

use std::borrow::Cow;

/// The longest such value in a log event, in bytes.
pub const MAX_LOG_VALUE_LEN: usize = 512;

/// `text` fit for a log field: control characters (a newline that would
/// forge a second record, an escape that would recolour a terminal)
/// become spaces, and the rest is cut at the last whole character
/// inside [`MAX_LOG_VALUE_LEN`].
#[must_use]
pub fn bounded_log_text(text: &str) -> Cow<'_, str> {
    if text.len() <= MAX_LOG_VALUE_LEN && !text.chars().any(char::is_control) {
        return Cow::Borrowed(text);
    }
    let mut kept = String::with_capacity(text.len().min(MAX_LOG_VALUE_LEN));
    for c in text.chars() {
        let c = if c.is_control() { ' ' } else { c };
        if kept.len() + c.len_utf8() > MAX_LOG_VALUE_LEN {
            break;
        }
        kept.push(c);
    }
    Cow::Owned(kept)
}

/// How long a run of letters and digits is that looks like a key.
const KEY_LEN: usize = 16;

/// Whether `run`, letters and digits only, looks like a key: long, and with
/// both of them. A word has no digit, and a number no letter.
fn looks_like_a_key(run: &str) -> bool {
    run.len() >= KEY_LEN
        && run.bytes().any(|b| b.is_ascii_digit())
        && run.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Whether `text` holds a long run of letters and digits, as a key, a token or
/// a digest is.
#[must_use]
pub fn holds_a_key(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(looks_like_a_key)
}

/// `text`, such as the error of a tool, with each address in it as
/// [`shown_address`] shows it.
#[must_use]
pub fn shown_text(text: &str) -> Cow<'_, str> {
    if !text.contains("://") {
        return Cow::Borrowed(text);
    }
    let ends_one =
        |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '(' | ')');
    let shown = text
        .split_inclusive(ends_one)
        .flat_map(|part| {
            let end = part.trim_end_matches(ends_one);
            [shown_address(end), Cow::Borrowed(&part[end.len()..])]
        })
        .collect::<String>();
    Cow::Owned(shown)
}

/// `address` as a log, a trace or the text of a plan shows it: a user, a query,
/// a fragment and a part that looks like a key can be a secret, so `***` stands
/// for each. Any other text, such as the path of a load script, stays as it is.
#[must_use]
pub fn shown_address(address: &str) -> Cow<'_, str> {
    let Some((scheme, rest)) = address.split_once("://") else {
        return Cow::Borrowed(address);
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let (user, host) = match authority.rsplit_once('@') {
        Some((_, host)) => ("***@", host),
        None => ("", authority),
    };
    let (path, more) = match path.find(['?', '#']) {
        Some(at) => (&path[..=at], "***"),
        None => (path, ""),
    };
    if user.is_empty() && more.is_empty() && !holds_a_key(path) {
        return Cow::Borrowed(address);
    }
    let path: String = path
        .split_inclusive(|c: char| !c.is_ascii_alphanumeric())
        .flat_map(|part| {
            let run = part.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
            let run_shown = if looks_like_a_key(run) { "***" } else { run };
            [run_shown, &part[run.len()..]]
        })
        .collect();
    Cow::Owned(format!("{scheme}://{user}{host}{path}{more}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_text_is_logged_as_it_is() {
        assert!(matches!(
            bounded_log_text("connection refused (os error 111)"),
            Cow::Borrowed("connection refused (os error 111)")
        ));
    }

    #[test]
    fn an_address_is_shown_without_what_can_be_a_secret() {
        for (address, shown) in [
            ("http://shop.lab/health", "http://shop.lab/health"),
            ("http://shop.lab/a?token=x&b=c", "http://shop.lab/a?***"),
            ("http://shop.lab?x#y", "http://shop.lab?***"),
            ("https://shop.lab/a#x?y", "https://shop.lab/a#***"),
            ("http://u:p@shop.lab:80/a", "http://***@shop.lab:80/a"),
            ("http://u:p@shop.lab", "http://***@shop.lab"),
            ("http://shop.lab/a@b", "http://shop.lab/a@b"),
            ("load/checkout.js", "load/checkout.js"),
            (
                "https://hooks.lab/T0/8f14e45fceea167a5a36dedd4bea2543/x",
                "https://hooks.lab/T0/***/x",
            ),
            (
                "http://shop.lab/api/v1/internationalisation",
                "http://shop.lab/api/v1/internationalisation",
            ),
        ] {
            assert_eq!(shown_address(address), shown);
        }
    }

    #[test]
    fn a_key_is_long_and_has_letters_and_digits() {
        for (text, is_one) in [
            ("a8f5f167f44f4964", true),
            ("a8f5f167f44f496", false),
            ("token: a8f5f167f44f4964e6.", true),
            ("internationalisation", false),
            ("12345678901234567890", false),
            ("health-check-of-the-shop-2", false),
            ("3f2504e0-4f89-11d3-9a0c-0305e82c3301", false),
        ] {
            assert_eq!(holds_a_key(text), is_one, "{text}");
        }
    }

    #[test]
    fn each_address_in_a_text_is_shown_without_its_secrets() {
        for (text, shown) in [
            ("no address here?", "no address here?"),
            (
                "error for url (http://u:p@a.lab/b?c=d): refused",
                "error for url (http://***@a.lab/b?***): refused",
            ),
            (
                "'http://a.lab/x?y' and\n\"http://b.lab/z\"",
                "'http://a.lab/x?***' and\n\"http://b.lab/z\"",
            ),
        ] {
            assert_eq!(shown_text(text), shown);
        }
    }

    #[test]
    fn control_characters_in_logged_text_become_spaces() {
        assert_eq!(
            bounded_log_text("down\nlevel=INFO forged\u{1b}[31m"),
            "down level=INFO forged [31m"
        );
    }

    #[test]
    fn logged_text_is_cut_at_a_whole_character_inside_the_bound() {
        let long = "é".repeat(MAX_LOG_VALUE_LEN);
        let kept = bounded_log_text(&long);
        assert_eq!(kept.len(), MAX_LOG_VALUE_LEN);
        assert!(kept.chars().all(|c| c == 'é'));
    }
}
