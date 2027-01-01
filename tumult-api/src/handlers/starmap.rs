//! `GET /api/starmap?range=&env=&focus=&depth=&kinds=&budget=&include=&view=` —
//! the Star Map: organisation, ICT entities, systems, components,
//! services, workloads and the evidence against them as one graph.
//!
//! The handler only gathers rows: the service catalogue, the call graph
//! and the calls to external peers from spans, runs and manual records
//! in the window, the risk scan (which brings coverage, posture and the
//! manifests), the `ChaosGraph` tables, the function register,
//! `org.yaml`, what the connectors read from other tools and, while entity
//! events are on, the deployments and hosts they reported with the hosts
//! the spans name.
//! [`tumult_graph::starmap::assemble`] turns them into the response.
//! Nothing is persisted.
//!
//! Beside the graph, `layers` says how each service on it was seen, as the
//! table of the coverage by layer says it ([`Seen`]): in the last 30 days,
//! whatever range the map shows.
//!
//! Scoped principals see only their environments: every query filters on
//! the environment, and the assembly drops what is left without one.
//!
//! Reading and assembling both happen on the blocking pool. The
//! serialised response is kept for 30 s under a key made of the
//! parameters and the principal's scopes, and carries an `ETag`; a
//! request with `Cache-Control: no-cache` reads the lake again unless
//! the kept response is younger than 2 s (see
//! `crate::handlers::starmap_cache` for the bounds).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, RETRY_AFTER as RETRY_AFTER_HEADER,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Extension;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tumult_compliance::dora::register::MAP_SERVICE;
use tumult_compliance::dora::roi::reconcile::{Binding, Reach};
use tumult_compliance::dora::HouseParams;
use tumult_compliance::org::glob_match;
use tumult_compliance::OrgTree;
use tumult_graph::starmap::{
    assemble, ArticleRow, CallRow, CoverFrom, CoverRow, DefinitionRow, DependsRow, DeploymentRow,
    DetailKey, Details, ExperimentRow, FunctionRow, GapRow, HostRow, Liveness, ObjectRow,
    OrgUnitRow, OutsideCallRow, OutsideServiceRow, PeerRow, PostureRow, RiskRow, RiskSubject,
    RunRow, SeenBy, ServiceHostRow, ServiceRow, SloRow, StarInputs, StarKind, StarMap, StarNode,
    StarQuery, SuppressionRow, SystemRow, WorkloadRow, DEFAULT_BUDGET, DETAIL_VALUES, MAX_BUDGET,
    MAX_DEPTH,
};
use tumult_graph::topology::{Declarations, DependencyDeclaration, ServiceDeclaration};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{scope, IctRegister, Reader, RunVerdict, SloStatus};
use tumult_risk::rules::PEER_RULE;
use tumult_risk::{CoverageStatus, Inputs, Report, Risk, EXTERNAL_SUBJECT};

use crate::auth::Principal;
use crate::error::{bad_request, forbidden, ApiError};
use crate::handlers::layers::{self, Seen};
use crate::handlers::starmap_cache::{
    CachedMap, Miss, StarMapCache, REFRESH_FLOOR, RETRY_AFTER, TTL,
};
use crate::handlers::{conformance, risks};
use crate::sql_util::{
    bound_rows, invalid_range, now_ns, parse_range, read_then_build, with_reader,
    PARENT_LOOKBACK_NS,
};
use crate::ApiState;

const DEFAULT_RANGE: &str = "7d";
/// The only value `view` accepts: a focus with only what depends on it.
const VIEW_BLAST: &str = "blast";
/// The only value `include` accepts.
const INCLUDE_RUNS: &str = "runs";
/// Namespace a manifest without one deploys to.
const DEFAULT_NAMESPACE: &str = "default";
/// The entity type of a Kubernetes deployment.
const DEPLOYMENT_TYPE: &str = "k8s.deployment";
/// Where a deployment entity's description holds its namespace and name.
const NAMESPACE_PATH: &str = "$.\"k8s.namespace.name\"";
const DEPLOYMENT_PATH: &str = "$.\"k8s.deployment.name\"";
/// The entity type of a host.
const HOST_TYPE: &str = "host";
/// The attribute that identifies a host: in the id of a host entity, and
/// on the resource of the spans of a service that runs on it.
const HOST_ID_KEY: &str = "host.id";
/// The attribute that identifies a pod: in the id of a pod entity, and
/// in the description of a container in it.
const POD_UID_KEY: &str = "k8s.pod.uid";
/// Where a host entity's description holds its name.
const HOST_NAME_PATH: &str = "$.\"host.name\"";
/// The name of the root span of a run.
const RUN_ROOT_SPAN: &str = "resilience.experiment";
/// Most hosts read for one map. No map shows more nodes than the largest
/// budget, so the read stops there and the map says `truncated`.
const HOST_ROW_LIMIT: usize = MAX_BUDGET;
/// Most rows read from one `ChaosGraph` table. Those tables hold the
/// whole history, not a window, so the read is capped; a map built from
/// a capped read says `truncated`.
const GRAPH_ROW_LIMIT: usize = 50_000;
/// Most rows of calls to external peers read for one map, one row per
/// caller and peer. A peer named by an address can come in many
/// spellings (an IP, a pod name); no map shows more nodes than the
/// largest budget, so the read stops there and the map says `truncated`.
const PEER_ROW_LIMIT: usize = MAX_BUDGET;
/// The service names a runner reports as: `tumult` for the CLI, `tumultd`
/// for a run of the daemon, and `tumult-mcp` for the MCP server and the CLI
/// in its container. Their client spans are probes of the systems they test, not
/// calls the system makes, so they name no peer. A tool that gets their
/// telemetry lists them too, and they are no service of the team there.
pub const RUNNER_SERVICES: &[&str] = &["tumult", "tumult-mcp", "tumultd"];

#[derive(Deserialize)]
pub(crate) struct StarMapParams {
    range: Option<String>,
    env: Option<String>,
    focus: Option<String>,
    depth: Option<u8>,
    kinds: Option<String>,
    budget: Option<usize>,
    include: Option<String>,
    view: Option<String>,
}

/// The time window and environments every query is confined to.
pub(super) struct Window {
    pub(super) from_ns: i64,
    pub(super) to_ns: i64,
    /// Empty means every environment.
    pub(super) envs: Vec<String>,
}

/// What a valid request asks for. It carries no time: the window is
/// taken when the lake is read, which can be well after the request
/// arrived when it waited for another build of the same map.
pub(super) struct Plan {
    pub(super) query: StarQuery,
    range_s: i64,
    /// Empty means every environment.
    envs: Vec<String>,
}

impl StarMapParams {
    /// The parameters of the whole map of `env` over `range`.
    pub(super) fn of_window(range: Option<String>, env: Option<String>) -> Self {
        Self {
            range,
            env,
            focus: None,
            depth: None,
            kinds: None,
            budget: None,
            include: None,
            view: None,
        }
    }
}

impl Plan {
    /// The window of this request when the lake is read at `to_ns`.
    fn window(&self, to_ns: i64) -> Window {
        Window {
            from_ns: to_ns - self.range_s * 1_000_000_000,
            to_ns,
            envs: self.envs.clone(),
        }
    }
}

fn parse_kinds(list: &str) -> Result<Vec<StarKind>, ApiError> {
    list.split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(|token| {
            StarKind::parse(token).ok_or_else(|| bad_request(format!("unknown kind {token:?}")))
        })
        .collect()
}

fn check_depth(depth: Option<u8>) -> Result<Option<u8>, ApiError> {
    match depth {
        Some(d) if !(1..=MAX_DEPTH).contains(&d) => Err(bad_request(format!(
            "invalid depth {d}; expected 1 to {MAX_DEPTH}"
        ))),
        other => Ok(other),
    }
}

fn check_budget(budget: Option<usize>) -> Result<usize, ApiError> {
    match budget {
        None => Ok(DEFAULT_BUDGET),
        Some(b) if (1..=MAX_BUDGET).contains(&b) => Ok(b),
        Some(b) => Err(bad_request(format!(
            "invalid budget {b}; expected 1 to {MAX_BUDGET}"
        ))),
    }
}

fn check_include(include: Option<&str>) -> Result<bool, ApiError> {
    match include {
        None | Some("") => Ok(false),
        Some(INCLUDE_RUNS) => Ok(true),
        Some(other) => Err(bad_request(format!(
            "invalid include {other:?}; expected {INCLUDE_RUNS}"
        ))),
    }
}

/// Whether the request asks for the view of a blast radius, which needs a
/// `focus`.
fn check_view(view: Option<&str>, focus: Option<&str>) -> Result<bool, ApiError> {
    match view {
        None | Some("") => Ok(false),
        Some(VIEW_BLAST) if focus.is_some() => Ok(true),
        Some(VIEW_BLAST) => Err(bad_request("view=blast needs a focus")),
        Some(other) => Err(bad_request(format!(
            "invalid view {other:?}; expected {VIEW_BLAST}"
        ))),
    }
}

/// Environments the request may read: the requested one when the
/// principal is allowed it, else the principal's own scopes.
fn envs_for(principal: &Principal, env: Option<&str>) -> Result<Vec<String>, ApiError> {
    let Some(env) = env else {
        return Ok(principal.env_scopes.clone());
    };
    if !principal.env_allowed(env) {
        return Err(forbidden(format!(
            "environment {env} is outside the principal's scopes"
        )));
    }
    Ok(vec![env.to_string()])
}

pub(super) fn validate(params: StarMapParams, principal: &Principal) -> Result<Plan, ApiError> {
    let range = params.range.unwrap_or_else(|| DEFAULT_RANGE.to_string());
    let Some(range_s) = parse_range(&range) else {
        return Err(bad_request(invalid_range(&range)));
    };
    let envs = envs_for(principal, params.env.as_deref())?;
    let focus = params.focus.filter(|f| !f.is_empty());
    let depth = check_depth(params.depth)?.filter(|_| focus.is_some());
    let kinds = params.kinds.as_deref().map(parse_kinds).transpose()?;
    let blast = check_view(params.view.as_deref(), focus.as_deref())?;
    let query = StarQuery {
        range,
        env: params.env,
        scope: (!envs.is_empty()).then(|| envs.clone()),
        focus,
        depth,
        kinds: kinds.filter(|k| !k.is_empty()),
        budget: check_budget(params.budget)?,
        include_runs: check_include(params.include.as_deref())?,
        blast,
        // As in `GET /api/starmap/dependants`, so the two name the same nodes.
        keep_without_env: blast && principal.env_scopes.is_empty(),
    };
    Ok(Plan {
        query,
        range_s,
        envs,
    })
}

fn org_units(org: &OrgTree) -> Vec<OrgUnitRow> {
    org.unit_ids()
        .map(|id| OrgUnitRow {
            path: org.path_of(id),
            name: org.node(id).name.clone(),
            kind: org.node(id).kind.clone(),
        })
        .collect()
}

/// Each name with the path of the unit `owner` gives it; names nobody
/// claims are left out. `owner` is always a method of [`OrgTree`], the
/// one place an `org.yaml` pattern is matched.
fn owners(
    org: &OrgTree,
    names: BTreeSet<String>,
    owner: impl Fn(&str) -> Option<usize>,
) -> BTreeMap<String, String> {
    names
        .into_iter()
        .filter_map(|name| {
            let unit = owner(&name)?;
            Some((name, org.path_of(unit)))
        })
        .collect()
}

/// The active functions of the register, one row each whatever the
/// number of their licensed activities, with the services the register
/// maps to them out of `names`.
fn functions(register: &IctRegister, names: &BTreeSet<String>) -> Vec<FunctionRow> {
    let mut rows: BTreeMap<&str, FunctionRow> = BTreeMap::new();
    for function in register.functions.iter().filter(|f| f.active) {
        let id = function.function_id.as_str();
        rows.entry(id).or_insert_with(|| FunctionRow {
            id: id.to_string(),
            tier: function.tier.clone(),
            org_unit: function.org_unit.clone(),
            services: BTreeSet::new(),
        });
    }
    let mappings = register.services.iter().filter(|m| m.kind == MAP_SERVICE);
    for mapping in mappings {
        if let Some(row) = rows.get_mut(mapping.function_id.as_str()) {
            row.services.extend(services_named(&mapping.pattern, names));
        }
    }
    rows.into_values().collect()
}

/// The services one register pattern names: each of `names` it matches
/// with the one `org.yaml` matcher, and the pattern itself when it is a
/// name, not empty and with no `*`.
fn services_named(pattern: &str, names: &BTreeSet<String>) -> Vec<String> {
    let literal = !pattern.is_empty() && !pattern.contains('*');
    let matched = names.iter().filter(|name| glob_match(pattern, name));
    matched
        .cloned()
        .chain(literal.then(|| pattern.to_string()))
        .collect()
}

/// A non-empty string column.
fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn count(row: &Value, key: &str) -> u64 {
    row.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Most values of one detail read for one row: one more than a node
/// lists, so the node says that there are more.
const DETAIL_READ: usize = DETAIL_VALUES + 1;
/// Most characters of one value of a detail.
const DETAIL_CHARS: usize = 200;

/// The distinct values of `expr` in a group, each cut to
/// [`DETAIL_CHARS`]: the smallest [`DETAIL_READ`], sorted, and NULL when
/// the group has none. `expr` is fixed text of this module, never a
/// request.
fn detail_list_sql(expr: &str) -> String {
    format!(
        "list_slice(list_sort(list(DISTINCT left({expr}, {DETAIL_CHARS})) \
         FILTER (WHERE {expr} IS NOT NULL)), 1, {DETAIL_READ})"
    )
}

/// The attribute `key` of the map `attrs`, trimmed, NULL when blank. The
/// key is fixed text of this module, never a request.
fn attr_sql(attrs: &str, key: &str) -> String {
    format!("NULLIF(trim({attrs}['{key}']), '')")
}

/// An address attribute with its port attribute as one text: `db-1:5432`,
/// `[fd00::1]:5432`, or the address alone when the port is absent or not
/// a number. The address is written as [`PEER_NAME_SQL`] writes one: in
/// lower case, without a port of its own. NULL without an address.
fn endpoint_sql(attrs: &str, address_key: &str, port_key: &str) -> String {
    let address = format!(
        "NULLIF(lower(regexp_replace(regexp_replace(trim({attrs}['{address_key}']), \
         '^\\[([^\\]]*)\\](:[0-9]+)?$', '\\1'), '^([^:]*):[0-9]+$', '\\1')), '')"
    );
    let port = format!("trim({attrs}['{port_key}'])");
    format!(
        "CASE WHEN {address} IS NULL THEN NULL \
         WHEN NOT regexp_full_match(COALESCE({port}, ''), '[0-9]{{1,5}}') THEN {address} \
         WHEN contains({address}, ':') THEN '[' || {address} || ']:' || {port} \
         ELSE {address} || ':' || {port} END"
    )
}

/// The first of the attributes `keys` of the map `attrs` that is not
/// blank.
fn first_attr_sql(attrs: &str, keys: &[&str]) -> String {
    let each: Vec<String> = keys.iter().map(|key| attr_sql(attrs, key)).collect();
    format!("COALESCE({})", each.join(", "))
}

/// The values of the list column `column` of a row, as a detail reads
/// them: texts that are not blank.
fn detail_values(row: &Value, column: &str) -> BTreeSet<String> {
    row.get(column)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect()
}

/// The details of a row: each key with the values of its list column,
/// the keys with no value left out.
fn details_of(row: &Value, columns: &[(DetailKey, &str)]) -> Details {
    columns
        .iter()
        .map(|(key, column)| (*key, detail_values(row, column)))
        .filter(|(_, values)| !values.is_empty())
        .collect()
}

/// The entity type of a Kubernetes namespace: it is in no namespace.
const NAMESPACE_TYPE: &str = "k8s.namespace";
/// The description keys that name the workload an entity belongs to,
/// each with the kind of that workload, the nearest to a person first: a
/// pod of a deployment names its replica set too, and a job its cron
/// job.
const OWNER_KEYS: &[(&str, &str, &str)] = &[
    ("k8s.deployment", "k8s.deployment.name", "deployment"),
    ("k8s.statefulset", "k8s.statefulset.name", "statefulset"),
    ("k8s.daemonset", "k8s.daemonset.name", "daemonset"),
    ("k8s.cronjob", "k8s.cronjob.name", "cronjob"),
    ("k8s.job", "k8s.job.name", "job"),
    ("k8s.replicaset", "k8s.replicaset.name", "replicaset"),
];

/// The first text of a description entry.
fn described(description: &Value, key: &str) -> Option<String> {
    description
        .get(key)
        .map(description_values)
        .and_then(|values| values.into_iter().next())
}

/// The entity type of a container.
const CONTAINER_TYPE: &str = "container";

/// The name of an entity of `entity_type`: `<type>.name` of its
/// description, and for a container the name Kubernetes or its runtime
/// gave it.
fn object_name(entity_type: &str, description: &Value) -> Option<String> {
    let own = described(description, &format!("{entity_type}.name"));
    if entity_type != CONTAINER_TYPE {
        return own;
    }
    own.or_else(|| described(description, "k8s.container.name"))
}

/// Kind and name of the workloads that may own an entity, the one to
/// hang it from first: what `k8s.workload.kind` and `k8s.workload.name`
/// say, then each of [`OWNER_KEYS`] that has a value and is not the
/// entity itself.
fn object_owners(entity_type: &str, description: &Value) -> Vec<(String, String)> {
    let named = described(description, "k8s.workload.kind")
        .zip(described(description, "k8s.workload.name"));
    let by_key = OWNER_KEYS
        .iter()
        .filter(|(own, _, _)| *own != entity_type)
        .filter_map(|(_, key, kind)| Some(((*kind).to_string(), described(description, key)?)));
    named.into_iter().chain(by_key).collect()
}

/// What the description of an entity that is neither a host nor a
/// deployment says about it: its phase, the image of a container, and
/// for a node what a host says.
fn object_details(entity_type: &str, description: &Value) -> Details {
    let mut details = described_host(description);
    let phase = described(description, &format!("{entity_type}.phase"));
    let image = described(description, "container.image.name").map(|name| {
        match described(description, "container.image.tag") {
            Some(tag) => format!("{name}:{tag}"),
            None => name,
        }
    });
    for (key, value) in [(DetailKey::Phase, phase), (DetailKey::Image, image)] {
        if let Some(value) = value {
            details.entry(key).or_default().insert(value);
        }
    }
    details
}

/// The description keys a host detail is read from, the first that has a
/// value. The keys are those of the semantic conventions for `host`,
/// `os` and `cloud`.
const HOST_DETAIL_KEYS: &[(DetailKey, &[&str])] = &[
    (DetailKey::Ip, &["host.ip"]),
    (DetailKey::Mac, &["host.mac"]),
    (DetailKey::Arch, &["host.arch"]),
    (DetailKey::HostType, &["host.type"]),
    (DetailKey::Os, &["os.description", "os.name", "os.type"]),
    (DetailKey::OsVersion, &["os.version"]),
    (DetailKey::Cloud, &["cloud.provider"]),
    (DetailKey::Region, &["cloud.region"]),
    (DetailKey::Zone, &["cloud.availability_zone"]),
];

/// The values of one description entry: a text, a number, or a list of
/// them, each cut to [`DETAIL_CHARS`], the smallest [`DETAIL_READ`].
fn description_values(value: &Value) -> BTreeSet<String> {
    let one = |value: &Value| -> Option<String> {
        let text = match value {
            Value::String(text) => text.trim().to_string(),
            Value::Number(number) => number.to_string(),
            _ => return None,
        };
        (!text.is_empty()).then(|| text.chars().take(DETAIL_CHARS).collect())
    };
    let all: BTreeSet<String> = match value {
        Value::Array(items) => items.iter().filter_map(one).collect(),
        other => one(other).into_iter().collect(),
    };
    all.into_iter().take(DETAIL_READ).collect()
}

/// What the description of a host entity says about the host. The
/// column holds JSON, which a row gives as an object or as its text.
fn host_details(description: Option<&Value>) -> Details {
    described_host(&description_of(description))
}

/// The description of an entity as an object. The column holds JSON,
/// which a row gives as an object or as its text.
fn description_of(description: Option<&Value>) -> Value {
    match description {
        Some(Value::String(text)) => serde_json::from_str(text).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    }
}

/// The host details of a description that is an object.
fn described_host(description: &Value) -> Details {
    HOST_DETAIL_KEYS
        .iter()
        .filter_map(|(key, names)| {
            let values = names
                .iter()
                .filter_map(|name| description.get(name))
                .map(description_values)
                .find(|values| !values.is_empty())?;
            Some((*key, values))
        })
        .collect()
}

/// Rows with whether more were left unread.
type Capped<T> = (Vec<T>, bool);

/// The row limit of each capped source.
#[derive(Clone, Copy)]
struct Caps {
    covers: usize,
    articles: usize,
    depends: usize,
    /// Rows of who declared what: one for each source of a service, and one
    /// for each source of a dependency.
    declarations: usize,
    /// Services that other tools saw, one row for each tool, and calls.
    outside: usize,
    gaps: usize,
    peers: usize,
    hosts: usize,
    /// Entities that are neither a host nor a deployment.
    objects: usize,
    /// Pairs of a service and a host its spans name.
    host_links: usize,
}

impl Caps {
    const fn all(limit: usize) -> Self {
        Self {
            covers: limit,
            articles: limit,
            depends: limit,
            declarations: limit,
            outside: limit,
            gaps: limit,
            peers: limit,
            hosts: limit,
            objects: limit,
            host_links: limit,
        }
    }

    /// The limits of one map. The peers, the hosts and the other
    /// entities are nodes, and no map shows more nodes than the largest
    /// budget; the tables of the graph hold the whole history.
    const fn of_a_map() -> Self {
        Self {
            peers: PEER_ROW_LIMIT,
            hosts: HOST_ROW_LIMIT,
            objects: HOST_ROW_LIMIT,
            ..Self::all(GRAPH_ROW_LIMIT)
        }
    }
}

/// At most `limit` rows of `sql`, in a stable order so that a capped
/// read returns the same rows every time. `source` names what is read,
/// as `table.kind`, in the log and in the error. The statement is never
/// logged as such; the store's own message for a failed read
/// (`error.message`) may quote the part of it that failed.
fn capped_rows(
    reader: &Reader,
    source: &str,
    sql: &str,
    limit: usize,
) -> Result<Capped<Value>, String> {
    let stmt = Bound {
        sql: sql.to_string(),
        binds: Binds::new(),
    };
    capped_bound_rows(reader, source, &stmt, limit)
}

/// [`capped_rows`] of a statement with bound values.
fn capped_bound_rows(
    reader: &Reader,
    source: &str,
    stmt: &Bound,
    limit: usize,
) -> Result<Capped<Value>, String> {
    let capped = Bound {
        sql: capped_sql(&stmt.sql, limit),
        binds: stmt.binds.clone(),
    };
    let mut found = bound_rows(reader, &capped).map_err(|error| {
        tracing::warn!(source, error.message = %error, "star map source read failed");
        format!("star map source {source}: {error}")
    })?;
    let cut = found.len() > limit;
    if cut {
        tracing::warn!(
            source,
            limit,
            "star map source read stopped at its row limit"
        );
    }
    found.truncate(limit);
    Ok((found, cut))
}

/// At most `limit` rows of `sql` and one more, in a stable order: the one
/// more says that the read was cut.
fn capped_sql(sql: &str, limit: usize) -> String {
    let probe = limit.saturating_add(1);
    format!("{sql} ORDER BY ALL LIMIT {probe}")
}

/// The framework references of the verified manual records of the window.
fn manual_refs_sql(window: &Window) -> Bound {
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list(
        "m.target_environment",
        &window.envs,
        &mut binds,
    ));
    let sql = format!(
        "SELECT m.id AS id, unnest(m.framework_refs) AS reference \
         FROM manual_experiments m \
         WHERE m.status = 'verified' AND m.executed_at_ns >= {} \
         AND m.executed_at_ns < {}{scope}",
        window.from_ns, window.to_ns
    );
    Bound { sql, binds }
}

/// The graph nodes of the kind `kind`, one of the fixed kinds the Star Map
/// reads. The kind is written into the statement: it is taken only from
/// that fixed list, never from a request.
fn nodes_of_kind_sql(kind: &str) -> String {
    format!("SELECT id, label FROM graph_nodes WHERE kind = '{kind}'")
}

/// Q1, the service catalogue: one row per distinct resource-attribute
/// tuple. Experiment root spans are left out because their target columns
/// name the system under test, not the system the runner belongs to.
fn services_sql(window: &Window) -> Bound {
    // A key is written into the statement: it is taken only from the fixed
    // attribute names below, never from a request.
    let attr = |key: &str| format!("NULLIF(resource_attrs['{key}'], '')");
    let versions = detail_list_sql("NULLIF(trim(service_version), '')");
    let host_names = detail_list_sql(&attr_sql("resource_attrs", "host.name"));
    let ips = detail_list_sql(&attr_sql("resource_attrs", "k8s.pod.ip"));
    // Where a server span says the service was reached.
    let endpoints = detail_list_sql(&format!(
        "CASE WHEN upper(span_kind) = 'SERVER' THEN {} END",
        endpoint_sql("span_attrs", "server.address", "server.port")
    ));
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list(
        "target_environment",
        &window.envs,
        &mut binds,
    ));
    let sql = format!(
        "SELECT service_name AS service, {} AS entity_id, {} AS entity_tier, \
         {} AS entity_owner, NULLIF(target_system, '') AS system, {} AS component, \
         NULLIF(target_environment, '') AS environment, {} AS k8s_namespace, \
         {} AS k8s_deployment, MAX(service_version) AS version, COUNT(*) AS spans, \
         MAX(ts_ns) AS last_seen_ns, {versions} AS versions, {host_names} AS host_names, \
         {ips} AS ips, {endpoints} AS endpoints \
         FROM spans WHERE ts_ns >= {} AND ts_ns < {} AND service_name <> '' \
         AND span_name <> 'resilience.experiment'{scope} \
         GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9",
        attr("ict.entity.id"),
        attr("ict.entity.tier"),
        attr("ict.entity.owner"),
        attr("resilience.target.component"),
        attr("k8s.namespace.name"),
        attr("k8s.deployment.name"),
        window.from_ns,
        window.to_ns,
    );
    Bound { sql, binds }
}

fn services(
    reader: &Reader,
    window: &Window,
    levels: &BTreeMap<String, &'static str>,
) -> Result<Vec<ServiceRow>, String> {
    let found = bound_rows(reader, &services_sql(window))?;
    Ok(found
        .iter()
        .filter_map(|row| {
            let service = text(row, "service")?;
            Some(ServiceRow {
                conformance: levels.get(&service).map(|level| (*level).to_string()),
                service,
                entity_id: text(row, "entity_id"),
                entity_tier: text(row, "entity_tier"),
                entity_owner: text(row, "entity_owner"),
                system: text(row, "system"),
                component: text(row, "component"),
                environment: text(row, "environment"),
                k8s_namespace: text(row, "k8s_namespace"),
                k8s_deployment: text(row, "k8s_deployment"),
                version: text(row, "version"),
                spans: count(row, "spans"),
                last_seen_ns: row.get("last_seen_ns").and_then(Value::as_i64).unwrap_or(0),
                details: details_of(
                    row,
                    &[
                        (DetailKey::Version, "versions"),
                        (DetailKey::HostName, "host_names"),
                        (DetailKey::Ip, "ips"),
                        (DetailKey::Endpoint, "endpoints"),
                    ],
                ),
            })
        })
        .collect())
}

/// The deployments entity events reported, each as its current state
/// with its liveness, last received since the window opened. The
/// namespace and name are read from the description, where the
/// Collector's `k8s_cluster` receiver writes them. An entity that names
/// no environment is in no scope, as for the entity list.
fn deployments_sql(window: &Window) -> Bound {
    let mut binds = Binds::new();
    let namespace = binds.text(NAMESPACE_PATH);
    let name = binds.text(DEPLOYMENT_PATH);
    let entity_type = binds.text(DEPLOYMENT_TYPE);
    let from = binds.text(&window.from_ns.to_string());
    let scope = scope::and(scope::in_list("environment", &window.envs, &mut binds));
    let sql = format!(
        "SELECT json_extract_string(description, CAST({namespace} AS VARCHAR)) AS namespace, \
         json_extract_string(description, CAST({name} AS VARCHAR)) AS name, \
         environment, liveness \
         FROM entities_current \
         WHERE entity_type = CAST({entity_type} AS VARCHAR) \
         AND last_received_ns >= CAST({from} AS BIGINT){scope}"
    );
    Bound { sql, binds }
}

/// The deployments of [`deployments_sql`]; none while entity events are
/// off, whatever the store holds from a time they were on.
fn deployments(
    reader: &Reader,
    window: &Window,
    entity_events: bool,
) -> Result<Vec<DeploymentRow>, String> {
    if !entity_events {
        return Ok(Vec::new());
    }
    let found = bound_rows(reader, &deployments_sql(window))?;
    Ok(found
        .iter()
        .filter_map(|row| {
            Some(DeploymentRow {
                namespace: text(row, "namespace")?,
                name: text(row, "name")?,
                environment: text(row, "environment"),
                liveness: Liveness::parse(row.get("liveness")?.as_str()?)?,
            })
        })
        .collect())
}

/// The hosts entity events reported, each as its current state with its
/// liveness, last received since the window opened. The id is the
/// entity's `host.id`. The name and the details ([`HOST_DETAIL_KEYS`])
/// are read from the description, which holds what the event said and
/// what `resourcedetection` wrote on its resource. An entity that names no environment is in no
/// scope, as for the entity list.
fn hosts_sql(window: &Window) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(HOST_ID_KEY);
    let name = binds.text(HOST_NAME_PATH);
    let entity_type = binds.text(HOST_TYPE);
    let from = binds.text(&window.from_ns.to_string());
    let scope = scope::and(scope::in_list("environment", &window.envs, &mut binds));
    let sql = format!(
        "SELECT entity_id[CAST({id} AS VARCHAR)] AS id, \
         json_extract_string(description, CAST({name} AS VARCHAR)) AS name, \
         environment, liveness, CAST(description AS VARCHAR) AS description \
         FROM entities_current \
         WHERE entity_type = CAST({entity_type} AS VARCHAR) \
         AND last_received_ns >= CAST({from} AS BIGINT){scope}"
    );
    Bound { sql, binds }
}

/// The hosts of [`hosts_sql`], at most `limit`; none while entity events
/// are off, whatever the store holds from a time they were on. A host
/// entity known by other attributes than `host.id` is read by [`objects_sql`].
fn hosts(
    reader: &Reader,
    window: &Window,
    limit: usize,
    entity_events: bool,
) -> Result<Capped<HostRow>, String> {
    if !entity_events {
        return Ok((Vec::new(), false));
    }
    let (found, cut) =
        capped_bound_rows(reader, "entities_current.host", &hosts_sql(window), limit)?;
    let hosts = found
        .iter()
        .filter_map(|row| {
            Some(HostRow {
                id: text(row, "id")?,
                name: text(row, "name"),
                environment: text(row, "environment"),
                liveness: Liveness::parse(row.get("liveness")?.as_str()?)?,
                details: host_details(row.get("description")),
            })
        })
        .collect();
    Ok((hosts, cut))
}

/// Every entity that entity events reported and that neither
/// [`hosts_sql`] nor [`deployments_sql`] gives a node: each as its
/// current state with its liveness, last received since the window
/// opened. A host known by other attributes than `host.id`, and a
/// deployment whose description lacks its namespace or its name, are
/// among them. An entity that names no environment is in no scope, as
/// for the entity list.
fn objects_sql(window: &Window) -> Bound {
    let mut binds = Binds::new();
    let pod = binds.text(POD_UID_KEY);
    let host = binds.text(HOST_TYPE);
    let host_id = binds.text(HOST_ID_KEY);
    let deployment = binds.text(DEPLOYMENT_TYPE);
    let namespace = binds.text(NAMESPACE_PATH);
    let name = binds.text(DEPLOYMENT_PATH);
    let from = binds.text(&window.from_ns.to_string());
    let scope = scope::and(scope::in_list("environment", &window.envs, &mut binds));
    let sql = format!(
        "SELECT entity_type, entity_key, environment, liveness, \
         entity_id[CAST({pod} AS VARCHAR)] AS pod_uid, \
         CAST(description AS VARCHAR) AS description \
         FROM entities_current \
         WHERE NOT (entity_type = CAST({host} AS VARCHAR) \
         AND COALESCE(entity_id[CAST({host_id} AS VARCHAR)], '') <> '') \
         AND NOT (entity_type = CAST({deployment} AS VARCHAR) \
         AND COALESCE(json_extract_string(description, CAST({namespace} AS VARCHAR)), '') <> '' \
         AND COALESCE(json_extract_string(description, CAST({name} AS VARCHAR)), '') <> '') \
         AND last_received_ns >= CAST({from} AS BIGINT){scope}"
    );
    Bound { sql, binds }
}

/// The entities of [`objects_sql`], at most `limit`; none while entity
/// events are off, whatever the store holds from a time they were on.
fn objects(
    reader: &Reader,
    window: &Window,
    limit: usize,
    entity_events: bool,
) -> Result<Capped<ObjectRow>, String> {
    if !entity_events {
        return Ok((Vec::new(), false));
    }
    let (found, cut) = capped_bound_rows(
        reader,
        "entities_current.other",
        &objects_sql(window),
        limit,
    )?;
    let objects = found
        .iter()
        .filter_map(|row| {
            let entity_type = text(row, "entity_type")?;
            let description = description_of(row.get("description"));
            let namespace = described(&description, "k8s.namespace.name")
                .filter(|_| entity_type != NAMESPACE_TYPE);
            Some(ObjectRow {
                key: text(row, "entity_key")?,
                name: object_name(&entity_type, &description),
                namespace,
                environment: text(row, "environment"),
                liveness: Liveness::parse(row.get("liveness")?.as_str()?)?,
                owners: object_owners(&entity_type, &description),
                pod_uid: text(row, "pod_uid").or_else(|| described(&description, POD_UID_KEY)),
                node: described(&description, "k8s.node.name"),
                details: object_details(&entity_type, &description),
                entity_type,
            })
        })
        .collect();
    Ok((objects, cut))
}

/// The hosts the spans of each service name in the window: the `host.id`
/// on their resource, as `resourcedetection` writes it. Experiment root
/// spans are left out, as from the service catalogue. A link is read only
/// from this attribute, never guessed from a name.
fn service_hosts_sql(window: &Window) -> Bound {
    let mut binds = Binds::new();
    let host = format!(
        "resource_attrs[CAST({} AS VARCHAR)]",
        binds.text(HOST_ID_KEY)
    );
    let from = binds.text(&window.from_ns.to_string());
    let to = binds.text(&window.to_ns.to_string());
    let root = binds.text(RUN_ROOT_SPAN);
    let scope = scope::and(scope::in_list(
        "target_environment",
        &window.envs,
        &mut binds,
    ));
    let sql = format!(
        "SELECT DISTINCT service_name AS service, {host} AS host_id \
         FROM spans WHERE ts_ns >= CAST({from} AS BIGINT) \
         AND ts_ns < CAST({to} AS BIGINT) AND service_name <> '' \
         AND span_name <> CAST({root} AS VARCHAR) AND {host} <> ''{scope}"
    );
    Bound { sql, binds }
}

/// The pairs of [`service_hosts_sql`], at most `limit`; none while entity
/// events are off, since no host is read then.
fn service_hosts(
    reader: &Reader,
    window: &Window,
    limit: usize,
    entity_events: bool,
) -> Result<Capped<ServiceHostRow>, String> {
    if !entity_events {
        return Ok((Vec::new(), false));
    }
    let stmt = service_hosts_sql(window);
    let (found, cut) = capped_bound_rows(reader, "spans.host_id", &stmt, limit)?;
    let links = found
        .iter()
        .filter_map(|row| {
            Some(ServiceHostRow {
                service: text(row, "service")?,
                host_id: text(row, "host_id")?,
            })
        })
        .collect();
    Ok((links, cut))
}

/// Q2, observed calls: a child span whose parent belongs to another
/// service, as [`tumult_lake::calls::service_calls_sql`] reads them.
/// Scoped requests need both ends in an allowed environment.
fn calls_sql(window: &Window) -> Bound {
    tumult_lake::calls::service_calls_sql(window.from_ns, window.to_ns, &window.envs)
}

fn calls(reader: &Reader, window: &Window) -> Result<Vec<CallRow>, String> {
    let found = bound_rows(reader, &calls_sql(window))?;
    Ok(found
        .iter()
        .filter_map(|row| {
            Some(CallRow {
                client: text(row, "client")?,
                server: text(row, "server")?,
                calls: count(row, "calls"),
                errors: count(row, "errors"),
                avg_duration_ns: row
                    .get("avg_duration_ns")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
            })
        })
        .collect())
}

/// The name of the peer of the client span `s`: the first that is not
/// blank of `server.service.name`, its older names `service.peer.name`
/// and `peer.service`, `db.namespace` and `server.address`. An address
/// is written in lower case and without its port: `DB-1:5432` is `db-1`,
/// and `[FD00::1]:5432` is `fd00::1`; an IPv6 address with no brackets
/// is kept whole.
/// `db.system.name` names nothing: two databases of one kind stay two.
/// The attribute names are fixed text, never a request.
const PEER_NAME_SQL: &str = concat!(
    "COALESCE(NULLIF(trim(s.span_attrs['server.service.name']), ''), ",
    "NULLIF(trim(s.span_attrs['service.peer.name']), ''), ",
    "NULLIF(trim(s.span_attrs['peer.service']), ''), ",
    "NULLIF(trim(s.span_attrs['db.namespace']), ''), ",
    "NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), ",
    r"'^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''))",
);

/// The span attributes that name the database of a call, the first that
/// is not blank: `db.namespace` and its older name.
const DATABASE_KEYS: &[&str] = &["db.namespace", "db.name"];

/// The span attributes that name the instance, the node or the cluster a
/// database call reached, the first that is not blank. The semantic
/// conventions have no single attribute for it: `db.instance.id` is the
/// general one, deprecated without a successor, and the others belong to
/// one database each, under their present and their older names.
const DB_INSTANCE_KEYS: &[&str] = &[
    "db.instance.id",
    "oracle.db.instance.name",
    "db.mssql.instance_name",
    "elasticsearch.node.name",
    "db.elasticsearch.node.name",
    "cassandra.coordinator.id",
    "db.cassandra.coordinator.id",
];

/// Q3, calls to external peers: client spans in the window that no span
/// answers, so the peer sent none of its own, grouped by caller and peer
/// ([`PEER_NAME_SQL`]). A client span with a child span is a call between
/// services, which Q2 reads. The child is looked for in the same trace
/// and from [`PARENT_LOOKBACK_NS`] before the window opened, so a read of
/// a short window skips the row groups of older spans. The client spans of the runner are left out.
/// Errors are counted on the client span: the peer sent nothing. Every
/// value is bound; scoped requests need the caller in an allowed
/// environment. The risk scan reads its untested peers from the same rows.
pub(super) fn peers_sql(window: &Window) -> Bound {
    let mut binds = Binds::new();
    let runners = RUNNER_SERVICES
        .iter()
        .map(|name| binds.text(name))
        .collect::<Vec<_>>()
        .join(", ");
    let from = binds.text(&window.from_ns.to_string());
    let to = binds.text(&window.to_ns.to_string());
    let child_from = binds.text(&(window.from_ns - PARENT_LOOKBACK_NS).to_string());
    let scope = scope::and(scope::in_list(
        "s.target_environment",
        &window.envs,
        &mut binds,
    ));
    let attrs = "s.span_attrs";
    let endpoint = endpoint_sql(attrs, "server.address", "server.port");
    let network_peer = endpoint_sql(attrs, "network.peer.address", "network.peer.port");
    let transport = format!("lower({})", attr_sql(attrs, "network.transport"));
    let protocol = format!(
        "concat_ws('/', lower({}), {})",
        attr_sql(attrs, "network.protocol.name"),
        attr_sql(attrs, "network.protocol.version")
    );
    let protocol = format!("NULLIF({protocol}, '')");
    let database = first_attr_sql(attrs, DATABASE_KEYS);
    let db_instance = first_attr_sql(attrs, DB_INSTANCE_KEYS);
    let endpoints = detail_list_sql("k.endpoint");
    let network_peers = detail_list_sql("k.network_peer");
    let transports = detail_list_sql("k.transport");
    let protocols = detail_list_sql("k.protocol");
    let db_names = detail_list_sql("k.db_name");
    let db_instances = detail_list_sql("k.db_instance");
    let sql = format!(
        "SELECT k.client AS client, k.peer AS peer, MIN(k.technology) AS technology, \
         MIN(k.environment) AS environment, COUNT(*) AS calls, \
         COUNT(*) FILTER (WHERE k.status_code = 'Error') AS errors, \
         AVG(k.duration_ns) AS avg_duration_ns, {endpoints} AS endpoints, \
         {network_peers} AS network_peers, {transports} AS transports, \
         {protocols} AS protocols, {db_names} AS db_names, {db_instances} AS db_instances \
         FROM (SELECT s.service_name AS client, {PEER_NAME_SQL} AS peer, \
         NULLIF(trim(s.span_attrs['db.system.name']), '') AS technology, \
         NULLIF(s.target_environment, '') AS environment, s.status_code, s.duration_ns, \
         {endpoint} AS endpoint, {network_peer} AS network_peer, {transport} AS transport, \
         {protocol} AS protocol, {database} AS db_name, {db_instance} AS db_instance \
         FROM spans s \
         WHERE upper(s.span_kind) = 'CLIENT' AND s.service_name <> '' \
         AND s.service_name NOT IN ({runners}) \
         AND s.ts_ns >= CAST({from} AS BIGINT) AND s.ts_ns < CAST({to} AS BIGINT){scope} \
         AND NOT EXISTS (SELECT 1 FROM spans ch WHERE ch.trace_id = s.trace_id \
         AND ch.parent_span_id = s.span_id AND ch.ts_ns >= CAST({child_from} AS BIGINT))) AS k \
         WHERE k.peer IS NOT NULL \
         GROUP BY 1, 2"
    );
    Bound { sql, binds }
}

fn peers(reader: &Reader, window: &Window, limit: usize) -> Result<Capped<PeerRow>, String> {
    let (found, cut) = capped_bound_rows(reader, "spans.peers", &peers_sql(window), limit)?;
    let rows = found
        .iter()
        .filter_map(|row| {
            Some(PeerRow {
                client: text(row, "client")?,
                peer: text(row, "peer")?,
                technology: text(row, "technology"),
                environment: text(row, "environment"),
                calls: count(row, "calls"),
                errors: count(row, "errors"),
                avg_duration_ns: row
                    .get("avg_duration_ns")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
                details: details_of(
                    row,
                    &[
                        (DetailKey::Endpoint, "endpoints"),
                        (DetailKey::NetworkPeer, "network_peers"),
                        (DetailKey::Transport, "transports"),
                        (DetailKey::Protocol, "protocols"),
                        (DetailKey::Database, "db_names"),
                        (DetailKey::DbInstance, "db_instances"),
                    ],
                ),
            })
        })
        .collect();
    Ok((rows, cut))
}

/// The external peers that the active functions of `register` reach
/// through the calls of `window`, by the name of the peer: the rule of
/// the `dora` block of an ext node, for every tier. The reconciliation of
/// the register of information reads them.
pub(super) fn functions_by_peer(
    reader: &Reader,
    window: &Window,
    register: &IctRegister,
) -> Result<Reach, String> {
    let (peers, _) = peers(reader, window, PEER_ROW_LIMIT)?;
    let mut inputs = StarInputs {
        services: services(reader, window, &BTreeMap::new())?,
        calls: calls(reader, window)?,
        peers,
        ..StarInputs::default()
    };
    inputs.functions = functions(register, &inputs.service_names());
    let scope = (!window.envs.is_empty()).then_some(window.envs.as_slice());
    Ok(tumult_graph::starmap::functions_by_peer(&inputs, scope))
}

/// Runs and verified manual records that started inside the window. A run
/// is read from its root, which is built from the journal when the run
/// sent no trace. The outcome of a run is on its root or its completion
/// log; a run completes after it starts, so only logs since the window
/// opened are read.
fn runs_sql(window: &Window) -> Bound {
    let mut binds = Binds::new();
    let span_scope = scope::and(scope::in_list(
        "s.target_environment",
        &window.envs,
        &mut binds,
    ));
    let manual_scope = scope::and(scope::in_list(
        "m.target_environment",
        &window.envs,
        &mut binds,
    ));
    let (from, to) = (window.from_ns, window.to_ns);
    let status = tumult_lake::run_outcome_sql("s", "l");
    let completions = tumult_lake::run_completion_join_sql("s", "l", Some(from));
    let sql = format!(
        "SELECT s.experiment_id AS id, any_value(s.experiment_name) AS experiment, \
         any_value(s.target_system) AS system, any_value(s.target_environment) AS environment, \
         MIN(s.ts_ns) AS started_ns, \
         any_value({status}) AS status, \
         false AS manual \
         FROM run_roots s {completions} \
         WHERE s.experiment_id IS NOT NULL \
           AND s.experiment_name IS NOT NULL \
           AND s.ts_ns >= {from} AND s.ts_ns < {to}{span_scope} \
         GROUP BY s.experiment_id \
         UNION ALL \
         SELECT m.id, m.experiment_name, m.target_system, m.target_environment, \
         m.executed_at_ns, m.outcome_status, true \
         FROM manual_experiments m \
         WHERE m.status = 'verified' AND m.outcome_status != 'inconclusive' \
           AND m.executed_at_ns >= {from} AND m.executed_at_ns < {to}{manual_scope}"
    );
    Bound { sql, binds }
}

/// The scorecard's rule: a run fails by its verdict
/// ([`tumult_lake::run_verdict`]), a manual record unless it passed or
/// partly passed, and so does a run that never reported an outcome.
/// `None` for a run that proves nothing: it is no evidence at all.
fn failed(status: Option<&str>) -> Option<bool> {
    let status = status.map(str::to_ascii_lowercase);
    if matches!(status.as_deref(), Some("passed" | "partial")) {
        return Some(false);
    }
    match status.as_deref().and_then(tumult_lake::run_verdict) {
        Some(RunVerdict::NoEvidence) => None,
        verdict => Some(verdict != Some(RunVerdict::Pass)),
    }
}

fn runs(reader: &Reader, window: &Window) -> Result<Vec<RunRow>, String> {
    let found = bound_rows(reader, &runs_sql(window))?;
    Ok(found
        .iter()
        .filter_map(|row| {
            Some(RunRow {
                id: text(row, "id")?,
                experiment: text(row, "experiment")?,
                system: text(row, "system"),
                environment: text(row, "environment"),
                started_ns: row.get("started_ns").and_then(Value::as_i64)?,
                failed: failed(row.get("status").and_then(Value::as_str))?,
                manual: row.get("manual").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect())
}

fn status_token(status: CoverageStatus) -> &'static str {
    match status {
        CoverageStatus::Covered => "covered",
        CoverageStatus::Stale => "stale",
        CoverageStatus::Missing => "missing",
    }
}

/// One row per tested system: its latest experiments, the coverage row
/// and the posture, all from the risk scan.
fn systems(inputs: &Inputs, report: &Report) -> Vec<SystemRow> {
    let posture = tumult_risk::posture::compute(inputs);
    inputs
        .targets
        .iter()
        .map(|target| {
            let same = |name: &str, env: &Option<String>| {
                name == target.target && *env == target.environment
            };
            SystemRow {
                system: target.target.clone(),
                environment: target.environment.clone(),
                criticality: target.criticality.clone(),
                posture: posture
                    .targets
                    .iter()
                    .find(|p| same(&p.target, &p.environment))
                    .map(|p| PostureRow {
                        score: p.score,
                        band: p.band.clone(),
                    }),
                disciplines: report
                    .coverage
                    .targets
                    .iter()
                    .filter(|c| same(&c.target, &c.environment))
                    .flat_map(|c| &c.cells)
                    .map(|cell| (cell.kind.clone(), status_token(cell.status).to_string()))
                    .collect(),
                experiments: target
                    .experiments
                    .iter()
                    .map(|e| ExperimentRow {
                        name: e.name.clone(),
                        kind: e.kind.clone(),
                        passed: e.passed,
                        last_run_ns: e.last_run_ns,
                    })
                    .collect(),
            }
        })
        .collect()
}

fn namespace_of(workload: &tumult_risk::Workload) -> String {
    workload
        .namespace
        .clone()
        .unwrap_or_else(|| DEFAULT_NAMESPACE.to_string())
}

fn workloads(inputs: &Inputs) -> Vec<WorkloadRow> {
    inputs
        .workloads
        .iter()
        .map(|w| WorkloadRow {
            name: w.name.clone(),
            namespace: namespace_of(w),
            kind: w.kind.clone(),
            labels: w.labels.clone(),
        })
        .collect()
}

/// Risk subjects the Star Map has a node for: a workload or a registered
/// definition (by id). Every other subject names a discipline or an
/// objective, and the risk then belongs to its target.
fn subjects(inputs: &Inputs) -> BTreeMap<String, RiskSubject> {
    let workloads = inputs.workloads.iter().map(|w| {
        let subject = RiskSubject::Workload {
            namespace: namespace_of(w),
            name: w.name.clone(),
        };
        (w.qualified_name(), subject)
    });
    let definitions = inputs
        .definitions
        .iter()
        .map(|d| (d.id.clone(), RiskSubject::Definition(d.id.clone())));
    workloads.chain(definitions).collect()
}

/// The subject of a risk about an external peer, untested or not in the
/// register of information: its `ext` node, never a service or a system
/// of the same name.
fn peer_subject(risk: &Risk) -> Option<RiskSubject> {
    let untested = risk.rule == "untested_dependency" && risk.subject == EXTERNAL_SUBJECT;
    let peer = untested || risk.rule == PEER_RULE;
    if !peer {
        return None;
    }
    risk.target.clone().map(RiskSubject::Peer)
}

fn risk_row(risk: &Risk, subjects: &BTreeMap<String, RiskSubject>) -> RiskRow {
    RiskRow {
        target: risk.target.clone(),
        environment: risk.environment.clone(),
        subject: peer_subject(risk).or_else(|| subjects.get(&risk.subject).cloned()),
        severity: risk.severity.as_str().to_string(),
        recommended_kind: risk.recommended_kind.clone(),
        suppression: risk.suppression.as_ref().map(|s| SuppressionRow {
            actor: s.actor.clone(),
            reason: s.reason.clone(),
            expires_at_ns: s.expires_at_ns,
        }),
    }
}

fn risk_rows(inputs: &Inputs, report: &Report) -> Vec<RiskRow> {
    let subjects = subjects(inputs);
    report
        .risks
        .iter()
        .chain(&report.suppressed)
        .map(|risk| risk_row(risk, &subjects))
        .collect()
}

fn definitions(inputs: &Inputs) -> Vec<DefinitionRow> {
    inputs
        .definitions
        .iter()
        .map(|d| DefinitionRow {
            id: Some(d.id.clone()),
            name: d.name.clone(),
        })
        .collect()
}

/// The `ChaosGraph` article id a hand-written framework reference names,
/// for example `DORA Art. 25(1)` to `compliance:DORA/Art.25`. A DORA
/// reference is read as its registry id first (`dora.art25.1` names the
/// same article), as the score reads it. A paragraph suffix falls back to
/// its article. `None` when the registry has no such citation.
fn manual_article(reference: &str) -> Option<String> {
    if let Some(id) = tumult_core::compliance::requirement_id(reference) {
        return tumult_graph::requirement_article_id(&id);
    }
    let reference = reference.trim();
    reference
        .match_indices(char::is_whitespace)
        .find_map(|(at, _)| {
            let (framework, control) = reference.split_at(at);
            let whole = control.trim();
            let article = whole.split('(').next().unwrap_or(whole);
            [whole, article]
                .into_iter()
                .find_map(|c| tumult_graph::resolve_citation(framework, c))
        })
        .map(|c| tumult_graph::compliance_article_id(c.framework, c.control_id))
}

/// Evidence toward compliance articles: `ChaosGraph` edges from
/// experiments, and the framework references on manual records.
fn covers(reader: &Reader, window: &Window, limit: usize) -> Result<Capped<CoverRow>, String> {
    let (edges, cut) = capped_rows(
        reader,
        "graph_edges.evidence",
        crate::sql::EVIDENCE_EDGES,
        limit,
    )?;
    let mut out: Vec<CoverRow> = edges
        .iter()
        .filter_map(|row| {
            let src = text(row, "src")?;
            Some(CoverRow {
                from: CoverFrom::Experiment(src.strip_prefix("exp:")?.to_string()),
                article: text(row, "dst")?,
                evidenced: text(row, "rel")? == "evidences",
            })
        })
        .collect();
    let manual = bound_rows(reader, &manual_refs_sql(window))?;
    out.extend(manual.iter().filter_map(|row| {
        Some(CoverRow {
            from: CoverFrom::Manual(text(row, "id")?),
            article: manual_article(&text(row, "reference")?)?,
            evidenced: true,
        })
    }));
    Ok((out, cut))
}

/// `(id, label)` of the graph nodes of one kind.
fn graph_nodes(
    reader: &Reader,
    kind: &str,
    limit: usize,
) -> Result<Capped<(String, String)>, String> {
    let (found, cut) = capped_rows(
        reader,
        &format!("graph_nodes.{kind}"),
        &nodes_of_kind_sql(kind),
        limit,
    )?;
    let nodes = found
        .iter()
        .filter_map(|row| {
            let id = text(row, "id")?;
            let label = text(row, "label").unwrap_or_else(|| id.clone());
            Some((id, label))
        })
        .collect();
    Ok((nodes, cut))
}

fn articles(reader: &Reader, limit: usize) -> Result<Capped<ArticleRow>, String> {
    let (nodes, cut) = graph_nodes(reader, "compliance_article", limit)?;
    let rows = nodes
        .into_iter()
        .map(|(id, label)| ArticleRow { id, label })
        .collect();
    Ok((rows, cut))
}

fn gaps(reader: &Reader, limit: usize) -> Result<Capped<GapRow>, String> {
    let (nodes, cut) = graph_nodes(reader, "coverage_gap", limit)?;
    let rows = nodes
        .into_iter()
        .map(|(id, label)| GapRow { id, label })
        .collect();
    Ok((rows, cut))
}

/// Declared service dependencies from a loaded topology file.
fn depends(reader: &Reader, limit: usize) -> Result<Capped<DependsRow>, String> {
    let (found, cut) = capped_rows(
        reader,
        "graph_edges.depends_on",
        crate::sql::DEPENDS_ON_EDGES,
        limit,
    )?;
    let edges = found
        .iter()
        .filter_map(|row| {
            Some(DependsRow {
                from: text(row, "src")?.strip_prefix("svc:")?.to_string(),
                to: text(row, "dst")?.strip_prefix("svc:")?.to_string(),
            })
        })
        .collect();
    Ok((edges, cut))
}

/// The names of the services a loaded topology file declares, also those
/// with no dependency.
fn declared_services(reader: &Reader, limit: usize) -> Result<Capped<String>, String> {
    let (found, cut) = capped_rows(
        reader,
        "graph_nodes.declared_service",
        crate::sql::DECLARED_SERVICES,
        limit,
    )?;
    let names = found
        .iter()
        .filter_map(|row| Some(text(row, "id")?.strip_prefix("svc:")?.to_string()))
        .collect();
    Ok((names, cut))
}

/// Which source declares each service and each dependency, and when.
fn declarations(reader: &Reader, limit: usize) -> Result<(Declarations, bool), String> {
    let at = |row: &Value| row["imported_at_ns"].as_i64();
    let (services, cut_services) = capped_rows(
        reader,
        "topology_services",
        crate::sql::SERVICE_DECLARATIONS,
        limit,
    )?;
    let (dependencies, cut_dependencies) = capped_rows(
        reader,
        "topology_dependencies",
        crate::sql::DEPENDENCY_DECLARATIONS,
        limit,
    )?;
    let declared = Declarations {
        services: services
            .iter()
            .filter_map(|row| {
                Some(ServiceDeclaration {
                    source: text(row, "source")?,
                    service: text(row, "service")?,
                    owner: text(row, "owner"),
                    tier: text(row, "tier"),
                    imported_at_ns: at(row),
                })
            })
            .collect(),
        dependencies: dependencies
            .iter()
            .filter_map(|row| {
                Some(DependencyDeclaration {
                    source: text(row, "source")?,
                    service: text(row, "service")?,
                    depends_on: text(row, "depends_on")?,
                    imported_at_ns: at(row),
                })
            })
            .collect(),
    };
    Ok((declared, cut_services || cut_dependencies))
}

/// What the connectors read of the services since the window opened: one
/// row for each source and environment of a service.
fn outside_services_sql(window: &Window) -> Bound {
    outside_sql("service", "outside_services", window)
}

/// [`outside_services_sql`] for the calls between services.
fn outside_calls_sql(window: &Window) -> Bound {
    outside_sql("client, server, server_kind", "outside_calls", window)
}

/// The columns `what` of `table` with who saw it and when. Both are fixed
/// text of this module, never a request.
fn outside_sql(what: &str, table: &str, window: &Window) -> Bound {
    let mut binds = Binds::new();
    let from = binds.text(&window.from_ns.to_string());
    let scope = scope::and(scope::in_list("environment", &window.envs, &mut binds));
    let sql = format!(
        "SELECT {what}, environment, source, first_seen_ns, last_seen_ns, confirmed_ns, \
         calls_per_s, error_share, p99_ns \
         FROM {table} WHERE last_seen_ns >= CAST({from} AS BIGINT){scope}"
    );
    Bound { sql, binds }
}

/// Who saw the service or the call of `row`, when, and with which numbers.
fn seen_by(row: &Value) -> Option<SeenBy> {
    let number = |name: &str| row.get(name).and_then(Value::as_f64);
    let time = |name: &str| row.get(name).and_then(Value::as_i64);
    Some(SeenBy {
        source: text(row, "source")?,
        first_seen_ns: time("first_seen_ns")?,
        last_seen_ns: time("last_seen_ns")?,
        confirmed_ns: time("confirmed_ns")?,
        calls_per_s: number("calls_per_s"),
        error_share: number("error_share"),
        p99_ns: number("p99_ns"),
    })
}

/// The services that other tools saw, at most `limit` rows.
fn outside_services(
    reader: &Reader,
    window: &Window,
    limit: usize,
) -> Result<Capped<OutsideServiceRow>, String> {
    let stmt = outside_services_sql(window);
    let (found, cut) = capped_bound_rows(reader, "outside_services", &stmt, limit)?;
    let rows = found
        .iter()
        .filter_map(|row| {
            Some(OutsideServiceRow {
                service: text(row, "service")?,
                environment: text(row, "environment")?,
                seen: seen_by(row)?,
            })
        })
        .collect();
    Ok((rows, cut))
}

/// The calls that other tools saw, at most `limit` rows.
fn outside_calls(
    reader: &Reader,
    window: &Window,
    limit: usize,
) -> Result<Capped<OutsideCallRow>, String> {
    let stmt = outside_calls_sql(window);
    let (found, cut) = capped_bound_rows(reader, "outside_calls", &stmt, limit)?;
    let rows = found
        .iter()
        .filter_map(|row| {
            Some(OutsideCallRow {
                client: text(row, "client")?,
                server: text(row, "server")?,
                server_is_service: text(row, "server_kind").map(|kind| kind == "service"),
                environment: text(row, "environment")?,
                seen: seen_by(row)?,
            })
        })
        .collect();
    Ok((rows, cut))
}

/// The SLOs in use, a draft or active: the newest version of each SLO that
/// is not retired, with how it stands over its window at `now_ns`.
fn slos(reader: &Reader, now_ns: i64) -> Result<Vec<SloRow>, String> {
    let stored = reader.current_slos().map_err(|e| e.to_string())?;
    stored
        .into_iter()
        .filter(|slo| slo.status != SloStatus::Retired)
        .map(|slo| {
            Ok(SloRow {
                standing: Some(super::slos::standing_on_map(reader, &slo, now_ns)?),
                id: slo.definition.id().to_string(),
                name: slo.definition.name().to_string(),
                service: slo.definition.service().to_string(),
                environment: slo.definition.environment().map(str::to_string),
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)] // what the org file and the daemon give the map
fn load(
    reader: &Reader,
    window: &Window,
    manifests_dir: Option<&FsPath>,
    org: &OrgTree,
    caps: Caps,
    params: &HouseParams,
    binding: &Binding,
    entity_events: bool,
) -> Result<StarInputs, String> {
    let risk_inputs = risks::gather(
        reader,
        window.to_ns,
        window.from_ns,
        &window.envs,
        manifests_dir,
        params,
        binding,
    )?;
    let report = tumult_risk::scan(&risk_inputs);
    let levels = conformance::levels(reader, window.from_ns, &window.envs)?;
    let (covers, cut_covers) = covers(reader, window, caps.covers)?;
    let (articles, cut_articles) = articles(reader, caps.articles)?;
    let (depends, cut_depends) = depends(reader, caps.depends)?;
    let (declared_services, cut_declared) = declared_services(reader, caps.depends)?;
    let (declarations, cut_declarations) = declarations(reader, caps.declarations)?;
    let (outside_services, cut_outside) = outside_services(reader, window, caps.outside)?;
    let (outside_calls, cut_outside_calls) = outside_calls(reader, window, caps.outside)?;
    let (gaps, cut_gaps) = gaps(reader, caps.gaps)?;
    let (peers, cut_peers) = peers(reader, window, caps.peers)?;
    let (hosts, cut_hosts) = hosts(reader, window, caps.hosts, entity_events)?;
    let (objects, cut_objects) = objects(reader, window, caps.objects, entity_events)?;
    let (service_hosts, cut_host_links) =
        service_hosts(reader, window, caps.host_links, entity_events)?;
    let mut inputs = StarInputs {
        as_of_ns: window.to_ns,
        org_units: org_units(org),
        services: services(reader, window, &levels)?,
        calls: calls(reader, window)?,
        peers,
        systems: systems(&risk_inputs, &report),
        workloads: workloads(&risk_inputs),
        deployments: deployments(reader, window, entity_events)?,
        hosts,
        objects,
        service_hosts,
        risks: risk_rows(&risk_inputs, &report),
        definitions: definitions(&risk_inputs),
        runs: runs(reader, window)?,
        covers,
        articles,
        depends,
        declared_services,
        declarations,
        outside_services,
        outside_calls,
        gaps,
        slos: slos(reader, window.to_ns)?,
        truncated: cut_covers
            || cut_articles
            || cut_depends
            || cut_declared
            || cut_declarations
            || cut_outside
            || cut_outside_calls
            || cut_gaps
            || cut_peers
            || cut_hosts
            || cut_objects
            || cut_host_links,
        ..StarInputs::default()
    };
    let register = reader.ict_register().map_err(|e| e.to_string())?;
    inputs.functions = functions(&register, &inputs.service_names());
    inputs.entity_owners = owners(org, inputs.entity_ids(), |id| org.assign_entity(id));
    inputs.experiment_owners = owners(org, inputs.experiment_names(), |name| {
        org.owner_of_experiment(name)
    });
    Ok(inputs)
}

/// Assemble inside a `starmap.assemble` span that records what was asked
/// for and how large the answer is. `envs` is the number of environments
/// the request is confined to, `0` for all of them.
fn assemble_traced(
    parent: &tracing::Span,
    inputs: &StarInputs,
    query: &StarQuery,
    envs: usize,
) -> StarMap {
    let span = tracing::info_span!(
        parent: parent,
        "starmap.assemble",
        range = %query.range,
        envs,
        nodes = tracing::field::Empty,
        edges = tracing::field::Empty,
        clustered = tracing::field::Empty,
    );
    let _entered = span.enter();
    let map = assemble(inputs, query);
    span.record("nodes", map.counts.nodes);
    span.record("edges", map.counts.edges);
    span.record("clustered", map.counts.clustered);
    map
}

/// The cache key: every parameter that shapes the response, and the
/// principal's scopes, never only the `env` parameter. JSON keeps the
/// parts apart whatever characters they carry.
pub(super) fn cache_key(query: &StarQuery, scopes: &[String]) -> String {
    let mut scopes = scopes.to_vec();
    scopes.sort();
    scopes.dedup();
    let mut kinds: Vec<&str> = query
        .kinds
        .iter()
        .flatten()
        .map(|kind| kind.as_str())
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    json!({
        "range": query.range,
        "scopes": scopes,
        "env": query.env,
        "focus": query.focus,
        "depth": query.depth,
        "kinds": query.kinds.as_ref().map(|_| kinds),
        "budget": query.budget,
        "runs": query.include_runs,
        "blast": query.blast,
    })
    .to_string()
}

/// Whether the request asks for a response read from the lake now.
fn wants_fresh(headers: &HeaderMap) -> bool {
    headers
        .get_all(CACHE_CONTROL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|directive| directive.trim().eq_ignore_ascii_case("no-cache"))
}

/// The oldest stored response this request accepts. `no-cache` is
/// honoured down to [`REFRESH_FLOOR`] and no further, so no viewer can
/// make every request read the lake.
pub(super) fn max_age(headers: &HeaderMap) -> Duration {
    if wants_fresh(headers) {
        return REFRESH_FLOOR;
    }
    TTL
}

/// Whether `If-None-Match` names `etag`. The comparison is weak, as the
/// header asks: `W/"x"` matches `"x"`, and `*` matches anything.
fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| candidate == "*" || candidate.trim_start_matches("W/") == etag)
}

/// The response for a serialised map: `304` when the caller already
/// holds it. `private` because the body depends on who asked, `no-cache`
/// so a browser revalidates with the `ETag` instead of trusting a copy.
pub(super) fn respond(map: &CachedMap, headers: &HeaderMap) -> Response {
    let validators = [
        (ETAG, map.etag.clone()),
        (CACHE_CONTROL, "private, no-cache".to_string()),
    ];
    if not_modified(headers, &map.etag) {
        return (StatusCode::NOT_MODIFIED, validators).into_response();
    }
    let json = [(CONTENT_TYPE, "application/json")];
    (validators, json, map.body.clone()).into_response()
}

/// How the services of a map were seen in the last `days` days, by node id.
#[derive(Serialize)]
struct NodeLayers {
    days: i64,
    nodes: BTreeMap<String, layers::Service>,
}

/// The response: the graph, and how its services were seen.
#[derive(Serialize)]
struct MapAnswer {
    #[serde(flatten)]
    map: StarMap,
    layers: NodeLayers,
}

/// Whether `node` has the name of a service, as a run names its target and a
/// signal its sender. Tumult does not look at itself.
fn is_a_service(node: &StarNode) -> bool {
    matches!(
        node.kind,
        StarKind::System | StarKind::Service | StarKind::Ext
    ) && !RUNNER_SERVICES.contains(&node.label.as_str())
}

/// How each service of `map` was seen: in its environment, else in that of
/// the map, else where a run tested it.
fn node_layers(map: &StarMap, seen: &Seen) -> NodeLayers {
    let of = |node: &StarNode| match node.env.as_deref().or(map.env.as_deref()) {
        Some(environment) => seen.of(&node.label, Some(environment)),
        None => seen.anywhere(&node.label),
    };
    let services = map.nodes.iter().filter(|node| is_a_service(node));
    NodeLayers {
        days: layers::DAYS,
        nodes: services.map(|node| (node.id.clone(), of(node))).collect(),
    }
}

/// Read, assemble and serialise on the blocking pool. How the services were
/// seen is read in all the environments of the caller, `scopes`, as the table
/// of the coverage by layer reads it: a signal that names no environment
/// would not count in a map of one.
async fn build(
    state: &ApiState,
    query: StarQuery,
    window: Window,
    scopes: Vec<String>,
) -> Result<CachedMap, ApiError> {
    let parent = tracing::Span::current();
    let envs = window.envs.len();
    let to_ns = window.to_ns;
    let read = move |reader: &Reader| Seen::read(reader, to_ns, &scopes);
    let seen = with_reader(&state.db_path, read).await?;
    build_with(state, window, move |inputs| {
        let map = assemble_traced(&parent, &inputs, &query, envs);
        let layers = node_layers(&map, &seen);
        serde_json::to_vec(&MapAnswer { map, layers })
            .map(CachedMap::new)
            .map_err(|e| e.to_string())
    })
    .await
}

/// Read the rows of the map in `window` and give them to `answer`, both on
/// the blocking pool.
pub(super) async fn build_with(
    state: &ApiState,
    window: Window,
    answer: impl FnOnce(StarInputs) -> Result<CachedMap, String> + Send + 'static,
) -> Result<CachedMap, ApiError> {
    let org = state.org();
    let manifests_dir: Option<PathBuf> = state.manifests_dir().cloned();
    let params = state.score_runtime().params();
    let binding = state.score_runtime().binding();
    let entity_events = state.entity_events;
    let read = move |reader: &Reader| {
        load(
            reader,
            &window,
            manifests_dir.as_deref(),
            &org,
            Caps::of_a_map(),
            &params,
            &binding,
            entity_events,
        )
    };
    read_then_build(&state.db_path, read, answer).await
}

/// The map `plan` asks for: the stored one, or the one `read` returns
/// for the window as it is when the read starts.
pub(super) async fn cached<F, Fut>(
    cache: &StarMapCache,
    key: &str,
    max_age: Duration,
    plan: Plan,
    read: F,
) -> Result<Arc<CachedMap>, ApiError>
where
    F: FnOnce(StarQuery, Window) -> Fut,
    Fut: Future<Output = Result<CachedMap, ApiError>>,
{
    // The cache calls this when the request's turn to read has come.
    let build = || {
        let window = plan.window(now_ns());
        read(plan.query, window)
    };
    let answered = cache.get_or_build(key, max_age, build).await;
    answered.map_err(|miss| match miss {
        Miss::Busy => busy(),
        Miss::Failed(error) => error,
    })
}

/// `503` with `Retry-After`: more requests wait for the lake than the
/// cache lets wait, or this one waited as long as one may.
fn busy() -> ApiError {
    let retry = [(RETRY_AFTER_HEADER, RETRY_AFTER.as_secs().to_string())];
    let error = json!({"error": "too many star map requests are waiting; try again shortly"});
    (StatusCode::SERVICE_UNAVAILABLE, retry, axum::Json(error))
        .into_response()
        .into()
}

pub(crate) async fn starmap(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<StarMapParams>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let plan = validate(params, &principal)?;
    let key = cache_key(&plan.query, &principal.env_scopes);
    let max_age = max_age(&headers);
    // A reload of the org file is no API write: the cache follows it here.
    let org_version = state.score_runtime().org_version();
    state.starmap_cache.follow_org(org_version);
    let read = |query, window| build(&state, query, window, principal.env_scopes.clone());
    let map = cached(&state.starmap_cache, &key, max_age, plan, read).await?;
    Ok(respond(&map, &headers))
}

/// The statements of the Star Map, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let open = Window {
        from_ns: 1_774_900_000_000_000_000,
        to_ns: 1_774_986_400_000_000_000,
        envs: vec![],
    };
    let prod = Window {
        from_ns: open.from_ns,
        to_ns: open.to_ns,
        envs: vec!["prod".to_string()],
    };
    tumult_test_utils::sql_statements![
        services_sql(&open),
        services_sql(&prod),
        calls_sql(&prod),
        capped_sql(&peers_sql(&prod).sql, 5_000),
        runs_sql(&open),
        runs_sql(&prod),
        capped_sql(crate::sql::EVIDENCE_EDGES, 5_000),
        capped_sql(crate::sql::DEPENDS_ON_EDGES, 5_000),
        manual_refs_sql(&prod),
        capped_sql(&nodes_of_kind_sql("compliance_article"), 5_000),
        capped_sql(&nodes_of_kind_sql("coverage_gap"), 5_000),
        deployments_sql(&open),
        deployments_sql(&prod),
        capped_sql(&hosts_sql(&open).sql, 5_000),
        capped_sql(&hosts_sql(&prod).sql, 5_000),
        capped_sql(&objects_sql(&open).sql, 5_000),
        capped_sql(&objects_sql(&prod).sql, 5_000),
        capped_sql(&service_hosts_sql(&open).sql, 5_000),
        capped_sql(&service_hosts_sql(&prod).sql, 5_000),
        capped_sql(&outside_services_sql(&prod).sql, 5_000),
        capped_sql(&outside_calls_sql(&prod).sql, 5_000),
    ]
}

#[cfg(test)]
mod tests {
    use tumult_otel::logging::testing::{capture_closed_spans, capture_json};

    #[test]
    fn a_description_entry_gives_its_texts_and_numbers_and_nothing_else() {
        let values =
            |value: Value| -> Vec<String> { description_values(&value).into_iter().collect() };
        assert_eq!(values(serde_json::json!(" node-a ")), vec!["node-a"]);
        assert_eq!(values(serde_json::json!(5432)), vec!["5432"]);
        assert_eq!(
            values(serde_json::json!(["fd00::4", 7, "", true, {"a": 1}, "10.0.0.4"])),
            vec!["10.0.0.4", "7", "fd00::4"]
        );
        assert!(values(serde_json::json!({"a": "b"})).is_empty());
        assert!(values(Value::Null).is_empty());
        let long = "x".repeat(DETAIL_CHARS + 5);
        assert_eq!(values(serde_json::json!(long))[0].len(), DETAIL_CHARS);
        let many: Vec<String> = (0..40).map(|n| format!("v{n:02}")).collect();
        assert_eq!(values(serde_json::json!(many)).len(), DETAIL_READ);
    }

    #[test]
    fn a_map_reads_no_more_nodes_than_the_largest_budget_shows() {
        let caps = Caps::of_a_map();
        assert_eq!(
            (caps.peers, caps.hosts, caps.objects),
            (MAX_BUDGET, MAX_BUDGET, MAX_BUDGET)
        );
        assert_eq!(
            (
                caps.covers,
                caps.articles,
                caps.depends,
                caps.declarations,
                caps.gaps,
                caps.host_links
            ),
            (
                GRAPH_ROW_LIMIT,
                GRAPH_ROW_LIMIT,
                GRAPH_ROW_LIMIT,
                GRAPH_ROW_LIMIT,
                GRAPH_ROW_LIMIT,
                GRAPH_ROW_LIMIT
            )
        );
    }

    use super::*;

    fn plan() -> Plan {
        Plan {
            query: StarQuery::default(),
            range_s: 3_600,
            envs: vec![],
        }
    }

    #[tokio::test]
    async fn a_waiter_reads_a_window_that_ends_after_the_write_it_waited_through() {
        let cache = StarMapCache::default();
        let release = tokio::sync::Notify::new();
        // The leader reads the lake, slowly, and then fails.
        let leader = cached(&cache, "k", TTL, plan(), |_, _| async {
            release.notified().await;
            Err(crate::error::unavailable("lake gone"))
        });
        // The waiter arrives while the leader reads.
        let waiter = cached(&cache, "k", TTL, plan(), |_, window: Window| async move {
            Ok(CachedMap::new(window.to_ns.to_string().into_bytes()))
        });
        tokio::pin!(leader, waiter);
        assert!(futures_poll(&mut leader).await.is_none());
        assert!(futures_poll(&mut waiter).await.is_none(), "it queues");

        // A write lands, then the leader gives up and the waiter reads.
        // sleep: the clock moves past the window the leader read before the write
        std::thread::sleep(Duration::from_millis(2));
        cache.clear();
        let cleared_ns = now_ns();
        release.notify_one();
        assert!(leader.await.is_err());
        let Ok(map) = waiter.await else {
            panic!("the waiter's read failed");
        };
        let read_to_ns: i64 = String::from_utf8_lossy(&map.body).parse().expect("to_ns");
        assert!(
            read_to_ns >= cleared_ns,
            "the window ends {} ns before the write",
            cleared_ns - read_to_ns
        );
    }

    #[tokio::test]
    async fn a_request_the_cache_refuses_is_told_when_to_come_back() {
        let cache = StarMapCache::default();
        let mut held = Vec::new();
        // More requests than the cache lets wait, each for its own map
        // and each stuck in its read.
        for i in 0..80 {
            let key = format!("k{i}");
            let cache = &cache;
            let mut ask = Box::pin(async move {
                let stuck = |_, _| std::future::pending::<Result<CachedMap, ApiError>>();
                cached(cache, &key, TTL, plan(), stuck).await
            });
            if let Some(answer) = futures_poll(&mut ask).await {
                let Err(refused) = answer else {
                    panic!("a stuck read answered");
                };
                let response = refused.into_response();
                assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
                assert_eq!(response.headers()[RETRY_AFTER_HEADER], "2");
                return;
            }
            held.push(ask);
        }
        panic!("eighty stuck requests and none was refused");
    }

    /// Poll `future` once: its output when it is ready already.
    async fn futures_poll<F: Future + Unpin>(future: &mut F) -> Option<F::Output> {
        tokio::select! {
            biased;
            output = future => Some(output),
            () = std::future::ready(()) => None,
        }
    }

    #[test]
    fn outcome_rule_matches_the_scorecard() {
        for passed in ["Completed", "completed", "passed", "partial"] {
            assert_eq!(failed(Some(passed)), Some(false), "{passed}");
        }
        for broke in ["Deviated", "Failed", "failed", "Halted", ""] {
            assert_eq!(failed(Some(broke)), Some(true), "{broke}");
        }
        for nothing in ["Aborted", "interrupted"] {
            assert_eq!(failed(Some(nothing)), None, "{nothing} is no evidence");
        }
        assert_eq!(
            failed(None),
            Some(true),
            "a run with no outcome did not pass"
        );
    }

    #[test]
    fn graph_table_reads_are_capped_and_say_so() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = tumult_lake::Store::open(&dir.path().join("k.duckdb")).expect("store");
        let reader = store.read_only().expect("reader");
        // A new lake carries the compliance registry as graph nodes.
        let (all, cut) = graph_nodes(&reader, "compliance_article", GRAPH_ROW_LIMIT).expect("read");
        assert!(all.len() > 3, "{}", all.len());
        assert!(!cut);

        let (some, cut) = graph_nodes(&reader, "compliance_article", 3).expect("read");
        assert!(cut, "rows were left out");
        assert_eq!(some, all[..3], "the same rows first, whatever the cap");

        let (exact, cut) = graph_nodes(&reader, "compliance_article", all.len()).expect("read");
        assert_eq!(exact.len(), all.len());
        assert!(!cut, "a table that fits exactly is whole");

        let (edges, cut) = depends(&reader, 3).expect("read");
        assert!(edges.is_empty() && !cut);
    }

    /// A client span of `checkout` to the peer `peer` that nothing answers.
    fn peer_call(peer: &str) -> tumult_lake::SpanRow {
        tumult_lake::SpanRow {
            ts_ns: now_ns() - 1_000_000_000,
            trace_id: format!("trace-{peer}"),
            span_id: format!("call-{peer}"),
            span_name: "query".into(),
            span_kind: "Client".into(),
            status_code: "Ok".into(),
            service_name: "checkout".into(),
            span_attrs: vec![("peer.service".into(), peer.into())],
            events: "[]".into(),
            ..tumult_lake::SpanRow::default()
        }
    }

    /// A server span of `service` whose resource names the host `host_id`.
    fn on_host(service: &str, host_id: &str) -> tumult_lake::SpanRow {
        tumult_lake::SpanRow {
            ts_ns: now_ns() - 1_000_000_000,
            trace_id: format!("trace-{service}"),
            span_id: format!("serve-{service}"),
            span_name: "GET /".into(),
            span_kind: "Server".into(),
            status_code: "Ok".into(),
            service_name: service.into(),
            resource_attrs: vec![(HOST_ID_KEY.into(), host_id.into())],
            events: "[]".into(),
            ..tumult_lake::SpanRow::default()
        }
    }

    /// The live state of the host `id`, received now.
    fn host_state(id: &str) -> tumult_lake::EntityEventRow {
        tumult_lake::EntityEventRow {
            kind: tumult_lake::EntityEventKind::State,
            ts_ns: now_ns(),
            received_at_ns: now_ns(),
            entity_type: HOST_TYPE.into(),
            entity_id: vec![(HOST_ID_KEY.into(), id.into())],
            description: serde_json::json!({"host.name": format!("node-{id}")}),
            relationships: serde_json::json!([]),
            interval_s: Some(0),
            delete_reason: None,
            wire_form: tumult_lake::WireForm::Spec,
            observer: "token:default".into(),
            schema_url: None,
            environment: String::new(),
        }
    }

    /// A lake whose graph holds two rows of every capped source, on
    /// top of the compliance registry a new lake carries, calls to two
    /// external peers, and two hosts that the spans of two services name.
    fn graph_lake() -> (tempfile::TempDir, tumult_lake::Store) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = tumult_lake::Store::open(&dir.path().join("k.duckdb")).expect("store");
        let writer = store.writer().expect("writer");
        let seed = "INSERT INTO graph_edges (src, rel, dst, run_id, ts) VALUES \
             ('exp:a', 'evidences', 'compliance:DORA/Art.25', 'r1', 1), \
             ('exp:b', 'evidences', 'compliance:DORA/Art.25', 'r2', 1), \
             ('svc:a', 'depends_on', 'svc:b', 'topology', 1), \
             ('svc:b', 'depends_on', 'svc:c', 'topology', 1); \
             INSERT INTO graph_nodes (id, kind, label) VALUES \
             ('gap:one', 'coverage_gap', 'one'), ('gap:two', 'coverage_gap', 'two'); \
             INSERT INTO topology_services (source, service, position) VALUES \
             ('file', 'a', 0), ('file', 'b', 1); \
             INSERT INTO topology_dependencies (source, service, depends_on, position) \
             VALUES ('file', 'a', 'b', 0);";
        for statement in seed.split(';').filter(|s| !s.trim().is_empty()) {
            writer.execute(statement, ()).expect("seed");
        }
        writer
            .insert_spans(&[
                peer_call("payments-db"),
                peer_call("cache"),
                on_host("checkout", "h-1"),
                on_host("cart", "h-2"),
            ])
            .expect("spans");
        writer
            .apply_entity_events(
                &[host_state("h-1"), host_state("h-2")],
                &tumult_lake::EntityLimits::default(),
            )
            .expect("hosts");
        drop(writer);
        (dir, store)
    }

    fn any_time() -> Window {
        Window {
            from_ns: 0,
            to_ns: now_ns(),
            envs: vec![],
        }
    }

    /// A run of the drill mapped to DORA Art. 25, as its journal says.
    fn drill_run(id: &str, status: &str, started_at_ns: i64) -> tumult_core::types::Journal {
        serde_json::from_value(serde_json::json!({
            "experiment_title": "Purge drill",
            "experiment_id": id,
            "status": status,
            "started_at_ns": started_at_ns,
            "ended_at_ns": started_at_ns + 1,
            "duration_ms": 1,
            "method_results": [],
            "rollback_results": [],
        }))
        .expect("journal")
    }

    #[test]
    fn a_purged_run_is_no_longer_evidence() {
        use tumult_core::types::{Experiment, RegulatoryMapping, RegulatoryRequirement};
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("k.duckdb");
        let drill = Experiment {
            title: "Purge drill".into(),
            regulatory: Some(RegulatoryMapping {
                frameworks: vec!["DORA".into()],
                requirements: vec![RegulatoryRequirement {
                    id: "Art. 25".into(),
                    description: "Testing of ICT tools and systems".into(),
                    evidence: "scenario-based fault injection".into(),
                }],
                tester: None,
                scenarios: Vec::new(),
            }),
            ..Experiment::default()
        };
        // The old run completed and evidences the article; the new one
        // deviated, so it only maps the drill to it.
        let store = tumult_lake::AnalyticsStore::open(&path).expect("store");
        for journal in [
            drill_run("old-1", "completed", 1_577_836_800_000_000_000),
            drill_run("new-1", "deviated", now_ns()),
        ] {
            store
                .ingest_journal_with_experiment(&journal, Some(&drill))
                .expect("ingest");
        }
        assert_eq!(store.purge_older_than_days(30).expect("purge"), 1);
        drop(store);

        let lake = tumult_lake::Store::open(&path).expect("lake");
        let reader = lake.read_only().expect("reader");
        let (rows, cut) = covers(&reader, &any_time(), GRAPH_ROW_LIMIT).expect("read");
        assert!(!cut);
        let drill_covers: Vec<(&str, bool)> = rows
            .iter()
            .filter(|row| row.from == CoverFrom::Experiment("Purge drill".into()))
            .map(|row| (row.article.as_str(), row.evidenced))
            .collect();
        assert_eq!(drill_covers, [("compliance:DORA/Art.25", false)]);
    }

    #[test]
    fn an_outside_call_says_if_its_server_is_a_service() {
        let (_dir, store) = graph_lake();
        let writer = store.writer().expect("writer");
        let seen = "INSERT INTO outside_calls (source, environment, client, server, server_kind, \
             first_seen_ns, last_seen_ns, confirmed_ns) VALUES \
             ('tool', 'lab', 'a', 'b', 'service', 1, 1, 1), \
             ('tool', 'lab', 'a', 'c', 'peer', 1, 1, 1), \
             ('tool', 'lab', 'a', 'd', NULL, 1, 1, 1)";
        writer.execute(seen, ()).expect("seed");
        drop(writer);

        let reader = store.read_only().expect("reader");
        let (rows, cut) = outside_calls(&reader, &any_time(), GRAPH_ROW_LIMIT).expect("read");

        assert!(!cut);
        let mut kinds: Vec<(&str, Option<bool>)> = rows
            .iter()
            .map(|row| (row.server.as_str(), row.server_is_service))
            .collect();
        kinds.sort_unstable();
        assert_eq!(kinds, [("b", Some(true)), ("c", Some(false)), ("d", None)]);
    }

    #[test]
    fn any_one_capped_source_marks_the_map_truncated() {
        let (_dir, store) = graph_lake();
        // Two calls that one tool saw, and one service.
        let seen = "INSERT INTO outside_calls (source, environment, client, server, \
             first_seen_ns, last_seen_ns, confirmed_ns) VALUES \
             ('tool', 'lab', 'a', 'b', 1, 1, 1), ('tool', 'lab', 'b', 'c', 1, 1, 1); \
             INSERT INTO outside_services (source, environment, service, \
             first_seen_ns, last_seen_ns, confirmed_ns) VALUES ('tool', 'lab', 'a', 1, 1, 1)";
        let writer = store.writer().expect("writer");
        for statement in seen.split(';') {
            writer.execute(statement, ()).expect("seed");
        }
        drop(writer);
        let reader = store.read_only().expect("reader");
        let org = OrgTree::empty();
        let read = |caps: Caps| {
            let params = HouseParams::default();
            let binding = Binding::default();
            let inputs = load(
                &reader,
                &any_time(),
                None,
                &org,
                caps,
                &params,
                &binding,
                true,
            )
            .expect("load");
            (
                inputs.truncated,
                assemble(&inputs, &StarQuery::default()).truncated,
            )
        };
        let whole = Caps::all(GRAPH_ROW_LIMIT);
        assert_eq!(read(whole), (false, false), "nothing was cut");
        let both = Caps {
            hosts: 2,
            host_links: 2,
            ..whole
        };
        assert_eq!(read(both), (false, false), "a read that fits exactly");

        let cut = [
            ("covers", Caps { covers: 1, ..whole }),
            (
                "articles",
                Caps {
                    articles: 1,
                    ..whole
                },
            ),
            (
                "depends",
                Caps {
                    depends: 1,
                    ..whole
                },
            ),
            (
                "declarations",
                Caps {
                    declarations: 1,
                    ..whole
                },
            ),
            (
                "outside calls",
                Caps {
                    outside: 1,
                    ..whole
                },
            ),
            ("gaps", Caps { gaps: 1, ..whole }),
            ("peers", Caps { peers: 1, ..whole }),
            ("hosts", Caps { hosts: 1, ..whole }),
            (
                "host links",
                Caps {
                    host_links: 1,
                    ..whole
                },
            ),
        ];
        for (source, caps) in cut {
            assert_eq!(read(caps), (true, true), "only {source} was cut");
        }
    }

    #[test]
    fn hosts_are_read_by_host_id_with_their_names_only_while_entity_events_are_on() {
        let (_dir, store) = graph_lake();
        let reader = store.read_only().expect("reader");
        let (rows, cut) = hosts(&reader, &any_time(), GRAPH_ROW_LIMIT, true).expect("read");
        assert!(!cut);
        let named: Vec<(&str, Option<&str>)> = rows
            .iter()
            .map(|row| (row.id.as_str(), row.name.as_deref()))
            .collect();
        assert_eq!(
            named,
            [("h-1", Some("node-h-1")), ("h-2", Some("node-h-2"))]
        );
        assert!(rows
            .iter()
            .all(|row| row.liveness == Liveness::Live && row.environment.is_none()));
        let (links, cut) =
            service_hosts(&reader, &any_time(), GRAPH_ROW_LIMIT, true).expect("read");
        assert!(!cut);
        let pairs: Vec<(&str, &str)> = links
            .iter()
            .map(|link| (link.service.as_str(), link.host_id.as_str()))
            .collect();
        assert_eq!(pairs, [("cart", "h-2"), ("checkout", "h-1")]);

        let off = hosts(&reader, &any_time(), GRAPH_ROW_LIMIT, false).expect("read");
        assert_eq!(off, (Vec::new(), false), "the store holds two hosts");
        let off = service_hosts(&reader, &any_time(), GRAPH_ROW_LIMIT, false).expect("read");
        assert_eq!(off, (Vec::new(), false), "the spans name two hosts");
    }

    #[test]
    fn a_capped_read_is_logged_by_its_source_and_never_by_its_sql() {
        let (_dir, store) = graph_lake();
        let reader = store.read_only().expect("reader");
        let mut cut = false;
        let logs = capture_json(tracing::Level::INFO, || {
            (_, cut) = depends(&reader, 1).expect("read");
        });
        assert!(cut);

        let [event] = logs.events.as_slice() else {
            panic!("one event, not {}", logs.raw);
        };
        assert_eq!(event["level"], "WARN");
        assert_eq!(event["source"], "graph_edges.depends_on");
        assert_eq!(event["limit"], 1);
        assert!(!logs.raw.contains("SELECT"), "{}", logs.raw);
    }

    #[test]
    fn a_failed_source_read_names_the_source() {
        let (_dir, store) = graph_lake();
        let reader = store.read_only().expect("reader");
        let mut failed = None;
        let logs = capture_json(tracing::Level::INFO, || {
            failed = capped_rows(&reader, "graph_edges.nothing", "SELECT nothing FROM", 1).err();
        });
        let message = failed.expect("the statement is not SQL");
        assert!(
            message.starts_with("star map source graph_edges.nothing: "),
            "{message}"
        );

        let [event] = logs.events.as_slice() else {
            panic!("one event, not {}", logs.raw);
        };
        assert_eq!(event["level"], "WARN");
        assert_eq!(event["source"], "graph_edges.nothing");
        let error = event["error.message"].as_str().expect("error.message");
        assert!(!error.is_empty());
        assert!(event.get("sql").is_none(), "{event}");
    }

    #[test]
    fn manual_references_resolve_to_registry_articles() {
        assert_eq!(
            manual_article("DORA Art. 25").as_deref(),
            Some("compliance:DORA/Art.25")
        );
        assert_eq!(
            manual_article("DORA Art. 25(1)").as_deref(),
            Some("compliance:DORA/Art.25"),
            "a paragraph falls back to its article"
        );
        assert_eq!(
            manual_article("dora art25").as_deref(),
            Some("compliance:DORA/Art.25")
        );
        assert_eq!(manual_article("DORA"), None);
        assert_eq!(manual_article("Company policy 7"), None);
    }

    #[test]
    fn a_registry_id_falls_under_the_article_the_old_form_of_it_does() {
        for (registry, old, article) in [
            ("dora.art25.1", "DORA Art. 25(1)", "compliance:DORA/Art.25"),
            (
                "dora.art24.6",
                "DORA Art. 24(6)",
                "compliance:DORA/Art.24(6)",
            ),
            ("dora.art12.1", "DORA Art. 12(1)", "compliance:DORA/Art.12"),
            ("dora.art11", "DORA-Art11", "compliance:DORA/Art.11"),
        ] {
            assert_eq!(
                manual_article(registry).as_deref(),
                Some(article),
                "{registry}"
            );
            assert_eq!(manual_article(old).as_deref(), Some(article), "{old}");
        }
        assert_eq!(
            manual_article("NIS2 Art. 21(2)(c)").as_deref(),
            Some("compliance:NIS2/Art.21(2)(c)")
        );
        assert_eq!(
            manual_article("dora.art5.2").as_deref(),
            Some("compliance:DORA/Art.5")
        );
        assert_eq!(
            manual_article("dora.art11.6a").as_deref(),
            Some("compliance:DORA/Art.11")
        );
    }

    #[test]
    fn parameters_are_bounded() {
        assert!(check_depth(Some(0)).is_err());
        assert!(check_depth(Some(MAX_DEPTH + 1)).is_err());
        assert_eq!(check_depth(Some(MAX_DEPTH)).ok(), Some(Some(MAX_DEPTH)));
        assert_eq!(check_depth(None).ok(), Some(None));
        assert_eq!(check_budget(None).ok(), Some(DEFAULT_BUDGET));
        assert!(check_budget(Some(0)).is_err());
        assert!(check_budget(Some(MAX_BUDGET + 1)).is_err());
        assert_eq!(check_include(Some("runs")).ok(), Some(true));
        assert_eq!(check_include(None).ok(), Some(false));
        assert!(check_include(Some("all")).is_err());
        let kinds = parse_kinds("service, system").ok();
        assert_eq!(kinds, Some(vec![StarKind::Service, StarKind::System]));
        assert!(parse_kinds("service,planet").is_err());
    }

    #[test]
    fn queries_confine_every_table_to_the_window_and_scope() {
        let window = Window {
            from_ns: 100,
            to_ns: 200,
            envs: vec!["demo".into(), "o'hare".into()],
        };
        let q = services_sql(&window);
        assert!(q.sql.contains("ts_ns >= 100 AND ts_ns < 200"));
        assert!(q.sql.contains("target_environment IN ($1, $2)"));
        assert!(q.sql.contains("span_name <> 'resilience.experiment'"));
        assert!(q
            .sql
            .contains("resource_attrs['resilience.target.component']"));
        assert!(!q.sql.contains("resilience.target.name"));
        assert_eq!(q.binds.params(), ["demo", "o'hare"]);
        let q = calls_sql(&window);
        assert!(q.sql.contains("c.target_environment IN ($1, $2)"));
        assert!(q.sql.contains("p.target_environment IN ($3, $4)"));
        assert_eq!(q.binds.params(), ["demo", "o'hare", "demo", "o'hare"]);
        let q = runs_sql(&window);
        assert!(q.sql.contains("s.target_environment IN ($1, $2)"));
        assert!(q.sql.contains("m.target_environment IN ($3, $4)"));
        assert_eq!(q.binds.params(), ["demo", "o'hare", "demo", "o'hare"]);
        let q = peers_sql(&window);
        assert!(q.sql.contains("s.service_name NOT IN ($1, $2, $3)"));
        assert!(q
            .sql
            .contains("s.ts_ns >= CAST($4 AS BIGINT) AND s.ts_ns < CAST($5 AS BIGINT)"));
        assert!(q.sql.contains("s.target_environment IN ($7, $8)"));
        let child_from = (100 - PARENT_LOOKBACK_NS).to_string();
        assert_eq!(
            q.binds.params(),
            [
                "tumult",
                "tumult-mcp",
                "tumultd",
                "100",
                "200",
                child_from.as_str(),
                "demo",
                "o'hare"
            ]
        );
        let q = hosts_sql(&window);
        assert!(q.sql.contains("last_received_ns >= CAST($4 AS BIGINT)"));
        assert!(q.sql.contains("environment IN ($5, $6)"));
        assert_eq!(
            q.binds.params(),
            [
                HOST_ID_KEY,
                HOST_NAME_PATH,
                HOST_TYPE,
                "100",
                "demo",
                "o'hare"
            ]
        );
        let q = service_hosts_sql(&window);
        assert!(q
            .sql
            .contains("ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT)"));
        assert!(q.sql.contains("span_name <> CAST($4 AS VARCHAR)"));
        assert!(q.sql.contains("target_environment IN ($5, $6)"));
        assert_eq!(
            q.binds.params(),
            [HOST_ID_KEY, "100", "200", RUN_ROOT_SPAN, "demo", "o'hare"]
        );
    }

    #[test]
    fn joins_are_bounded_in_time_on_both_sides() {
        let hour = 3_600 * 1_000_000_000_i64;
        let window = Window {
            from_ns: 2 * hour,
            to_ns: 3 * hour,
            envs: vec![],
        };
        let q = calls_sql(&window).sql;
        assert!(q.contains(&format!(
            "c.ts_ns >= {} AND c.ts_ns < {}",
            2 * hour,
            3 * hour
        )));
        assert!(
            q.contains(&format!("p.ts_ns >= {hour} AND p.ts_ns < {}", 3 * hour)),
            "the parent side reaches one hour before the window: {q}"
        );
        let q = runs_sql(&window).sql;
        assert!(
            q.contains(&tumult_lake::run_completions_sql(Some(2 * hour))),
            "the completion log join is bounded: {q}"
        );
        let q = peers_sql(&window);
        assert!(
            q.sql.contains("ch.ts_ns >= CAST($6 AS BIGINT)"),
            "{}",
            q.sql
        );
        assert_eq!(
            q.binds.params()[5],
            hour.to_string(),
            "the answer is looked for from one hour before the window"
        );
    }

    #[test]
    fn owners_come_from_the_org_tree_matcher() {
        let org = OrgTree::from_yaml(
            "nodes:\n  - {name: data, kind: domain}\n  - {name: db-team, parent: data}\n\
             assignments:\n  - team: db-team\n    targets: [\"pg-*\"]\n    entities: [\"CIF-*\"]\n",
        )
        .expect("org fixture");
        let names = |list: &[&str]| list.iter().map(|n| (*n).to_string()).collect();
        let entities = owners(&org, names(&["cif-0001", "CIF-0002", "abc-1"]), |id| {
            org.assign_entity(id)
        });
        assert_eq!(
            entities,
            BTreeMap::from([
                ("CIF-0002".to_string(), "data/db-team".to_string()),
                ("cif-0001".to_string(), "data/db-team".to_string()),
            ]),
            "the pattern matches whatever the case, and keys stay as reported"
        );
        let experiments = owners(&org, names(&["pg-failover", "cache-stampede"]), |name| {
            org.owner_of_experiment(name)
        });
        assert_eq!(
            experiments,
            BTreeMap::from([("pg-failover".to_string(), "data/db-team".to_string())])
        );
    }

    fn query() -> StarQuery {
        StarQuery::default()
    }

    #[test]
    fn the_cache_key_separates_principals_and_parameters() {
        let scopes = |list: &[&str]| -> Vec<String> { list.iter().map(|s| (*s).into()).collect() };
        let base = cache_key(&query(), &scopes(&["demo", "prod"]));
        assert_eq!(
            base,
            cache_key(&query(), &scopes(&["prod", "demo", "demo"])),
            "scope order does not matter"
        );
        assert_ne!(base, cache_key(&query(), &scopes(&["demo"])));
        assert_ne!(base, cache_key(&query(), &scopes(&[])));
        assert_ne!(
            cache_key(&query(), &scopes(&["a,b"])),
            cache_key(&query(), &scopes(&["a", "b"])),
            "scopes cannot be glued together"
        );
        let differing = [
            StarQuery {
                range: "30d".into(),
                ..query()
            },
            StarQuery {
                env: Some("demo".into()),
                ..query()
            },
            StarQuery {
                focus: Some("svc:a".into()),
                ..query()
            },
            StarQuery {
                focus: Some("svc:a".into()),
                depth: Some(3),
                ..query()
            },
            StarQuery {
                kinds: Some(vec![StarKind::Service]),
                ..query()
            },
            StarQuery {
                budget: 7,
                ..query()
            },
            StarQuery {
                include_runs: true,
                ..query()
            },
        ];
        let mut keys: Vec<String> = differing
            .iter()
            .map(|q| cache_key(q, &scopes(&["demo", "prod"])))
            .collect();
        keys.push(base);
        let distinct: BTreeSet<&String> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len(), "{keys:?}");

        let kinds = |list: Vec<StarKind>| StarQuery {
            kinds: Some(list),
            ..query()
        };
        assert_eq!(
            cache_key(&kinds(vec![StarKind::System, StarKind::Service]), &[]),
            cache_key(&kinds(vec![StarKind::Service, StarKind::System]), &[]),
            "kind order does not matter"
        );
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, value.parse().expect("header value"));
        }
        map
    }

    #[test]
    fn request_headers_choose_fresh_and_not_modified() {
        assert!(!wants_fresh(&headers(&[])));
        assert!(wants_fresh(&headers(&[("cache-control", "no-cache")])));
        assert!(wants_fresh(&headers(&[(
            "cache-control",
            "max-age=0, No-Cache"
        )])));
        assert!(!wants_fresh(&headers(&[("cache-control", "max-age=0")])));

        let etag = "\"abc\"";
        assert!(!not_modified(&headers(&[]), etag));
        assert!(not_modified(
            &headers(&[("if-none-match", "\"abc\"")]),
            etag
        ));
        assert!(not_modified(
            &headers(&[("if-none-match", "\"old\", W/\"abc\"")]),
            etag
        ));
        assert!(not_modified(&headers(&[("if-none-match", "*")]), etag));
        assert!(!not_modified(
            &headers(&[("if-none-match", "\"abd\"")]),
            etag
        ));
    }

    #[test]
    fn a_held_response_is_answered_with_304_and_no_body() {
        let map = CachedMap::new(b"{}".to_vec());
        let full = respond(&map, &headers(&[]));
        assert_eq!(full.status(), StatusCode::OK);
        assert_eq!(full.headers()[ETAG], map.etag.as_str());
        assert_eq!(full.headers()[CACHE_CONTROL], "private, no-cache");
        assert_eq!(full.headers()[CONTENT_TYPE], "application/json");

        let mut held = HeaderMap::new();
        held.insert(IF_NONE_MATCH, map.etag.parse().expect("etag value"));
        let short = respond(&map, &held);
        assert_eq!(short.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(short.headers()[ETAG], map.etag.as_str());
        assert!(short.headers().get(CONTENT_TYPE).is_none());
    }

    #[test]
    fn assembly_runs_inside_a_span_that_says_what_it_built() {
        let inputs = StarInputs {
            services: vec![
                ServiceRow {
                    service: "checkout".into(),
                    system: Some("shop".into()),
                    environment: Some("demo".into()),
                    ..ServiceRow::default()
                },
                ServiceRow {
                    service: "ledger".into(),
                    system: Some("shop".into()),
                    environment: Some("demo".into()),
                    ..ServiceRow::default()
                },
            ],
            ..StarInputs::default()
        };
        let query = StarQuery {
            range: "14d".into(),
            ..StarQuery::default()
        };
        let (map, spans) =
            capture_closed_spans(|| assemble_traced(&tracing::Span::none(), &inputs, &query, 2));
        assert!(map.counts.nodes > 0);

        let [span] = spans.as_slice() else {
            panic!("one span, not {spans:?}");
        };
        assert_eq!(span.name, "starmap.assemble");
        assert_eq!(
            span.fields,
            serde_json::json!({
                "range": "14d",
                "envs": 2,
                "nodes": map.counts.nodes,
                "edges": map.counts.edges,
                "clustered": 0,
            })
        );

        let open = Window {
            from_ns: 100,
            to_ns: 200,
            envs: vec![],
        };
        assert!(!services_sql(&open).sql.contains("target_environment IN"));
        assert!(!calls_sql(&open).sql.contains(" IN ("));
    }
}
