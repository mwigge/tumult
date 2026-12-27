//! The policy for an experiment that an agent asks for: a fault needs a
//! guard, a rollback where it does not end by itself, the environment it is
//! for and a note of its blast radius.
//!
//! One rule set, [`lacks`]. The daemon refuses a run that an agent asks for
//! with a lack, and warns a person of the same in its dry run. `tumult
//! validate` warns too: a file of a person that runs today runs on.
//!
//! It reads every step of a plan ([`Place::providers_of`]) and takes what a
//! function does from the manifest that has it, not from what the step says
//! it is. It can not judge whether the tolerance of a guard is a good one: a
//! person reads that.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::Serialize;
use tumult_core::tool_policy::{Place, ToolPolicy};
use tumult_core::types::{Activity, ActivityType, Experiment, Guard, Provider};

use tumult_ingest::alone::{Effect, Part, StepEffect};

use crate::generator::{Ending, FitTable};

/// Actions that inject no fault: they wait, undo a fault, repair, write what
/// a test itself reads, or run a bundled pack inside their own process.
const NO_FAULT: [&str; 27] = [
    "tumult-agentic::smoke",
    "tumult-agentic::trajectory",
    "tumult-cloud::aws_fis_stop_experiment",
    "tumult-cloud::azure_chaos_cancel",
    "tumult-containers::start-container",
    "tumult-containers::unpause-container",
    "tumult-db-postgres::backup",
    "tumult-db-postgres::restart-if-down",
    "tumult-db-postgres::start-primary",
    "tumult-db-postgres::write-markers",
    "tumult-db-redis::set-key",
    "tumult-hold::hold",
    "tumult-hold::noop",
    "tumult-kafka::create-topic",
    "tumult-kafka::partition-broker-rollback",
    "tumult-kubernetes::delete_network_policy",
    "tumult-kubernetes::uncordon_node",
    "tumult-loadtest::k6-start",
    "tumult-loadtest::k6-stop",
    "tumult-net::start_proxy",
    "tumult-net::stop_proxy",
    "tumult-network::block-dns-rollback",
    "tumult-network::partition-host-rollback",
    "tumult-network::redirect-dns-rollback",
    "tumult-network::reset-tc",
    "tumult-process::resume-process",
    "tumult-windows::network_blackhole_rollback",
];

/// The clock actions that test a certificate, a token or a command of their
/// own and leave every clock as it is, and the undo of the others.
const OWN_CLOCK: [&str; 5] = [
    "tumult-timewarp::advance-clock-past-cert-expiry",
    "tumult-timewarp::restore-clock",
    "tumult-timewarp::skew-clock",
    "tumult-timewarp::stop-entropy-drain",
    "tumult-timewarp::token-ttl",
];

/// The plugin whose steps only wait.
const HOLD: &str = "tumult-hold";

/// The plugin whose actions stay in the folder of the run.
const REHEARSAL: &str = "tumult-rehearsal::";

/// Faults that end by themselves and that the fit table does not hold, as
/// the generator never offers them: each takes a duration, or runs a pack
/// to its end. Pumba ends its faults too, unless its step is killed midway.
const ENDS_BY_ITSELF: [&str; 19] = [
    "tumult-db-mysql::lock-table",
    "tumult-db-postgres::lock-table",
    "tumult-db-redis::simulate-failover",
    "tumult-kubernetes::pod_network_latency",
    "tumult-kubernetes::pod_stress",
    "tumult-pumba::iptables-loss",
    "tumult-pumba::netem-corrupt",
    "tumult-pumba::netem-delay",
    "tumult-pumba::netem-duplicate",
    "tumult-pumba::netem-loss",
    "tumult-pumba::netem-rate",
    "tumult-pumba::pause-container",
    "tumult-pumba::stress-container",
    "tumult-stress::combined-stress",
    "tumult-stress::cpu-stress",
    "tumult-stress::io-stress",
    "tumult-stress::memory-stress",
    "tumult-timewarp::rng-pressure",
    "tumult-timewarp::entropy-drain",
];

/// Actions that act wherever they stand, and that undo a fault when they
/// stand in the rollbacks: a request, a command or a tool on another machine,
/// the old number of replicas, and a restored database.
const UNDO_IN_A_ROLLBACK: [&str; 5] = [
    "tumult-db-postgres::restore",
    "tumult-http::send",
    "tumult-kubernetes::scale_deployment",
    "tumult-ssh::execute",
    "tumult-ssh::run_tool",
];

/// The action that sends a signal to a container: `SIGCONT` lets a stopped
/// process go on, so it undoes a fault.
const SIGNAL: &str = "tumult-containers::kill-container";

/// An action that undoes a fault, for a start with no approval of a test that
/// has it in its method.
struct Undo {
    action: &'static str,
    /// The faults it undoes.
    of: &'static [&'static str],
    /// The arguments that have to be the same in both, or absent in both:
    /// what the two act on, and what changes how one of them acts.
    same: &'static [&'static str],
}

/// The undos that Tumult is sure of. Any other action in a method counts as a
/// fault of its own.
const UNDOES: [Undo; 14] = [
    Undo {
        action: "tumult-cloud::aws_fis_stop_experiment",
        of: &["tumult-cloud::aws_fis_start_experiment"],
        same: &["experiment_template_id", "experiment_id", "region"],
    },
    Undo {
        action: "tumult-cloud::azure_chaos_cancel",
        of: &["tumult-cloud::azure_chaos_start"],
        same: &["subscription", "resource_group", "experiment_id"],
    },
    Undo {
        action: "tumult-containers::start-container",
        of: &["tumult-containers::stop-container"],
        same: &["container_id", "runtime"],
    },
    Undo {
        action: "tumult-containers::unpause-container",
        of: &["tumult-containers::pause-container"],
        same: &["container_id", "runtime"],
    },
    Undo {
        action: "tumult-db-postgres::start-primary",
        of: &["tumult-db-postgres::stop-primary"],
        same: &["container_id", "runtime"],
    },
    Undo {
        action: "tumult-kafka::partition-broker-rollback",
        of: &["tumult-kafka::partition-broker"],
        same: &["broker_ip", "cluster_ips", "kafka_port"],
    },
    Undo {
        action: "tumult-kubernetes::delete_network_policy",
        of: &["tumult-kubernetes::apply_network_policy"],
        same: &["namespace", "name"],
    },
    Undo {
        action: "tumult-kubernetes::uncordon_node",
        of: &["tumult-kubernetes::cordon_node"],
        same: &["name"],
    },
    Undo {
        action: "tumult-net::stop_proxy",
        of: &[
            "tumult-net::corrupt_bytes",
            "tumult-net::fragment_stream",
            "tumult-net::inject_latency",
            "tumult-net::terminate_connections",
            "tumult-net::throttle_bandwidth",
        ],
        same: &["listen"],
    },
    Undo {
        action: "tumult-network::partition-host-rollback",
        of: &["tumult-network::partition-host"],
        same: &["target_ip", "direction"],
    },
    Undo {
        // It takes away every redirect of Tumult.
        action: "tumult-network::redirect-dns-rollback",
        of: &["tumult-network::redirect-dns"],
        same: &[],
    },
    Undo {
        action: "tumult-network::reset-tc",
        of: &[
            "tumult-network::add-corruption",
            "tumult-network::add-latency",
            "tumult-network::add-packet-loss",
            "tumult-network::delay-dns",
        ],
        same: &["interface"],
    },
    Undo {
        action: "tumult-rehearsal::remove",
        of: &["tumult-rehearsal::fill"],
        same: &["area", "name", "fail_after"],
    },
    Undo {
        action: "tumult-rehearsal::start-worker",
        of: &["tumult-rehearsal::kill-worker"],
        same: &["area"],
    },
];

/// Whether the action `undo` undoes what the action `fault` does.
fn undoes_the_fault(undo: &Activity, fault: &Activity) -> bool {
    let acts = |step: &Activity| step.activity_type == ActivityType::Action;
    let (Some(undo_id), Some(fault_id)) = (id_of(&undo.provider), id_of(&fault.provider)) else {
        return false;
    };
    let is_same = |name: &&str| argument(&undo.provider, name) == argument(&fault.provider, name);
    acts(undo)
        && acts(fault)
        && UNDOES.iter().any(|known| {
            known.action == undo_id
                && known.of.contains(&fault_id.as_str())
                && known.same.iter().all(is_same)
        })
}

fn argument<'a>(provider: &'a Provider, name: &str) -> Option<&'a serde_json::Value> {
    match provider {
        Provider::Native { arguments, .. } | Provider::Script { arguments, .. } => {
            arguments.get(name)
        }
        Provider::Process { .. } => None,
    }
}

/// What the action at `place` of `experiment` does besides a fault. Nobody
/// knows which of two steps comes first when one runs in the background, so
/// such a step is no undo and has none.
fn part_of(place: Place, experiment: &Experiment) -> Part {
    let Place::Method(at) = place else {
        return Part::Counts;
    };
    let method = &experiment.method;
    let step = &method[at];
    if only_waits(&step.provider) {
        return Part::Waits;
    }
    let fault = method[..at]
        .iter()
        .rposition(|fault| !fault.background && undoes_the_fault(step, fault));
    let Some(fault) = fault.filter(|_| !step.background) else {
        return Part::Counts;
    };
    let mut rollbacks = experiment.rollbacks.iter();
    Part::Undoes {
        fault,
        in_rollbacks: rollbacks.any(|rollback| undoes_the_fault(rollback, &method[fault])),
    }
}

/// The most failed looks in a row that a guard may wait for. A guard looks
/// each second, and the most patient guard that ships with Tumult waits for
/// 10, so a run stops within about 10 seconds of the target getting worse.
pub const MAX_GUARD_BREACHES: u32 = 10;

/// The longest outage that a guard may wait for when the method plans one, in
/// seconds: the longest of the drafts that Tumult suggests.
pub const MAX_PLANNED_OUTAGE_S: f64 = 30.0;

/// The rule that a fault needs a guard.
pub const RULE_GUARD: &str = "agent.guard";
/// The rule that a fault that stays needs a rollback.
pub const RULE_ROLLBACK: &str = "agent.rollback";
/// The rule that a fault names its environment.
pub const RULE_ENVIRONMENT: &str = "agent.environment";
/// The rule that a fault says what it reaches.
pub const RULE_BLAST_RADIUS: &str = "agent.blast_radius";

/// One thing that an experiment with a fault lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lack {
    /// The name of the rule, such as [`RULE_GUARD`].
    pub rule: &'static str,
    /// What is missing and how to add it. It names steps as the experiment
    /// it was read from does.
    pub reason: String,
}

/// What is known of the run that is asked for, besides its plan.
#[derive(Clone, Copy, Default)]
pub struct Asked<'a> {
    /// The environment of the run, once one is named.
    pub environment: Option<&'a str>,
    /// The tool policy of who runs it: its plugin folders say which of their
    /// functions act. Without one only the plugins of Tumult are known.
    pub policy: Option<&'a ToolPolicy>,
}

/// What `experiment` lacks for the run `asked` when an agent asks for it, in
/// a fixed order. None when it injects no fault, or when it has all of it.
#[must_use]
pub fn lacks(experiment: &Experiment, asked: Asked<'_>) -> Vec<Lack> {
    let kinds = Kinds::of(asked.policy);
    let faults = kinds.faults_of(experiment);
    if faults.is_empty() {
        return Vec::new();
    }
    let staying: Vec<String> = faults
        .iter()
        .filter(|(_, effect)| *effect == Effect::Stays)
        .map(|(place, _)| place.owner_in(experiment))
        .collect();
    [
        (!experiment.guards.iter().any(is_a_real_guard)).then(no_guard),
        (!staying.is_empty() && !kinds.has_an_undo(experiment)).then(|| no_rollback(&staying)),
        environment_lack(experiment, asked.environment),
        is_blank(experiment.blast_radius.as_deref()).then(no_blast_radius),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What each step of `experiment` does, for the one who judges whether a run
/// of an allowed test may start with no approval
/// ([`tumult_ingest::alone`]).
#[must_use]
pub fn effects_of(experiment: &Experiment, policy: Option<&ToolPolicy>) -> Vec<StepEffect> {
    let kinds = Kinds::of(policy);
    Place::providers_of(experiment)
        .into_iter()
        .map(|(place, provider)| {
            let says = says_it_acts(place, experiment);
            StepEffect {
                place,
                effect: kinds.effect_of(place, provider, says),
                in_the_method: kinds.effect_of(Place::Method(0), provider, says),
                undoes: matches!(place, Place::Rollback(_))
                    && says
                    && kinds.undoes(place, provider),
                is_known: id_of(provider).is_some_and(|id| kinds.knows(&id)),
                part: part_of(place, experiment),
            }
        })
        .collect()
}

/// The warning of a check of `experiment` for the person who made it: a head
/// line and one line for each of its [`lacks`]. Nothing when it has none.
#[must_use]
pub fn warning_lines(experiment: &Experiment, policy: Option<&ToolPolicy>) -> Vec<String> {
    let asked = Asked {
        policy,
        ..Asked::default()
    };
    let lacks = lacks(experiment, asked);
    if lacks.is_empty() {
        return Vec::new();
    }
    let head =
        "Only for AI agents: a person can run this. When an agent asks the daemon for this run, \
                the daemon refuses it:";
    let each = lacks.iter().map(|lack| format!("  {}", lack.reason));
    std::iter::once(head.to_string()).chain(each).collect()
}

fn no_guard() -> Lack {
    Lack {
        rule: RULE_GUARD,
        reason: format!(
            "the plan has a fault and no guard that can stop it. Add one under guards: a probe \
             that looks at the target and stops the run after 1 to {MAX_GUARD_BREACHES} failed \
             looks in a row (min_breaches). A step of tumult-hold looks at nothing, so it is no \
             guard"
        ),
    }
}

fn no_rollback(staying: &[String]) -> Lack {
    let said = match staying {
        [first @ .., last] if !first.is_empty() => format!(
            "the faults of {} and {last} do not end by themselves, and nothing undoes them. Add \
             an action that undoes each of them",
            first.join(", ")
        ),
        one => format!(
            "the fault of {} does not end by itself, and nothing undoes it. Add the action that \
             undoes it",
            one.join(", ")
        ),
    };
    Lack {
        rule: RULE_ROLLBACK,
        reason: format!(
            "{said} under rollbacks. A probe, a step that waits and another fault undo nothing"
        ),
    }
}

/// The lack of an environment, or of the one of the run: `asked`. The
/// refusal does not name the one of the plan, which can be a value that was
/// filled in.
fn environment_lack(experiment: &Experiment, asked: Option<&str>) -> Option<Lack> {
    let target = experiment.target.as_ref();
    let named = target.and_then(|target| target.environment.as_deref());
    let reason = if is_blank(named) {
        "the plan does not say which environment its fault is for. Add environment under target, \
         such as staging"
            .to_string()
    } else {
        let asked = asked?;
        if !experiment.is_for_another_environment(asked) {
            return None;
        }
        format!(
            "the plan is for another environment than '{asked}', where the run is asked for. Ask \
             for it in the environment under target, or write a plan for '{asked}'"
        )
    };
    Some(Lack {
        rule: RULE_ENVIRONMENT,
        reason,
    })
}

fn no_blast_radius() -> Lack {
    Lack {
        rule: RULE_BLAST_RADIUS,
        reason:
            "the plan does not say what its fault can reach. Add a note of it under blast_radius, \
                 such as: the cache of one shop"
                .into(),
    }
}

fn is_blank(text: Option<&str>) -> bool {
    text.is_none_or(|text| text.trim().is_empty())
}

/// Whether `guard` can stop a run: its probe looks at something, and it does
/// not wait longer than [`MAX_GUARD_BREACHES`] or [`MAX_PLANNED_OUTAGE_S`].
fn is_a_real_guard(guard: &Guard) -> bool {
    !only_waits(&guard.probe.provider)
        && guard.min_breaches <= MAX_GUARD_BREACHES
        && guard
            .back_within_s
            .is_none_or(|seconds| seconds <= MAX_PLANNED_OUTAGE_S)
}

fn only_waits(provider: &Provider) -> bool {
    matches!(provider, Provider::Native { plugin, .. } if plugin == HOLD)
}

/// What the step at `place` of `experiment` says it does. A control has no
/// type: it acts at each of its hooks. A load is no step.
fn says_it_acts(place: Place, experiment: &Experiment) -> bool {
    let acts = |step: Option<&Activity>| {
        step.is_some_and(|step| step.activity_type == ActivityType::Action)
    };
    match place {
        Place::Method(at) => acts(experiment.method.get(at)),
        Place::Rollback(at) => acts(experiment.rollbacks.get(at)),
        Place::SteadyStateProbe(at) => {
            let hypothesis = experiment.steady_state_hypothesis.as_ref();
            acts(hypothesis.and_then(|hypothesis| hypothesis.probes.get(at)))
        }
        Place::Guard(at) => acts(experiment.guards.get(at).map(|guard| &guard.probe)),
        Place::Control(_) => true,
        Place::Load => false,
    }
}

/// Whether `provider` lets a stopped process of a container go on.
fn lets_go_on(id: &str, provider: &Provider) -> bool {
    let Provider::Script { arguments, .. } = provider else {
        return false;
    };
    let signal = arguments.get("signal").and_then(|signal| signal.as_str());
    id == SIGNAL && signal.is_some_and(|signal| matches!(signal, "SIGCONT" | "CONT"))
}

/// Which functions act, each `plugin::function`: those of Tumult, and those
/// of the plugin folders of the operator.
struct Kinds {
    of_tumult: &'static Known,
    actions: BTreeSet<String>,
    probes: BTreeSet<String>,
}

impl Kinds {
    fn of(policy: Option<&ToolPolicy>) -> Self {
        let mut kinds = Self {
            of_tumult: known(),
            actions: BTreeSet::new(),
            probes: BTreeSet::new(),
        };
        let folders = policy.filter(|policy| !policy.admin_plugin_folders().is_empty());
        if let Some(policy) = folders {
            let plugins = tumult_exec::policy::plugins_of(policy).plugins;
            add_functions(&plugins, &mut kinds.actions, &mut kinds.probes);
        }
        kinds
    }

    /// Each step of `experiment`, wherever it stands, that injects a fault.
    fn faults_of(&self, experiment: &Experiment) -> Vec<(Place, Effect)> {
        Place::providers_of(experiment)
            .into_iter()
            .map(|(place, provider)| {
                let says = says_it_acts(place, experiment);
                (place, self.effect_of(place, provider, says))
            })
            .filter(|(_, effect)| *effect != Effect::NoFault)
            .collect()
    }

    /// Whether a rollback undoes something: an action that is no fault. A
    /// step that only looks or waits undoes nothing.
    fn has_an_undo(&self, experiment: &Experiment) -> bool {
        experiment.rollbacks.iter().enumerate().any(|(at, step)| {
            step.activity_type == ActivityType::Action
                && self.undoes(Place::Rollback(at), &step.provider)
        })
    }

    /// Whether the action `provider`, the rollback at `place`, undoes a fault.
    fn undoes(&self, place: Place, provider: &Provider) -> bool {
        !only_waits(provider)
            && !id_of(provider).is_some_and(|id| self.only_looks(&id))
            && self.effect_of(place, provider, true) == Effect::NoFault
    }

    fn knows(&self, id: &str) -> bool {
        self.only_looks(id) || self.actions.contains(id) || self.of_tumult.actions.contains(id)
    }

    fn only_looks(&self, id: &str) -> bool {
        self.of_tumult.probes.contains(id) || self.probes.contains(id)
    }

    /// What `provider` does at `place`. `says` is whether its step says that
    /// it acts, which counts only for what no manifest knows.
    fn effect_of(&self, place: Place, provider: &Provider, says: bool) -> Effect {
        let undoes = matches!(place, Place::Rollback(_));
        let when = |acts: bool| {
            if acts && !undoes {
                return Effect::Stays;
            }
            Effect::NoFault
        };
        let Some(id) = id_of(provider) else {
            return when(says);
        };
        let is_in = |list: &[&str]| list.contains(&id.as_str());
        let harmless = id.starts_with(REHEARSAL) || is_in(&NO_FAULT) || is_in(&OWN_CLOCK);
        if harmless || self.only_looks(&id) || lets_go_on(&id, provider) {
            return Effect::NoFault;
        }
        if is_in(&ENDS_BY_ITSELF) || self.of_tumult.ends_by_itself.contains(&id) {
            return Effect::Ends;
        }
        if self.of_tumult.actions.contains(&id) && !is_in(&UNDO_IN_A_ROLLBACK) {
            return Effect::Stays;
        }
        when(says || self.actions.contains(&id) || self.of_tumult.actions.contains(&id))
    }
}

/// `plugin::function` of `provider`; none for a program.
fn id_of(provider: &Provider) -> Option<String> {
    match provider {
        Provider::Native {
            plugin, function, ..
        }
        | Provider::Script {
            plugin, function, ..
        } => Some(format!("{plugin}::{function}")),
        Provider::Process { .. } => None,
    }
}

/// Add each function of `plugins` to `actions` or `probes`, as its manifest
/// lists it.
fn add_functions(
    plugins: &[tumult_plugin::discovery::DiscoveredPlugin],
    actions: &mut BTreeSet<String>,
    probes: &mut BTreeSet<String>,
) {
    for plugin in plugins {
        let manifest = &plugin.manifest;
        let id = |name: &String| format!("{}::{name}", manifest.name);
        actions.extend(manifest.actions.iter().map(|action| id(&action.name)));
        probes.extend(manifest.probes.iter().map(|probe| id(&probe.name)));
    }
}

/// The functions of the plugins of Tumult, each `plugin::function`.
struct Known {
    actions: BTreeSet<String>,
    probes: BTreeSet<String>,
    /// The faults of the fit table that end by themselves.
    ends_by_itself: BTreeSet<String>,
}

fn known() -> &'static Known {
    static KNOWN: OnceLock<Known> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let native = tumult_exec::native_registry();
        let mut actions: BTreeSet<String> = native.qualified_actions().into_iter().collect();
        let mut probes: BTreeSet<String> = native.qualified_probes().into_iter().collect();
        let bundled = tumult_plugin::discovery::bundled().plugins;
        add_functions(&bundled, &mut actions, &mut probes);
        // A table that can not be read names no ending: every fault then
        // needs a rollback.
        let table = FitTable::bundled().unwrap_or_else(|error| {
            tracing::error!(
                name: "agent_policy.fit_table.not_read",
                { error.message = %error },
                "the fit table can not be read, so no fault is known to end by itself"
            );
            FitTable::default()
        });
        let ends_by_itself = table
            .entries
            .iter()
            .filter(|entry| matches!(entry.ending, Some(Ending::Itself { .. })))
            .map(crate::generator::FitEntry::id)
            .collect();
        Known {
            actions,
            probes,
            ends_by_itself,
        }
    })
}

#[cfg(test)]
mod tests;
