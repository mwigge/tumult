//! Native dispatch — [`NativeExecutor`] implementation for `tumult-kubernetes`.
//!
//! Routes `tumult-kubernetes.<function>` calls to [`crate::actions`] and
//! [`crate::probes`]. A `kube` client is built from the ambient credentials
//! (in-cluster service account, `KUBECONFIG`, or `~/.kube/config`) per call.

use tumult_plugin::arguments::{K8S_NETEM_IMAGE, K8S_STRESS_IMAGE};
use tumult_plugin::manifest::TargetKind;
use tumult_plugin::native::{
    arg_num, arg_opt_str, arg_str, NativeArgs, NativeArgument, NativeError, NativeExecutor,
};
use tumult_plugin::Layer;

use crate::inject::{self, StressKind};
use crate::{actions, probes};

/// The functions of [`FUNCTIONS`] that only read the cluster.
const PROBES: &[&str] = &[
    "pod_is_ready",
    "deployment_is_ready",
    "all_pods_ready",
    "node_status",
    "service_has_endpoints",
    "count_pods_in_phase",
];

/// Functions `tumult-kubernetes` provides to the experiment runner.
const FUNCTIONS: &[&str] = &[
    "delete_pod",
    "scale_deployment",
    "cordon_node",
    "uncordon_node",
    "drain_node",
    "apply_network_policy",
    "delete_network_policy",
    "pod_network_latency",
    "pod_stress",
    "pod_is_ready",
    "deployment_is_ready",
    "all_pods_ready",
    "node_status",
    "service_has_endpoints",
    "count_pods_in_phase",
];

/// The functions of [`FUNCTIONS`] that reach the whole cluster: they
/// name a node, not a namespace.
const CLUSTER_WIDE: &[&str] = &["cordon_node", "uncordon_node", "drain_node", "node_status"];

/// The target of every other function: its namespace. On a service the
/// tool policy lets a step name only a listed namespace.
const NAMESPACE_TARGET: &[(&str, TargetKind)] = &[("namespace", TargetKind::Namespace)];

/// The image of an in-pod fault: the one the operator names in `variable`,
/// else `default`. The registry refuses an `image` argument.
fn operator_image(variable: &str, default: &str) -> String {
    std::env::var(variable)
        .ok()
        .filter(|image| !image.is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// Resolve the target pod for an in-pod fault: use the explicit `pod` argument,
/// else resolve the first pod matching `label_selector` (reporting how many
/// pods matched, so a wide selector's arbitrary victim is visible).
async fn resolve_pod(
    client: kube::Client,
    args: &NativeArgs,
    namespace: &str,
) -> Result<inject::ResolvedPod, NativeError> {
    let pod = arg_opt_str(args, "pod")?;
    let selector = arg_opt_str(args, "label_selector")?;
    if pod.is_none() && selector.is_none() {
        return Err(NativeError::MissingArgument {
            argument: "pod (or label_selector)".to_string(),
        });
    }
    inject::resolve_target_pod(client, namespace, pod, selector)
        .await
        .map_err(NativeError::execution)
}

/// Parse the stress kind from arguments. Exactly one of `cpu_workers` or
/// `mem_bytes` must be present.
fn stress_kind(args: &NativeArgs) -> Result<StressKind, NativeError> {
    let cpu = arg_num::<u32>(args, "cpu_workers")?;
    let mem = arg_num::<u64>(args, "mem_bytes")?;
    match (cpu, mem) {
        (Some(_), Some(_)) => Err(NativeError::invalid_argument(
            "cpu_workers",
            "set exactly one of `cpu_workers` or `mem_bytes`, not both",
        )),
        (Some(workers), None) => Ok(StressKind::Cpu { workers }),
        (None, Some(bytes)) => Ok(StressKind::Memory { bytes }),
        (None, None) => Err(NativeError::MissingArgument {
            argument: "cpu_workers (or mem_bytes)".to_string(),
        }),
    }
}

/// One declared argument.
const fn argument(
    name: &'static str,
    kind: &'static str,
    required: bool,
    meaning: &'static str,
) -> NativeArgument {
    NativeArgument {
        name,
        kind,
        required,
        meaning,
    }
}

const NAMESPACE: NativeArgument = argument("namespace", "text", true, "the namespace");
const NAME: NativeArgument = argument("name", "text", true, "the name of the object");
const GRACE: NativeArgument = argument(
    "grace_period_seconds",
    "whole number",
    false,
    "the seconds a pod has to stop; 0 stops it at once",
);
const POD: NativeArgument = argument("pod", "text", false, "the pod; or give label_selector");
const SELECTOR: NativeArgument = argument(
    "label_selector",
    "text",
    false,
    "the labels of the pods, such as app=web",
);
const DURATION_S: NativeArgument = argument(
    "duration_s",
    "whole number",
    false,
    "how long the fault lasts in seconds; default 30",
);

/// The arguments of each function, as [`NativeExecutor::execute`] reads
/// them.
const ARGUMENTS: &[(&str, &[NativeArgument])] = &[
    ("delete_pod", &[NAMESPACE, NAME, GRACE]),
    (
        "scale_deployment",
        &[
            NAMESPACE,
            NAME,
            argument("replicas", "whole number", true, "the number of replicas"),
        ],
    ),
    ("cordon_node", &[NAME]),
    ("uncordon_node", &[NAME]),
    ("drain_node", &[NAME, GRACE]),
    (
        "apply_network_policy",
        &[
            NAMESPACE,
            argument("policy", "object", true, "a NetworkPolicy object"),
        ],
    ),
    ("delete_network_policy", &[NAMESPACE, NAME]),
    (
        "pod_network_latency",
        &[
            NAMESPACE,
            POD,
            SELECTOR,
            argument(
                "delay_ms",
                "whole number",
                true,
                "the delay in milliseconds",
            ),
            argument(
                "jitter_ms",
                "whole number",
                false,
                "the jitter in milliseconds; default 0",
            ),
            DURATION_S,
            argument(
                "iface",
                "text",
                false,
                "the network interface of the pod; default eth0",
            ),
        ],
    ),
    (
        "pod_stress",
        &[
            NAMESPACE,
            POD,
            SELECTOR,
            DURATION_S,
            argument(
                "cpu_workers",
                "whole number",
                false,
                "the CPU workers; or give mem_bytes",
            ),
            argument(
                "mem_bytes",
                "whole number",
                false,
                "the bytes of memory to hold",
            ),
            argument(
                "target_container",
                "text",
                false,
                "the container of the pod to stress",
            ),
        ],
    ),
    ("pod_is_ready", &[NAMESPACE, NAME]),
    ("deployment_is_ready", &[NAMESPACE, NAME]),
    (
        "all_pods_ready",
        &[
            NAMESPACE,
            argument("label_selector", "text", true, "the labels of the pods"),
        ],
    ),
    ("node_status", &[NAME]),
    ("service_has_endpoints", &[NAMESPACE, NAME]),
    (
        "count_pods_in_phase",
        &[
            NAMESPACE,
            argument("label_selector", "text", true, "the labels of the pods"),
            argument("phase", "text", true, "the phase, such as Running"),
        ],
    ),
];

/// [`NativeExecutor`] for the `tumult-kubernetes` plugin.
pub struct KubernetesExecutor;

#[async_trait::async_trait(?Send)]
impl NativeExecutor for KubernetesExecutor {
    fn name(&self) -> &'static str {
        "tumult-kubernetes"
    }

    /// Deleting a pod or a network policy destroys what it names.
    fn listed_on_a_service(&self) -> &'static [&'static str] {
        &["delete_pod", "delete_network_policy"]
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn probes(&self) -> &'static [&'static str] {
        PROBES
    }

    fn layer(&self, function: &str, _args: &NativeArgs) -> Option<Layer> {
        // The cluster says it of the service.
        self.is_probe(function).then_some(Layer::Grey)
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        ARGUMENTS
            .iter()
            .find(|(name, _)| *name == function)
            .map_or(&[], |(_, arguments)| arguments)
    }

    fn targets(&self, function: &str) -> &'static [(&'static str, TargetKind)] {
        if CLUSTER_WIDE.contains(&function) || !FUNCTIONS.contains(&function) {
            return &[];
        }
        NAMESPACE_TARGET
    }

    #[allow(clippy::too_many_lines)] // Flat dispatch over all registered functions; one match arm per function
    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        // Validate the function name before building a client, so typos fail
        // fast with the available-function list instead of a connection error.
        if !FUNCTIONS.contains(&function) {
            return Err(NativeError::unknown_function(
                self.name(),
                function,
                FUNCTIONS,
            ));
        }

        let client = kube::Client::try_default()
            .await
            .map_err(|e| NativeError::execution_context("kubernetes client init failed", e))?;

        match function {
            "delete_pod" => {
                let ns = arg_str(args, "namespace")?;
                let name = arg_str(args, "name")?;
                let grace = arg_num::<u32>(args, "grace_period_seconds")?;
                actions::delete_pod(client, ns, name, grace)
                    .await
                    .map_err(NativeError::execution)
            }
            "scale_deployment" => {
                let ns = arg_str(args, "namespace")?;
                let name = arg_str(args, "name")?;
                let replicas = arg_num::<i32>(args, "replicas")?.ok_or_else(|| {
                    NativeError::MissingArgument {
                        argument: "replicas".to_string(),
                    }
                })?;
                actions::scale_deployment(client, ns, name, replicas)
                    .await
                    .map_err(NativeError::execution)
            }
            "cordon_node" => {
                let name = arg_str(args, "name")?;
                actions::cordon_node(client, name)
                    .await
                    .map_err(NativeError::execution)
            }
            "uncordon_node" => {
                let name = arg_str(args, "name")?;
                actions::uncordon_node(client, name)
                    .await
                    .map_err(NativeError::execution)
            }
            "drain_node" => {
                let name = arg_str(args, "name")?;
                let grace = arg_num::<u32>(args, "grace_period_seconds")?;
                let result = actions::drain_node(client, name, grace)
                    .await
                    .map_err(NativeError::execution)?;
                Ok(result.to_string())
            }
            "apply_network_policy" => {
                let ns = arg_str(args, "namespace")?;
                let policy_value =
                    args.get("policy")
                        .cloned()
                        .ok_or_else(|| NativeError::MissingArgument {
                            argument: "policy".to_string(),
                        })?;
                let policy = serde_json::from_value(policy_value).map_err(|e| {
                    NativeError::invalid_argument("policy", format!("invalid NetworkPolicy: {e}"))
                })?;
                actions::apply_network_policy(client, ns, policy)
                    .await
                    .map_err(NativeError::execution)
            }
            "delete_network_policy" => {
                let ns = arg_str(args, "namespace")?;
                let name = arg_str(args, "name")?;
                actions::delete_network_policy(client, ns, name)
                    .await
                    .map_err(NativeError::execution)
            }
            "pod_network_latency" => {
                let ns = arg_str(args, "namespace")?;
                let pod = resolve_pod(client.clone(), args, ns).await?;
                let delay_ms = arg_num::<u32>(args, "delay_ms")?.ok_or_else(|| {
                    NativeError::MissingArgument {
                        argument: "delay_ms".to_string(),
                    }
                })?;
                let jitter_ms = arg_num::<u32>(args, "jitter_ms")?.unwrap_or(0);
                let duration_s = arg_num::<u32>(args, "duration_s")?.unwrap_or(30);
                let iface = arg_opt_str(args, "iface")?.unwrap_or(inject::DEFAULT_IFACE);
                let image = operator_image(K8S_NETEM_IMAGE, inject::DEFAULT_NETEM_IMAGE);
                let out = inject::pod_network_latency(
                    client, ns, &pod.name, delay_ms, jitter_ms, duration_s, iface, &image,
                )
                .await
                .map_err(NativeError::execution)?;
                Ok(pod.annotate(&out))
            }
            "pod_stress" => {
                let ns = arg_str(args, "namespace")?;
                let pod = resolve_pod(client.clone(), args, ns).await?;
                let duration_s = arg_num::<u32>(args, "duration_s")?.unwrap_or(30);
                let kind = stress_kind(args)?;
                let target_container = arg_opt_str(args, "target_container")?;
                let image = operator_image(K8S_STRESS_IMAGE, inject::DEFAULT_STRESS_IMAGE);
                let out = inject::pod_stress(
                    client,
                    ns,
                    &pod.name,
                    kind,
                    duration_s,
                    target_container,
                    &image,
                )
                .await
                .map_err(NativeError::execution)?;
                Ok(pod.annotate(&out))
            }
            "pod_is_ready" => {
                let ns = arg_str(args, "namespace")?;
                let name = arg_str(args, "name")?;
                let ready = probes::pod_is_ready(client, ns, name)
                    .await
                    .map_err(NativeError::execution)?;
                Ok(format!("{ready}"))
            }
            "deployment_is_ready" => {
                let ns = arg_str(args, "namespace")?;
                let name = arg_str(args, "name")?;
                let status = probes::deployment_is_ready(client, ns, name)
                    .await
                    .map_err(NativeError::execution)?;
                serde_json::to_string(&status).map_err(NativeError::execution)
            }
            "all_pods_ready" => {
                let ns = arg_str(args, "namespace")?;
                let selector = arg_str(args, "label_selector")?;
                let (total, ready) = probes::all_pods_ready(client, ns, selector)
                    .await
                    .map_err(NativeError::execution)?;
                Ok(format!("{{\"total\":{total},\"ready\":{ready}}}"))
            }
            "node_status" => {
                let name = arg_str(args, "name")?;
                let status = probes::node_status(client, name)
                    .await
                    .map_err(NativeError::execution)?;
                serde_json::to_string(&status).map_err(NativeError::execution)
            }
            "service_has_endpoints" => {
                let ns = arg_str(args, "namespace")?;
                let name = arg_str(args, "name")?;
                let has = probes::service_has_endpoints(client, ns, name)
                    .await
                    .map_err(NativeError::execution)?;
                Ok(format!("{has}"))
            }
            "count_pods_in_phase" => {
                let ns = arg_str(args, "namespace")?;
                let selector = arg_str(args, "label_selector")?;
                let phase = arg_str(args, "phase")?;
                let count = probes::count_pods_in_phase(client, ns, selector, phase)
                    .await
                    .map_err(NativeError::execution)?;
                Ok(format!("{count}"))
            }
            _ => Err(NativeError::unknown_function(
                self.name(),
                function,
                FUNCTIONS,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_probe_says_where_it_looks_from_and_an_action_does_not() {
        let args = NativeArgs::new();
        for function in KubernetesExecutor.functions() {
            let layer = KubernetesExecutor
                .is_probe(function)
                .then_some(tumult_plugin::Layer::Grey);
            assert_eq!(
                KubernetesExecutor.layer(function, &args),
                layer,
                "{function}"
            );
        }
    }

    #[test]
    fn a_service_starts_these_functions_only_under_an_entry_of_its_operator() {
        assert_eq!(
            KubernetesExecutor.listed_on_a_service(),
            ["delete_pod", "delete_network_policy"]
        );
    }

    #[test]
    fn each_function_but_those_of_a_node_names_its_namespace_as_its_target() {
        for function in FUNCTIONS {
            let expected: &[(&str, TargetKind)] = if function.contains("node") {
                &[]
            } else {
                &[("namespace", TargetKind::Namespace)]
            };
            assert_eq!(KubernetesExecutor.targets(function), expected, "{function}");
        }
        assert!(KubernetesExecutor.targets("no_such").is_empty());
    }

    #[test]
    fn each_function_gives_its_own_arguments() {
        let names = |function: &str| -> Vec<&str> {
            let arguments = KubernetesExecutor.arguments(function);
            arguments.iter().map(|argument| argument.name).collect()
        };

        for function in FUNCTIONS {
            assert!(!names(function).is_empty(), "{function}");
        }
        assert_eq!(
            names("count_pods_in_phase"),
            ["namespace", "label_selector", "phase"]
        );
        assert!(names("no_such").is_empty());
    }

    #[test]
    fn the_six_read_only_functions_are_probes() {
        assert_eq!(
            KubernetesExecutor.probes(),
            [
                "pod_is_ready",
                "deployment_is_ready",
                "all_pods_ready",
                "node_status",
                "service_has_endpoints",
                "count_pods_in_phase",
            ]
        );
    }

    #[test]
    fn executor_names_the_plugin_and_registers_every_function() {
        let executor = KubernetesExecutor;
        assert_eq!(executor.name(), "tumult-kubernetes");
        let expected = [
            "delete_pod",
            "scale_deployment",
            "cordon_node",
            "uncordon_node",
            "drain_node",
            "apply_network_policy",
            "delete_network_policy",
            "pod_network_latency",
            "pod_stress",
            "pod_is_ready",
            "deployment_is_ready",
            "all_pods_ready",
            "node_status",
            "service_has_endpoints",
            "count_pods_in_phase",
        ];
        assert_eq!(executor.functions().len(), expected.len());
        for function in expected {
            assert!(
                executor.functions().contains(&function),
                "{function} is implemented but not registered"
            );
        }
    }

    #[test]
    fn stress_kind_requires_exactly_one_of_cpu_or_mem() {
        let mut args = NativeArgs::new();
        assert!(
            matches!(stress_kind(&args), Err(NativeError::MissingArgument { .. })),
            "no stress arg must be a missing-argument error"
        );

        args.insert("cpu_workers".into(), serde_json::json!(4));
        assert!(matches!(
            stress_kind(&args),
            Ok(StressKind::Cpu { workers: 4 })
        ));

        args.insert("mem_bytes".into(), serde_json::json!(1024));
        assert!(
            matches!(stress_kind(&args), Err(NativeError::InvalidArgument { .. })),
            "both cpu and mem set must be rejected"
        );

        args.remove("cpu_workers");
        assert!(matches!(
            stress_kind(&args),
            Ok(StressKind::Memory { bytes: 1024 })
        ));
    }

    #[tokio::test]
    async fn unknown_function_is_rejected_before_client_init() {
        let err = KubernetesExecutor
            .execute("explode_cluster", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::UnknownFunction { .. }),
            "expected UnknownFunction, got: {err:?}"
        );
        assert!(err.to_string().contains("delete_pod"));
    }
}
