//! The known name that a mistyped one is probably meant to be.

/// The name of `known` that is nearest to `written`, when it is near enough
/// to be a typing error: one wrong character in a short name, a third of a
/// long one at most. `None` when no name is near, so a message never sends
/// its reader to a name that is unlike theirs.
#[must_use]
pub fn nearest<'a>(written: &str, known: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    // Every plugin of Tumult shares this start: it makes no two names near.
    let own = written.strip_prefix("tumult-").unwrap_or(written);
    let most = (own.chars().count() / 3).max(1);
    known
        .into_iter()
        .map(|name| (strsim::damerau_levenshtein(written, name), name))
        .filter(|(distance, _)| *distance <= most)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, name)| name)
}

/// `Did you mean 'name'? ` for the [`nearest`] name, else nothing.
#[must_use]
pub fn did_you_mean<'a>(written: &str, known: impl IntoIterator<Item = &'a str>) -> String {
    nearest(written, known).map_or_else(String::new, |name| format!("Did you mean '{name}'? "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typing_error_finds_the_name_it_was_meant_to_be() {
        let known = ["title", "method", "rollbacks"];

        assert_eq!(nearest("methods", known), Some("method"));
        assert_eq!(nearest("rolbacks", known), Some("rollbacks"));
        assert_eq!(did_you_mean("titel", known), "Did you mean 'title'? ");
    }

    #[test]
    fn the_nearest_of_two_near_names_is_the_one_named() {
        assert_eq!(nearest("probee", ["prober", "probes"]), Some("prober"));
        assert_eq!(nearest("pauses", ["paused", "pauses"]), Some("pauses"));
    }

    #[test]
    fn a_name_unlike_every_known_one_gets_no_guess() {
        assert_eq!(nearest("widget", ["title", "method"]), None);
        assert_eq!(nearest("ab", ["cd"]), None);
        assert_eq!(nearest("ab", ["ac"]), Some("ac"));
        assert_eq!(did_you_mean("widget", ["title"]), "");
        assert_eq!(nearest("tumult-nope", ["tumult-hold", "tumult-net"]), None);
        assert_eq!(nearest("tumult-htp", ["tumult-http"]), Some("tumult-http"));
    }
}
