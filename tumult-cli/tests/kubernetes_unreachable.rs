//! What `tumult` does with Kubernetes when the cluster cannot be reached.
//!
//! The binary reads a kubeconfig of the test. Its one cluster is a port on
//! loopback where nothing listens, so no step leaves this machine. Building
//! the Kubernetes client needs a TLS crypto provider: without one the
//! binary panicked before it tried to connect.
#![cfg(unix)]

mod lab;

use std::process::Output;

use lab::Lab;
use tumult_lake::Store;

/// A kubeconfig whose one cluster listens on a closed loopback port.
const KUBECONFIG: &str = "apiVersion: v1
kind: Config
clusters:
- cluster:
    server: https://127.0.0.1:1
  name: closed
contexts:
- context:
    cluster: closed
    user: nobody
  name: closed
current-context: closed
users:
- name: nobody
  user: {}
";

/// One Kubernetes step: delete a pod.
const DELETE_A_POD: &str = r"title: Delete a pod
description: One Kubernetes step on a cluster that cannot be reached
method[1]:
  - name: delete-pod
    activity_type: action
    provider:
      type: native
      plugin: tumult-kubernetes
      function: delete_pod
      arguments:
        namespace: shop
        name: api-0
rollbacks[0]:
";

/// The steps of the stored runs.
const STORED_STEPS: &str = "SELECT name, status, error FROM activity_results";

/// What the error of a step says when the cluster refused the connection.
const NOT_REACHED: &str = "client error (Connect)";

/// `tumult` with `args`, with the kubeconfig of the test and nothing of the
/// Kubernetes setup of this machine.
fn tumult_with_kubeconfig(lab: &Lab, args: &[&str]) -> Output {
    let kubeconfig = lab.path("kubeconfig.yaml");
    std::fs::write(&kubeconfig, KUBECONFIG).expect("kubeconfig");
    lab.command(args)
        .env("KUBECONFIG", &kubeconfig)
        .env_remove("KUBERNETES_SERVICE_HOST")
        .env_remove("KUBERNETES_SERVICE_PORT")
        .output()
        .expect("run tumult")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_kubernetes_step_that_cannot_reach_its_cluster_fails_with_a_connection_error() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("experiment.toon"), DELETE_A_POD).expect("experiment");

    let output = tumult_with_kubeconfig(
        &lab,
        &["run", "experiment.toon", "--journal-path", "journal.toon"],
    );

    let says = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{says}");
    assert!(!says.contains("panicked"), "{says}");
    let reader = Store::at(&lab.path("lake.duckdb"))
        .read_only()
        .expect("the run is stored");
    let steps = reader.query_json_rows(STORED_STEPS).expect("stored steps");
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0]["name"], "delete-pod");
    assert_eq!(steps[0]["status"], "failed");
    let error = steps[0]["error"].as_str().unwrap_or_default();
    assert!(!error.contains("panicked"), "{error}");
    assert!(error.contains(NOT_REACHED), "{error}");
}

#[test]
fn discovery_on_a_cluster_that_cannot_be_reached_ends_with_a_connection_error() {
    let lab = Lab::with_state("ok");

    let output = tumult_with_kubeconfig(&lab, &["topology", "discover-k8s"]);

    let says = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{says}");
    assert!(!says.contains("panicked"), "{says}");
    assert!(
        says.contains("kubernetes service discovery failed"),
        "{says}"
    );
    assert!(says.contains(NOT_REACHED), "{says}");
}
