//! Turns input rows into nodes and typed edges, and records the facts
//! the spine and overlay passes need. Every choice between candidates is
//! made on sorted keys, never on row order.

use std::collections::{BTreeMap, BTreeSet};

use super::concentration::critical_or_important;
use super::graph::Graph;
use super::ids;
use super::input::{
    CallRow, DeploymentRow, Details, FunctionRow, HostRow, ObjectRow, OutsideCallRow,
    OutsideServiceRow, PeerRow, RunRow, ServiceRow, SloRow, StarInputs, SystemRow, WorkloadRow,
    ENTITY_LABEL,
};
use super::model::{
    DetailKey, DetailSource, EdgeSource, Flag, Gap, Posture, SeenBy, StarKind, StarNode, StarRel,
};
use crate::topology::sources_differ;

/// Id of the organisation root.
pub(super) const ROOT: &str = "org:";
/// Id of the unit that holds everything nobody owns.
pub(super) const UNASSIGNED: &str = "org:(unassigned)";
/// Path of the unassigned unit in `org.yaml` terms.
const UNASSIGNED_PATH: &str = "(unassigned)";

/// What one service reported about where it belongs.
#[derive(Debug, Default)]
pub(super) struct SvcLinks {
    pub components: BTreeSet<String>,
    pub systems: BTreeSet<String>,
    pub entities: BTreeSet<String>,
    /// Register functions that name the service. One service may serve
    /// many functions, so these never make it a conflict.
    pub functions: BTreeSet<String>,
}

/// Relations learned while building that are not edges themselves.
#[derive(Debug, Default)]
pub(super) struct Facts {
    /// Entity id to the `ict.entity.owner` values reported for it.
    pub ent_owners: BTreeMap<String, BTreeSet<String>>,
    pub ent_systems: BTreeMap<String, BTreeSet<String>>,
    pub sys_entities: BTreeMap<String, BTreeSet<String>>,
    /// System id to the names of the experiments run against it.
    pub sys_experiments: BTreeMap<String, BTreeSet<String>>,
    pub sys_by_name: BTreeMap<String, BTreeSet<String>>,
    /// Systems the coverage matrix has a row for.
    pub sys_rows: BTreeSet<String>,
    pub svc_links: BTreeMap<String, SvcLinks>,
    /// `(namespace, deployment)` to the services reporting it.
    pub svc_k8s: BTreeMap<(String, String), BTreeSet<String>>,
    /// Experiment name to definition node id, for registered definitions.
    pub def_ids: BTreeMap<String, String>,
    /// Org unit name to node id; the first path in sorted order wins.
    pub org_names: BTreeMap<String, String>,
    /// Entity id to the org path the function register names as owner.
    pub ent_units: BTreeMap<String, String>,
    /// Entity ids of the register functions that are critical or
    /// important.
    pub critical_functions: BTreeSet<String>,
}

pub(super) struct Builder<'a> {
    pub inputs: &'a StarInputs,
    pub scope: Option<&'a [String]>,
    pub include_runs: bool,
    pub graph: Graph,
    pub facts: Facts,
    /// Risks that found no node to attach to. A scoped caller counts
    /// only those in its environments: one with no environment names
    /// either a node dropped for scope or something environment-less,
    /// and scope hides both.
    pub risks_unplaced: u64,
}

/// Whether `env` is visible to the caller.
pub(super) fn in_scope(scope: Option<&[String]>, env: Option<&str>) -> bool {
    let Some(allowed) = scope else {
        return true;
    };
    env.is_some_and(|e| allowed.iter().any(|a| a == e))
}

/// Rank of a criticality or tier label, in tenths of the layout weight.
pub(super) fn tier_rank(level: Option<&str>) -> u8 {
    match level.map(str::to_ascii_lowercase).as_deref() {
        Some("critical") => 30,
        Some("high" | "important") => 20,
        Some("medium") => 15,
        _ => 10,
    }
}

/// Keep the highest tier seen; ties go to the smaller label.
fn raise_tier(node: &mut StarNode, tier: Option<&str>) {
    let Some(tier) = tier.map(str::to_ascii_lowercase) else {
        return;
    };
    let new = tier_rank(Some(&tier));
    let current = tier_rank(node.tier.as_deref());
    let better = match node.tier.as_deref() {
        None => true,
        Some(held) => new > current || (new == current && tier.as_str() < held),
    };
    if !better {
        return;
    }
    node.criticality_weight = f64::from(new) / 10.0;
    node.tier = Some(tier);
}

fn keep_min(slot: &mut Option<String>, value: Option<&str>) {
    let Some(value) = value else {
        return;
    };
    if slot.as_deref().is_none_or(|held| value < held) {
        *slot = Some(value.to_string());
    }
}

pub(super) fn keep_max(slot: &mut Option<i64>, value: i64) {
    if slot.is_none_or(|held| value > held) {
        *slot = Some(value);
    }
}

pub(super) fn sys_id(env: Option<&str>, system: &str) -> String {
    format!("sys:{}/{}", ids::env_seg(env), ids::seg(system))
}

pub(super) fn svc_id(service: &str) -> String {
    format!("svc:{}", ids::seg(service))
}

/// Id of an entity: the lower-case form of its trimmed id, so two
/// spellings of one id are one node.
pub(super) fn ent_id(raw: &str) -> String {
    format!("ent:{}", ids::seg(&raw.trim().to_lowercase()))
}

/// Id of an external peer: one node per name, whatever the environment.
pub(super) fn ext_id(peer: &str) -> String {
    format!("ext:{}", ids::seg(peer))
}

/// Id of a definition the registry knows.
pub(super) fn def_id(registry_id: &str) -> String {
    format!("def:{}", ids::seg(registry_id))
}

/// Id of a definition known only by its experiment name. A registry id
/// never contains an unencoded `/`, so the two forms cannot collide.
fn named_def_id(name: &str) -> String {
    format!("def:name/{}", ids::seg(name))
}

/// Id of a run, or of a manual record.
pub(super) fn run_id(id: &str, manual: bool) -> String {
    let prefix = if manual { "man" } else { "run" };
    format!("{prefix}:{}", ids::seg(id))
}

pub(super) fn org_id(path: &str) -> String {
    format!("org:{}", ids::path(path))
}

/// Id of a Kubernetes workload, from a manifest or from entity events.
fn workload_id(namespace: &str, kind: &str, name: &str) -> String {
    format!(
        "wl:{}/{}/{}",
        ids::seg(namespace),
        ids::seg(&kind.to_lowercase()),
        ids::seg(name)
    )
}

/// Id of a host that entity events reported, by its `host.id`.
fn host_id(id: &str) -> String {
    format!("host:{}", ids::seg(id))
}

/// The entity type of a Kubernetes node: a machine, drawn as a host.
const NODE_TYPE: &str = "k8s.node";
/// The entity type of a host. One that is known by its `host.id` is a
/// [`HostRow`]; one known by other attributes comes as an object.
const HOST_TYPE: &str = "host";
/// The entity type of a Kubernetes pod.
const POD_TYPE: &str = "k8s.pod";
/// The entity types that are a Kubernetes workload with a namespace and
/// a name, each with its kind as a manifest spells it in lower case. An
/// entity of one of them joins the workload a manifest gave.
const WORKLOAD_TYPES: &[(&str, &str)] = &[
    ("k8s.statefulset", "statefulset"),
    ("k8s.daemonset", "daemonset"),
    ("k8s.replicaset", "replicaset"),
    ("k8s.replicationcontroller", "replicationcontroller"),
    ("k8s.job", "job"),
    ("k8s.cronjob", "cronjob"),
];

/// Id and kind of the node of an entity that is neither a host nor a
/// deployment. A node is a host. A workload with a namespace and a name
/// has the id of that workload. Anything else is on the ring of
/// workloads under an id of its own, made from what identifies it.
fn object_node(row: &ObjectRow) -> (String, StarKind) {
    if row.entity_type == NODE_TYPE || row.entity_type == HOST_TYPE {
        return (host_id(&row.key), StarKind::Host);
    }
    let kind = WORKLOAD_TYPES
        .iter()
        .find(|(entity_type, _)| *entity_type == row.entity_type)
        .map(|(_, kind)| *kind);
    let id = match (kind, &row.namespace, &row.name) {
        (Some(kind), Some(namespace), Some(name)) => workload_id(namespace, kind, name),
        _ => format!("obj:{}", ids::seg(&row.key)),
    };
    (id, StarKind::Workload)
}

/// What identifies an entity, without its type: the key of the entity
/// list is `<type>|<identity>`.
fn identity_of(key: &str) -> &str {
    key.split_once('|').map_or(key, |(_, identity)| identity)
}

/// The order object rows are taken in: by type and identity, the rows
/// that name the entity before those that do not.
fn object_order(row: &ObjectRow) -> (&str, &str, bool, Option<&str>, Option<&str>) {
    (
        &row.entity_type,
        &row.key,
        row.name.is_none(),
        row.name.as_deref(),
        row.environment.as_deref(),
    )
}

/// The order host rows are taken in: by id, the rows that name the host
/// before those that do not, then by name and environment.
fn host_order(row: &HostRow) -> (&str, bool, Option<&str>, Option<&str>) {
    (
        &row.id,
        row.name.is_none(),
        row.name.as_deref(),
        row.environment.as_deref(),
    )
}

/// Put the details of a row on its node, with who told them.
fn add_details(node: &mut StarNode, source: DetailSource, details: &Details) {
    for (key, values) in details {
        node.add_detail(*key, source, values);
    }
}

/// Add a flag, keeping the list sorted and free of repeats.
pub(super) fn flag(node: &mut StarNode, flag: Flag) {
    if let Err(at) = node.flags.binary_search(&flag) {
        node.flags.insert(at, flag);
    }
}

fn org_parent(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((head, _)) => org_id(head),
        None => ROOT.to_string(),
    }
}

/// Coverage state of one system from its discipline statuses.
fn coverage_gap(statuses: &[(String, String)]) -> Option<Gap> {
    if statuses.iter().any(|(_, s)| s == "covered") {
        return None;
    }
    if statuses.iter().any(|(_, s)| s == "stale") {
        return Some(Gap::Stale);
    }
    Some(Gap::Missing)
}

impl<'a> Builder<'a> {
    pub fn new(inputs: &'a StarInputs, scope: Option<&'a [String]>, include_runs: bool) -> Self {
        Self {
            inputs,
            scope,
            include_runs,
            graph: Graph::default(),
            facts: Facts::default(),
            risks_unplaced: 0,
        }
    }

    /// Build every node and typed edge the inputs describe.
    pub fn build(&mut self) {
        self.add_org();
        let mut services: Vec<&ServiceRow> = self.inputs.services.iter().collect();
        services.sort_by(|a, b| (&a.service, &a.entity_id).cmp(&(&b.service, &b.entity_id)));
        for row in services {
            self.add_service(row);
        }
        let mut systems: Vec<&SystemRow> = self.inputs.systems.iter().collect();
        systems.sort_by(|a, b| (&a.system, &a.environment).cmp(&(&b.system, &b.environment)));
        for row in systems {
            self.add_system(row);
        }
        self.add_definitions();
        self.add_runs();
        let mut workloads: Vec<&WorkloadRow> = self.inputs.workloads.iter().collect();
        workloads.sort_by(|a, b| {
            (&a.namespace, &a.kind, &a.name).cmp(&(&b.namespace, &b.kind, &b.name))
        });
        for row in workloads {
            self.add_workload(row);
        }
        let inputs = self.inputs;
        for row in &inputs.deployments {
            self.add_deployment(row);
        }
        self.add_hosts();
        self.add_objects();
        self.add_calls();
        self.add_peers();
        self.add_depends();
        self.add_functions();
        self.add_slos();
        self.add_outside();
        self.add_covers();
        self.add_gaps();
    }

    fn add_org(&mut self) {
        let root = self.graph.ensure(ROOT, StarKind::Org, "(company)", false);
        root.org_kind = Some("company".to_string());
        let mut units: Vec<_> = self.inputs.org_units.iter().collect();
        units.sort_by(|a, b| a.path.cmp(&b.path));
        for unit in units {
            if unit.path == UNASSIGNED_PATH {
                continue;
            }
            if unit.path.is_empty() {
                self.name_root(&unit.name, &unit.kind);
                continue;
            }
            self.add_org_unit(&unit.path, &unit.name, &unit.kind);
        }
    }

    fn name_root(&mut self, name: &str, kind: &str) {
        let root = self.graph.ensure(ROOT, StarKind::Org, "(company)", false);
        if !name.is_empty() {
            root.label = name.to_string();
        }
        if !kind.is_empty() {
            root.org_kind = Some(kind.to_string());
        }
    }

    fn add_org_unit(&mut self, path: &str, name: &str, kind: &str) {
        let id = org_id(path);
        let node = self.graph.ensure(&id, StarKind::Org, name, false);
        node.label = name.to_string();
        node.org_kind = Some(kind.to_string());
        node.parent = Some(org_parent(path));
        self.facts
            .org_names
            .entry(name.to_string())
            .or_insert_with(|| id.clone());
        self.ensure_org_chain(path);
    }

    /// A unit whose ancestors are missing from the file still needs them.
    /// Walks the path itself, never an id.
    fn ensure_org_chain(&mut self, path: &str) {
        let mut current = path;
        while let Some((head, _)) = current.rsplit_once('/') {
            let id = org_id(head);
            if self.graph.has(&id) {
                return;
            }
            let label = head.rsplit('/').next().unwrap_or_default();
            let node = self.graph.ensure(&id, StarKind::Org, label, false);
            node.org_kind = Some("unit".to_string());
            node.parent = Some(org_parent(head));
            current = head;
        }
    }

    /// The entity node for an id as reported. Ids compare without
    /// regard to case, as the `org.yaml` matcher compares them, so
    /// spellings that differ only by case are one node: its id carries
    /// the lower-case form, its label a reported spelling
    /// ([`ids::shown_entity`]). A spelling that does not have the agreed
    /// form flags the node; nothing else about the id is rewritten.
    fn ensure_entity(
        &mut self,
        raw: &str,
        tier: Option<&str>,
        owner: Option<&str>,
        declared: bool,
    ) -> String {
        let key = raw.trim();
        let id = ent_id(key);
        let node = self.graph.ensure(&id, StarKind::Entity, key, declared);
        node.label = ids::shown_entity(&node.label, key).to_string();
        if !ids::well_formed_entity(key) {
            flag(node, Flag::MalformedId);
        }
        raise_tier(node, tier);
        if let Some(owner) = owner {
            self.facts
                .ent_owners
                .entry(id.clone())
                .or_default()
                .insert(owner.to_string());
        }
        id
    }

    fn ensure_system(&mut self, env: Option<&str>, name: &str, declared: bool) -> String {
        let id = sys_id(env, name);
        let known = self.graph.has(&id);
        let node = self.graph.ensure(&id, StarKind::System, name, declared);
        if !known {
            node.env = env.map(str::to_string);
        }
        self.facts
            .sys_by_name
            .entry(name.to_string())
            .or_default()
            .insert(id.clone());
        id
    }

    fn ensure_component(&mut self, system: &str, component: &str, declared: bool) -> String {
        let key = system.strip_prefix("sys:").unwrap_or(system);
        let id = format!("cmp:{key}/{}", ids::seg(component));
        let env = self.graph.nodes.get(system).and_then(|n| n.env.clone());
        let node = self
            .graph
            .ensure(&id, StarKind::Component, component, declared);
        node.env = env;
        node.parent = Some(system.to_string());
        id
    }

    fn entity_implements(&mut self, entity: &str, system: &str, source: EdgeSource) {
        self.graph.link(entity, StarRel::Implements, system, source);
        self.facts
            .ent_systems
            .entry(entity.to_string())
            .or_default()
            .insert(system.to_string());
        self.facts
            .sys_entities
            .entry(system.to_string())
            .or_default()
            .insert(entity.to_string());
    }

    fn add_service(&mut self, row: &ServiceRow) {
        let env = row.environment.as_deref();
        if !in_scope(self.scope, env) {
            return;
        }
        let svc = svc_id(&row.service);
        let node = self
            .graph
            .ensure(&svc, StarKind::Service, &row.service, false);
        keep_min(&mut node.env, env);
        keep_min(&mut node.conformance, row.conformance.as_deref());
        keep_max(&mut node.last_seen_ns, row.last_seen_ns);
        raise_tier(node, row.entity_tier.as_deref());
        node.add_detail(DetailKey::Version, DetailSource::OwnSpans, &row.version);
        add_details(node, DetailSource::OwnSpans, &row.details);

        let entity = row.entity_id.as_deref().map(|raw| {
            self.ensure_entity(
                raw,
                row.entity_tier.as_deref(),
                row.entity_owner.as_deref(),
                false,
            )
        });
        let system = row
            .system
            .as_deref()
            .map(|name| self.ensure_system(env, name, false));
        let component = match (&system, row.component.as_deref()) {
            (Some(system), Some(component)) => {
                Some(self.ensure_component(system, component, false))
            }
            _ => None,
        };
        if let Some(system) = &system {
            if let Some(node) = self.graph.nodes.get_mut(system) {
                keep_max(&mut node.last_seen_ns, row.last_seen_ns);
            }
        }
        self.link_service(
            &svc,
            entity.as_deref(),
            system.as_deref(),
            component.as_deref(),
        );
        if let (Some(ns), Some(deployment)) = (&row.k8s_namespace, &row.k8s_deployment) {
            self.facts
                .svc_k8s
                .entry((ns.clone(), deployment.clone()))
                .or_default()
                .insert(svc);
        }
    }

    fn link_service(
        &mut self,
        svc: &str,
        entity: Option<&str>,
        system: Option<&str>,
        component: Option<&str>,
    ) {
        let telemetry = EdgeSource::Telemetry;
        if let Some(entity) = entity {
            self.graph.link(svc, StarRel::Implements, entity, telemetry);
        }
        if let (Some(entity), Some(system)) = (entity, system) {
            self.entity_implements(entity, system, telemetry);
        }
        if let (Some(entity), Some(component)) = (entity, component) {
            self.graph
                .link(component, StarRel::Implements, entity, telemetry);
        }
        let links = self.facts.svc_links.entry(svc.to_string()).or_default();
        links.entities.extend(entity.map(str::to_string));
        links.systems.extend(system.map(str::to_string));
        links.components.extend(component.map(str::to_string));
    }

    fn add_system(&mut self, row: &SystemRow) {
        let env = row.environment.as_deref();
        if !in_scope(self.scope, env) {
            return;
        }
        let id = self.ensure_system(env, &row.system, false);
        let node = self.graph.ensure(&id, StarKind::System, &row.system, false);
        raise_tier(node, row.criticality.as_deref());
        node.posture = row.posture.as_ref().map(|p| Posture {
            score: p.score,
            band: p.band.clone(),
        });
        node.evidence.by_discipline = row.disciplines.iter().cloned().collect();
        node.gap = coverage_gap(&row.disciplines);
        self.facts.sys_rows.insert(id.clone());
        let names = self.facts.sys_experiments.entry(id).or_default();
        names.extend(row.experiments.iter().map(|e| e.name.clone()));
    }

    fn add_definitions(&mut self) {
        let mut rows: Vec<_> = self.inputs.definitions.iter().collect();
        rows.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        for row in rows {
            let Some(registry_id) = &row.id else {
                continue;
            };
            let id = def_id(registry_id);
            self.facts
                .def_ids
                .entry(row.name.clone())
                .or_insert_with(|| id.clone());
            self.graph.ensure(&id, StarKind::Def, &row.name, false);
        }
        // Unregistered definitions exist only when the caller may see
        // everything; scoped callers learn of them through their systems.
        if self.scope.is_some() {
            return;
        }
        for row in self.inputs.definitions.iter().filter(|r| r.id.is_none()) {
            self.def_node(&row.name);
        }
    }

    /// The definition node for an experiment name, created on first use.
    pub fn def_node(&mut self, name: &str) -> String {
        let id = self.def_id_of(name);
        self.graph.ensure(&id, StarKind::Def, name, false);
        id
    }

    /// The id an experiment name stands for: its registered definition,
    /// else the by-name form.
    fn def_id_of(&self, name: &str) -> String {
        match self.facts.def_ids.get(name) {
            Some(id) => id.clone(),
            None => named_def_id(name),
        }
    }

    fn visible_runs(&self) -> Vec<&'a RunRow> {
        let mut runs: Vec<&RunRow> = self
            .inputs
            .runs
            .iter()
            .filter(|r| in_scope(self.scope, r.environment.as_deref()))
            .collect();
        runs.sort_by(|a, b| a.id.cmp(&b.id));
        runs
    }

    /// Runs become evidence counts, `tested_by` and `broke` edges, and
    /// with `include=runs` nodes of their own.
    fn add_runs(&mut self) {
        let runs = self.visible_runs();
        let mut latest = self.latest_from_rows();
        let mut in_window: BTreeSet<(String, String)> = BTreeSet::new();
        for run in &runs {
            let system = run
                .system
                .as_deref()
                .map(|name| self.ensure_system(run.environment.as_deref(), name, false));
            self.count_run(run, system.as_deref());
            let (Some(system), false) = (system, run.manual) else {
                continue;
            };
            let key = (system, run.experiment.clone());
            let seen = latest.entry(key.clone()).or_insert((i64::MIN, false));
            *seen = (*seen).max((run.started_ns, run.failed));
            in_window.insert(key);
        }
        for ((system, experiment), (_, failed)) in &latest {
            let def = self.def_node(experiment);
            self.facts
                .sys_experiments
                .entry(system.clone())
                .or_default()
                .insert(experiment.clone());
            if self.include_runs && in_window.contains(&(system.clone(), experiment.clone())) {
                continue;
            }
            self.graph
                .link(system, StarRel::TestedBy, &def, EdgeSource::Evidence);
            if *failed {
                self.graph
                    .link(&def, StarRel::Broke, system, EdgeSource::Evidence);
            }
        }
        if self.include_runs {
            for run in runs {
                self.add_run_node(run);
            }
        }
    }

    /// Latest known outcome per `(system, experiment)` from the coverage
    /// rows, which look further back than the window.
    fn latest_from_rows(&self) -> BTreeMap<(String, String), (i64, bool)> {
        let mut latest = BTreeMap::new();
        for row in &self.inputs.systems {
            let env = row.environment.as_deref();
            if !in_scope(self.scope, env) {
                continue;
            }
            for experiment in &row.experiments {
                let key = (sys_id(env, &row.system), experiment.name.clone());
                let seen = latest.entry(key).or_insert((i64::MIN, false));
                *seen = (*seen).max((experiment.last_run_ns, !experiment.passed));
            }
        }
        latest
    }

    fn count_run(&mut self, run: &RunRow, system: Option<&str>) {
        let mut targets: Vec<String> = system.map(str::to_string).into_iter().collect();
        if !run.manual {
            targets.push(self.def_node(&run.experiment));
        }
        for id in targets {
            let Some(node) = self.graph.nodes.get_mut(&id) else {
                continue;
            };
            if run.manual {
                node.evidence.manual += 1;
            } else {
                node.evidence.runs += 1;
            }
            node.evidence.failed += u64::from(run.failed);
            keep_max(&mut node.evidence.last_run_ns, run.started_ns);
        }
    }

    fn add_run_node(&mut self, run: &RunRow) {
        let id = run_id(&run.id, run.manual);
        let node = self
            .graph
            .ensure(&id, StarKind::Run, &run.experiment, false);
        node.env.clone_from(&run.environment);
        node.last_seen_ns = Some(run.started_ns);
        node.evidence.runs = u64::from(!run.manual);
        node.evidence.manual = u64::from(run.manual);
        node.evidence.failed = u64::from(run.failed);
        node.evidence.last_run_ns = Some(run.started_ns);
        let evidence = EdgeSource::Evidence;
        if !run.manual {
            let def = self.def_node(&run.experiment);
            self.graph.link(&id, StarRel::TestedBy, &def, evidence);
        }
        let Some(system) = run.system.as_deref() else {
            return;
        };
        let system = sys_id(run.environment.as_deref(), system);
        self.graph.link(&system, StarRel::TestedBy, &id, evidence);
        if run.failed {
            self.graph.link(&id, StarRel::Broke, &system, evidence);
        }
    }

    fn systems_named(&self, name: &str, env: Option<&str>) -> Vec<String> {
        let Some(ids) = self.facts.sys_by_name.get(name) else {
            return Vec::new();
        };
        ids.iter()
            .filter(|id| {
                let node_env = self.graph.nodes.get(*id).and_then(|n| n.env.as_deref());
                env.is_none() || node_env == env
            })
            .cloned()
            .collect()
    }

    /// Systems a workload belongs to: the labelled one (created when no
    /// telemetry or evidence knows it), else a system sharing its name
    /// or `app` label. A system is only ever created in an environment
    /// the caller may see.
    fn workload_systems(
        &mut self,
        row: &WorkloadRow,
        env: Option<&str>,
        app: Option<&str>,
    ) -> Vec<String> {
        if let Some(name) = label(row, "resilience.target.system") {
            let found = self.systems_named(name, env);
            if !found.is_empty() {
                return found;
            }
            if !in_scope(self.scope, env) {
                return Vec::new();
            }
            return vec![self.ensure_system(env, name, true)];
        }
        let by_name = self.systems_named(&row.name, env);
        if !by_name.is_empty() {
            return by_name;
        }
        app.map(|app| self.systems_named(app, env))
            .unwrap_or_default()
    }

    /// Services running on a workload: by k8s resource attributes, else
    /// by the `app` label naming the service.
    fn workload_services(&self, row: &WorkloadRow, app: Option<&str>) -> (Vec<String>, EdgeSource) {
        let key = (row.namespace.clone(), row.name.clone());
        if let Some(found) = self.facts.svc_k8s.get(&key) {
            return (found.iter().cloned().collect(), EdgeSource::Telemetry);
        }
        let by_app = app.map(svc_id).filter(|id| self.graph.has(id));
        (by_app.into_iter().collect(), EdgeSource::Declared)
    }

    /// A workload is checked against the caller's environments before
    /// anything is built from it: one labelled for a hidden environment,
    /// or one with no environment and nothing visible to run under,
    /// leaves no node, edge, tier or owner behind.
    fn add_workload(&mut self, row: &WorkloadRow) {
        let env_label = label(row, "resilience.target.environment");
        if env_label.is_some() && !in_scope(self.scope, env_label) {
            return;
        }
        let app = label(row, "app").or_else(|| label(row, "app.kubernetes.io/name"));
        let systems = self.workload_systems(row, env_label, app);
        let components: Vec<String> = match label(row, "resilience.target.component") {
            Some(component) => systems
                .iter()
                .map(|system| self.ensure_component(system, component, true))
                .collect(),
            None => Vec::new(),
        };
        let (services, service_source) = self.workload_services(row, app);
        let homeless = services.is_empty() && systems.is_empty();
        if homeless && !in_scope(self.scope, env_label) {
            return;
        }
        if let Some(entity) = label(row, ENTITY_LABEL) {
            self.declare_entity(row, entity, [&systems, &components, &services]);
        }
        let (hosts, source) = if !services.is_empty() {
            (services, service_source)
        } else if !components.is_empty() {
            (components, EdgeSource::Declared)
        } else {
            (systems, EdgeSource::Declared)
        };
        let host_env = hosts
            .iter()
            .filter_map(|h| self.graph.nodes.get(h).and_then(|n| n.env.clone()))
            .min();
        let id = workload_id(&row.namespace, &row.kind, &row.name);
        let node = self.graph.ensure(&id, StarKind::Workload, &row.name, false);
        node.env = env_label.map(str::to_string).or(host_env);
        node.parent = Some(hosts.first().cloned().unwrap_or(UNASSIGNED.to_string()));
        for host in &hosts {
            self.graph.link(host, StarRel::RunsOn, &id, source);
        }
    }

    /// A deployment that entity events reported joins the workload of
    /// its namespace and name: the one a manifest gave, else a new one,
    /// run on by the services whose spans name that pair. It takes the
    /// environment rule of services (the smallest one reported), and of
    /// two rows of one deployment the more alive state wins.
    fn add_deployment(&mut self, row: &DeploymentRow) {
        let env = row.environment.as_deref();
        if !in_scope(self.scope, env) {
            return;
        }
        let id = workload_id(&row.namespace, "deployment", &row.name);
        let pair = (row.namespace.clone(), row.name.clone());
        let services: Vec<String> = self
            .facts
            .svc_k8s
            .get(&pair)
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        let known = self.graph.has(&id);
        let node = self.graph.ensure(&id, StarKind::Workload, &row.name, false);
        keep_min(&mut node.env, env);
        let held = node.liveness.unwrap_or(row.liveness);
        node.liveness = Some(held.min(row.liveness));
        if !known {
            let parent = services.first().map_or(UNASSIGNED, String::as_str);
            node.parent = Some(parent.to_string());
        }
        for service in &services {
            self.graph
                .link(service, StarRel::RunsOn, &id, EdgeSource::Telemetry);
        }
    }

    /// The hosts that entity events reported, each a node of its own.
    /// The rows of one host are taken named ones first, so the node shows
    /// the smallest `host.name` the caller may see, else its `host.id`.
    fn add_hosts(&mut self) {
        let services = self.host_services();
        let mut rows: Vec<&HostRow> = self.inputs.hosts.iter().collect();
        rows.sort_by(|a, b| host_order(a).cmp(&host_order(b)));
        for row in rows {
            self.add_host(row, services.get(&row.id));
        }
    }

    /// `host.id` to the services on the map whose spans name it.
    fn host_services(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for row in &self.inputs.service_hosts {
            let service = svc_id(&row.service);
            if self.graph.has(&service) {
                found
                    .entry(row.host_id.clone())
                    .or_default()
                    .insert(service);
            }
        }
        found
    }

    /// A host takes the rules of a deployment: the smallest environment
    /// reported, and of two rows the more alive state. The services whose
    /// spans name its `host.id` run on it, and it hangs from the first of
    /// them, else from the unassigned unit.
    fn add_host(&mut self, row: &HostRow, services: Option<&BTreeSet<String>>) {
        let env = row.environment.as_deref();
        if !in_scope(self.scope, env) {
            return;
        }
        let id = host_id(&row.id);
        let label = row.name.as_deref().unwrap_or(&row.id);
        let known = self.graph.has(&id);
        let node = self.graph.ensure(&id, StarKind::Host, label, false);
        keep_min(&mut node.env, env);
        let held = node.liveness.unwrap_or(row.liveness);
        node.liveness = Some(held.min(row.liveness));
        node.add_detail(DetailKey::HostId, DetailSource::EntityEvents, [&row.id]);
        node.add_detail(DetailKey::HostName, DetailSource::EntityEvents, &row.name);
        add_details(node, DetailSource::EntityEvents, &row.details);
        if known {
            return;
        }
        let services: Vec<&String> = services.into_iter().flatten().collect();
        let parent = services.first().map_or(UNASSIGNED, |s| s.as_str());
        node.parent = Some(parent.to_string());
        for service in services {
            self.graph
                .link(service, StarRel::RunsOn, &id, EdgeSource::Telemetry);
        }
    }

    /// Every other entity that entity events reported is a node: a node
    /// of the cluster a host, anything else on the ring of workloads. It
    /// takes the rules of a host: the smallest environment reported, and
    /// of two rows the more alive state. The nodes are made first, so
    /// that a pod finds its owner, its node and its containers whatever
    /// the order of the rows.
    fn add_objects(&mut self) {
        let mut rows: Vec<&ObjectRow> = self
            .inputs
            .objects
            .iter()
            .filter(|row| in_scope(self.scope, row.environment.as_deref()))
            .collect();
        rows.sort_by(|a, b| object_order(a).cmp(&object_order(b)));
        let mut pods: BTreeMap<&str, String> = BTreeMap::new();
        let mut nodes: BTreeMap<&str, String> = BTreeMap::new();
        let mut fresh: BTreeSet<String> = BTreeSet::new();
        for row in &rows {
            let (id, kind) = object_node(row);
            if !self.graph.has(&id) {
                fresh.insert(id.clone());
            }
            let label = row.name.as_deref().unwrap_or_else(|| identity_of(&row.key));
            let node = self.graph.ensure(&id, kind, label, false);
            keep_min(&mut node.env, row.environment.as_deref());
            let held = node.liveness.unwrap_or(row.liveness);
            node.liveness = Some(held.min(row.liveness));
            node.add_detail(
                DetailKey::EntityType,
                DetailSource::EntityEvents,
                [&row.entity_type],
            );
            node.add_detail(
                DetailKey::Namespace,
                DetailSource::EntityEvents,
                &row.namespace,
            );
            add_details(node, DetailSource::EntityEvents, &row.details);
            if row.entity_type == POD_TYPE {
                if let Some(uid) = &row.pod_uid {
                    pods.entry(uid).or_insert_with(|| id.clone());
                }
                node.add_detail(DetailKey::Node, DetailSource::EntityEvents, &row.node);
            } else if row.entity_type == NODE_TYPE {
                if let Some(name) = &row.node {
                    nodes.entry(name).or_insert_with(|| id.clone());
                }
            }
        }
        for row in &rows {
            let (id, _) = object_node(row);
            let pod = match &row.pod_uid {
                Some(uid) if row.entity_type != POD_TYPE => pods.get(uid.as_str()),
                _ => None,
            };
            let owner = row.namespace.as_deref().and_then(|namespace| {
                row.owners
                    .iter()
                    .map(|(kind, name)| workload_id(namespace, kind, name))
                    .find(|owner| *owner != id && self.graph.has(owner))
            });
            let holder = pod.cloned().or(owner).filter(|holder| *holder != id);
            if let Some(holder) = &holder {
                self.graph
                    .link(holder, StarRel::RunsOn, &id, EdgeSource::Telemetry);
            }
            if row.entity_type == POD_TYPE {
                if let Some(node) = row.node.as_deref().and_then(|name| nodes.get(name)) {
                    self.graph
                        .link(&id, StarRel::RunsOn, node, EdgeSource::Telemetry);
                }
            }
            if fresh.remove(&id) {
                if let Some(node) = self.graph.nodes.get_mut(&id) {
                    node.parent = Some(holder.unwrap_or_else(|| UNASSIGNED.to_string()));
                }
            }
        }
    }

    /// An `ict.entity.id` label declares the entity behind the workload's
    /// systems, components and services.
    fn declare_entity(&mut self, row: &WorkloadRow, raw: &str, linked: [&Vec<String>; 3]) {
        let [systems, components, services] = linked;
        let entity = self.ensure_entity(
            raw,
            label(row, "ict.entity.tier"),
            label(row, "ict.entity.owner"),
            true,
        );
        let declared = EdgeSource::Declared;
        for system in systems {
            self.entity_implements(&entity, system, declared);
        }
        for from in components.iter().chain(services) {
            self.graph
                .link(from, StarRel::Implements, &entity, declared);
        }
        for service in services {
            let links = self.facts.svc_links.entry(service.clone()).or_default();
            links.entities.insert(entity.clone());
        }
    }

    fn add_calls(&mut self) {
        let mut calls: Vec<&CallRow> = self.inputs.calls.iter().collect();
        calls.sort_by(|a, b| {
            (&a.client, &a.server, a.calls, a.errors)
                .cmp(&(&b.client, &b.server, b.calls, b.errors))
        });
        for call in calls {
            let from = svc_id(&call.client);
            let to = svc_id(&call.server);
            if !self.graph.has(&from) || !self.graph.has(&to) {
                continue;
            }
            let edge = self
                .graph
                .link(&from, StarRel::Calls, &to, EdgeSource::Observed);
            super::cluster::add_traffic(
                edge,
                Some(call.calls),
                Some(call.errors),
                Some(call.avg_duration_ns),
            );
        }
    }

    /// Calls to peers that sent no span: one `ext` node per peer name,
    /// linked from each caller on the map with the traffic of its calls.
    /// Calls the caller may not see are left out, so they neither show
    /// nor lend the node their environment, which is the smallest one
    /// left. The node hangs from its busiest caller.
    fn add_peers(&mut self) {
        let mut rows: Vec<&PeerRow> = self
            .inputs
            .peers
            .iter()
            .filter(|row| in_scope(self.scope, row.environment.as_deref()))
            .collect();
        rows.sort_by(|a, b| {
            (&a.client, &a.peer, a.calls, a.errors).cmp(&(&b.client, &b.peer, b.calls, b.errors))
        });
        // Peer id to its callers' ids, each with the calls it made.
        let mut traffic: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
        for row in rows {
            let from = svc_id(&row.client);
            if !self.graph.has(&from) {
                continue;
            }
            let id = ext_id(&row.peer);
            let node = self.graph.ensure(&id, StarKind::Ext, &row.peer, false);
            keep_min(&mut node.env, row.environment.as_deref());
            keep_min(&mut node.technology, row.technology.as_deref());
            add_details(node, DetailSource::CallerSpans, &row.details);
            let edge = self
                .graph
                .link(&from, StarRel::Calls, &id, EdgeSource::Observed);
            super::cluster::add_traffic(
                edge,
                Some(row.calls),
                Some(row.errors),
                Some(row.avg_duration_ns),
            );
            *traffic.entry(id).or_default().entry(from).or_default() += row.calls;
        }
        for (peer, callers) in &traffic {
            let parent = busiest(callers);
            if let Some(node) = self.graph.nodes.get_mut(peer) {
                node.parent = parent.cloned();
            }
        }
    }

    fn add_depends(&mut self) {
        let mut declared: Vec<&String> = self.inputs.declared_services.iter().collect();
        declared.sort();
        for name in declared {
            self.graph
                .ensure(&svc_id(name), StarKind::Service, name, true);
        }
        let mut rows: Vec<_> = self.inputs.depends.iter().collect();
        rows.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
        for row in rows {
            let from = svc_id(&row.from);
            let to = svc_id(&row.to);
            self.graph.ensure(&from, StarKind::Service, &row.from, true);
            self.graph.ensure(&to, StarKind::Service, &row.to, true);
            self.graph
                .link(&from, StarRel::DependsOn, &to, EdgeSource::Declared);
        }
        self.add_declared_by();
    }

    /// What other tools saw: the services first, so that a call finds both
    /// of its ends whatever the order of the rows. It declares nothing, and
    /// it changes no count of the telemetry of Tumult.
    fn add_outside(&mut self) {
        let inputs = self.inputs;
        let mut services: Vec<&OutsideServiceRow> = inputs.outside_services.iter().collect();
        services.sort_by(|a, b| (&a.service, &a.environment).cmp(&(&b.service, &b.environment)));
        for row in services {
            self.add_outside_service(row);
        }
        let mut calls: Vec<&OutsideCallRow> = inputs
            .outside_calls
            .iter()
            .filter(|row| in_scope(self.scope, Some(&row.environment)))
            .collect();
        calls.sort_by(|a, b| {
            (&a.client, &a.server, &a.environment).cmp(&(&b.client, &b.server, &b.environment))
        });
        for row in &calls {
            let seen_ns = row.seen.last_seen_ns;
            self.outside_service(&row.client, &row.environment, seen_ns);
            if row.server_is_service == Some(true) {
                self.outside_service(&row.server, &row.environment, seen_ns);
            }
        }
        for row in calls {
            self.add_outside_call(row);
        }
    }

    fn add_outside_service(&mut self, row: &OutsideServiceRow) {
        if !in_scope(self.scope, Some(&row.environment)) {
            return;
        }
        let seen_at = row.seen.last_seen_ns;
        let node = self.outside_service(&row.service, &row.environment, seen_at);
        add_seen_by(&mut node.seen_by, &row.seen);
    }

    /// The node of a service that another tool saw.
    fn outside_service(&mut self, name: &str, env: &str, seen_ns: i64) -> &mut StarNode {
        let node = self
            .graph
            .ensure(&svc_id(name), StarKind::Service, name, false);
        keep_min(&mut node.env, Some(env));
        keep_max(&mut node.last_seen_ns, seen_ns);
        node
    }

    /// A call that another tool saw. Its called end is a service when the
    /// tool says so, or when it does not say and the map has one of that
    /// name; else it is an external peer.
    fn add_outside_call(&mut self, row: &OutsideCallRow) {
        let env = row.environment.as_str();
        let from = svc_id(&row.client);
        let service = svc_id(&row.server);
        let is_service = row
            .server_is_service
            .unwrap_or_else(|| self.graph.has(&service));
        let to = if is_service {
            service
        } else {
            let peer = self.peer_by_kind(&from, &row.server);
            let id = peer.unwrap_or_else(|| ext_id(&row.server));
            let node = self.graph.ensure(&id, StarKind::Ext, &row.server, false);
            keep_min(&mut node.env, Some(env));
            node.parent.get_or_insert_with(|| from.clone());
            id
        };
        let edge = self
            .graph
            .link(&from, StarRel::Calls, &to, EdgeSource::Reported);
        add_seen_by(&mut edge.seen_by, &row.seen);
    }

    /// The one peer of the kind `kind` that `client` calls. A tool may name
    /// a database by its kind only, such as `postgresql`, where the spans
    /// name the database itself. With two of a kind nobody can say which.
    fn peer_by_kind(&self, client: &str, kind: &str) -> Option<String> {
        let first = (client.to_owned(), StarRel::Calls, String::new());
        let mut found = self
            .graph
            .edges
            .range(first..)
            .take_while(|((from, rel, _), _)| from == client && *rel == StarRel::Calls)
            .filter_map(|((_, _, to), _)| self.graph.nodes.get(to))
            .filter(|node| node.kind == StarKind::Ext)
            .filter(|node| node.technology.as_deref() == Some(kind));
        let one = found.next()?;
        found.next().is_none().then(|| one.id.clone())
    }

    /// Say on each declared service and dependency who declares it.
    fn add_declared_by(&mut self) {
        for (name, declared_by) in self.inputs.declarations.services_by_source() {
            let Some(node) = self.graph.nodes.get_mut(&svc_id(name)) else {
                continue;
            };
            if sources_differ(&declared_by) {
                flag(node, Flag::SourcesDiffer);
            }
            node.declared_by = declared_by;
        }
        for ((from, to), declared_by) in self.inputs.declarations.dependencies_by_source() {
            let key = (svc_id(from), StarRel::DependsOn, svc_id(to));
            if let Some(edge) = self.graph.edges.get_mut(&key) {
                edge.declared_by = declared_by;
            }
        }
    }

    /// Each active function of the register is a declared entity with
    /// its tier, implemented by the services the register maps to it. A
    /// service named only by the register is a declared node.
    fn add_functions(&mut self) {
        let mut rows: Vec<&FunctionRow> = self.inputs.functions.iter().collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        for row in rows {
            let entity = self.ensure_entity(&row.id, Some(&row.tier), None, true);
            if let Some(unit) = &row.org_unit {
                self.facts.ent_units.insert(entity.clone(), unit.clone());
            }
            if critical_or_important(&row.tier) {
                self.facts.critical_functions.insert(entity.clone());
            }
            for service in &row.services {
                let svc = svc_id(service);
                self.graph.ensure(&svc, StarKind::Service, service, true);
                self.graph
                    .link(&svc, StarRel::Implements, &entity, EdgeSource::Declared);
                let links = self.facts.svc_links.entry(svc).or_default();
                links.functions.insert(entity.clone());
            }
        }
    }

    /// Each SLO in the scope of the caller is a declared `slo` node that
    /// measures its service, carries how the SLO stands, and the service
    /// counts it. A service no span names is declared, in the environment
    /// of the SLO.
    fn add_slos(&mut self) {
        let mut rows: Vec<&SloRow> = self
            .inputs
            .slos
            .iter()
            .filter(|row| in_scope(self.scope, row.environment.as_deref()))
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        for row in rows {
            let id = format!("slo:{}", ids::seg(&row.id));
            let node = self.graph.ensure(&id, StarKind::Slo, &row.name, true);
            node.env.clone_from(&row.environment);
            node.slo.clone_from(&row.standing);
            let svc = svc_id(&row.service);
            let service = self
                .graph
                .ensure(&svc, StarKind::Service, &row.service, true);
            if service.declared {
                keep_min(&mut service.env, row.environment.as_deref());
            }
            service.slo_count += 1;
            self.graph
                .link(&id, StarRel::Measures, &svc, EdgeSource::Declared);
        }
    }

    fn add_covers(&mut self) {
        let labels: BTreeMap<&str, &str> = self
            .inputs
            .articles
            .iter()
            .map(|a| (a.id.as_str(), a.label.as_str()))
            .collect();
        for cover in &self.inputs.covers {
            let from = match &cover.from {
                super::input::CoverFrom::Experiment(name) => self.def_id_of(name),
                super::input::CoverFrom::Manual(id) => run_id(id, true),
            };
            if !self.graph.has(&from) {
                continue;
            }
            let label = labels.get(cover.article.as_str()).copied();
            let label = label.unwrap_or(cover.article.as_str());
            let article = ids::path(&cover.article);
            self.graph.ensure(&article, StarKind::Article, label, false);
            let source = if cover.evidenced {
                EdgeSource::Evidence
            } else {
                EdgeSource::Declared
            };
            self.graph.link(&from, StarRel::Covers, &article, source);
        }
    }

    fn add_gaps(&mut self) {
        for gap in &self.inputs.gaps {
            let id = ids::path(&gap.id);
            let node = self.graph.ensure(&id, StarKind::Gap, &gap.label, false);
            node.gap = Some(Gap::Missing);
        }
    }
}

/// Add `seen` to `list`, which is sorted by source and has each source
/// once: of two environments, the one that was seen last, and the first of
/// two that were seen at the same time.
fn add_seen_by(list: &mut Vec<SeenBy>, seen: &SeenBy) {
    match list.binary_search_by(|held| held.source.cmp(&seen.source)) {
        Err(at) => list.insert(at, seen.clone()),
        Ok(at) if list[at].last_seen_ns < seen.last_seen_ns => list[at] = seen.clone(),
        Ok(_) => {}
    }
}

/// The caller with the most calls; of callers with as many, the
/// smallest id.
fn busiest(callers: &BTreeMap<String, u64>) -> Option<&String> {
    callers
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(id, _)| id)
}

fn label<'r>(row: &'r WorkloadRow, key: &str) -> Option<&'r str> {
    row.labels
        .get(key)
        .map(String::as_str)
        .filter(|v| !v.is_empty())
}
