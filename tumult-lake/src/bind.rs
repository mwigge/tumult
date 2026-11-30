//! Values bound to the placeholders of a statement.
//!
//! A value from a request, a row or a file reaches a statement as a bound
//! parameter, never as part of its text. A function that puts a value in a
//! statement asks [`Binds`] for its placeholder, `$1`, `$2`, and so on.
//! The statement then runs with [`Binds::params`]. Each placeholder names
//! its value, so the parts of a statement can be joined in any order.

/// The texts of one statement, in the order of their `$n` placeholders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Binds(Vec<String>);

impl Binds {
    /// No values yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Bind the text `value`, and give the placeholder that reads it.
    pub fn text(&mut self, value: &str) -> String {
        self.0.push(value.to_string());
        format!("${}", self.0.len())
    }

    /// The values, to run the statement with.
    #[must_use]
    pub fn params(&self) -> &[String] {
        &self.0
    }
}

/// A statement with the values of its `$n` placeholders. Its text is the
/// statement as a SQL corpus keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    /// The text, with a placeholder where each value goes.
    pub sql: String,
    /// The values of the placeholders.
    pub binds: Binds,
}

impl AsRef<str> for Bound {
    fn as_ref(&self) -> &str {
        &self.sql
    }
}

/// The pattern of an `ILIKE ... ESCAPE '\'` that is `text` and nothing
/// else: a `%`, a `_` or a `\` in it matches only itself.
#[must_use]
pub fn like_exact(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// The pattern of an `ILIKE ... ESCAPE '\'` that holds `text` anywhere, as
/// [`like_exact`] reads it.
#[must_use]
pub fn like_contains(text: &str) -> String {
    format!("%{}%", like_exact(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_value_gets_the_next_placeholder() {
        let mut binds = Binds::new();
        assert_eq!(binds.text("a"), "$1");
        assert_eq!(binds.text("it's"), "$2");
        assert_eq!(binds.params(), ["a", "it's"]);
    }

    #[test]
    fn a_bound_statement_reads_as_its_text() {
        let mut binds = Binds::new();
        let id = binds.text("run-1");
        let bound = Bound {
            sql: format!("SELECT * FROM runs WHERE id = {id}"),
            binds,
        };
        let text: &str = bound.as_ref();
        assert_eq!(text, "SELECT * FROM runs WHERE id = $1");
    }

    #[test]
    fn a_like_pattern_matches_wildcards_and_the_escape_as_themselves() {
        assert_eq!(like_exact(r"50%_a\b"), r"50\%\_a\\b");
        assert_eq!(like_contains("o'neil_"), r"%o'neil\_%");
        assert_eq!(like_exact("plain"), "plain");
    }
}
