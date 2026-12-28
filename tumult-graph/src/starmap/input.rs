//! Plain input rows for [`super::assemble`]. The API handler fills these
//! from the lake, the risk scanner, the manifests directory and `org.yaml`;
//! nothing here knows where a row came from.

use std::collections::{BTreeMap, BTreeSet};

use super::model::{DetailKey, Liveness, SeenBy, SloStanding};
use crate::topology::Declarations;

/// What telemetry reported about one thing, by field: the caller reads
/// the values, the assembly puts them on the node. A caller that read
/// more than [`super::DETAIL_VALUES`] values of a field passes one more,
/// so the node says that there are more.
pub type Details = BTreeMap<DetailKey, BTreeSet<String>>;

/// One unit of the organisation tree. The root has an empty `path`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OrgUnitRow {
    /// Slash-separated path from the root, for example `platform/edge/edge-team`.
    pub path: String,
    pub name: String,
    /// `company`, `domain`, `unit`, `team` or `unassigned`.
    pub kind: String,
}

/// One distinct resource-attribute tuple a service reported in the window.
/// A service that reports two entity ids yields two rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServiceRow {
    pub service: String,
    pub entity_id: Option<String>,
    pub entity_tier: Option<String>,
    pub entity_owner: Option<String>,
    pub system: Option<String>,
    pub component: Option<String>,
    pub environment: Option<String>,
    pub k8s_namespace: Option<String>,
    pub k8s_deployment: Option<String>,
    pub version: Option<String>,
    pub spans: u64,
    pub last_seen_ns: i64,
    /// Telemetry-contract conformance level of the service, when known.
    pub conformance: Option<String>,
    /// The versions, host names and pod addresses the spans name, and
    /// where its server spans say it was reached. `version` is one of the
    /// versions, and is on the node also when this names none.
    pub details: Details,
}

/// Observed calls between two services (parent and child span).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallRow {
    pub client: String,
    pub server: String,
    pub calls: u64,
    pub errors: u64,
    pub avg_duration_ns: f64,
}

/// Calls from a service to a peer that sent no span of its own: client
/// spans with no child span, named by their peer attributes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PeerRow {
    /// The calling service.
    pub client: String,
    /// The name of the peer, as the caller read it from the attributes.
    pub peer: String,
    /// `db.system.name` of the calls: a label of the peer, never its name.
    pub technology: Option<String>,
    /// The smallest environment the calls were made in.
    pub environment: Option<String>,
    pub calls: u64,
    pub errors: u64,
    pub avg_duration_ns: f64,
    /// Where the calls went and what they name: addresses, ports, the
    /// database and its instance.
    pub details: Details,
}

/// Posture of one system, copied from the posture computation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostureRow {
    pub score: f64,
    pub band: String,
}

/// The latest run of one experiment against a system.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExperimentRow {
    pub name: String,
    /// The discipline; `None` for a manual record that is not a test.
    pub kind: Option<String>,
    pub passed: bool,
    pub last_run_ns: i64,
}

/// One tested (or manually exercised) system with its coverage row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SystemRow {
    pub system: String,
    pub environment: Option<String>,
    pub criticality: Option<String>,
    pub posture: Option<PostureRow>,
    /// `(discipline, status)` with status `covered`, `stale` or `missing`.
    pub disciplines: Vec<(String, String)>,
    pub experiments: Vec<ExperimentRow>,
}

/// One workload from the manifests directory.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkloadRow {
    pub name: String,
    pub namespace: String,
    pub kind: String,
    pub labels: BTreeMap<String, String>,
}

/// One Kubernetes deployment that entity events reported: the current
/// state of one `k8s.deployment` entity.
#[derive(Debug, Clone, PartialEq)]
pub struct DeploymentRow {
    pub namespace: String,
    pub name: String,
    /// `None` when the sender named no environment.
    pub environment: Option<String>,
    pub liveness: Liveness,
}

/// One host that entity events reported: the current state of one `host`
/// entity.
#[derive(Debug, Clone, PartialEq)]
pub struct HostRow {
    /// `host.id`, the attribute that identifies the host.
    pub id: String,
    /// `host.name` from the description, when the sender gave one.
    pub name: Option<String>,
    /// `None` when the sender named no environment.
    pub environment: Option<String>,
    pub liveness: Liveness,
    /// What the description of the entity says about the host: its
    /// addresses, architecture, operating system and cloud.
    pub details: Details,
}

/// One entity that entity events reported and that is no [`HostRow`]
/// and no [`DeploymentRow`]: a pod, a node, a container, a stateful set,
/// or any other type a sender names.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectRow {
    /// The type of the entity, such as `k8s.pod`.
    pub entity_type: String,
    /// What identifies the entity, as the entity list gives it.
    pub key: String,
    /// The name of the entity, when its description gives one.
    pub name: Option<String>,
    /// `k8s.namespace.name`, for a Kubernetes object in a namespace.
    pub namespace: Option<String>,
    /// `None` when the sender named no environment.
    pub environment: Option<String>,
    pub liveness: Liveness,
    /// Kind and name of the workloads that may own the entity, such as
    /// `("Deployment", "checkout")` for a pod, the one to hang it from
    /// first. The entity hangs from the first that is on the map.
    pub owners: Vec<(String, String)>,
    /// `k8s.pod.uid`: of a pod, or of the pod a container is in.
    pub pod_uid: Option<String>,
    /// `k8s.node.name`: of a node, or of the node a pod runs on.
    pub node: Option<String>,
    /// What the description of the entity says about it.
    pub details: Details,
}

/// A service whose spans name a host: the resource of the spans carries
/// that `host.id`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServiceHostRow {
    pub service: String,
    pub host_id: String,
}

/// An active suppression of one risk.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SuppressionRow {
    pub actor: String,
    pub reason: String,
    pub expires_at_ns: Option<i64>,
}

/// What a risk is filed against, when that is more specific than its
/// target.
#[derive(Debug, Clone, PartialEq)]
pub enum RiskSubject {
    /// A workload from the manifests directory.
    Workload { namespace: String, name: String },
    /// An experiment definition, by registry id or by name.
    Definition(String),
    /// An external peer, by name: the risk belongs to its `ext` node.
    Peer(String),
}

/// One risk from the scanner, open or suppressed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RiskRow {
    pub target: Option<String>,
    pub environment: Option<String>,
    pub subject: Option<RiskSubject>,
    pub severity: String,
    pub recommended_kind: Option<String>,
    pub suppression: Option<SuppressionRow>,
}

/// One registered experiment definition.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DefinitionRow {
    /// Registry id; `None` when the definition is known only by name.
    pub id: Option<String>,
    pub name: String,
}

/// One run (or manual record) inside the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunRow {
    pub id: String,
    /// Experiment name.
    pub experiment: String,
    pub system: Option<String>,
    pub environment: Option<String>,
    pub started_ns: i64,
    pub failed: bool,
    pub manual: bool,
}

/// What a `covers` edge starts from.
#[derive(Debug, Clone, PartialEq)]
pub enum CoverFrom {
    /// An experiment, by name.
    Experiment(String),
    /// A manual record, by id.
    Manual(String),
}

/// Evidence toward, or a declared mapping to, a compliance article.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverRow {
    pub from: CoverFrom,
    /// `ChaosGraph` article id, for example `compliance:DORA/Art.25`.
    pub article: String,
    /// `true` when backed by a run (`evidences`), `false` when only
    /// declared (`maps_to_compliance`).
    pub evidenced: bool,
}

/// One compliance article node.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArticleRow {
    pub id: String,
    pub label: String,
}

/// A declared service dependency from a topology file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DependsRow {
    pub from: String,
    pub to: String,
}

/// A service that another tool saw in the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutsideServiceRow {
    pub service: String,
    /// The environment of the connector.
    pub environment: String,
    /// Which tool, when, and what it measured.
    pub seen: SeenBy,
}

/// Calls that another tool saw in the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutsideCallRow {
    pub client: String,
    pub server: String,
    /// Whether the called end is a service with telemetry of its own;
    /// `None` when the tool does not say.
    pub server_is_service: Option<bool>,
    /// The environment of the connector.
    pub environment: String,
    /// Which tool, when, and what it measured.
    pub seen: SeenBy,
}

/// A `ChaosGraph` coverage gap (an available fault that was never injected).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GapRow {
    /// `gap:<plugin>::<action>`.
    pub id: String,
    pub label: String,
}

/// One active function of the register in `org.yaml`, as the caller read
/// it from the lake: one row per function, whatever the number of its
/// licensed activities.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FunctionRow {
    /// The function's `ict.entity.id`.
    pub id: String,
    /// `critical`, `important` or `other`.
    pub tier: String,
    /// Path of the org unit the register names as the owner.
    pub org_unit: Option<String>,
    /// The services the register maps to the function, resolved by the
    /// caller: each service name of the rows one of its globs matches,
    /// with the one matcher that reads `org.yaml`, and each name written
    /// with no `*`, whether or not it sent anything.
    pub services: BTreeSet<String>,
}

/// One SLO in use, a draft or active, as the caller read it from the lake.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SloRow {
    /// The id of the SLO; its node is `slo:<id>`.
    pub id: String,
    pub name: String,
    /// The `service.name` the SLO measures.
    pub service: String,
    /// `None` when the SLO reads every environment of the service.
    pub environment: Option<String>,
    /// How the SLO stands over its window, as the caller counted it; its
    /// node carries it. `None` when the caller did not count it.
    pub standing: Option<SloStanding>,
}

/// Label a manifest uses to name the entity behind a workload.
pub(super) const ENTITY_LABEL: &str = "ict.entity.id";

/// Everything [`super::assemble`] needs. Row order carries no meaning.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StarInputs {
    pub as_of_ns: i64,
    pub org_units: Vec<OrgUnitRow>,
    /// Entity id (trimmed, as reported) to the path of the org unit
    /// `org.yaml` assigns it to. The caller resolves these with the one
    /// matcher that reads `org.yaml`; nothing here matches a pattern.
    /// [`StarInputs::entity_ids`] lists the ids to resolve.
    pub entity_owners: BTreeMap<String, String>,
    /// Experiment name to the path of the org unit that owns it, resolved
    /// the same way. [`StarInputs::experiment_names`] lists the names.
    pub experiment_owners: BTreeMap<String, String>,
    pub services: Vec<ServiceRow>,
    pub calls: Vec<CallRow>,
    pub peers: Vec<PeerRow>,
    pub systems: Vec<SystemRow>,
    pub workloads: Vec<WorkloadRow>,
    /// Deployments that entity events reported; empty while entity
    /// events are off.
    pub deployments: Vec<DeploymentRow>,
    /// Hosts that entity events reported; empty while entity events are
    /// off.
    pub hosts: Vec<HostRow>,
    /// Every other entity that entity events reported; empty while
    /// entity events are off.
    pub objects: Vec<ObjectRow>,
    /// The hosts the spans of each service name; empty while entity
    /// events are off.
    pub service_hosts: Vec<ServiceHostRow>,
    pub risks: Vec<RiskRow>,
    pub definitions: Vec<DefinitionRow>,
    pub runs: Vec<RunRow>,
    pub covers: Vec<CoverRow>,
    pub articles: Vec<ArticleRow>,
    pub depends: Vec<DependsRow>,
    /// The names of the services a topology file declares, with or
    /// without a dependency: a service that depends on nothing, and that
    /// nothing depends on, is on the map too.
    pub declared_services: Vec<String>,
    /// Which source declares each of the services and dependencies above.
    pub declarations: Declarations,
    /// What other tools saw. A row is no declaration, and its numbers are
    /// not those of the rows above.
    pub outside_services: Vec<OutsideServiceRow>,
    pub outside_calls: Vec<OutsideCallRow>,
    pub gaps: Vec<GapRow>,
    pub functions: Vec<FunctionRow>,
    pub slos: Vec<SloRow>,
    /// The caller stopped reading a table at its row limit, so rows
    /// are missing from the vectors above.
    pub truncated: bool,
}

impl StarInputs {
    /// Every entity id the rows mention, trimmed: the keys the caller
    /// resolves into [`StarInputs::entity_owners`].
    #[must_use]
    pub fn entity_ids(&self) -> BTreeSet<String> {
        let reported = self.services.iter().filter_map(|s| s.entity_id.as_deref());
        let declared = self
            .workloads
            .iter()
            .filter_map(|w| w.labels.get(ENTITY_LABEL).map(String::as_str));
        let registered = self.functions.iter().map(|f| f.id.as_str());
        reported
            .chain(declared)
            .chain(registered)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Every service name the rows mention: the names the caller matches
    /// the service globs of [`StarInputs::functions`] against.
    #[must_use]
    pub fn service_names(&self) -> BTreeSet<String> {
        let observed = self.services.iter().map(|s| &s.service);
        let declared = self.depends.iter().flat_map(|d| [&d.from, &d.to]);
        let outside = self.outside_services.iter().map(|s| &s.service);
        observed
            .chain(declared)
            .chain(&self.declared_services)
            .chain(outside)
            .cloned()
            .collect()
    }

    /// Every experiment name the rows mention: the keys the caller
    /// resolves into [`StarInputs::experiment_owners`].
    #[must_use]
    pub fn experiment_names(&self) -> BTreeSet<String> {
        let tested = self
            .systems
            .iter()
            .flat_map(|s| s.experiments.iter().map(|e| &e.name));
        let ran = self.runs.iter().map(|r| &r.experiment);
        let defined = self.definitions.iter().map(|d| &d.name);
        tested.chain(ran).chain(defined).cloned().collect()
    }
}

/// Depth used when `focus` is set and `depth` is not.
pub const DEFAULT_DEPTH: u8 = 2;
/// Largest `depth` a request may ask for.
pub const MAX_DEPTH: u8 = 4;
/// Default node budget before clustering starts.
pub const DEFAULT_BUDGET: usize = 1500;
/// Largest node budget a request may ask for.
pub const MAX_BUDGET: usize = 5000;

/// The request, already validated by the handler.
#[derive(Debug, Clone, PartialEq)]
pub struct StarQuery {
    pub range: String,
    /// The requested environment, echoed in the response.
    pub env: Option<String>,
    /// Environments the caller may see. `None` means every environment,
    /// including nodes that carry none.
    pub scope: Option<Vec<String>>,
    pub focus: Option<String>,
    /// BFS depth around `focus`; defaults to [`DEFAULT_DEPTH`].
    pub depth: Option<u8>,
    pub kinds: Option<Vec<super::StarKind>>,
    pub budget: usize,
    pub include_runs: bool,
    /// Show `focus` with only what depends on it, in place of everything
    /// within `depth`.
    pub blast: bool,
    /// Keep the nodes that name no environment although `scope` is set:
    /// for a caller who may see every environment.
    pub keep_without_env: bool,
}

impl Default for StarQuery {
    fn default() -> Self {
        Self {
            range: "7d".to_string(),
            env: None,
            scope: None,
            focus: None,
            depth: None,
            kinds: None,
            budget: DEFAULT_BUDGET,
            include_runs: false,
            blast: false,
            keep_without_env: false,
        }
    }
}
