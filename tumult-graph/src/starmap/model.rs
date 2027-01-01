//! The Star Map response: one node list, one edge list, and the overlay
//! blocks every lens reads from.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::topology::{DeclaredBy, DependencyDeclaredBy};
use crate::{EdgeRel, NodeKind};

/// Node kinds the Star Map exposes. Each but a host and a cluster maps
/// onto one `ChaosGraph` [`NodeKind`], so both graphs share a vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StarKind {
    Org,
    Entity,
    System,
    Component,
    Service,
    Workload,
    Host,
    Ext,
    Def,
    Run,
    Slo,
    Article,
    Gap,
    Cluster,
}

impl StarKind {
    /// Every kind, in ring order.
    pub const ALL: [Self; 14] = [
        Self::Org,
        Self::Entity,
        Self::System,
        Self::Component,
        Self::Service,
        Self::Workload,
        Self::Host,
        Self::Ext,
        Self::Def,
        Self::Run,
        Self::Slo,
        Self::Article,
        Self::Gap,
        Self::Cluster,
    ];

    /// Wire token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Org => "org",
            Self::Entity => "entity",
            Self::System => "system",
            Self::Component => "component",
            Self::Service => "service",
            Self::Workload => "workload",
            Self::Host => "host",
            Self::Ext => "ext",
            Self::Def => "def",
            Self::Run => "run",
            Self::Slo => "slo",
            Self::Article => "article",
            Self::Gap => "gap",
            Self::Cluster => "cluster",
        }
    }

    /// Parse a wire token.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == token)
    }

    /// The `ChaosGraph` kind this node would be stored as. A cluster is a
    /// rendering aggregate and has none. Nor has a host: only entity
    /// events report one, and the `ChaosGraph` does not read them.
    #[must_use]
    pub fn graph_kind(self) -> Option<NodeKind> {
        match self {
            Self::Org => Some(NodeKind::OrgUnit),
            Self::Entity => Some(NodeKind::IctEntity),
            Self::System => Some(NodeKind::System),
            Self::Component => Some(NodeKind::Component),
            Self::Service => Some(NodeKind::Service),
            Self::Workload => Some(NodeKind::Workload),
            Self::Ext => Some(NodeKind::External),
            Self::Def => Some(NodeKind::Experiment),
            Self::Run => Some(NodeKind::Journal),
            Self::Slo => Some(NodeKind::Slo),
            Self::Article => Some(NodeKind::ComplianceArticle),
            Self::Gap => Some(NodeKind::CoverageGap),
            Self::Host | Self::Cluster => None,
        }
    }

    /// Layout ring: 1 org, 2 entity, 3 system and component, 4 service,
    /// 5 workload, host and external, 6 satellites. Articles and clusters are
    /// never collapsed (`0`).
    #[must_use]
    pub fn ring(self) -> u8 {
        match self {
            Self::Article | Self::Cluster => 0,
            Self::Org => 1,
            Self::Entity => 2,
            Self::System | Self::Component => 3,
            Self::Service => 4,
            Self::Workload | Self::Host | Self::Ext => 5,
            Self::Def | Self::Run | Self::Slo | Self::Gap => 6,
        }
    }
}

/// The nine relations the Star Map exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StarRel {
    Owns,
    Implements,
    Calls,
    RunsOn,
    DependsOn,
    TestedBy,
    Broke,
    Covers,
    Measures,
}

impl StarRel {
    /// Every relation, in declaration order.
    pub const ALL: [Self; 9] = [
        Self::Owns,
        Self::Implements,
        Self::Calls,
        Self::RunsOn,
        Self::DependsOn,
        Self::TestedBy,
        Self::Broke,
        Self::Covers,
        Self::Measures,
    ];

    /// Wire token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owns => "owns",
            Self::Implements => "implements",
            Self::Calls => "calls",
            Self::RunsOn => "runs_on",
            Self::DependsOn => "depends_on",
            Self::TestedBy => "tested_by",
            Self::Broke => "broke",
            Self::Covers => "covers",
            Self::Measures => "measures",
        }
    }

    /// The one place `ChaosGraph` relation names map to Star Map names.
    /// Relations with no Star Map meaning return `None`.
    #[must_use]
    pub fn from_graph(rel: EdgeRel) -> Option<Self> {
        match rel {
            EdgeRel::Owns => Some(Self::Owns),
            EdgeRel::Implements => Some(Self::Implements),
            EdgeRel::RunsOn => Some(Self::RunsOn),
            EdgeRel::Measures => Some(Self::Measures),
            EdgeRel::DependsOn => Some(Self::DependsOn),
            EdgeRel::Targets | EdgeRel::Yielded => Some(Self::TestedBy),
            EdgeRel::Evidences | EdgeRel::MapsToCompliance => Some(Self::Covers),
            EdgeRel::Exhibited | EdgeRel::ObservedOn => Some(Self::Broke),
            _ => None,
        }
    }
}

/// Where an edge was learned from. When two sources report the same edge
/// the earlier variant wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeSource {
    /// Resource attributes on telemetry.
    Telemetry,
    /// Parent and child spans.
    Observed,
    /// Runs and their outcomes.
    Evidence,
    /// Another tool that Tumult reads, such as `SigNoz`.
    Reported,
    /// `org.yaml`, manifests or a topology file.
    Declared,
}

/// Evidence state of an in-scope node. Ordered so the worse state is
/// the greater one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    /// Evidence exists but none of it is fresh.
    Stale,
    /// No evidence in any discipline.
    Missing,
}

/// How recently entity events reported a node, as the store's
/// `entities_current` view says. Ordered so the less alive state is the
/// greater one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Liveness {
    /// Reported within three of its report intervals, or reports none.
    Live,
    /// Three report intervals passed without a report.
    Expired,
    /// Reported as deleted.
    Gone,
}

impl Liveness {
    /// Parse the token the store gives.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "live" => Some(Self::Live),
            "expired" => Some(Self::Expired),
            "gone" => Some(Self::Gone),
            _ => None,
        }
    }
}

/// Something about a node the reader should not trust at face value.
/// Serialised as a sorted list of tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    /// The entity id does not have the agreed form
    /// (`^[a-z][a-z0-9]*(-[a-z0-9]+)+$`, at most 63 characters). It is
    /// shown exactly as reported, never rewritten.
    MalformedId,
    /// Telemetry reports more than one owner for the entity.
    MultipleOwners,
    /// Telemetry and the `org.yaml` assignment name different owners for
    /// the entity, or either names a unit outside the one the function
    /// register names.
    OwnerConflict,
    /// Two sources of the declared topology name another owner or another
    /// tier for the service.
    SourcesDiffer,
}

/// What hangs below an entity or an org unit, counted. The `gap` of an
/// entity is the best of its systems, so one tested system clears it;
/// these counts say how many systems that hides.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Rollup {
    pub systems: usize,
    /// Systems with no evidence in any discipline.
    pub untested_systems: usize,
    /// Systems whose evidence is all stale.
    pub stale_systems: usize,
    /// Failed runs against those systems.
    pub failed: u64,
    pub risks_open: u64,
    pub risks_suppressed: u64,
    /// Nodes below with a gap: for an entity its systems, for an org
    /// unit everything on its spine except entities.
    pub gaps: usize,
}

/// Posture block, copied from the posture computation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Posture {
    pub score: f64,
    pub band: String,
}

/// Counts only; the drawer loads the rows from existing endpoints.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Evidence {
    pub runs: u64,
    pub failed: u64,
    pub manual: u64,
    pub last_run_ns: Option<i64>,
    /// Discipline to `covered`, `stale` or `missing`.
    pub by_discipline: BTreeMap<String, String>,
}

/// Risks attached to a node. Suppressed is never the same as absent.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RiskSummary {
    pub open: u64,
    pub suppressed: u64,
    /// Worst severity among open risks.
    pub worst: Option<String>,
    /// Earliest expiry among the suppressions.
    pub suppression_expires_ns: Option<i64>,
    pub suppressed_by: Option<String>,
    pub suppression_reason: Option<String>,
    /// Disciplines the open risks recommend testing.
    pub recommended: Vec<String>,
}

/// The `dora` block of an external peer: the critical or important
/// functions of the register that reach it through calls. It supports a
/// concentration review; it is not a count of ICT third-party service
/// providers.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DoraSummary {
    /// How many functions reach the peer, listed or not.
    pub critical_functions: usize,
    /// Node ids of the functions, sorted, at most ten.
    pub functions: Vec<String>,
}

/// Most values one [`Detail`] lists.
pub const DETAIL_VALUES: usize = 10;

/// What a [`Detail`] says about its node. The order here is the order of
/// the details of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailKey {
    /// `host.id` of a host.
    HostId,
    /// `host.name`: of a host, or of the hosts the spans of a service name.
    HostName,
    /// `host.ip` of a host; `k8s.pod.ip` of the pods of a service.
    Ip,
    /// `host.mac` of a host.
    Mac,
    /// `host.arch` of a host.
    Arch,
    /// `host.type` of a host, such as the machine type of a cloud.
    HostType,
    /// `os.description`, else `os.name`, else `os.type` of a host.
    Os,
    /// `os.version` of a host.
    OsVersion,
    /// `cloud.provider` of a host.
    Cloud,
    /// `cloud.region` of a host.
    Region,
    /// `cloud.availability_zone` of a host.
    Zone,
    /// `service.version` of a service.
    Version,
    /// `server.address` with `server.port`: where a service was reached,
    /// or where the callers of an external peer reached it.
    Endpoint,
    /// `network.peer.address` with `network.peer.port` of the calls to an
    /// external peer.
    NetworkPeer,
    /// `network.transport` of the calls to an external peer.
    Transport,
    /// `network.protocol.name` with `network.protocol.version` of the
    /// calls to an external peer.
    Protocol,
    /// `db.namespace` of the calls to an external peer: the database.
    Database,
    /// What names the instance, the node or the cluster of the database
    /// an external peer is, as its callers say.
    DbInstance,
    /// The type of an entity that entity events reported, such as
    /// `k8s.pod`.
    EntityType,
    /// `k8s.namespace.name` of a Kubernetes object.
    Namespace,
    /// `k8s.node.name`: the node a pod runs on.
    Node,
    /// The phase of a pod or a namespace.
    Phase,
    /// `container.image.name` with `container.image.tag` of a container.
    Image,
}

/// Who told Tumult a [`Detail`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailSource {
    /// The spans the node sends itself.
    OwnSpans,
    /// The client spans of the services that call the node, which sends
    /// none.
    CallerSpans,
    /// Entity events about the node.
    EntityEvents,
}

/// One fact telemetry reported about a node, such as its addresses. It
/// is what the senders said, shown as it came: nothing checks it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Detail {
    pub key: DetailKey,
    pub source: DetailSource,
    /// The smallest [`DETAIL_VALUES`] values, sorted, none twice.
    pub values: Vec<String>,
    /// More values were reported than `values` lists.
    pub more: bool,
}

/// How an SLO stands over its window, on its `slo` node: the numbers its
/// page shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SloStanding {
    /// `draft` or `active`: the map shows the SLOs in use only.
    pub status: String,
    pub target: f64,
    pub window_days: u32,
    /// Share of the valid events of the window that were good; `None`
    /// with no event.
    pub attainment: Option<f64>,
    /// Share of the error budget not spent, from 0 to 1; `None` with no
    /// event.
    pub budget_left: Option<f64>,
}

/// One tool of others that saw a service or a call, when, and what it
/// measured in its last window. The numbers of two tools are never added
/// up: one call can reach both.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SeenBy {
    /// The name of the connector.
    pub source: String,
    /// When the tool saw it first, as far as Tumult knows.
    pub first_seen_ns: i64,
    /// When the tool saw it last.
    pub last_seen_ns: i64,
    /// When Tumult last asked the tool, and it was there.
    pub confirmed_ns: i64,
    /// Requests a second.
    pub calls_per_s: Option<f64>,
    /// The share of them that failed, from 0 to 1.
    pub error_share: Option<f64>,
    /// The time that 99 of 100 stay under, in nanoseconds.
    pub p99_ns: Option<f64>,
}

/// One node. Every field is always present so the shape is stable; the
/// `maturity` block is reserved for the score document's source and stays
/// `null` until it exists.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StarNode {
    pub id: String,
    pub kind: StarKind,
    pub label: String,
    /// Spine parent used by the layout.
    pub parent: Option<String>,
    pub env: Option<String>,
    pub tier: Option<String>,
    /// Org-tree kind for `org` nodes (`company`, `team`, ...).
    pub org_kind: Option<String>,
    pub criticality_weight: f64,
    pub conformance: Option<String>,
    /// What an external peer is, such as `postgresql`, when its callers
    /// say so.
    pub technology: Option<String>,
    pub last_seen_ns: Option<i64>,
    pub posture: Option<Posture>,
    pub evidence: Evidence,
    pub gap: Option<Gap>,
    pub risks: RiskSummary,
    /// How the SLO of an `slo` node stands; `null` on every other node.
    pub slo: Option<SloStanding>,
    pub slo_count: u32,
    /// Set on an external peer that a critical or important function of
    /// the register reaches; `null` on every other node.
    pub dora: Option<DoraSummary>,
    /// Reserved: a per-node maturity score with its layer roll-up.
    pub maturity: Option<serde_json::Value>,
    /// Two different entity ids were reported for this service.
    pub conflict: bool,
    /// Warnings about the node itself, sorted.
    pub flags: Vec<Flag>,
    /// Counts over what hangs below; entities and org units only.
    pub rollup: Option<Rollup>,
    /// Known only from a declaration (manifest or topology file).
    pub declared: bool,
    /// The sources of the declared topology that declare the service, what
    /// each says of it and when, in the order in which they count. Empty on
    /// every node that no topology declares.
    pub declared_by: Vec<DeclaredBy>,
    /// The tools of others that saw the service, by name. Empty on every
    /// node that none did.
    pub seen_by: Vec<SeenBy>,
    /// How recently entity events reported this workload or host; `None`
    /// when none did, and always while entity events are off.
    pub liveness: Option<Liveness>,
    /// What telemetry says the node is: the addresses, versions and
    /// identifiers of a host, a service or an external peer, sorted by
    /// key, then by who told them. Empty on every other kind, and when the
    /// senders said nothing.
    pub details: Vec<Detail>,
    /// Number of nodes whose spine parent is this node.
    pub children: usize,
    /// Collapsed node count, for clusters.
    pub members: Option<usize>,
}

impl StarNode {
    /// Add `values` to the detail `key` that `source` told, keeping the
    /// details sorted by key and source and each list at its
    /// [`DETAIL_VALUES`] smallest values. The result does not depend on
    /// the order values are added in.
    pub fn add_detail<'v>(
        &mut self,
        key: DetailKey,
        source: DetailSource,
        values: impl IntoIterator<Item = &'v String>,
    ) {
        for value in values {
            let found = self
                .details
                .binary_search_by_key(&(key, source), |d| (d.key, d.source));
            let at = match found {
                Ok(at) => at,
                Err(at) => {
                    self.details.insert(
                        at,
                        Detail {
                            key,
                            source,
                            values: Vec::new(),
                            more: false,
                        },
                    );
                    at
                }
            };
            let detail = &mut self.details[at];
            if let Err(slot) = detail.values.binary_search(value) {
                detail.values.insert(slot, value.clone());
                if detail.values.len() > DETAIL_VALUES {
                    detail.values.pop();
                    detail.more = true;
                }
            }
        }
    }

    /// A node with empty overlays.
    #[must_use]
    pub fn new(id: impl Into<String>, kind: StarKind, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            parent: None,
            env: None,
            tier: None,
            org_kind: None,
            criticality_weight: 1.0,
            conformance: None,
            technology: None,
            last_seen_ns: None,
            posture: None,
            evidence: Evidence::default(),
            gap: None,
            risks: RiskSummary::default(),
            slo: None,
            slo_count: 0,
            dora: None,
            maturity: None,
            conflict: false,
            flags: Vec::new(),
            rollup: None,
            declared: false,
            declared_by: Vec::new(),
            seen_by: Vec::new(),
            liveness: None,
            details: Vec::new(),
            children: 0,
            members: None,
        }
    }
}

/// One edge. The id is `from|rel|to`, so it is stable across requests.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StarEdge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub rel: StarRel,
    pub source: EdgeSource,
    /// The sources that declare a `depends_on` edge, and when.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub declared_by: Vec<DependencyDeclaredBy>,
    /// The tools of others that saw a `calls` edge. The numbers beside this
    /// list are those of the telemetry Tumult has itself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen_by: Vec<SeenBy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_duration_ns: Option<f64>,
}

/// Worst overlay state inside a cluster.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ClusterWorst {
    pub gap: Option<Gap>,
    pub risk: Option<String>,
}

/// Summary of one collapsed group; the matching node has kind `cluster`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StarCluster {
    pub id: String,
    pub label: String,
    pub members: usize,
    pub worst: ClusterWorst,
}

/// Why two nodes may be one thing under two names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SameSignal {
    /// Two services report the same Kubernetes namespace and deployment.
    K8sDeployment,
    /// Two services, or two external peers, have the same name once both
    /// names are normalised.
    Name,
    /// A service and an external peer have the same name once both names
    /// are normalised.
    PeerName,
    /// The two share most of their call neighbours. This only supports
    /// another reason: alone it never makes a pair.
    CallNeighbours,
}

/// One reason of a pair, with what stands behind it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SameReason {
    pub signal: SameSignal,
    /// What the two share: a deployment as `namespace/deployment` (the
    /// smallest, when they share more than one) or the normalised name.
    /// `null` for call neighbours.
    pub value: Option<String>,
    /// Deployments or call neighbours the two share; `null` for a name.
    pub shared: Option<usize>,
    /// Deployments or call neighbours either has; `null` for a name.
    pub of: Option<usize>,
}

/// Two nodes that may be one thing under two names. It is a suggestion
/// for a person to review, never evidence: it changes no node, edge,
/// gap, roll-up or score, and nothing is merged.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SamePair {
    /// The smaller of the two node ids.
    pub a: String,
    pub b: String,
    /// Sorted by signal.
    pub reasons: Vec<SameReason>,
}

/// The "possibly the same" list of a map.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PossiblySame {
    /// The pairs with the most reasons first, then by id; at most 100.
    pub pairs: Vec<SamePair>,
    /// More pairs were found than the list holds.
    pub truncated: bool,
}

/// Totals for the legend.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Counts {
    pub nodes: usize,
    pub edges: usize,
    /// Nodes removed by `focus` and `kinds`.
    pub pruned: usize,
    /// Nodes collapsed into clusters.
    pub clustered: usize,
    /// Risks and gaps are counted before clustering, so they do not
    /// change with the node budget.
    pub risks_open: u64,
    pub risks_suppressed: u64,
    /// Risks the caller may see that belong to no node on the map.
    pub risks_unplaced: u64,
    pub gaps: usize,
}

/// The whole response.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StarMap {
    pub as_of_ns: i64,
    pub range: String,
    pub env: Option<String>,
    pub focus: Option<String>,
    /// With a `focus`: whether that node exists and the caller may see
    /// it. `false` comes with an empty map.
    pub focus_found: Option<bool>,
    /// Only in the view of a blast radius: how the nodes depend on the focus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blast: Option<super::Blast>,
    pub depth: Option<u8>,
    pub disclaimer: &'static str,
    /// A source table was longer than its row limit: evidence edges,
    /// articles, gaps or declared dependencies may be missing.
    pub truncated: bool,
    pub maturity: Option<serde_json::Value>,
    pub counts: Counts,
    pub nodes: Vec<StarNode>,
    pub edges: Vec<StarEdge>,
    pub clusters: Vec<StarCluster>,
    /// Nodes that may be one thing under two names, for a person to
    /// review. Found among the nodes the caller may see, before focus,
    /// kinds and the budget, so the list does not change with them.
    pub possibly_same: PossiblySame,
}
