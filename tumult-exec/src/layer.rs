//! Where a check looks from: the one place that answers it for a step.
//!
//! The word comes from the author of the step, else from the plugin that the
//! step calls. Nothing is guessed: a step that neither of them explains is
//! "not said", which is not the same as [`Layer::Nothing`].

use std::collections::BTreeMap;

use tumult_core::types::{Activity, ActivityType, Experiment, Layer, Provider};
use tumult_plugin::discovery::DiscoveryReport;

/// The layer of `step`, a step as the run fills it in: what its author
/// wrote, else what the function it calls says of its arguments. `None` is
/// "not said". `plugins` are the script plugins that the step may use, see
/// [`crate::policy::plugins_of`].
#[must_use]
pub fn layer_of(step: &Activity, plugins: &DiscoveryReport) -> Option<Layer> {
    step.layer.or_else(|| match &step.provider {
        Provider::Process { .. } => None,
        Provider::Script {
            plugin, function, ..
        } => {
            let probes = &plugins.find(plugin)?.manifest.probes;
            probes.iter().find(|probe| probe.name == *function)?.layer
        }
        Provider::Native {
            plugin,
            function,
            arguments,
        } => crate::native_registry()
            .get(plugin)?
            .layer(function, arguments),
    })
}

/// The steps of `experiment` that look: the probes of the steady state, the
/// probes of the guards and the probe steps of the method.
fn checks(experiment: &Experiment) -> impl Iterator<Item = &Activity> {
    let steady_state = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|hypothesis| &hypothesis.probes);
    let guards = experiment.guards.iter().map(|guard| &guard.probe);
    let method = experiment
        .method
        .iter()
        .filter(|step| step.activity_type == ActivityType::Probe);
    steady_state.chain(guards).chain(method)
}

/// What `tumult validate` says of the layers of an experiment: where its
/// checks look from, then what to do when none looks from outside or when
/// Tumult can not know. It is advice and refuses nothing.
///
/// `filled` is the experiment with its values filled in, or `written` again
/// when they are not there. Only the names of `written` are shown, so no
/// value that was filled in is.
#[must_use]
pub fn looks_from(
    written: &Experiment,
    filled: &Experiment,
    plugins: &DiscoveryReport,
) -> Vec<String> {
    let mut found: BTreeMap<Layer, usize> = BTreeMap::new();
    let mut not_said: Vec<String> = Vec::new();
    let mut not_filled = false;
    let mut only_health_pages = true;
    for (step, as_run) in checks(written).zip(checks(filled)) {
        let asks_a_page = matches!(&step.provider, Provider::Native { plugin, .. }
            if plugin == tumult_http::PLUGIN);
        match layer_of(as_run, plugins) {
            Some(Layer::Nothing) => {}
            Some(layer) => {
                *found.entry(layer).or_default() += 1;
                only_health_pages &= asks_a_page && step.layer.is_none();
            }
            None if asks_a_page => not_filled = true,
            None => not_said.push(format!("'{}'", step.name)),
        }
    }

    let load = written.load.is_some();
    let mut places: Vec<String> = found
        .iter()
        .map(|(layer, count)| {
            let checks = if *count == 1 { "check" } else { "checks" };
            let load = if load && *layer == Layer::Black {
                " and the load test"
            } else {
                ""
            };
            format!("{} ({count} {checks}{load})", layer.word())
        })
        .collect();
    let outside = load || found.contains_key(&Layer::Black);
    if load && !found.contains_key(&Layer::Black) {
        places.insert(0, format!("{} (the load test)", Layer::Black.word()));
    }

    let all_known = not_said.is_empty() && !not_filled;
    let mut lines = vec![match (places.is_empty(), all_known) {
        (false, _) => format!("Looks from: {}", places.join(", ")),
        (true, true) => "Looks from: nowhere, no check looks at the system".to_string(),
        (true, false) => "Looks from: not known yet".to_string(),
    }];
    if !outside && all_known {
        let why = if !places.is_empty() && only_health_pages {
            ": a health page is what the service says about itself"
        } else {
            ""
        };
        lines.push(format!(
            "  No check looks from outside, as a user does{why}. Add a check of a page or a \
             request that a user makes"
        ));
    }
    if !not_said.is_empty() {
        lines.push(format!(
            "  Not said: Tumult can not know what {} looks at. Add a line to the step: \
             layer: black (outside), grey (told), white (inside) or none (it looks at nothing)",
            not_said.join(", ")
        ));
    }
    if not_filled {
        lines.push(
            "  A check has an address that is not filled in here: the run fills it in, and \
             Tumult knows the layer then"
                .to_string(),
        );
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_core::engine::parse_experiment;
    use tumult_core::types::{Guard, Hypothesis};
    use tumult_plugin::discovery::{DiscoveredPlugin, PluginOrigin};
    use tumult_plugin::manifest::{ScriptPluginManifest, ScriptProbe};

    fn bundled() -> DiscoveryReport {
        crate::policy::plugins_of(&tumult_core::tool_policy::ToolPolicy::without_file())
    }

    /// A probe step with `provider` as its lines of TOON, and `layer` when
    /// it is not empty.
    fn step(name: &str, layer: &str, provider: &[&str]) -> String {
        let layer = if layer.is_empty() {
            String::new()
        } else {
            format!("    layer: {layer}\n")
        };
        let provider: String = provider.iter().map(|l| format!("      {l}\n")).collect();
        format!("  - name: {name}\n    activity_type: probe\n{layer}    provider:\n{provider}")
    }

    fn page(name: &str, url: &str) -> String {
        let url = format!("  url: \"{url}\"");
        step(
            name,
            "",
            &[
                "type: native",
                "plugin: tumult-http",
                "function: check",
                "arguments:",
                &url,
            ],
        )
    }

    fn script(layer: &str, plugin: &str, function: &str) -> String {
        step(
            "look",
            layer,
            &[
                "type: script",
                &format!("plugin: {plugin}"),
                &format!("function: {function}"),
            ],
        )
    }

    fn wait() -> String {
        step(
            "wait",
            "",
            &["type: native", "plugin: tumult-hold", "function: noop"],
        )
    }

    fn program(layer: &str) -> String {
        step("my script", layer, &["type: process", "path: \"true\""])
    }

    fn experiment(steps: &[String]) -> Experiment {
        let text = format!("title: t\nmethod[{}]:\n{}", steps.len(), steps.concat());
        parse_experiment(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn of(step: &str) -> Option<Layer> {
        layer_of(&experiment(&[step.to_string()]).method[0], &bundled())
    }

    fn said(steps: &[String]) -> Vec<String> {
        let plan = experiment(steps);
        looks_from(&plan, &plan, &bundled())
    }

    #[test]
    fn the_plugin_says_where_its_probe_looks_from() {
        assert_eq!(
            of(&script("", "tumult-db-redis", "redis-info")),
            Some(Layer::Grey)
        );
        assert_eq!(
            of(&script("", "tumult-db-redis", "redis-ping")),
            Some(Layer::Black)
        );
        assert_eq!(of(&wait()), Some(Layer::Nothing));
        assert_eq!(of(&page("p", "http://shop/checkout")), Some(Layer::Black));
        assert_eq!(of(&page("p", "http://shop/health")), Some(Layer::Grey));
    }

    #[test]
    fn the_word_of_the_step_wins() {
        let asks = page("p", "http://prometheus/api/v1/query")
            .replace("    provider:", "    layer: grey\n    provider:");
        assert_eq!(of(&asks), Some(Layer::Grey));
        assert_eq!(
            of(&script("white", "tumult-db-redis", "redis-info")),
            Some(Layer::White)
        );
        assert_eq!(of(&program("none")), Some(Layer::Nothing));
    }

    #[test]
    fn what_nobody_said_is_not_guessed() {
        assert_eq!(of(&program("")), None);
        assert_eq!(of(&script("", "no-such-plugin", "look")), None);
        assert_eq!(of(&script("", "tumult-db-redis", "no-such-probe")), None);
        assert_eq!(of(&script("", "tumult-db-redis", "flush-all")), None);
        let ssh = step(
            "look",
            "",
            &["type: native", "plugin: tumult-ssh", "function: execute"],
        );
        assert_eq!(of(&ssh), None);
    }

    #[test]
    fn a_plugin_of_an_admin_without_the_word_is_not_said() {
        let probe = |name: &str, layer| ScriptProbe {
            name: name.into(),
            layer,
            ..ScriptProbe::default()
        };
        let plugins = DiscoveryReport {
            plugins: vec![DiscoveredPlugin {
                manifest: ScriptPluginManifest {
                    name: "theirs".into(),
                    probes: vec![probe("silent", None), probe("says", Some(Layer::White))],
                    ..ScriptPluginManifest::default()
                },
                origin: PluginOrigin::Bundled,
                digest: String::new(),
                tree: tumult_plugin::tree::PluginTree::from_files(Vec::new(), "theirs").into(),
            }],
            ..DiscoveryReport::default()
        };
        let layer = |function| {
            let plan = experiment(&[script("", "theirs", function)]);
            layer_of(&plan.method[0], &plugins)
        };
        assert_eq!(layer("silent"), None);
        assert_eq!(layer("says"), Some(Layer::White));
    }

    /// Only these leave it to the author of a step: they run any command.
    const ANY_COMMAND: &str = "tumult-ssh";

    #[test]
    fn every_bundled_probe_has_a_layer() {
        for plugin in bundled().plugins {
            for probe in &plugin.manifest.probes {
                assert!(
                    probe.layer.is_some(),
                    "the probe {} of {} has no `layer:` in its plugin.toon",
                    probe.name,
                    plugin.manifest.name
                );
            }
        }
        let registry = crate::native_registry();
        let url = [("url".to_string(), "http://shop/".into())].into();
        for name in registry.plugin_names() {
            let plugin = registry.get(name).unwrap();
            for probe in plugin.probes() {
                assert!(plugin.layer(probe, &url).is_some(), "{name}::{probe}");
            }
        }
        let ssh = registry.get(ANY_COMMAND).unwrap();
        assert!(ssh.probes().is_empty());
    }

    #[test]
    fn a_test_that_asks_only_a_health_page_is_told_to_look_from_outside() {
        assert_eq!(
            said(&[page("up", "http://shop/health"), wait()]),
            [
                "Looks from: Told (1 check)",
                "  No check looks from outside, as a user does: a health page is what the \
                 service says about itself. Add a check of a page or a request that a user makes",
            ]
        );
        let other = said(&[
            page("up", "http://shop/health"),
            script("", "tumult-db-redis", "redis-info"),
        ]);
        assert_eq!(other[0], "Looks from: Told (2 checks)");
        assert!(other[1].starts_with("  No check looks from outside, as a user does. Add"));
        let by_the_author = said(&[page("up", "http://shop/health")
            .replace("    provider:", "    layer: grey\n    provider:")]);
        assert!(!by_the_author[1].contains("health page"));
    }

    #[test]
    fn a_test_that_looks_from_outside_gets_no_advice() {
        assert_eq!(
            said(&[
                page("up", "http://shop/health"),
                page("buy", "http://shop/checkout"),
                page("pay", "http://shop/pay"),
            ]),
            ["Looks from: Outside (2 checks), Told (1 check)"]
        );
    }

    #[test]
    fn a_step_that_nobody_explains_is_named_with_the_line_to_add() {
        let lines = said(&[program(""), page("up", "http://shop/health")]);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0], "Looks from: Told (1 check)");
        assert!(
            lines[1].starts_with("  Not said: Tumult can not know what 'my script' looks at"),
            "{lines:?}"
        );
        assert_eq!(said(&[program("")])[0], "Looks from: not known yet");
    }

    #[test]
    fn a_test_whose_checks_only_wait_looks_nowhere() {
        let lines = said(&[wait()]);
        assert_eq!(
            lines[0],
            "Looks from: nowhere, no check looks at the system"
        );
        assert!(
            lines[1].starts_with("  No check looks from outside, as a user does. Add"),
            "{lines:?}"
        );
    }

    #[test]
    fn an_address_is_read_as_the_run_fills_it_in_and_is_not_shown() {
        let written = experiment(&[page("up", "${shop}")]);
        let filled = experiment(&[page("up", "http://secret-shop/health")]);

        let here = looks_from(&written, &filled, &bundled());
        assert_eq!(here[0], "Looks from: Told (1 check)");
        assert!(!here.concat().contains("secret-shop"), "{here:?}");

        let not_here = looks_from(&written, &written, &bundled());
        assert_eq!(not_here[0], "Looks from: not known yet");
        assert!(
            not_here[1].contains("the run fills it in") && not_here.len() == 2,
            "{not_here:?}"
        );
    }

    #[test]
    fn a_load_test_looks_from_outside() {
        let load = "load:\n  tool: oha\n  script: \"http://shop/\"\n  vus: 1\n  duration_s: 1\n";
        let with_load = |steps: &[String]| {
            let text = format!(
                "title: t\n{load}method[{}]:\n{}",
                steps.len(),
                steps.concat()
            );
            let plan = parse_experiment(&text).unwrap();
            looks_from(&plan, &plan, &bundled())
        };
        assert_eq!(
            with_load(&[page("up", "http://shop/health")]),
            ["Looks from: Outside (the load test), Told (1 check)"]
        );
        assert_eq!(
            with_load(&[page("buy", "http://shop/checkout")]),
            ["Looks from: Outside (1 check and the load test)"]
        );
    }

    #[test]
    fn steady_state_and_guards_look_and_an_action_or_a_rollback_does_not() {
        let look = |text: String| experiment(&[text]).method[0].clone();
        let action = Activity {
            activity_type: ActivityType::Action,
            ..look(page("act", "http://shop/act"))
        };
        let plan = Experiment {
            steady_state_hypothesis: Some(Hypothesis {
                title: "up".into(),
                probes: vec![look(page("buy", "http://shop/checkout"))],
            }),
            guards: vec![Guard {
                name: "limit".into(),
                probe: look(page("up", "http://shop/health")),
                min_breaches: 1,
                back_within_s: None,
            }],
            method: vec![action],
            rollbacks: vec![look(script("", "tumult-db-redis", "redis-info"))],
            ..Experiment::default()
        };
        assert_eq!(
            looks_from(&plan, &plan, &bundled()),
            ["Looks from: Outside (1 check), Told (1 check)"]
        );
    }
}
