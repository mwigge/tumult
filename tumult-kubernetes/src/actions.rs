//! Kubernetes chaos actions.
//!
//! Actions that mutate cluster state: delete pods, drain nodes,
//! scale deployments, apply network policies.

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::{Node, Pod};
use k8s_openapi::api::networking::v1::NetworkPolicy;
use kube::api::{Api, DeleteParams, EvictParams, Patch, PatchParams};
use kube::Client;

use crate::error::KubeError;

/// Delete a pod by name. Optionally set a grace period.
///
/// # Errors
///
/// Returns [`KubeError`] if the Kubernetes API call fails.
#[tracing::instrument(skip(client))]
#[must_use = "callers must check whether the pod was successfully deleted"]
pub async fn delete_pod(
    client: Client,
    namespace: &str,
    name: &str,
    grace_period_seconds: Option<u32>,
) -> Result<String, KubeError> {
    let _span = crate::telemetry::begin_delete_pod(namespace, name);
    let pods: Api<Pod> = Api::namespaced(client, namespace);
    let mut dp = DeleteParams::default();
    if let Some(grace) = grace_period_seconds {
        dp = dp.grace_period(grace);
    }
    pods.delete(name, &dp).await?;
    Ok(format!("pod {namespace}/{name} deleted"))
}

/// Scale a deployment to a target number of replicas.
///
/// # Errors
///
/// Returns [`KubeError`] if the Kubernetes API call fails.
#[tracing::instrument(skip(client))]
#[must_use = "callers must check whether the deployment was successfully scaled"]
pub async fn scale_deployment(
    client: Client,
    namespace: &str,
    name: &str,
    replicas: i32,
) -> Result<String, KubeError> {
    let _span = crate::telemetry::begin_scale_deployment(namespace, name, replicas);
    let deployments: Api<Deployment> = Api::namespaced(client, namespace);

    let patch = serde_json::json!({
        "spec": {
            "replicas": replicas
        }
    });

    deployments
        .patch(name, &PatchParams::apply("tumult"), &Patch::Merge(&patch))
        .await?;

    Ok(format!(
        "deployment {namespace}/{name} scaled to {replicas} replicas"
    ))
}

/// Cordon a node (mark as unschedulable).
///
/// # Errors
///
/// Returns [`KubeError`] if the Kubernetes API call fails.
#[tracing::instrument(skip(client))]
#[must_use = "callers must check whether the node was successfully cordoned"]
pub async fn cordon_node(client: Client, name: &str) -> Result<String, KubeError> {
    let _span = crate::telemetry::begin_cordon_node(name);
    let nodes: Api<Node> = Api::all(client);

    let patch = serde_json::json!({
        "spec": {
            "unschedulable": true
        }
    });

    nodes
        .patch(name, &PatchParams::apply("tumult"), &Patch::Merge(&patch))
        .await?;

    Ok(format!("node {name} cordoned"))
}

/// Uncordon a node (mark as schedulable).
///
/// # Errors
///
/// Returns [`KubeError`] if the Kubernetes API call fails.
#[tracing::instrument(skip(client))]
#[must_use = "callers must check whether the node was successfully uncordoned"]
pub async fn uncordon_node(client: Client, name: &str) -> Result<String, KubeError> {
    let _span = crate::telemetry::begin_uncordon_node(name);
    let nodes: Api<Node> = Api::all(client);

    let patch = serde_json::json!({
        "spec": {
            "unschedulable": false
        }
    });

    nodes
        .patch(name, &PatchParams::apply("tumult"), &Patch::Merge(&patch))
        .await?;

    Ok(format!("node {name} uncordoned"))
}

/// Result of a node drain operation.
#[derive(Debug, Clone)]
pub struct DrainResult {
    pub node: String,
    pub evicted: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub skipped_daemonsets: usize,
}

impl std::fmt::Display for DrainResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "node {} drained: {} evicted, {} failed, {} daemonset pods skipped",
            self.node,
            self.evicted.len(),
            self.failed.len(),
            self.skipped_daemonsets
        )
    }
}

/// Drain a node: cordon it, then evict all non-DaemonSet pods on it.
///
/// Pods are removed through the policy/v1 **Eviction** subresource rather than
/// plain deletes, so `PodDisruptionBudgets` are honoured: a pod whose eviction
/// would violate its PDB lands in [`DrainResult::failed`] with the apiserver's
/// error instead of being silently force-deleted.
///
/// # Errors
///
/// Returns [`KubeError`] if the Kubernetes API call fails (cordon or pod list).
#[tracing::instrument(skip(client))]
#[must_use = "callers must check the drain result for eviction failures"]
pub async fn drain_node(
    client: Client,
    name: &str,
    grace_period_seconds: Option<u32>,
) -> Result<DrainResult, KubeError> {
    let _span = crate::telemetry::begin_drain_node(name, grace_period_seconds);
    // Cordon first, then list pods.  `client` is Arc-backed; one clone covers
    // the cordon helper — the original is moved into the pod-list Api (K-A-01).
    cordon_node(client.clone(), name).await?;

    let pod_list = Api::<Pod>::all(client.clone())
        .list(&kube::api::ListParams::default().fields(&format!("spec.nodeName={name}")))
        .await?;

    let mut evicted = Vec::new();
    let mut failed = Vec::new();
    let mut skipped_daemonsets = 0;
    let delete_options =
        grace_period_seconds.map(|grace| DeleteParams::default().grace_period(grace));

    for pod in pod_list {
        let pod_name = pod.metadata.name.unwrap_or_default();
        let pod_ns = pod.metadata.namespace.unwrap_or_else(|| "default".into());

        if let Some(refs) = &pod.metadata.owner_references {
            if refs.iter().any(|r| r.kind == "DaemonSet") {
                skipped_daemonsets += 1;
                continue;
            }
        }

        // Per-namespace Api requires an owned Client; kube Client is Arc-backed
        // so each clone here is a single atomic refcount increment.
        let ns_pods: Api<Pod> = Api::namespaced(client.clone(), &pod_ns);
        let ep = EvictParams {
            delete_options: delete_options.clone(),
            ..EvictParams::default()
        };
        match ns_pods.evict(&pod_name, &ep).await {
            Ok(_) => evicted.push(format!("{pod_ns}/{pod_name}")),
            Err(e) => failed.push((format!("{pod_ns}/{pod_name}"), e.to_string())),
        }
    }

    crate::telemetry::event_drain_completed(evicted.len(), failed.len(), skipped_daemonsets);
    Ok(DrainResult {
        node: name.to_string(),
        evicted,
        failed,
        skipped_daemonsets,
    })
}

/// Apply a network policy to a namespace.
///
/// # Errors
///
/// Returns [`KubeError`] if the Kubernetes API call fails.
#[tracing::instrument(skip(client, policy))]
#[must_use = "callers must check whether the network policy was successfully applied"]
pub async fn apply_network_policy(
    client: Client,
    namespace: &str,
    policy: NetworkPolicy,
) -> Result<String, KubeError> {
    let policies: Api<NetworkPolicy> = Api::namespaced(client, namespace);
    let name = policy
        .metadata
        .name
        .clone()
        .unwrap_or_else(|| "tumult-policy".into());
    let _span = crate::telemetry::begin_apply_network_policy(namespace, &name);
    policies
        .patch(&name, &PatchParams::apply("tumult"), &Patch::Apply(&policy))
        .await?;
    Ok(format!("network policy {namespace}/{name} applied"))
}

/// Delete a network policy from a namespace. One that is not there is no
/// error: this undoes [`apply_network_policy`], and an undo may run twice.
///
/// # Errors
///
/// Returns [`KubeError`] if the Kubernetes API call fails.
#[tracing::instrument(skip(client))]
#[must_use = "callers must check whether the network policy was successfully deleted"]
pub async fn delete_network_policy(
    client: Client,
    namespace: &str,
    name: &str,
) -> Result<String, KubeError> {
    let _span = crate::telemetry::begin_delete_network_policy(namespace, name);
    let policies: Api<NetworkPolicy> = Api::namespaced(client, namespace);
    match policies.delete(name, &DeleteParams::default()).await {
        Ok(_) => Ok(format!("network policy {namespace}/{name} deleted")),
        Err(kube::Error::Api(status)) if status.code == 404 => Ok(format!(
            "network policy {namespace}/{name} is not there; nothing to do"
        )),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    // K8s actions require a live cluster — tests are integration-only.
    // Unit tests validate error type construction.
    use super::*;

    #[test]
    fn error_formats_invalid_config() {
        let err = KubeError::InvalidConfig {
            field: "replicas",
            reason: "must be >= 0".into(),
        };
        assert!(err.to_string().contains("replicas"));
    }
}
