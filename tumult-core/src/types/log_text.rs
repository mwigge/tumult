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

/// `address` as a log, a trace or the text of a plan shows it: a user, a query
/// and a fragment can be a secret, so `***` stands for each. Any other text,
/// such as the path of a load script, stays as it is.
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
    if user.is_empty() && more.is_empty() {
        return Cow::Borrowed(address);
    }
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
        ] {
            assert_eq!(shown_address(address), shown);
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
