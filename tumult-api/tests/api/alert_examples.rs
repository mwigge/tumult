//! The example rules of `examples/alerts`: each alert of them, sent to a real
//! receiver with the labels and texts of the file, is kept whole and leads to
//! a suggested test. `promtool` tests when they fire.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Deserialize;
use serde_json::{json, Value};
use tumult_core::types::{Activity, ActivityType, Experiment, ExperimentTarget, Provider};
use tumult_lake::RegisteredDefinition;

use crate::alerts::{one_alert, send, token_for_alerts};
use crate::common::*;

/// The alerts of a file, and the version of the message that brings them.
const FILES: [(&str, &str); 2] = [("prometheus-rules.yml", "4"), ("grafana-rules.yml", "1")];

#[derive(Deserialize)]
struct File {
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    rules: Vec<Rule>,
}

/// An alert of Prometheus has an `alert`, one of Grafana a `title`. A rule
/// with neither keeps a number.
#[derive(Deserialize)]
struct Rule {
    #[serde(alias = "title")]
    alert: Option<String>,
    #[serde(default)]
    labels: BTreeMap<String, String>,
    #[serde(default)]
    annotations: BTreeMap<String, String>,
}

/// The alerts of the example `name`, by their names.
fn alerts_of(name: &str) -> BTreeMap<String, Rule> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let text = std::fs::read_to_string(root.join("examples/alerts").join(name)).unwrap();
    let file: File = serde_yaml::from_str(&text).unwrap();
    let rules = file.groups.into_iter().flat_map(|group| group.rules);
    rules
        .filter_map(|rule| Some((rule.alert.clone()?, rule)))
        .collect()
}

/// The message with the alert `name` of `rule`, as it fires for `checkout`.
fn fired(name: &str, rule: &Rule, version: &str) -> Value {
    let mut labels = rule.labels.clone();
    labels.insert("alertname".into(), name.into());
    // The rules of Prometheus take the service from the metric.
    labels
        .entry("service".into())
        .or_insert_with(|| "checkout".into());
    let annotations: BTreeMap<&String, String> = rule
        .annotations
        .iter()
        .map(|(key, text)| (key, text.replace("{{ $labels.service }}", "checkout")))
        .collect();
    let mut message = one_alert(|alert| {
        alert["labels"] = json!(labels);
        alert["annotations"] = json!(annotations);
        alert["fingerprint"] = json!(tumult_lake::definition_hash(name)[..16]);
    });
    message["version"] = json!(version);
    message
}

/// An experiment on `checkout` in staging, which runs on Kubernetes.
fn checkout_on_kubernetes() -> RegisteredDefinition {
    let experiment = Experiment {
        title: "checkout drill".into(),
        target: Some(ExperimentTarget {
            system: "checkout".into(),
            technology: Some("kubernetes".into()),
            environment: Some("staging".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        method: vec![Activity {
            name: "a step".into(),
            activity_type: ActivityType::Action,
            provider: Provider::Native {
                plugin: "tumult-kubernetes".into(),
                function: "pod_stress".into(),
                arguments: HashMap::from([
                    ("namespace".to_string(), json!("shop")),
                    ("label_selector".to_string(), json!("app=checkout")),
                ]),
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let toon = tumult_authoring::encode_experiment(&experiment).unwrap();
    let hash = tumult_lake::definition_hash(&toon);
    RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: "checkout drill".into(),
        definition_toon: toon,
        content_hash: hash,
        registered_at_ns: 1,
        registered_by: None,
    }
}

#[tokio::test]
async fn each_example_alert_is_kept_whole_and_leads_to_one_suggested_test() {
    for (file, version) in FILES {
        let srv = spawn_server().await;
        let root = add_scoped_token(&srv, "root", "admin", &[]).await;
        let sender = token_for_alerts(&srv, &root, "staging").await;
        let definition = checkout_on_kubernetes();
        exec_write(&srv, move |writer| {
            writer
                .register_definition(&definition)
                .map_err(|e| e.to_string())
        })
        .await;
        let rules = alerts_of(file);
        for (name, rule) in &rules {
            let (status, said) = send(&srv, &sender, &fired(name, rule, version)).await;
            assert_eq!(status, 200, "{file}, {name}: {said}");
        }

        let (_, list) = get_auth(&srv.base, "/api/alerts", &root).await;
        let kept = list["alerts"].as_array().unwrap();
        assert_eq!(kept.len(), 3, "{file}: {list}");
        for alert in kept {
            let name = alert["name"].as_str().unwrap();
            let rule = &rules[name];
            assert_eq!(alert["service"], "checkout", "{file}: {alert}");
            assert_eq!(alert["severity"], rule.labels["severity"].as_str());
            // Nothing of the two texts is cut.
            let said = rule.annotations["summary"].replace("{{ $labels.service }}", "checkout");
            assert_eq!(alert["summary"], said, "{file}, {name}");
            let description = rule.annotations["description"].as_str();
            assert_eq!(alert["sent"]["description"], description, "{file}, {name}");
            assert_eq!(alert["test"]["can_make"], true, "{file}: {alert}");
            assert_eq!(said.contains("expected"), name == "HttpSlowLimitExpected");
        }

        let path = "/api/alerts/suggestions";
        let (_, suggested) = get_auth(&srv.base, path, &root).await;
        assert_eq!(suggested["total"], 1, "{file}: {suggested}");
        let one = &suggested["suggestions"][0];
        assert_eq!(one["symptom"], "slow");
        assert_eq!(one["alerts"]["alerts"], 3, "{one}");
        assert_eq!(
            one["test"]["function"],
            "tumult-kubernetes::pod_network_latency"
        );
    }
}

/// A file of Grafana has each rule of Prometheus, with the same words.
#[test]
fn the_rules_for_grafana_say_what_the_ones_for_prometheus_say() {
    let (prometheus, grafana) = (alerts_of(FILES[0].0), alerts_of(FILES[1].0));
    assert!(prometheus.keys().eq(grafana.keys()));
    for (name, rule) in &prometheus {
        let other = &grafana[name];
        for label in ["severity", "tumult_symptom"] {
            assert_eq!(rule.labels[label], other.labels[label], "{name}");
        }
        for (key, text) in &rule.annotations {
            let same = text.replace("{{ $labels.service }}", "checkout").replace(
                "$value | humanizeDuration",
                "humanizeDuration $values.A.Value",
            );
            assert_eq!(&same, &other.annotations[key], "{name}");
        }
    }
}
