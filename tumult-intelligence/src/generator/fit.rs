//! The fit table: which tool functions apply to which kind of target.
//!
//! A script plugin says it in its manifest: each action and probe that the
//! generator may offer has a `fits` list of target classes. A native plugin
//! has no manifest file, so the same is said for it in `table.toon` of this
//! module, with the node property each argument takes. `table.toon` also
//! holds the healthy value of each probe that fits, and the functions the
//! generator never offers, each with its reason. A test checks that every
//! bundled function is in exactly one of these places.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use tumult_core::types::Tolerance;
use tumult_plugin::discovery::DiscoveredPlugin;
use tumult_plugin::manifest::{ArgumentType, ScriptArgument, ScriptPluginManifest, TargetKind};
use tumult_plugin::native::NativeExecutorRegistry;

use super::alerts::{symptoms_of, Symptom};

/// The data of the fit table that no manifest holds.
const TABLE: &str = include_str!("table.toon");

/// A kind of target that a tool function can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TargetClass {
    /// A `PostgreSQL` server.
    Postgres,
    /// A `MySQL` or `MariaDB` server.
    Mysql,
    /// A Redis server.
    Redis,
    /// A Kafka broker.
    KafkaBroker,
    /// A container that the node names.
    Container,
    /// A Kubernetes workload.
    K8sWorkload,
    /// A service that answers HTTP.
    HttpService,
    /// A host. The generator offers no fault of its own for it: each
    /// acts on the machine that runs Tumult.
    Host,
}

impl TargetClass {
    /// Every class, in the order the generator prefers a probe of it: the
    /// most specific first.
    pub const ALL: [Self; 8] = [
        Self::Postgres,
        Self::Mysql,
        Self::Redis,
        Self::KafkaBroker,
        Self::K8sWorkload,
        Self::HttpService,
        Self::Container,
        Self::Host,
    ];

    /// The name of the class, as a manifest writes it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
            Self::Redis => "redis",
            Self::KafkaBroker => "kafka-broker",
            Self::Container => "container",
            Self::K8sWorkload => "k8s-workload",
            Self::HttpService => "http-service",
            Self::Host => "host",
        }
    }

    /// What a person calls a target of the class.
    pub(super) fn in_words(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL database",
            Self::Mysql => "MySQL database",
            Self::Redis => "Redis server",
            Self::KafkaBroker => "Kafka broker",
            Self::Container => "container",
            Self::K8sWorkload => "Kubernetes workload",
            Self::HttpService => "HTTP service",
            Self::Host => "host",
        }
    }

    /// The class of the name `name`.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.as_str() == name)
    }
}

/// A property of a target node that a step argument can take its value
/// from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    /// A host name or an address, without a port.
    Host,
    /// `host:port`.
    HostPort,
    /// One address.
    Address,
    /// Addresses with commas between them.
    AddressList,
    /// The name of a container.
    Container,
    /// An `http` or `https` URL.
    Url,
    /// A Kubernetes namespace.
    Namespace,
    /// The port of [`Property::Host`].
    Port,
    /// The name of a database.
    Database,
    /// The name of a Kubernetes object, such as a deployment.
    Name,
    /// The labels of the pods of a Kubernetes workload, such as `app=web`.
    Selector,
    /// The name of a table of [`Property::Database`].
    Table,
}

impl Property {
    /// The property a target argument of `kind` takes.
    #[must_use]
    pub fn of_target(kind: TargetKind) -> Self {
        match kind {
            TargetKind::Host => Self::Host,
            TargetKind::HostPort => Self::HostPort,
            TargetKind::Address => Self::Address,
            TargetKind::AddressList => Self::AddressList,
            TargetKind::Container => Self::Container,
            TargetKind::Url => Self::Url,
            TargetKind::Namespace => Self::Namespace,
        }
    }

    /// The name of the property, as the table writes it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::HostPort => "host_port",
            Self::Address => "address",
            Self::AddressList => "address_list",
            Self::Container => "container",
            Self::Url => "url",
            Self::Namespace => "namespace",
            Self::Port => "port",
            Self::Database => "database",
            Self::Name => "name",
            Self::Selector => "selector",
            Self::Table => "table",
        }
    }

    /// Whether the property names the target itself, and not a part of it
    /// such as its port or its database.
    #[must_use]
    pub fn names_the_target(self) -> bool {
        !matches!(self, Self::Port | Self::Database | Self::Table)
    }
}

/// Whether a function is a fault or a probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionKind {
    Action,
    Probe,
}

/// Where the value of one argument of a function comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArgumentSource {
    /// The name, exactly as the function declares it.
    pub name: String,
    /// Whether a step must give it.
    pub required: bool,
    /// The property of the node it takes, when it names the target or a
    /// part of it.
    pub from: Option<Property>,
    /// The value a rule of the table sets, for a required argument that
    /// names no target.
    pub value: Option<String>,
    /// The value the manifest gives when a step sets none.
    pub default: Option<String>,
    /// It holds a password or a key: the generator sets it only by the name
    /// of a declared secret, never to a value.
    pub secret: bool,
    /// It says how the target is reached and names no part of it, as a user
    /// or a container runtime does: see `reached_with`. A draft takes it as
    /// the registered steps give it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reaches: bool,
    /// The declaration of a script argument, to check a value.
    #[serde(skip)]
    pub declared: Option<ScriptArgument>,
    /// How a caller may set it in a draft; `None` when no caller may.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub may_set: Option<MaySet>,
}

/// An argument of a fault that a caller may set in a draft: how hard or how
/// long the fault acts, and never what it acts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MaySet {
    /// The name, as a caller gives it.
    pub name: String,
    /// The kind of value in words, such as `whole number`.
    pub kind: &'static str,
    /// What the fault takes when no one sets it.
    pub default: Option<String>,
    /// The lowest and the highest value, for a number.
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// What it means.
    pub means: String,
}

/// One function the generator may offer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FitEntry {
    pub plugin: String,
    pub function: String,
    pub kind: FunctionKind,
    /// The classes of target it applies to.
    pub fits: BTreeSet<TargetClass>,
    /// Each argument it declares, sorted by name.
    pub arguments: Vec<ArgumentSource>,
    /// For a probe: what it answers when the target is healthy.
    pub healthy: Option<Tolerance>,
    /// It is a function of a native plugin.
    pub native: bool,
    /// For a fault: how it ends. A fault with none is never offered.
    pub ending: Option<Ending>,
    /// For a fault that takes the target down by design: for how long.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outage: Option<Outage>,
    /// For a fault whose step returns at once: the seconds it goes on after
    /// that. The method waits for its end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goes_on_for_s: Option<i64>,
}

/// The seconds that a look of the guard waits for an answer of a target that
/// is to be down, so it looks more often than a probe that waits.
pub(super) const LOOK_S: f64 = 2.0;

/// The seconds of the shortest outage that a look sees for sure. A look fails
/// when the target is down for all the time it waits, the one before it can
/// have started just before the outage, and a second is for the steps.
pub(super) fn shortest_outage_s() -> i64 {
    const FOR_THE_STEPS_S: f64 = 1.0;
    let interval = tumult_core::runner::SamplingConfig::default().interval;
    #[allow(clippy::cast_possible_truncation)] // some seconds
    let seconds = (LOOK_S + interval.as_secs_f64() + FOR_THE_STEPS_S).ceil() as i64;
    seconds
}

/// The planned outage of a fault that makes the probe of its target fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outage {
    /// How long the target is down.
    pub lasts: Lasts,
    /// The seconds the target gets to answer again after that.
    pub back_within_s: i64,
}

/// How long a target is down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lasts {
    /// These seconds: then the method undoes the fault. Each probe fails at
    /// once meanwhile.
    Held(i64),
    /// As long as the argument `argument` of the fault says, of which
    /// `in_a_second` are one second. The target answers no probe meanwhile,
    /// so each one waits for its time limit.
    Hangs { argument: String, in_a_second: i64 },
}

/// How a fault ends, so the target is as it was before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "by")]
pub enum Ending {
    /// It ends by itself; `after` says when, such as `after its duration,
    /// 30 s by default`, and `killed` why it still ends when its step is
    /// killed midway, such as `the server lifts it on its own timer`.
    Itself { after: String, killed: String },
    /// It lasts until the rollback of the draft runs `undo`, with the
    /// arguments of the fault it declares and the values of `set`.
    Rollback {
        undo: String,
        #[serde(default)]
        set: Vec<UndoValue>,
    },
}

/// A value the rollback sets, such as `if_not: ok`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoValue {
    pub name: String,
    pub value: String,
}

impl FitEntry {
    /// `plugin::function`.
    #[must_use]
    pub fn id(&self) -> String {
        format!("{}::{}", self.plugin, self.function)
    }

    /// The arguments a caller may set in a draft.
    pub fn may_set(&self) -> impl Iterator<Item = &MaySet> {
        self.arguments.iter().filter_map(|a| a.may_set.as_ref())
    }

    /// Whether it applies to a target of any of `classes`.
    #[must_use]
    pub fn applies_to(&self, classes: &BTreeSet<TargetClass>) -> bool {
        !self.fits.is_disjoint(classes)
    }
}

/// A function the generator never offers, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeverOffered {
    pub plugin: String,
    pub function: String,
    pub reason: String,
}

/// Why the fit table could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TableError {
    /// A manifest or the table names a class that does not exist.
    #[error("{function} fits {class}, which is no target class")]
    UnknownClass { function: String, class: String },
    /// The table names a function that no plugin has.
    #[error("the fit table names {function}, which no plugin has")]
    UnknownFunction { function: String },
    /// The table names an argument the function does not declare.
    #[error("the fit table sets {argument} of {function}, which it does not declare")]
    UnknownArgument { function: String, argument: String },
    /// The table lets a caller set an argument that could name a target, a
    /// secret, a path or a program.
    #[error("the fit table lets a caller set {argument} of {function}, which is no number and no yes or no")]
    NotToSet { function: String, argument: String },
    /// The data could not be read.
    #[error("{0}")]
    Unreadable(String),
}

/// The fit table of a catalog.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FitTable {
    /// The functions that fit some class, sorted by plugin and function.
    pub entries: Vec<FitEntry>,
    /// The functions never offered, sorted by plugin and function.
    pub never: Vec<NeverOffered>,
    /// The functions of the catalog with no `fits` and not on the list of
    /// [`Self::never`]. Empty for the bundled plugins: a test checks it.
    pub unplaced: Vec<String>,
    /// Which kind of alert leads to which of the faults.
    pub symptoms: Vec<Symptom>,
}

/// The part of a manifest the fit table reads.
#[derive(Debug, Default, Deserialize)]
struct FitsOf {
    #[serde(default)]
    actions: Vec<Fits>,
    #[serde(default)]
    probes: Vec<Fits>,
}

#[derive(Debug, Deserialize)]
struct Fits {
    name: String,
    #[serde(default)]
    fits: Vec<String>,
}

/// The data of `table.toon`.
#[derive(Debug, Deserialize)]
struct Table {
    native: Vec<NativeFit>,
    /// The values of required arguments that name no target.
    #[serde(default)]
    values: Vec<ValueRow>,
    healthy: Vec<Healthy>,
    #[serde(default)]
    ends: Vec<EndRow>,
    #[serde(default)]
    may_set: Vec<MaySetRow>,
    never: Vec<NeverOffered>,
}

/// An argument that a caller may set in a draft, as the table writes it.
/// The range is inside the one of the manifest: the fault still acts, and
/// it ends well before its step is stopped.
#[derive(Debug, Deserialize)]
struct MaySetRow {
    plugin: String,
    function: String,
    argument: String,
    #[serde(default)]
    min: Option<i64>,
    #[serde(default)]
    max: Option<i64>,
    means: String,
}

/// A value the table gives an argument of a script function.
#[derive(Debug, Deserialize)]
struct ValueRow {
    plugin: String,
    function: String,
    argument: String,
    value: String,
}

/// How one fault ends, as the table writes it, and how long its target is
/// down: `down_for_s`, or as long as the argument `hangs_for` says.
#[derive(Debug, Deserialize)]
struct EndRow {
    plugin: String,
    function: String,
    by: String,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    killed: Option<String>,
    #[serde(default)]
    undo: Option<String>,
    #[serde(default)]
    set: Vec<UndoValue>,
    #[serde(default)]
    down_for_s: Option<i64>,
    #[serde(default)]
    hangs_for: Option<String>,
    #[serde(default)]
    in_a_second: Option<i64>,
    #[serde(default)]
    back_within_s: Option<i64>,
    #[serde(default)]
    goes_on_for_s: Option<i64>,
}

/// How a fault ends, the outage it plans, and how long it goes on after its
/// step.
type Ends = (Ending, Option<Outage>, Option<i64>);

impl EndRow {
    /// The outage of the row: a fault that a rollback undoes is held, and one
    /// that ends by itself hangs its target.
    fn outage(&self, id: &str) -> Result<Option<Outage>, TableError> {
        let lasts = match (self.down_for_s, &self.hangs_for, self.in_a_second) {
            (None, None, None) if self.back_within_s.is_none() => return Ok(None),
            (Some(seconds), None, None) if self.undo.is_some() => Some(Lasts::Held(seconds)),
            (None, Some(argument), Some(in_a_second)) if self.undo.is_none() && in_a_second > 0 => {
                Some(Lasts::Hangs {
                    argument: argument.clone(),
                    in_a_second,
                })
            }
            _ => None,
        };
        lasts
            .zip(self.back_within_s)
            .map(|(lasts, back_within_s)| {
                Some(Outage {
                    lasts,
                    back_within_s,
                })
            })
            .ok_or_else(|| {
                TableError::Unreadable(format!(
                    "the outage of {id} is `down_for_s` with a rollback, or `hangs_for` and \
                     `in_a_second` without one, and `back_within_s`"
                ))
            })
    }

    fn ending(self) -> Result<((String, String), Ends), TableError> {
        let id = format!("{}::{}", self.plugin, self.function);
        let outage = self.outage(&id)?;
        let goes_on_for_s = self.goes_on_for_s;
        let ending = match (self.by.as_str(), self.after, self.undo, self.killed) {
            ("itself", Some(after), None, Some(killed)) => Ending::Itself { after, killed },
            ("rollback", None, Some(undo), None) => Ending::Rollback {
                undo,
                set: self.set,
            },
            _ => {
                return Err(TableError::Unreadable(format!(
                    "the ending of {id} is by itself with `after` and `killed`, or by rollback with `undo`"
                )))
            }
        };
        Ok((
            (self.plugin, self.function),
            (ending, outage, goes_on_for_s),
        ))
    }
}

#[derive(Debug, Deserialize)]
struct NativeFit {
    plugin: String,
    function: String,
    fits: Vec<String>,
    arguments: Vec<NativeSource>,
}

#[derive(Debug, Deserialize)]
struct NativeSource {
    name: String,
    #[serde(default)]
    from: Option<Property>,
    #[serde(default)]
    value: Option<String>,
    /// A step of a draft must give it, also when the function takes another
    /// argument in its place.
    #[serde(default)]
    required: bool,
}

#[derive(Debug, Deserialize)]
struct Healthy {
    plugin: String,
    function: String,
    answer: Tolerance,
}

impl FitTable {
    /// The fit table of the bundled script plugins and the native plugins
    /// of the runner.
    ///
    /// # Errors
    ///
    /// As [`Self::of`].
    pub fn bundled() -> Result<Self, TableError> {
        let mut table = Self::of(
            &tumult_plugin::discovery::bundled().plugins,
            tumult_exec::native_registry(),
        )?;
        table.symptoms = symptoms_of(&table)?;
        Ok(table)
    }

    /// The fit table of `scripts` and `native`.
    ///
    /// # Errors
    ///
    /// Returns a [`TableError`] when a manifest or the table names a class,
    /// a function or an argument that does not exist.
    pub fn of(
        scripts: &[DiscoveredPlugin],
        native: &NativeExecutorRegistry,
    ) -> Result<Self, TableError> {
        Self::of_text(TABLE, scripts, native)
    }

    /// The fit table of `scripts` and `native`, with the table `text`.
    fn of_text(
        text: &str,
        scripts: &[DiscoveredPlugin],
        native: &NativeExecutorRegistry,
    ) -> Result<Self, TableError> {
        let table: Table =
            tumult_core::toon::read(text).map_err(|e| TableError::Unreadable(e.to_string()))?;
        let healthy: BTreeMap<(String, String), Tolerance> = table
            .healthy
            .into_iter()
            .map(|h| ((h.plugin, h.function), h.answer))
            .collect();
        let never: BTreeSet<(String, String)> = table
            .never
            .iter()
            .map(|n| (n.plugin.clone(), n.function.clone()))
            .collect();
        let mut ends = table
            .ends
            .into_iter()
            .map(EndRow::ending)
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let mut fit = Self::default();
        for found in scripts {
            fit.add_script(found, &healthy, &never)?;
        }
        for entry in &table.native {
            fit.entries.push(native_entry(native, entry, &healthy)?);
        }
        for entry in &mut fit.entries {
            if entry.kind != FunctionKind::Action {
                continue;
            }
            match ends.remove(&(entry.plugin.clone(), entry.function.clone())) {
                Some((ending, outage, goes_on_for_s)) => {
                    entry.ending = Some(ending);
                    entry.outage = outage;
                    entry.goes_on_for_s = goes_on_for_s;
                }
                None => fit.unplaced.push(format!("{} (how it ends)", entry.id())),
            }
        }
        if let Some(((plugin, function), _)) = ends.into_iter().next() {
            return Err(TableError::UnknownFunction {
                function: format!("{plugin}::{function}"),
            });
        }
        for row in table.values {
            fit.give(row)?;
        }
        for row in table.may_set {
            fit.let_set(row)?;
        }
        fit.add_unplaced_natives(native, &table.native, &never);
        fit.never = table
            .never
            .into_iter()
            .filter(|n| Self::has_function(scripts, native, n))
            .collect();
        fit.entries
            .sort_by(|a, b| (&a.plugin, &a.function).cmp(&(&b.plugin, &b.function)));
        fit.never
            .sort_by(|a, b| (&a.plugin, &a.function).cmp(&(&b.plugin, &b.function)));
        fit.unplaced.sort();
        Ok(fit)
    }

    /// The entry of `plugin::function`.
    #[must_use]
    pub fn entry(&self, plugin: &str, function: &str) -> Option<&FitEntry> {
        self.entries
            .iter()
            .find(|e| e.plugin == plugin && e.function == function)
    }

    /// Why `plugin::function` is never offered, when it is on that list.
    #[must_use]
    pub fn never_offered(&self, plugin: &str, function: &str) -> Option<&str> {
        self.never
            .iter()
            .find(|n| n.plugin == plugin && n.function == function)
            .map(|n| n.reason.as_str())
    }

    /// The faults that apply to a target of `classes`.
    pub fn faults_for<'a, 'c>(
        &'a self,
        classes: &'c BTreeSet<TargetClass>,
    ) -> impl Iterator<Item = &'a FitEntry> + use<'a, 'c> {
        self.entries
            .iter()
            .filter(move |e| e.kind == FunctionKind::Action && e.applies_to(classes))
    }

    /// The probes that apply to a target of `classes`, the probe of the
    /// most specific class first.
    #[must_use]
    pub fn probes_for(&self, classes: &BTreeSet<TargetClass>) -> Vec<&FitEntry> {
        let mut probes = Vec::new();
        for class in TargetClass::ALL {
            if !classes.contains(&class) {
                continue;
            }
            for entry in &self.entries {
                let fits = entry.kind == FunctionKind::Probe && entry.fits.contains(&class);
                if fits && !probes.contains(&entry) {
                    probes.push(entry);
                }
            }
        }
        probes
    }

    /// The argument `name` of `plugin::function`, to change it.
    fn argument_of(
        &mut self,
        plugin: &str,
        function: &str,
        name: &str,
    ) -> Result<&mut ArgumentSource, TableError> {
        let id = format!("{plugin}::{function}");
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.plugin == plugin && e.function == function)
            .ok_or_else(|| TableError::UnknownFunction {
                function: id.clone(),
            })?;
        let argument = entry.arguments.iter_mut().find(|a| a.name == name);
        argument.ok_or_else(|| TableError::UnknownArgument {
            function: id,
            argument: name.to_string(),
        })
    }

    /// Give an argument the value of `row`.
    fn give(&mut self, row: ValueRow) -> Result<(), TableError> {
        let argument = self.argument_of(&row.plugin, &row.function, &row.argument)?;
        argument.value = Some(row.value);
        Ok(())
    }

    /// Let a caller set the argument that `row` names.
    fn let_set(&mut self, row: MaySetRow) -> Result<(), TableError> {
        let function = format!("{}::{}", row.plugin, row.function);
        let least = self.shortest_hang(&row);
        let argument = self.argument_of(&row.plugin, &row.function, &row.argument)?;
        let kind = argument.declared.as_ref().map(|declared| declared.kind);
        let min = least.or(row.min);
        // The table gives no lower bound of its own for a hang.
        let ranged = min.is_some() && row.max.is_some() && (least.is_none() || row.min.is_none());
        let settable = match kind {
            Some(ArgumentType::Integer | ArgumentType::Number) => ranged,
            Some(ArgumentType::Boolean) => !ranged,
            _ => false,
        };
        if argument.secret || argument.from.is_some() || !settable {
            return Err(TableError::NotToSet {
                function,
                argument: row.argument,
            });
        }
        argument.may_set = Some(MaySet {
            name: row.argument,
            kind: kind.map_or("", ArgumentType::words),
            default: argument.default.clone(),
            min,
            max: row.max,
            means: row.means,
        });
        Ok(())
    }

    /// The shortest hang that a look sees, in the unit of the argument that
    /// `row` lets a caller set. `None` for an argument that is no hang.
    fn shortest_hang(&self, row: &MaySetRow) -> Option<i64> {
        let outage = self.entry(&row.plugin, &row.function)?.outage.as_ref()?;
        let Lasts::Hangs {
            argument,
            in_a_second,
        } = &outage.lasts
        else {
            return None;
        };
        (*argument == row.argument).then(|| shortest_outage_s() * in_a_second)
    }

    /// Add the functions of the script plugin `found`.
    fn add_script(
        &mut self,
        found: &DiscoveredPlugin,
        healthy: &BTreeMap<(String, String), Tolerance>,
        never: &BTreeSet<(String, String)>,
    ) -> Result<(), TableError> {
        let manifest = &found.manifest;
        let fits = fits_of(found)?;
        let functions = manifest
            .actions
            .iter()
            .map(|a| (FunctionKind::Action, &a.name, &a.arguments))
            .chain(
                manifest
                    .probes
                    .iter()
                    .map(|p| (FunctionKind::Probe, &p.name, &p.arguments)),
            );
        for (kind, name, arguments) in functions {
            let id = format!("{}::{name}", manifest.name);
            if never.contains(&(manifest.name.clone(), name.clone())) {
                continue;
            }
            let classes = match fits.get(&(kind, name.clone())) {
                Some(classes) if !classes.is_empty() => classes,
                _ => {
                    self.unplaced.push(id);
                    continue;
                }
            };
            let fits = parse_classes(&id, classes)?;
            self.entries.push(FitEntry {
                plugin: manifest.name.clone(),
                function: name.clone(),
                kind,
                fits,
                arguments: script_sources(manifest, arguments),
                healthy: healthy.get(&(manifest.name.clone(), name.clone())).cloned(),
                native: false,
                ending: None,
                outage: None,
                goes_on_for_s: None,
            });
        }
        Ok(())
    }

    /// Note each native function that neither the native part of the
    /// table nor the list of [`Self::never`] holds.
    fn add_unplaced_natives(
        &mut self,
        native: &NativeExecutorRegistry,
        fitted: &[NativeFit],
        never: &BTreeSet<(String, String)>,
    ) {
        for plugin in native.plugin_names() {
            let Some(executor) = native.get(plugin) else {
                continue;
            };
            for function in executor.functions() {
                let key = (plugin.to_string(), (*function).to_string());
                let placed = fitted
                    .iter()
                    .any(|f| f.plugin == key.0 && f.function == key.1)
                    || never.contains(&key);
                if !placed {
                    self.unplaced.push(format!("{plugin}::{function}"));
                }
            }
        }
    }

    /// Whether `scripts` or `native` has the function of `never`.
    fn has_function(
        scripts: &[DiscoveredPlugin],
        native: &NativeExecutorRegistry,
        never: &NeverOffered,
    ) -> bool {
        let script = scripts
            .iter()
            .find(|found| found.manifest.name == never.plugin)
            .is_some_and(|found| found.manifest.function(&never.function).is_some());
        let native = native
            .get(&never.plugin)
            .is_some_and(|executor| executor.functions().contains(&never.function.as_str()));
        script || native
    }
}

/// The `fits` of each action and probe of the manifest of `found`, by kind
/// and name.
fn fits_of(
    found: &DiscoveredPlugin,
) -> Result<BTreeMap<(FunctionKind, String), Vec<String>>, TableError> {
    let Some(text) = found.text_of(Path::new("plugin.toon")) else {
        return Ok(BTreeMap::new());
    };
    let read: FitsOf = tumult_core::toon::read(text).map_err(|e| {
        TableError::Unreadable(format!("the manifest of {}: {e}", found.manifest.name))
    })?;
    let actions = read
        .actions
        .into_iter()
        .map(|f| ((FunctionKind::Action, f.name), f.fits));
    let probes = read
        .probes
        .into_iter()
        .map(|f| ((FunctionKind::Probe, f.name), f.fits));
    Ok(actions.chain(probes).collect())
}

/// The classes of `names`, for the function `id`.
fn parse_classes(id: &str, names: &[String]) -> Result<BTreeSet<TargetClass>, TableError> {
    names
        .iter()
        .map(|name| {
            TargetClass::parse(name).ok_or_else(|| TableError::UnknownClass {
                function: id.to_string(),
                class: name.clone(),
            })
        })
        .collect()
}

/// The arguments of the functions of `manifest` that say how a target is
/// reached, such as the user of a database. A target argument and its port
/// are among them: [`script_sources`] gives those a place on the node.
///
/// The declarations tell them: every function that reaches its target by one
/// target argument, a probe among them, takes such an argument too. A probe
/// changes nothing, so what it shares with every fault is no strength or
/// length of a fault. A secret is among them: a draft has to know that the
/// target asks for it.
fn reached_with(manifest: &ScriptPluginManifest) -> BTreeSet<String> {
    let actions = manifest.actions.iter().map(|a| (false, &a.arguments));
    let probes = manifest.probes.iter().map(|p| (true, &p.arguments));
    let functions: Vec<_> = actions.chain(probes).collect();
    let targets: BTreeSet<&str> = functions
        .iter()
        .flat_map(|(_, arguments)| arguments.iter())
        .filter(|argument| argument.target.is_some())
        .map(|argument| argument.name.as_str())
        .collect();
    let mut found = BTreeSet::new();
    for target in targets {
        let by_it: Vec<_> = functions
            .iter()
            .filter(|(_, arguments)| arguments.iter().any(|a| a.name == target))
            .collect();
        let Some(((_, first), others)) = by_it.split_first() else {
            continue;
        };
        if others.is_empty() || !by_it.iter().any(|(probe, _)| *probe) {
            continue;
        }
        let shared = first.iter().filter(|a| {
            others
                .iter()
                .all(|(_, o)| o.iter().any(|b| b.name == a.name))
        });
        found.extend(shared.map(|argument| argument.name.clone()));
    }
    found
}

/// The words in the name of an argument that make it hold a secret.
const SECRET_WORDS: [&str; 4] = ["password", "auth", "secret", "token"];

/// Whether the argument `name` holds a secret.
fn is_secret(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|word| lower.contains(word))
}

/// Where each argument of a script function takes its value from, sorted
/// by name. A target argument takes the property of its kind, a port the
/// port, and a text argument whose name ends in `database` the database, or
/// in `table` a table of it.
pub(super) fn script_sources(
    manifest: &ScriptPluginManifest,
    arguments: &[ScriptArgument],
) -> Vec<ArgumentSource> {
    let reached_with = reached_with(manifest);
    let mut sources: Vec<ArgumentSource> = arguments
        .iter()
        .map(|argument| {
            let from = argument
                .target
                .map(Property::of_target)
                .or_else(|| argument.port_of.as_ref().map(|_| Property::Port))
                .or_else(|| {
                    let named = |part: &str| {
                        argument.kind == ArgumentType::Text && argument.name.ends_with(part)
                    };
                    let table = || named("table").then_some(Property::Table);
                    named("database")
                        .then_some(Property::Database)
                        .or_else(table)
                });
            ArgumentSource {
                name: argument.name.clone(),
                required: argument.required,
                from,
                value: None,
                default: argument.default.clone(),
                secret: is_secret(&argument.name),
                reaches: from.is_none() && reached_with.contains(&argument.name),
                declared: Some(argument.clone()),
                may_set: None,
            }
        })
        .collect();
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    sources
}

/// The entry of the native function that `fit` names.
fn native_entry(
    native: &NativeExecutorRegistry,
    fit: &NativeFit,
    healthy: &BTreeMap<(String, String), Tolerance>,
) -> Result<FitEntry, TableError> {
    let id = format!("{}::{}", fit.plugin, fit.function);
    let executor = native
        .get(&fit.plugin)
        .filter(|executor| executor.functions().contains(&fit.function.as_str()))
        .ok_or_else(|| TableError::UnknownFunction {
            function: id.clone(),
        })?;
    let declared = executor.arguments(&fit.function);
    for source in &fit.arguments {
        if !declared.iter().any(|d| d.name == source.name) {
            return Err(TableError::UnknownArgument {
                function: id,
                argument: source.name.clone(),
            });
        }
    }
    let mut arguments: Vec<ArgumentSource> = declared
        .iter()
        .map(|d| {
            let set = fit.arguments.iter().find(|s| s.name == d.name);
            ArgumentSource {
                name: d.name.to_string(),
                required: d.required || set.is_some_and(|s| s.required),
                from: set.and_then(|s| s.from),
                value: set.and_then(|s| s.value.clone()),
                default: None,
                secret: is_secret(d.name),
                reaches: false,
                declared: None,
                may_set: None,
            }
        })
        .collect();
    arguments.sort_by(|a, b| a.name.cmp(&b.name));
    let kind = if executor.is_probe(&fit.function) {
        FunctionKind::Probe
    } else {
        FunctionKind::Action
    };
    Ok(FitEntry {
        plugin: fit.plugin.clone(),
        function: fit.function.clone(),
        kind,
        fits: parse_classes(&id, &fit.fits)?,
        arguments,
        healthy: healthy
            .get(&(fit.plugin.clone(), fit.function.clone()))
            .cloned(),
        native: true,
        ending: None,
        outage: None,
        goes_on_for_s: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arguments of `plugin::function` in the bundled table, as
    /// `(name, from, value)`.
    fn sources(plugin: &str, function: &str) -> Vec<(String, Option<Property>, Option<String>)> {
        FitTable::bundled()
            .unwrap()
            .entry(plugin, function)
            .unwrap()
            .arguments
            .iter()
            .map(|a| (a.name.clone(), a.from, a.value.clone()))
            .collect()
    }

    /// A table with one native fault, `scale_deployment`, and `ends`.
    fn scale_table(ends: &str) -> Result<FitTable, TableError> {
        let text = format!(
            "native[1]:
  - plugin: tumult-kubernetes
    function: scale_deployment
    fits[1]: k8s-workload
    arguments[3]:
      - name: name
        from: name
      - name: namespace
        from: namespace
      - name: replicas
        value: \"1\"
healthy[0]:
{ends}never[0]:
"
        );
        FitTable::of_text(&text, &[], tumult_exec::native_registry())
    }

    #[test]
    fn a_native_argument_takes_its_own_row_of_the_table_and_a_fault_its_ending() {
        let table = scale_table(
            "ends[1]:
  - plugin: tumult-kubernetes
    function: scale_deployment
    by: itself
    after: \"at once\"
    killed: \"one shot\"
",
        )
        .unwrap();
        let entry = table
            .entry("tumult-kubernetes", "scale_deployment")
            .unwrap();

        let got: Vec<_> = entry
            .arguments
            .iter()
            .map(|a| (a.name.as_str(), a.from, a.value.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("name", Some(Property::Name), None),
                ("namespace", Some(Property::Namespace), None),
                ("replicas", None, Some("1")),
            ]
        );
        assert_eq!(
            entry.ending,
            Some(Ending::Itself {
                after: "at once".into(),
                killed: "one shot".into()
            })
        );
        assert!(sources("tumult-kubernetes", "deployment_is_ready")
            .iter()
            .any(|(name, from, _)| name == "name" && *from == Some(Property::Name)));
    }

    /// An outage says how long it lasts in the one way its ending allows.
    #[test]
    fn an_outage_is_held_with_an_undo_or_hangs_without_one_and_says_when_it_is_over() {
        let row = |ending: &str, outage: &str| {
            let table = scale_table(&format!(
                "ends[1]:
  - plugin: tumult-kubernetes
    function: scale_deployment
{ending}{outage}"
            ));
            table.map(|table| {
                let entry = table.entry("tumult-kubernetes", "scale_deployment");
                entry.unwrap().outage.is_some()
            })
        };
        let itself = "    by: itself\n    after: \"at once\"\n    killed: \"one shot\"\n";
        let undone = "    by: rollback\n    undo: uncordon_node\n";
        let held = "    down_for_s: 5\n    back_within_s: 5\n";
        let hangs = "    hangs_for: replicas\n    in_a_second: 1\n    back_within_s: 5\n";
        assert_eq!(row(itself, ""), Ok(false));
        assert_eq!(row(itself, hangs), Ok(true));
        assert_eq!(row(undone, held), Ok(true));
        for (ending, outage) in [
            (itself, held),
            (undone, hangs),
            (itself, "    back_within_s: 5\n"),
            (itself, "    hangs_for: replicas\n    in_a_second: 1\n"),
            (
                itself,
                "    hangs_for: replicas\n    in_a_second: 0\n    back_within_s: 5\n",
            ),
        ] {
            let refused = row(ending, outage);
            assert!(
                matches!(refused, Err(TableError::Unreadable(_))),
                "{ending}{outage}: {refused:?}"
            );
        }
    }

    /// One function, or faults alone, can not tell a user from a strength.
    #[test]
    fn only_a_probe_and_another_function_tell_how_a_target_is_reached() {
        let plugins = tumult_plugin::discovery::bundled().plugins;
        let mut manifests = plugins.iter().map(|plugin| &plugin.manifest);
        let postgres = manifests.find(|m| m.name == "tumult-db-postgres");
        let whole = postgres.unwrap().clone();
        assert!(reached_with(&whole).contains("pg_user"));
        let mut one = whole.clone();
        one.actions.clear();
        one.probes.truncate(1);
        assert_eq!(one.probes.len(), 1);
        assert!(reached_with(&one).is_empty());
        let mut faults = whole;
        faults.probes.clear();
        assert!(reached_with(&faults).is_empty());
    }

    /// What the manifests of Tumult say of how a target is reached. An
    /// argument that comes here is taken from the registered steps.
    #[test]
    fn what_every_function_of_a_target_takes_says_how_it_is_reached() {
        let table = FitTable::bundled().unwrap();
        let mut found: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for entry in &table.entries {
            for argument in entry.arguments.iter().filter(|a| a.reaches) {
                let of_it = found.entry(entry.plugin.as_str()).or_default();
                of_it.insert(argument.name.as_str());
            }
        }
        let found: Vec<_> = found
            .into_iter()
            .map(|(plugin, names)| (plugin, names.into_iter().collect::<Vec<_>>()))
            .collect();
        let expected: [(&str, &[&str]); 5] = [
            ("tumult-containers", &["runtime"]),
            (
                "tumult-db-mysql",
                &["mysql_password", "mysql_user", "runtime"],
            ),
            ("tumult-db-postgres", &["pg_password", "pg_user", "runtime"]),
            ("tumult-db-redis", &["redis_auth", "redis_db", "runtime"]),
            ("tumult-kafka", &["runtime"]),
        ];
        assert_eq!(
            found,
            expected.map(|(plugin, names)| (plugin, names.to_vec()))
        );
    }

    /// A port is a number, so its kind alone would let a caller set it.
    #[test]
    fn a_caller_sets_no_argument_that_names_the_target_and_no_number_without_a_range() {
        let mut table = FitTable::bundled().unwrap();
        let mut set = |argument: &str, min, max| {
            let (plugin, function) = match argument {
                "latency_ms" => ("tumult-db-postgres", "inject-latency"),
                _ => ("tumult-db-redis", "simulate-hang"),
            };
            table.let_set(MaySetRow {
                plugin: plugin.into(),
                function: function.into(),
                argument: argument.into(),
                min,
                max,
                means: "a test".into(),
            })
        };
        for (argument, min, max) in [
            ("redis_port", Some(1), Some(9)),
            ("redis_host", None, None),
            ("latency_ms", Some(1), None),
            ("latency_ms", None, Some(9)),
            ("latency_ms", None, None),
            // The table names no lower bound of a hang: a look sets it.
            ("duration", Some(1), Some(9)),
            ("duration", None, None),
        ] {
            let refused = set(argument, min, max).unwrap_err();
            assert!(
                matches!(refused, TableError::NotToSet { .. }),
                "{argument} {min:?} {max:?}: {refused}"
            );
        }
        set("latency_ms", Some(1), Some(9)).unwrap();
        set("duration", None, Some(9)).unwrap();
        let hang = table.entry("tumult-db-redis", "simulate-hang").unwrap();
        let least = hang.may_set().next().unwrap().min;
        assert_eq!(least, Some(shortest_outage_s()));
        let block = table.entry("tumult-db-redis", "block-clients").unwrap();
        let least_ms = block.may_set().next().unwrap().min;
        assert_eq!((least, least_ms), (Some(4), Some(4_000)));
        #[allow(clippy::cast_precision_loss)] // some seconds
        let least = shortest_outage_s() as f64;
        assert!(least > LOOK_S, "a look waits for a shorter one to end");
    }

    #[test]
    fn a_fault_with_no_ending_is_unplaced_and_an_ending_of_no_fault_is_refused() {
        let unsaid = scale_table("").unwrap();
        let stray = scale_table(
            "ends[1]:
  - plugin: tumult-kubernetes
    function: gone
    by: itself
    after: \"at once\"
    killed: \"one shot\"
",
        );
        let muddled = scale_table(
            "ends[1]:
  - plugin: tumult-kubernetes
    function: scale_deployment
    by: rollback
    after: \"at once\"
",
        );

        assert!(unsaid
            .unplaced
            .contains(&"tumult-kubernetes::scale_deployment (how it ends)".to_string()));
        assert_eq!(
            stray.unwrap_err(),
            TableError::UnknownFunction {
                function: "tumult-kubernetes::gone".into()
            }
        );
        assert!(matches!(muddled, Err(TableError::Unreadable(_))));
        let unkilled = scale_table(
            "ends[1]:
  - plugin: tumult-kubernetes
    function: scale_deployment
    by: itself
    after: \"at once\"
",
        );
        assert!(matches!(unkilled, Err(TableError::Unreadable(_))));
    }

    #[test]
    fn only_a_text_argument_named_for_a_database_takes_the_database() {
        let got = sources("tumult-db-postgres", "inject-latency");

        let database: Vec<&str> = got
            .iter()
            .filter(|(_, from, _)| *from == Some(Property::Database))
            .map(|(name, _, _)| name.as_str())
            .collect();
        assert_eq!(database, ["pg_database"]);
    }

    #[test]
    fn a_script_function_that_fits_nothing_is_unplaced() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("lab");
        std::fs::create_dir_all(folder.join("actions")).unwrap();
        std::fs::write(folder.join("actions/a.sh"), "true\n").unwrap();
        let manifest = "name: lab
version: 0.1.0
description: a plugin of the lab
author: lab
actions[2]:
  - name: placed
    script: actions/a.sh
    description: fits a database
    fits[1]: postgres
  - name: nowhere
    script: actions/a.sh
    description: fits nothing
    fits[0]:
probes[0]:
";
        std::fs::write(folder.join("plugin.toon"), manifest).unwrap();
        let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();
        let plugin = tumult_plugin::discovery::admin_plugin(&folder, &digest).unwrap();

        let native = tumult_exec::native_registry();
        let table =
            FitTable::of_text("native[0]:\nhealthy[0]:\nnever[0]:\n", &[plugin], native).unwrap();

        let entries: Vec<&str> = table.entries.iter().map(|e| e.function.as_str()).collect();
        assert_eq!(entries, ["placed"]);
        assert!(table.unplaced.contains(&"lab::nowhere".to_string()));
    }

    #[test]
    fn a_native_function_with_no_row_is_unplaced_and_a_reason_for_no_function_is_dropped() {
        let text = "native[1]:
  - plugin: tumult-kubernetes
    function: scale_deployment
    fits[1]: k8s-workload
    arguments[0]:
healthy[0]:
never[1]:
  - plugin: tumult-nope
    function: gone
    reason: it is not there
";
        let native = tumult_exec::native_registry();

        let table = FitTable::of_text(text, &[], native).unwrap();

        assert!(
            table
                .unplaced
                .contains(&"tumult-kubernetes::deployment_is_ready".to_string()),
            "{:?}",
            table.unplaced
        );
        assert!(!table
            .unplaced
            .contains(&"tumult-kubernetes::scale_deployment".to_string()));
        assert_eq!(table.never_offered("tumult-nope", "gone"), None);
    }

    #[test]
    fn a_row_that_names_an_argument_the_native_function_lacks_is_refused() {
        let text = "native[1]:
  - plugin: tumult-kubernetes
    function: scale_deployment
    fits[1]: k8s-workload
    arguments[2]:
      - name: name
        from: name
      - name: bogus
        from: name
healthy[0]:
never[0]:
";

        let refused = FitTable::of_text(text, &[], tumult_exec::native_registry()).unwrap_err();

        assert_eq!(
            refused,
            TableError::UnknownArgument {
                function: "tumult-kubernetes::scale_deployment".into(),
                argument: "bogus".into(),
            }
        );
    }

    #[test]
    fn every_class_reads_back_from_its_name() {
        for class in TargetClass::ALL {
            assert_eq!(TargetClass::parse(class.as_str()), Some(class));
        }
        assert_eq!(TargetClass::parse("postgresql"), None);
    }

    #[test]
    fn an_argument_holds_a_secret_by_a_word_of_its_name() {
        for name in ["pg_password", "redis_auth", "token_secret", "API_TOKEN"] {
            assert!(is_secret(name), "{name}");
        }
        for name in ["pg_host", "container_id", "duration"] {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn only_the_port_and_the_database_do_not_name_the_target() {
        assert!(!Property::Port.names_the_target());
        assert!(!Property::Database.names_the_target());
        for property in [
            Property::Host,
            Property::HostPort,
            Property::Address,
            Property::AddressList,
            Property::Container,
            Property::Url,
            Property::Namespace,
            Property::Name,
        ] {
            assert!(property.names_the_target(), "{property:?}");
        }
    }
}
