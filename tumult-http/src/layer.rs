//! Where a request looks from, by the path of its URL.

use tumult_plugin::Layer;

/// The last part of a path where a service, or a tool beside it, reports on
/// the service itself. No user asks for these.
const REPORTS: [&str; 7] = [
    "health", "healthz", "ready", "readyz", "live", "livez", "metrics",
];

/// The rule in words, for a list of functions that has no URL.
pub(crate) const NOTE: &str =
    "Outside, or Told when the path ends in health, healthz, ready, readyz, live, livez or \
     metrics";

/// The layer of a request to `url`: grey for a path that ends in one of
/// [`REPORTS`], else black. `None` while the end of the path is a `${...}`
/// that nothing filled in yet.
pub(crate) fn of_url(url: &str) -> Option<Layer> {
    let address = url.split(['?', '#']).next().unwrap_or_default();
    let address = address
        .split_once("://")
        .map_or(address, |(_, after_scheme)| after_scheme)
        .trim_end_matches('/');
    let (before, last) = address.rsplit_once('/').unwrap_or((address, ""));
    let end = if last.is_empty() { before } else { last };
    if end.contains("${") {
        return None;
    }
    if REPORTS.contains(&last) {
        return Some(Layer::Grey);
    }
    Some(Layer::Black)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_looks_from_where_its_url_says() {
        use tumult_plugin::native::{NativeArgs, NativeExecutor as _};
        let to = |url: &str| NativeArgs::from([("url".to_string(), url.into())]);
        let http = crate::HttpExecutor;

        assert_eq!(
            http.layer("check", &to("http://shop/health")),
            Some(Layer::Grey)
        );
        assert_eq!(
            http.layer("check", &to("http://shop/pay")),
            Some(Layer::Black)
        );
        assert_eq!(http.layer("check", &NativeArgs::new()), None);
        assert_eq!(http.layer_note("check"), Some(NOTE));
    }

    #[test]
    fn a_path_where_the_service_reports_on_itself_is_told() {
        for path in REPORTS {
            for url in [
                format!("http://shop:8080/{path}"),
                format!("http://shop/api/{path}/"),
                format!("https://shop/{path}?full=1"),
                format!("https://shop/{path}#top"),
                format!("${{base}}/{path}"),
            ] {
                assert_eq!(of_url(&url), Some(Layer::Grey), "{url}");
            }
        }
    }

    #[test]
    fn any_other_path_is_what_a_user_asks_for() {
        for url in [
            "http://shop:8080/checkout",
            "http://shop",
            "http://shop/",
            "http://health",
            "http://metrics:9090/",
            "http://shop/health/history",
            "http://shop/healthy",
            "http://shop/search?back=/health",
            "${base}/checkout",
        ] {
            assert_eq!(of_url(url), Some(Layer::Black), "{url}");
        }
    }

    #[test]
    fn a_path_that_is_not_filled_in_is_not_guessed() {
        for url in [
            "${url}",
            "http://${shop}",
            "http://shop/${path}",
            "${base}/${path}/",
        ] {
            assert_eq!(of_url(url), None, "{url}");
        }
    }

    #[test]
    fn the_rule_in_words_names_each_path() {
        for path in REPORTS {
            assert!(NOTE.contains(path), "{path}");
        }
    }
}
