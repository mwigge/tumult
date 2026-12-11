//! Entity events: log records that carry the state or the deletion of an
//! entity.
//!
//! Two wire forms exist. The specification form names the event in the
//! record's `EventName` (`entity.state`, `entity.delete`) and uses the
//! `entity.*` attributes, with the report interval in seconds. The legacy
//! form, which Collector contrib still writes by default, names the event
//! in the attribute `otel.entity.event.type` (`entity_state`,
//! `entity_delete`) and uses the `otel.entity.*` attributes, with the
//! interval in milliseconds. Both become one [`EntityEventRow`].
//!
//! What a sender puts in an event is a claim about an entity, and its size
//! and shape are the sender's choice: every part is bounded here, and an
//! event that is too large, of the wrong shape or without identity is
//! counted and dropped. It is never stored as a log record instead.

use std::sync::atomic::{AtomicU64, Ordering};

use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::common::v1::{any_value, AnyValue, KeyValue};
use opentelemetry_proto::tonic::logs::v1::{LogRecord, ScopeLogs};
use opentelemetry_proto::tonic::resource::v1::Resource;
use serde_json::{Map, Value as Json};
use tumult_core::compliance::truncated;
use tumult_lake::{EntityEventKind, EntityEventRow, LogRow, WireForm, ENTITY_INTERVAL_MAX_S};

use crate::common::{self, ResourceCtx, WarnLimit};
use crate::logs;

/// Scope attribute a Collector sets on the scope that carries entity
/// events.
const SCOPE_MARKER: &str = "otel.entity.event_as_log";
/// Legacy attribute that names the event.
const LEGACY_EVENT_TYPE: &str = "otel.entity.event.type";

/// Longest entity type kept, in bytes.
pub const MAX_TYPE_LEN: usize = 128;
/// Longest key or value of one identifying attribute, in bytes.
pub const MAX_ID_PART_LEN: usize = 256;
/// Most identifying attributes of one entity.
pub const MAX_ID_PAIRS: usize = 16;
/// Largest description and relationships of one event, as JSON bytes.
pub const MAX_STATE_BYTES: usize = 64 * 1024;
/// Deepest nesting of maps and arrays in a description or a relationship.
pub const MAX_DEPTH: usize = 8;
/// Longest delete reason kept, in bytes; a longer one is cut.
pub const MAX_REASON_LEN: usize = 256;
/// Most relationships of one event.
pub const MAX_RELATIONSHIPS: usize = 64;
/// Longest environment name kept, in bytes.
pub const MAX_ENVIRONMENT_LEN: usize = 256;
/// Longest schema URL kept, in bytes.
pub const MAX_SCHEMA_URL_LEN: usize = 2048;
/// Most values in the description and the relationships of one event,
/// counting every entry of a map or a list at any depth.
pub const MAX_STATE_ELEMENTS: usize = 4096;

/// Entity events stored from one export. The store folds them in one
/// transaction on the single writer; an export beyond this would hold the
/// writer for longer than other telemetry should wait.
pub const MAX_EVENTS_PER_EXPORT: usize = 10_000;

/// Seconds between two warnings about dropped entity events.
const DROP_WARN_INTERVAL_S: u64 = 60;

/// Entity types whose identity may be read from the resource when the
/// event carries none, with the resource attributes that identify them.
/// The resource of a Collector describes the Collector, so this holds only
/// the type for which that is also the entity: `host_metrics` reports the
/// `host` it runs on without an id and `resourcedetection` puts `host.id`
/// on the resource.
const RESOURCE_IDENTITY: &[(&str, &[&str])] = &[("host", &["host.id"])];

/// The resource namespaces that describe an entity whose identity was read
/// from the resource (see [`RESOURCE_IDENTITY`]): `host_metrics` sends the
/// `host` with no description, and `resourcedetection` writes the name, the
/// addresses, the architecture, the operating system and the cloud of that
/// host on the resource. Each is kept by [`KEPT_DESCRIPTION_KEYS`] too.
const RESOURCE_DESCRIPTION: &[&str] = &["host.", "os.", "cloud."];

/// How a description key that is stored by default is recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptKey {
    /// This key and no other.
    Exact(&'static str),
    /// Every key that starts with this text and goes on after it.
    Prefix(&'static str),
    /// `k8s.<kind>.<field>` with this field, for a kind of one segment.
    K8sField(&'static str),
    /// `<kind>.<field>` with this field, for a kind of one segment.
    KindField(&'static str),
}

impl KeptKey {
    /// Whether `key` is one this rule keeps.
    #[must_use]
    pub fn matches(self, key: &str) -> bool {
        match self {
            Self::Exact(exact) => key == exact,
            Self::Prefix(prefix) => key.len() > prefix.len() && key.starts_with(prefix),
            Self::K8sField(field) => key
                .strip_prefix("k8s.")
                .is_some_and(|rest| kind_field(rest) == Some(field)),
            Self::KindField(field) => kind_field(key) == Some(field),
        }
    }

    /// The rule as the guide writes it.
    #[must_use]
    pub fn pattern(self) -> String {
        match self {
            Self::Exact(exact) => exact.to_string(),
            Self::Prefix(prefix) => format!("{prefix}*"),
            Self::K8sField(field) => format!("k8s.<kind>.{field}"),
            Self::KindField(field) => format!("<kind>.{field}"),
        }
    }
}

/// The field of a `<kind>.<field>` key whose kind is one segment.
fn kind_field(key: &str) -> Option<&str> {
    let (kind, field) = key.split_once('.')?;
    (!kind.is_empty()).then_some(field)
}

/// The description keys stored without the operator naming them: the
/// attributes the semantic conventions define for the entity types a
/// Collector reports, and what `k8s_cluster` writes for an object apart
/// from its labels, selectors and annotations. Every other key is removed
/// unless [`EntityOptions`] names it. `docs/guides/entity-events.md` shows
/// the same table and a test keeps the two alike.
pub const KEPT_DESCRIPTION_KEYS: &[KeptKey] = &[
    KeptKey::Prefix("host."),
    KeptKey::Prefix("os."),
    KeptKey::Prefix("service."),
    KeptKey::Prefix("deployment."),
    KeptKey::Prefix("cloud."),
    KeptKey::Prefix("ict."),
    KeptKey::Prefix("container.image."),
    KeptKey::Exact("container.id"),
    KeptKey::Exact("container.name"),
    KeptKey::Exact("container.runtime"),
    KeptKey::Exact("container.status"),
    KeptKey::Exact("container.status.reason"),
    KeptKey::Exact("k8s.container.name"),
    KeptKey::Exact("k8s.workload.kind"),
    KeptKey::Exact("k8s.workload.name"),
    KeptKey::K8sField("name"),
    KeptKey::K8sField("uid"),
    KeptKey::K8sField("start_time"),
    KeptKey::K8sField("creation_timestamp"),
    KeptKey::K8sField("phase"),
    KeptKey::K8sField("status_reason"),
    KeptKey::Prefix("k8s.node.condition_"),
    KeptKey::KindField("creation_timestamp"),
    KeptKey::Exact("schedule"),
    KeptKey::Exact("concurrency_policy"),
    KeptKey::Exact("current_revision"),
    KeptKey::Exact("update_revision"),
];

/// A key with a segment that starts with one of these, in any case, is a
/// label, a selector or an annotation whatever namespace it stands in
/// (`service.Labels.team`, `host.labels_json`, `host.annotation/owner`):
/// [`KEPT_DESCRIPTION_KEYS`] never keeps it. The plural forms start with
/// the singular ones.
const NEVER_KEPT_SEGMENTS: &[&str] = &["label", "annotation", "selector"];

/// What the ingest path knows about the sender and the operator's choices.
#[derive(Debug, Clone, Default)]
pub struct EntityOptions {
    /// Who reported the events: a name for the ingest token, never the
    /// token itself.
    pub observer: String,
    /// Label names kept from `k8s.<kind>.label.<name>` description keys.
    pub label_allow: Vec<String>,
    /// Description keys kept whatever they are: a whole key, or the start
    /// of one followed by `*`.
    pub attribute_allow: Vec<String>,
}

/// Why an entity event was not stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityDrop {
    /// Marked as an entity event but neither a state nor a delete.
    UnknownKind,
    /// No entity type, or an empty one.
    NoType,
    /// No identifying attributes on the event and none usable on the
    /// resource.
    NoIdentity,
    /// A part of the event has the wrong shape.
    Malformed,
    /// A part of the event is larger than this module keeps.
    Oversized,
    /// The export already gave [`MAX_EVENTS_PER_EXPORT`] entity events.
    ExportLimit,
    /// An identifying value that is not a string, such as a process id
    /// sent as a number.
    NonStringId,
}

impl EntityDrop {
    /// Every reason, in the order of the counters.
    pub const ALL: [Self; 7] = [
        Self::UnknownKind,
        Self::NoType,
        Self::NoIdentity,
        Self::Malformed,
        Self::Oversized,
        Self::ExportLimit,
        Self::NonStringId,
    ];

    /// The reason as it appears in logs and metrics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownKind => "unknown_kind",
            Self::NoType => "no_type",
            Self::NoIdentity => "no_identity",
            Self::Malformed => "malformed",
            Self::Oversized => "oversized",
            Self::ExportLimit => "export_limit",
            Self::NonStringId => "non_string_id",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::UnknownKind => 0,
            Self::NoType => 1,
            Self::NoIdentity => 2,
            Self::Malformed => 3,
            Self::Oversized => 4,
            Self::ExportLimit => 5,
            Self::NonStringId => 6,
        }
    }
}

/// Dropped entity events per reason, with the limit on the warning about
/// them.
pub(crate) struct EntityDrops {
    counts: [AtomicU64; 7],
    /// Keys removed from descriptions and relationships of stored events.
    filtered: AtomicU64,
    warn: WarnLimit,
    /// The limit on naming an unknown kind, apart from `warn` so that
    /// other drops cannot hide it.
    unknown_kind: WarnLimit,
}

impl EntityDrops {
    pub(crate) const fn new() -> Self {
        Self {
            counts: [
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
            ],
            filtered: AtomicU64::new(0),
            warn: WarnLimit::new(),
            unknown_kind: WarnLimit::new(),
        }
    }

    pub(crate) fn filtered(&self) -> u64 {
        self.filtered.load(Ordering::Relaxed)
    }

    pub(crate) fn count(&self, reason: EntityDrop) -> u64 {
        self.counts[reason.index()].load(Ordering::Relaxed)
    }

    pub(crate) fn total(&self) -> u64 {
        EntityDrop::ALL.iter().map(|r| self.count(*r)).sum()
    }
}

/// What this process dropped.
static DROPS: EntityDrops = EntityDrops::new();

/// Entity events dropped since start, all reasons together.
#[must_use]
pub fn entity_events_dropped_total() -> u64 {
    DROPS.total()
}

/// Entity events dropped since start for one reason.
#[must_use]
pub fn entity_events_dropped(reason: EntityDrop) -> u64 {
    DROPS.count(reason)
}

/// Keys removed since start from the descriptions and the relationships of
/// stored entity events, because nothing lists them as kept.
#[must_use]
pub fn entity_event_keys_filtered_total() -> u64 {
    DROPS.filtered()
}

/// One logs export, divided into what goes to `logs` and what goes to
/// `entity_versions`.
#[derive(Debug, Default)]
pub struct LogsSplit {
    /// The ordinary records, as [`crate::logs_request_to_rows`] gives them.
    pub logs: Vec<LogRow>,
    /// The entity events, in the order received.
    pub entities: Vec<EntityEventRow>,
    /// One entry per entity event that was dropped.
    pub dropped: Vec<EntityDrop>,
    /// Keys removed from the descriptions and the relationships of
    /// [`Self::entities`].
    pub filtered: u64,
}

/// Divide a logs export into log rows and entity events (pure apart from
/// the drop counter and its warning). `received_at_ns` is when the export
/// reached kronika; an event never carries a later time than that.
#[must_use]
pub fn split_entity_events(
    request: &ExportLogsServiceRequest,
    received_at_ns: i64,
    options: &EntityOptions,
) -> LogsSplit {
    split_with(request, received_at_ns, options, &DROPS)
}

/// [`split_entity_events`] counting into `tally`.
pub(crate) fn split_with(
    request: &ExportLogsServiceRequest,
    received_at_ns: i64,
    options: &EntityOptions,
    tally: &EntityDrops,
) -> LogsSplit {
    let mut split = LogsSplit::default();
    for resource_logs in &request.resource_logs {
        let resource = ResourceCtx::from_resource(resource_logs.resource.as_ref());
        for scope_logs in &resource_logs.scope_logs {
            let scope_attrs = logs::scope_attrs(scope_logs);
            let marked = scope_is_marked(scope_logs);
            let source = Source {
                resource: resource_logs.resource.as_ref(),
                environment: resource.target_environment.as_deref().unwrap_or(""),
                schema_url: schema_url(&scope_logs.schema_url, &resource_logs.schema_url),
                received_at_ns,
            };
            for record in &scope_logs.log_records {
                if !marked && !is_entity_event(record) {
                    split.logs.push(logs::log_row(
                        record,
                        &resource,
                        &scope_attrs,
                        received_at_ns,
                    ));
                    continue;
                }
                if split.entities.len() >= MAX_EVENTS_PER_EXPORT {
                    note_drop(EntityDrop::ExportLimit, record, tally);
                    split.dropped.push(EntityDrop::ExportLimit);
                    continue;
                }
                match normalise(record, &source, options) {
                    Ok((row, filtered)) => {
                        split.entities.push(row);
                        split.filtered += filtered;
                    }
                    Err(reason) => {
                        note_drop(reason, record, tally);
                        split.dropped.push(reason);
                    }
                }
            }
        }
    }
    tally.filtered.fetch_add(split.filtered, Ordering::Relaxed);
    split
}

/// Where a record came from: what its resource and scope say.
struct Source<'a> {
    resource: Option<&'a Resource>,
    environment: &'a str,
    schema_url: Option<&'a str>,
    received_at_ns: i64,
}

/// The scope's schema URL, else the resource's, else none.
fn schema_url<'a>(scope: &'a str, resource: &'a str) -> Option<&'a str> {
    [scope, resource].into_iter().find(|url| !url.is_empty())
}

/// Whether the scope says that all its records are entity events. The
/// marker is a boolean; a sender that writes it as text is accepted too.
fn scope_is_marked(scope_logs: &ScopeLogs) -> bool {
    let Some(scope) = scope_logs.scope.as_ref() else {
        return false;
    };
    match common::attr_str(&scope.attributes, SCOPE_MARKER).and_then(|v| v.value.as_ref()) {
        Some(any_value::Value::BoolValue(marked)) => *marked,
        Some(any_value::Value::StringValue(text)) => text == "true",
        _ => false,
    }
}

/// Whether the record itself says that it is an entity event.
fn is_entity_event(record: &LogRecord) -> bool {
    spec_kind(&record.event_name).is_some()
        || record
            .attributes
            .iter()
            .any(|kv| kv.key == LEGACY_EVENT_TYPE)
}

fn spec_kind(event_name: &str) -> Option<EntityEventKind> {
    match event_name {
        "entity.state" => Some(EntityEventKind::State),
        "entity.delete" => Some(EntityEventKind::Delete),
        _ => None,
    }
}

fn legacy_kind(record: &LogRecord) -> Option<EntityEventKind> {
    match text_attr(&record.attributes, LEGACY_EVENT_TYPE)? {
        "entity_state" => Some(EntityEventKind::State),
        "entity_delete" => Some(EntityEventKind::Delete),
        _ => None,
    }
}

/// The attribute names of one wire form.
struct Keys {
    form: WireForm,
    entity_type: &'static str,
    id: &'static str,
    description: &'static str,
    interval: &'static str,
    /// Milliseconds in the legacy form, seconds in the specification form.
    interval_in_ms: bool,
    relationships: Option<&'static str>,
    delete_reason: Option<&'static str>,
}

const SPEC: Keys = Keys {
    form: WireForm::Spec,
    entity_type: "entity.type",
    id: "entity.id",
    description: "entity.description",
    interval: "entity.report.interval",
    interval_in_ms: false,
    relationships: Some("entity.relationships"),
    delete_reason: Some("entity.delete.reason"),
};

const LEGACY: Keys = Keys {
    form: WireForm::Legacy,
    entity_type: "otel.entity.type",
    id: "otel.entity.id",
    description: "otel.entity.attributes",
    interval: "otel.entity.interval",
    interval_in_ms: true,
    relationships: None,
    delete_reason: None,
};

/// What the record is and in which form it is written. The event name
/// decides before the legacy attribute does.
fn kind_and_keys(record: &LogRecord) -> Result<(EntityEventKind, &'static Keys), EntityDrop> {
    if let Some(kind) = spec_kind(&record.event_name) {
        return Ok((kind, &SPEC));
    }
    legacy_kind(record)
        .map(|kind| (kind, &LEGACY))
        .ok_or(EntityDrop::UnknownKind)
}

/// One record as a row with the number of keys removed from it, or the
/// reason it cannot be a row.
fn normalise(
    record: &LogRecord,
    source: &Source<'_>,
    options: &EntityOptions,
) -> Result<(EntityEventRow, u64), EntityDrop> {
    let (kind, keys) = kind_and_keys(record)?;
    check_source(source)?;
    let attrs = record.attributes.as_slice();
    let entity_type = entity_type(attrs, keys)?;
    let (entity_id, from_resource) = identity(attrs, keys, entity_type, source.resource)?;
    let described_by = source.resource.filter(|_| from_resource);
    let state = match kind {
        EntityEventKind::State => state_of(attrs, keys, options, described_by, &entity_id)?,
        EntityEventKind::Delete => State::none(),
    };
    let row = EntityEventRow {
        kind,
        ts_ns: logs::log_ts(record, source.received_at_ns).min(source.received_at_ns),
        received_at_ns: source.received_at_ns,
        entity_type: entity_type.to_string(),
        entity_id,
        description: state.description,
        relationships: state.relationships,
        interval_s: state.interval_s,
        delete_reason: delete_reason(attrs, keys),
        wire_form: keys.form,
        observer: options.observer.clone(),
        schema_url: source.schema_url.map(str::to_string),
        environment: source.environment.to_string(),
    };
    Ok((row, state.filtered))
}

/// What only a state event says about its entity.
struct State {
    description: Json,
    relationships: Json,
    /// `None` when the event states none.
    interval_s: Option<i64>,
    /// Keys removed from the description and the relationships.
    filtered: u64,
}

impl State {
    /// The state of a delete: it has none, and the attributes that would
    /// hold one are not read, so a malformed one cannot stop the delete.
    fn none() -> Self {
        Self {
            description: Json::Object(Map::new()),
            relationships: Json::Array(Vec::new()),
            interval_s: None,
            filtered: 0,
        }
    }
}

/// The state an event gives. `described_by` is the resource the identity
/// `entity_id` was read from, when it was: it then also describes the
/// entity (see [`describe_from_resource`]).
fn state_of(
    attrs: &[KeyValue],
    keys: &Keys,
    options: &EntityOptions,
    described_by: Option<&Resource>,
    entity_id: &[(String, String)],
) -> Result<State, EntityDrop> {
    let mut filtered = 0;
    let mut budget = Budget::whole();
    let mut description = description(attrs, keys, options, &mut filtered, &mut budget)?;
    if let (Some(resource), Json::Object(object)) = (described_by, &mut description) {
        describe_from_resource(
            resource,
            entity_id,
            options,
            object,
            &mut filtered,
            &mut budget,
        )?;
    }
    let relationships = relationships(attrs, keys, &mut filtered, &mut budget)?;
    check_state_size(&description, &relationships)?;
    Ok(State {
        description,
        relationships,
        interval_s: interval_s(attrs, keys)?,
        filtered,
    })
}

/// The Unicode format characters (general category `Cf`), as inclusive
/// ranges in ascending order: soft hyphen, the Arabic and Syriac marks,
/// the zero-width characters, the bidirectional marks, embeddings,
/// overrides and isolates, the invisible operators, the byte order mark,
/// the interlinear anchors, the shorthand and musical controls and the
/// tag characters. A table kept here spares a dependency for one check;
/// U+180E is listed although Unicode moved it out of `Cf`, since it is
/// shown as nothing all the same.
const FORMAT_CHARACTERS: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x0890, 0x0891),
    (0x08E2, 0x08E2),
    (0x180E, 0x180E),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
];

/// Whether the character is one a reader does not see: a control
/// character, NUL included, or a format character such as a bidirectional
/// override or a zero-width space.
fn is_hidden(character: char) -> bool {
    if character.is_control() {
        return true;
    }
    let code = u32::from(character);
    FORMAT_CHARACTERS
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&code))
}

/// Whether the text holds a character that is not seen. What names an
/// entity is typed into URLs and read in log lines: NUL ends a string in
/// more than one place between here and a client, an override shows a
/// name reversed and a zero-width character makes two names read as one.
fn has_hidden(text: &str) -> bool {
    text.chars().any(is_hidden)
}

/// The environment and the schema URL are the sender's, like the event:
/// bounded, and free of control characters.
fn check_source(source: &Source<'_>) -> Result<(), EntityDrop> {
    let schema_url = source.schema_url.unwrap_or("");
    if source.environment.len() > MAX_ENVIRONMENT_LEN || schema_url.len() > MAX_SCHEMA_URL_LEN {
        return Err(EntityDrop::Oversized);
    }
    if has_hidden(source.environment) || has_hidden(schema_url) {
        return Err(EntityDrop::Malformed);
    }
    Ok(())
}

fn value_of<'a>(attrs: &'a [KeyValue], key: &str) -> Option<&'a any_value::Value> {
    common::attr_str(attrs, key).and_then(|v| v.value.as_ref())
}

/// A string attribute; `None` when absent or of another type.
fn text_attr<'a>(attrs: &'a [KeyValue], key: &str) -> Option<&'a str> {
    match value_of(attrs, key)? {
        any_value::Value::StringValue(text) => Some(text),
        _ => None,
    }
}

fn entity_type<'a>(attrs: &'a [KeyValue], keys: &Keys) -> Result<&'a str, EntityDrop> {
    let entity_type = match value_of(attrs, keys.entity_type) {
        None => return Err(EntityDrop::NoType),
        Some(any_value::Value::StringValue(text)) => text.as_str(),
        Some(_) => return Err(EntityDrop::Malformed),
    };
    if entity_type.is_empty() {
        return Err(EntityDrop::NoType);
    }
    if entity_type.len() > MAX_TYPE_LEN {
        return Err(EntityDrop::Oversized);
    }
    if has_hidden(entity_type) {
        return Err(EntityDrop::Malformed);
    }
    Ok(entity_type)
}

/// The identifying attributes, sorted by key: those of the event, or for
/// an event without any those of the resource (see
/// [`RESOURCE_IDENTITY`]), and whether they are those of the resource.
fn identity(
    attrs: &[KeyValue],
    keys: &Keys,
    entity_type: &str,
    resource: Option<&Resource>,
) -> Result<(Vec<(String, String)>, bool), EntityDrop> {
    let own = match value_of(attrs, keys.id) {
        None => &[][..],
        Some(any_value::Value::KvlistValue(map)) => map.values.as_slice(),
        Some(_) => return Err(EntityDrop::Malformed),
    };
    let from_resource = own.is_empty();
    let pairs = if from_resource {
        resource_identity(entity_type, resource).ok_or(EntityDrop::NoIdentity)?
    } else {
        own_identity(own)?
    };
    Ok((checked_identity(pairs)?, from_resource))
}

/// Identifying attributes within the size limits and free of control
/// characters, sorted by key, no key twice.
fn checked_identity(mut pairs: Vec<(String, String)>) -> Result<Vec<(String, String)>, EntityDrop> {
    for (key, value) in &pairs {
        if key.len() > MAX_ID_PART_LEN || value.len() > MAX_ID_PART_LEN {
            return Err(EntityDrop::Oversized);
        }
        if has_hidden(key) || has_hidden(value) {
            return Err(EntityDrop::Malformed);
        }
    }
    pairs.sort();
    if pairs.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(EntityDrop::Malformed);
    }
    Ok(pairs)
}

/// The id map of an event as text pairs. A value is a string that is not
/// empty, under a key that is not empty; nothing else identifies an
/// entity.
fn own_identity(own: &[KeyValue]) -> Result<Vec<(String, String)>, EntityDrop> {
    if own.len() > MAX_ID_PAIRS {
        return Err(EntityDrop::Oversized);
    }
    own.iter()
        .map(|kv| {
            let value = id_text(kv.value.as_ref())?;
            if kv.key.is_empty() || value.is_empty() {
                return Err(EntityDrop::Malformed);
            }
            Ok((kv.key.clone(), value))
        })
        .collect()
}

/// An identifying value. The key of an entity is text, so a number or a
/// boolean accepted here would name the same entity as the string that
/// reads alike (`1` and `"1"`): only a string is taken, and another type
/// is dropped under a reason of its own, so that a sender that writes
/// `process.pid` as a number is found.
fn id_text(value: Option<&AnyValue>) -> Result<String, EntityDrop> {
    match value.and_then(|v| v.value.as_ref()) {
        Some(any_value::Value::StringValue(text)) => Ok(text.clone()),
        Some(_) => Err(EntityDrop::NonStringId),
        None => Err(EntityDrop::Malformed),
    }
}

/// The identity the resource gives an entity of this type: every listed
/// attribute, present and not empty.
fn resource_identity(
    entity_type: &str,
    resource: Option<&Resource>,
) -> Option<Vec<(String, String)>> {
    let (_, id_keys) = RESOURCE_IDENTITY
        .iter()
        .find(|(known, _)| *known == entity_type)?;
    let attrs = resource?.attributes.as_slice();
    id_keys
        .iter()
        .map(|key| {
            let value = text_attr(attrs, key).filter(|value| !value.is_empty())?;
            Some(((*key).to_string(), value.to_string()))
        })
        .collect()
}

/// The label name of a `k8s.<kind>.label.<name>` key, `None` for any
/// other key.
pub(crate) fn label_name(key: &str) -> Option<&str> {
    let (kind, name) = key.strip_prefix("k8s.")?.split_once(".label.")?;
    if kind.is_empty() || kind.contains('.') || name.is_empty() {
        return None;
    }
    Some(name)
}

/// Whether [`KEPT_DESCRIPTION_KEYS`] keeps the key.
fn kept_by_default(key: &str) -> bool {
    KEPT_DESCRIPTION_KEYS.iter().any(|rule| rule.matches(key))
        && !key.split('.').any(never_kept_segment)
}

/// Whether the segment starts with one of [`NEVER_KEPT_SEGMENTS`],
/// whatever its case.
fn never_kept_segment(segment: &str) -> bool {
    let segment = segment.to_ascii_lowercase();
    NEVER_KEPT_SEGMENTS
        .iter()
        .any(|never| segment.starts_with(never))
}

/// Whether the operator listed the label this key holds.
fn label_is_allowed(key: &str, label_allow: &[String]) -> bool {
    label_name(key).is_some_and(|name| label_allow.iter().any(|allowed| allowed == name))
}

/// Whether the operator listed the key, whole or by how it starts.
fn attribute_is_allowed(key: &str, attribute_allow: &[String]) -> bool {
    attribute_allow.iter().any(|allowed| {
        allowed
            .strip_suffix('*')
            .map_or(allowed == key, |start| key.starts_with(start))
    })
}

fn is_scalar(value: &AnyValue) -> bool {
    !matches!(
        value.value,
        Some(any_value::Value::ArrayValue(_) | any_value::Value::KvlistValue(_))
    )
}

/// Whether the value is a scalar or a list of scalars, which is all a
/// semantic-convention attribute can be.
fn is_flat(value: Option<&AnyValue>) -> bool {
    match value.and_then(|v| v.value.as_ref()) {
        Some(any_value::Value::ArrayValue(array)) => array.values.iter().all(is_scalar),
        Some(any_value::Value::KvlistValue(_)) => false,
        _ => true,
    }
}

/// The stored value of one description entry; `None` when the entry is
/// removed. A key the operator named is kept with whatever it holds. A key
/// kept by default or as a listed label is kept only with a flat value, so
/// nothing nested rides in under a listed name.
fn kept_value(
    entry: &KeyValue,
    options: &EntityOptions,
    budget: &mut Budget,
) -> Result<Option<Json>, EntityDrop> {
    let value = entry.value.as_ref();
    if attribute_is_allowed(&entry.key, &options.attribute_allow) {
        budget.charge_key(&entry.key)?;
        return value_json(value, 1, budget).map(Some);
    }
    let listed = kept_by_default(&entry.key) || label_is_allowed(&entry.key, &options.label_allow);
    if !listed || !is_flat(value) {
        // A removed entry is still one the daemon had to look at.
        budget.take(0)?;
        return Ok(None);
    }
    budget.charge_key(&entry.key)?;
    value_json(value, 1, budget).map(Some)
}

/// The descriptive attributes that are kept as a JSON object, `{}` when
/// there are none; `filtered` counts the removed ones.
fn description(
    attrs: &[KeyValue],
    keys: &Keys,
    options: &EntityOptions,
    filtered: &mut u64,
    budget: &mut Budget,
) -> Result<Json, EntityDrop> {
    let entries = match value_of(attrs, keys.description) {
        None => return Ok(Json::Object(Map::new())),
        Some(any_value::Value::KvlistValue(map)) => map.values.as_slice(),
        Some(_) => return Err(EntityDrop::Malformed),
    };
    let mut object = Map::new();
    for entry in entries {
        match kept_value(entry, options, budget)? {
            Some(value) => {
                object.insert(entry.key.clone(), value);
            }
            None => *filtered += 1,
        }
    }
    Ok(Json::Object(object))
}

/// Add what the resource says about an entity it identifies: its
/// attributes in the namespaces of [`RESOURCE_DESCRIPTION`], under the
/// rules of any description entry. A key the event describes itself keeps
/// the value of the event, and an identifying attribute is not repeated.
fn describe_from_resource(
    resource: &Resource,
    entity_id: &[(String, String)],
    options: &EntityOptions,
    object: &mut Map<String, Json>,
    filtered: &mut u64,
    budget: &mut Budget,
) -> Result<(), EntityDrop> {
    for entry in &resource.attributes {
        let describes = RESOURCE_DESCRIPTION
            .iter()
            .any(|namespace| entry.key.starts_with(namespace));
        let identifies = entity_id.iter().any(|(key, _)| *key == entry.key);
        if !describes || identifies || object.contains_key(&entry.key) {
            continue;
        }
        match kept_value(entry, options, budget)? {
            Some(value) => {
                object.insert(entry.key.clone(), value);
            }
            None => *filtered += 1,
        }
    }
    Ok(())
}

/// The key the stored relationship type has; the specification also calls
/// it `type`.
const RELATIONSHIP_TYPE: &str = "relationship.type";
const RELATIONSHIP_TYPE_SHORT: &str = "type";

/// The relationships as a JSON array, `[]` when absent or in the legacy
/// form, which has none. `filtered` counts the keys left out.
fn relationships(
    attrs: &[KeyValue],
    keys: &Keys,
    filtered: &mut u64,
    budget: &mut Budget,
) -> Result<Json, EntityDrop> {
    let Some(value) = keys.relationships.and_then(|key| value_of(attrs, key)) else {
        return Ok(Json::Array(Vec::new()));
    };
    let any_value::Value::ArrayValue(array) = value else {
        return Err(EntityDrop::Malformed);
    };
    if array.values.len() > MAX_RELATIONSHIPS {
        return Err(EntityDrop::Oversized);
    }
    array
        .values
        .iter()
        .map(|item| match item.value.as_ref() {
            Some(any_value::Value::KvlistValue(map)) => {
                let stored = relationship(&map.values, filtered)?;
                budget.take(stored.to_string().len())?;
                Ok(stored)
            }
            _ => Err(EntityDrop::Malformed),
        })
        .collect::<Result<Vec<Json>, EntityDrop>>()
        .map(Json::Array)
}

/// One relationship as its type and the type and identity of its target,
/// under the names of the specification form. Nothing else a sender puts
/// in a relationship is stored.
fn relationship(entries: &[KeyValue], filtered: &mut u64) -> Result<Json, EntityDrop> {
    let relationship_type = text_attr(entries, RELATIONSHIP_TYPE)
        .or_else(|| text_attr(entries, RELATIONSHIP_TYPE_SHORT))
        .filter(|name| !name.is_empty())
        .ok_or(EntityDrop::Malformed)?;
    if relationship_type.len() > MAX_TYPE_LEN {
        return Err(EntityDrop::Oversized);
    }
    if has_hidden(relationship_type) {
        return Err(EntityDrop::Malformed);
    }
    let target_type = entity_type(entries, &SPEC).map_err(|reason| match reason {
        EntityDrop::Oversized => EntityDrop::Oversized,
        _ => EntityDrop::Malformed,
    })?;
    let target_id = match value_of(entries, SPEC.id) {
        Some(any_value::Value::KvlistValue(map)) if !map.values.is_empty() => {
            checked_identity(own_identity(&map.values)?)?
        }
        _ => return Err(EntityDrop::Malformed),
    };
    let known = [
        RELATIONSHIP_TYPE,
        RELATIONSHIP_TYPE_SHORT,
        SPEC.entity_type,
        SPEC.id,
    ];
    let unknown = entries
        .iter()
        .filter(|entry| !known.contains(&entry.key.as_str()))
        .count();
    *filtered += unknown as u64;
    let target_id: Map<String, Json> = target_id
        .into_iter()
        .map(|(key, value)| (key, Json::String(value)))
        .collect();
    let mut object = Map::new();
    object.insert(
        RELATIONSHIP_TYPE.into(),
        Json::String(relationship_type.into()),
    );
    object.insert(SPEC.entity_type.into(), Json::String(target_type.into()));
    object.insert(SPEC.id.into(), Json::Object(target_id));
    Ok(Json::Object(object))
}

/// What one event may still take while its description and relationships
/// are converted. It is charged before a value is built, so a description
/// that is too large stops the conversion where it exceeds the limit
/// instead of being built whole and measured afterwards. A charge is
/// never more than the JSON of the value takes, so the budget refuses
/// nothing that [`check_state_size`] would accept for its bytes.
struct Budget {
    bytes: usize,
    elements: usize,
}

impl Budget {
    const fn whole() -> Self {
        Self {
            bytes: MAX_STATE_BYTES,
            elements: MAX_STATE_ELEMENTS,
        }
    }

    /// Take one value of `bytes` from what is left.
    fn take(&mut self, bytes: usize) -> Result<(), EntityDrop> {
        self.elements = self.elements.checked_sub(1).ok_or(EntityDrop::Oversized)?;
        self.charge(bytes)
    }

    /// Take the bytes of a key with its quotes and colon.
    fn charge_key(&mut self, key: &str) -> Result<(), EntityDrop> {
        self.charge(key.len() + 3)
    }

    fn charge(&mut self, bytes: usize) -> Result<(), EntityDrop> {
        self.bytes = self.bytes.checked_sub(bytes).ok_or(EntityDrop::Oversized)?;
        Ok(())
    }
}

/// The least the JSON of a value takes, without what it contains.
fn least_json_len(value: &any_value::Value) -> usize {
    match value {
        any_value::Value::StringValue(text) => text.len() + 2,
        any_value::Value::BytesValue(bytes) => bytes.len() * 2 + 2,
        any_value::Value::BoolValue(_) | any_value::Value::StringValueStrindex(_) => 4,
        any_value::Value::IntValue(_) | any_value::Value::DoubleValue(_) => 1,
        any_value::Value::ArrayValue(_) | any_value::Value::KvlistValue(_) => 2,
    }
}

/// A key-value list as a JSON object that sits `depth` levels deep.
fn object_json<'a>(
    entries: impl Iterator<Item = &'a KeyValue>,
    depth: usize,
    budget: &mut Budget,
) -> Result<Json, EntityDrop> {
    if depth > MAX_DEPTH {
        return Err(EntityDrop::Malformed);
    }
    let mut object = Map::new();
    for kv in entries {
        budget.charge_key(&kv.key)?;
        object.insert(
            kv.key.clone(),
            value_json(kv.value.as_ref(), depth, budget)?,
        );
    }
    Ok(Json::Object(object))
}

/// One value with its type kept; `depth` is the level of its container.
/// Bytes become hex, a double JSON cannot hold becomes its text, and an
/// unset value becomes null.
fn value_json(
    value: Option<&AnyValue>,
    depth: usize,
    budget: &mut Budget,
) -> Result<Json, EntityDrop> {
    let Some(value) = value.and_then(|v| v.value.as_ref()) else {
        budget.take(4)?;
        return Ok(Json::Null);
    };
    budget.take(least_json_len(value))?;
    Ok(match value {
        any_value::Value::StringValue(text) => Json::String(text.clone()),
        any_value::Value::BoolValue(flag) => Json::Bool(*flag),
        any_value::Value::IntValue(int) => Json::from(*int),
        any_value::Value::DoubleValue(double) => serde_json::Number::from_f64(*double)
            .map_or_else(|| Json::String(double.to_string()), Json::Number),
        any_value::Value::BytesValue(bytes) => Json::String(common::hex_encode(bytes)),
        any_value::Value::ArrayValue(array) => {
            if depth + 1 > MAX_DEPTH {
                return Err(EntityDrop::Malformed);
            }
            let items: Result<Vec<Json>, EntityDrop> = array
                .values
                .iter()
                .map(|item| value_json(Some(item), depth + 1, budget))
                .collect();
            Json::Array(items?)
        }
        any_value::Value::KvlistValue(map) => object_json(map.values.iter(), depth + 1, budget)?,
        // An interned string cannot be resolved without the string table.
        any_value::Value::StringValueStrindex(_) => Json::Null,
    })
}

fn check_state_size(description: &Json, relationships: &Json) -> Result<(), EntityDrop> {
    let bytes = description.to_string().len() + relationships.to_string().len();
    if bytes > MAX_STATE_BYTES {
        return Err(EntityDrop::Oversized);
    }
    Ok(())
}

/// The report interval in whole seconds, `None` when the event states
/// none: the store then keeps the interval the entity has, which a 0
/// would overwrite. A legacy interval is in milliseconds and is rounded
/// up, so an entity that reports more often than once a second still
/// counts as periodic.
fn interval_s(attrs: &[KeyValue], keys: &Keys) -> Result<Option<i64>, EntityDrop> {
    let seconds = match value_of(attrs, keys.interval) {
        None => return Ok(None),
        Some(any_value::Value::IntValue(raw)) if keys.interval_in_ms => ms_to_s(*raw),
        Some(any_value::Value::IntValue(raw)) => *raw,
        Some(any_value::Value::DoubleValue(raw)) if raw.is_finite() => {
            let seconds = if keys.interval_in_ms {
                raw / 1_000.0
            } else {
                *raw
            };
            // Bounded before the cast, so the cast cannot overflow.
            seconds.ceil().clamp(0.0, ENTITY_INTERVAL_MAX_S as f64) as i64
        }
        Some(_) => return Err(EntityDrop::Malformed),
    };
    Ok(Some(seconds.clamp(0, ENTITY_INTERVAL_MAX_S)))
}

fn ms_to_s(ms: i64) -> i64 {
    if ms <= 0 {
        return 0;
    }
    ms / 1_000 + i64::from(ms % 1_000 != 0)
}

/// The reason of a delete without the characters a reader does not see,
/// cut to [`MAX_REASON_LEN`]; the legacy form has none. The reason is
/// cleaned rather than refused: an entity that is gone is recorded as
/// gone whatever the sender wrote about why.
fn delete_reason(attrs: &[KeyValue], keys: &Keys) -> Option<String> {
    let sent = common::attr_string(attrs, keys.delete_reason?)?;
    let reason: String = sent.chars().filter(|c| !is_hidden(*c)).collect();
    if reason.is_empty() {
        return None;
    }
    Some(truncated(&reason, MAX_REASON_LEN).to_string())
}

/// The entity type a dropped record names in either form, cut to what a
/// type can be long.
fn claimed_type(record: &LogRecord) -> &str {
    let attrs = record.attributes.as_slice();
    let claimed = text_attr(attrs, SPEC.entity_type)
        .or_else(|| text_attr(attrs, LEGACY.entity_type))
        .unwrap_or("");
    truncated(claimed, MAX_TYPE_LEN)
}

/// The name of a marked record of an unknown kind and the number of such
/// records not named since the last notice; `None` when this one is held
/// back too.
fn unknown_kind_notice(
    record: &LogRecord,
    tally: &EntityDrops,
    now_s: u64,
) -> Option<(String, u64)> {
    let suppressed = tally.unknown_kind.allow(now_s, DROP_WARN_INTERVAL_S)?;
    Some((claimed_event(record).to_string(), suppressed))
}

/// What a record of an unknown kind calls its event in either form, cut
/// to what a type can be long.
fn claimed_event(record: &LogRecord) -> &str {
    let claimed = if record.event_name.is_empty() {
        text_attr(&record.attributes, LEGACY_EVENT_TYPE).unwrap_or("")
    } else {
        record.event_name.as_str()
    };
    truncated(claimed, MAX_TYPE_LEN)
}

/// Say which unknown kind arrived, at most once per interval. A later
/// version of the specification may add kinds; the name in the log is how
/// an operator learns that a sender uses one this build drops.
fn note_unknown_kind(record: &LogRecord, tally: &EntityDrops) {
    let Some((event, suppressed)) = unknown_kind_notice(record, tally, common::now_s()) else {
        return;
    };
    // `?` escapes what the sender put in the name.
    tracing::warn!(
        name: "otlp.entity_event.unknown_kind",
        {
            entity.event.name = ?event,
            entity.event.dropped_total = tally.count(EntityDrop::UnknownKind),
            log.suppressed = suppressed,
        },
        "entity event of an unknown kind dropped"
    );
}

/// Count a dropped event and, at most once per interval, say so.
fn note_drop(reason: EntityDrop, record: &LogRecord, tally: &EntityDrops) {
    tally.counts[reason.index()].fetch_add(1, Ordering::Relaxed);
    if reason == EntityDrop::UnknownKind {
        note_unknown_kind(record, tally);
        return;
    }
    let Some(suppressed) = tally.warn.allow(common::now_s(), DROP_WARN_INTERVAL_S) else {
        return;
    };
    // `?` escapes what the sender put in the type.
    tracing::warn!(
        name: "otlp.entity_event.dropped",
        {
            entity.type = ?claimed_type(record),
            entity.event.drop_reason = reason.as_str(),
            entity.event.dropped_total = tally.total(),
            log.suppressed = suppressed,
        },
        "entity event dropped"
    );
}

#[cfg(test)]
mod tests;
