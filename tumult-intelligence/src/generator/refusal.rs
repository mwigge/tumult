//! Why there is no draft of a test, in two parts that belong together: what is
//! missing, and what a person does about it.

use std::fmt;

use serde::{Serialize, Serializer};

/// What to do about a test that only a person can write.
const BY_HAND: &str = "Write this test yourself. The page Author shows what fits the service";

/// Why there is no draft. In JSON and as text it is one line with both parts.
/// Of two, the smaller one is the one that a small change of an experiment
/// mends.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Refusal {
    /// Whether only a person can write the test.
    by_hand: bool,
    /// What is missing, with no full stop.
    pub why: String,
    /// What a person does about it, with no full stop.
    pub what_to_do: String,
}

impl Refusal {
    /// `why`, which `what_to_do` mends.
    pub fn new(why: impl Into<String>, what_to_do: impl Into<String>) -> Self {
        Self {
            by_hand: false,
            why: why.into(),
            what_to_do: what_to_do.into(),
        }
    }

    /// `why`, which leaves the test to a person, who does `what_to_do`.
    pub(super) fn yourself(why: impl Into<String>, what_to_do: impl Into<String>) -> Self {
        Self {
            by_hand: true,
            ..Self::new(why, what_to_do)
        }
    }

    /// The same advice for `why`, which has this reason in it.
    pub(super) fn because(&self, why: String) -> Self {
        Self {
            why,
            ..self.clone()
        }
    }
}

/// A reason that nothing but a test by hand answers.
impl From<String> for Refusal {
    fn from(why: String) -> Self {
        Self::yourself(why, BY_HAND)
    }
}

impl From<&str> for Refusal {
    fn from(why: &str) -> Self {
        why.to_string().into()
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. {}", self.why, self.what_to_do)
    }
}

impl Serialize for Refusal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_that_a_small_change_mends_comes_before_one_that_leaves_it_to_a_person() {
        let by_hand = Refusal::from("a secret");
        let mended = Refusal::new("no host", "Name the host");

        assert_eq!(
            [&by_hand, &mended].into_iter().min(),
            Some(&mended),
            "by the letters it would be the other one"
        );
        assert_eq!(mended.to_string(), "no host. Name the host");
        assert_eq!(serde_json::json!(mended), "no host. Name the host");
    }
}
