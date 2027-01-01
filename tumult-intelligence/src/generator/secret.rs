//! The secrets that the registered steps give, by their names. A draft takes
//! the reference of a step to a declared secret, such as
//! `${secrets.db.password}`, with the address of that same step. No value of
//! a secret is kept: one that is written out is known as such and dropped.

use std::collections::BTreeMap;

use indexmap::IndexMap;
use tumult_core::engine::is_a_plain_name;
use tumult_core::types::SecretValue;

use super::draft::SetArgument;
use super::refusal::Refusal;
use crate::sanitise::lake_text;

/// The secrets of an experiment, as its file declares them.
pub(super) type Declared = IndexMap<String, IndexMap<String, SecretValue>>;

/// A whole reference to a secret that its experiment declares.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Reference {
    group: String,
    key: String,
    from: ReadFrom,
}

/// Where a secret is read when the run starts, by its name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ReadFrom {
    Variable(String),
    File(String),
}

impl Reference {
    /// The reference that `value` is, and nothing beside it, to an entry of
    /// `declared`. `None` also for a variable whose name holds more than
    /// letters, digits and `_`, as an admin copies it into a command, and for a
    /// path that a page would show otherwise than it is, or a run would fill in.
    fn read(value: &str, declared: &Declared) -> Option<Self> {
        let inner = value.strip_prefix("${secrets.")?.strip_suffix('}')?;
        let (group, key) = inner.split_once('.')?;
        if !(is_a_plain_name(group) && is_a_plain_name(key)) {
            return None;
        }
        let from = match declared.get(group)?.get(key)? {
            SecretValue::Env { key } => {
                let is_plain = is_a_plain_name(key) && !key.contains('-');
                is_plain.then(|| ReadFrom::Variable(key.clone()))?
            }
            SecretValue::File { path } => {
                let path = path.to_str()?;
                let (_, hides_something) = lake_text(path);
                let is_plain = !hides_something && !path.contains("${");
                is_plain.then(|| ReadFrom::File(path.to_string()))?
            }
        };
        Some(Self {
            group: group.to_string(),
            key: key.to_string(),
            from,
        })
    }

    /// The reference as a step holds it.
    pub(super) fn written(&self) -> String {
        format!("${{secrets.{}.{}}}", self.group, self.key)
    }

    fn declaration(&self) -> SecretValue {
        match &self.from {
            ReadFrom::Variable(name) => SecretValue::Env { key: name.clone() },
            ReadFrom::File(path) => SecretValue::File { path: path.into() },
        }
    }
}

/// How a registered step gives a secret. It never holds the secret.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Given {
    Reference(Reference),
    /// The secret itself is in the step.
    WrittenOut,
    /// With a placeholder that is no reference to a declared secret alone.
    Otherwise,
}

impl Given {
    pub(super) fn read(value: &str, declared: &Declared) -> Self {
        match Reference::read(value, declared) {
            Some(reference) => Self::Reference(reference),
            None if value.contains("${") => Self::Otherwise,
            None => Self::WrittenOut,
        }
    }
}

/// The secrets that one step sends to its one server.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Sent {
    /// Whether the step works inside the container of its server.
    pub(super) in_the_container: bool,
    /// By the name of the argument.
    pub(super) given: BTreeMap<String, Given>,
    /// The definition of the step.
    pub(super) source: String,
}

impl Sent {
    pub(super) fn has_a_reference(&self) -> bool {
        let is_one = |given: &Given| matches!(given, Given::Reference(_));
        self.given.values().any(is_one)
    }

    /// The reference that `set` is, when a step of a draft sets it.
    fn reference_of(&self, set: &SetArgument) -> Option<&Reference> {
        match self.given.get(&set.name)? {
            Given::Reference(reference) if reference.written() == set.value => Some(reference),
            _ => None,
        }
    }

    /// The declarations of the secrets that `set`, the arguments of a draft,
    /// refer to.
    pub(super) fn declarations_of<'s>(
        &self,
        set: impl Iterator<Item = &'s SetArgument>,
    ) -> Declared {
        let mut declared = Declared::new();
        for reference in set.filter_map(|argument| self.reference_of(argument)) {
            let group = declared.entry(reference.group.clone()).or_default();
            group.insert(reference.key.clone(), reference.declaration());
        }
        declared
    }
}

/// Where the guide is that shows how an experiment reads a secret.
const GUIDE: &str = "https://tumult.rs/guides/variables-and-secrets.html shows how";

/// Why a draft can not set the secret `argument`, which the registered steps
/// give as `given`, or in another step than the one of the address.
pub(super) fn not_taken(argument: &str, given: Option<&Given>) -> Refusal {
    match given {
        Some(Given::WrittenOut) => Refusal::new(
            format!(
                "it needs {argument}, which a step of its experiment has written out, and Tumult \
                 does not copy a password"
            ),
            format!(
                "Move it to a variable. Name the variable in the block secrets of the experiment, \
                 write ${{secrets.<group>.<name>}} in the step, and register it again. {GUIDE}"
            ),
        ),
        Some(Given::Otherwise) => Refusal::new(
            format!(
                "it needs {argument}, which a step of its experiment does not take from a declared \
                 secret alone"
            ),
            format!(
                "Write ${{secrets.<group>.<name>}} alone in the step, and name its variable or its \
                 file in the block secrets of the experiment. {GUIDE}"
            ),
        ),
        Some(Given::Reference(_)) | None => Refusal::new(
            format!("it needs {argument}, and the step that gives the address does not give it"),
            format!("Give the address, the user and {argument} in one step of its experiment"),
        ),
    }
}
