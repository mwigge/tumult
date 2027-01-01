//! Tool implementations for the Tumult MCP server.
//!
//! Each function handles a single MCP tool call and returns
//! structured text content. The implementations are split into cohesive
//! submodules and re-exported here to preserve the flat `tools::*` API.

mod agentic;
mod agents;
mod analysis;
mod authoring;
/// Autopilot tools: decision-loop passes, status, human responses, export,
/// and change notifications.
pub mod autopilot;
mod cypher;
mod experiment;
mod gameday;
mod graph;
mod journals;
mod listing;
mod manual;
mod recommend;
mod reporting;
mod run_advice;
mod run_store;
/// Topology tools: declared-topology import, service map, compliance
/// lineage, and injection recommendations over the analytics store.
pub(crate) mod topology;
mod validation;
mod whoami;

pub use agentic::{agentic_list_scenarios, agentic_run_experiment, agentic_smoke};
pub use agents::agents;
pub use analysis::{analyze, analyze_persistent, store_stats};
pub use authoring::{fault_catalog, scaffold_experiment, ScaffoldArgs};
pub use autopilot::{
    autopilot_export, autopilot_notify_change, autopilot_once, autopilot_respond, autopilot_status,
};
pub use cypher::chaosgraph_cypher;
pub use experiment::{
    create_experiment, dry_run, read_definition, run_experiment, validate_experiment, LookedAt,
    RunExperimentRequest,
};
pub use gameday::{
    gameday_analyze, gameday_create, gameday_list, gameday_run, GameDayCreateRequest,
};
pub use graph::{chaosgraph_coverage_gaps, chaosgraph_neighbors, chaosgraph_query};
pub use journals::{discover_plugins, list_journals, query_traces, read_journal};
pub use listing::list_experiments;
pub(crate) use listing::{toon_kind, ToonKind};
pub use manual::{
    manual_create_draft, manual_get, manual_list, manual_plans_list, window_end, window_start,
    ManualFilter,
};
pub use recommend::{coverage, recommend, RecommendRequest};
pub use reporting::{compliance, report, trend};
pub use topology::{
    compliance_lineage, recommend_injection, topology_import, topology_map, topology_remove,
    topology_sources,
};
pub use validation::{
    is_file_of_lake, safe_resolve_output_path, safe_resolve_path, validate_action_name,
    validate_select_only,
};
pub use whoami::whoami;

/// A tool result carrying both human-readable text content and the
/// structured JSON object placed in `CallToolResult::structured_content`.
///
/// The structured map is the source of truth; `text` is a rendering of it
/// (or a raw/TOON rendering) and may be truncated to the server's text limit.
#[derive(Debug)]
pub struct StructuredReport {
    /// Text content returned to the client (possibly truncated).
    pub text: String,
    /// Structured content object; must conform to the tool's advertised
    /// output schema.
    pub structured: serde_json::Map<String, serde_json::Value>,
}

/// Maximum size of the text content returned by journal-bearing tools.
pub(crate) const MAX_TEXT_BYTES: usize = 512 * 1024;

/// Cap `text` at [`MAX_TEXT_BYTES`], appending an explicit truncation notice
/// (including `hint` if non-empty). Truncation happens on a char boundary.
pub(crate) fn cap_text(text: String, hint: &str) -> String {
    use std::fmt::Write as _;

    if text.len() <= MAX_TEXT_BYTES {
        return text;
    }
    let total = text.len();
    let mut cut = MAX_TEXT_BYTES;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut capped = text[..cut].to_string();
    let _ = write!(capped, "\n[truncated: showing first {cut} of {total} bytes");
    if !hint.is_empty() {
        capped.push_str("; ");
        capped.push_str(hint);
    }
    capped.push(']');
    capped
}

#[cfg(test)]
mod cap_text_tests {
    use super::{cap_text, MAX_TEXT_BYTES};

    #[test]
    fn cap_text_leaves_small_text_untouched() {
        let text = "hello".to_string();
        assert_eq!(cap_text(text.clone(), "hint"), text);
    }

    #[test]
    fn cap_text_truncates_and_notes() {
        let text = "x".repeat(MAX_TEXT_BYTES + 100);
        let capped = cap_text(text, "use summary=true");
        assert!(capped.len() < MAX_TEXT_BYTES + 100);
        assert!(capped.contains("[truncated: showing first"));
        assert!(capped.contains("use summary=true"));
    }

    #[test]
    fn cap_text_respects_char_boundaries() {
        // Multi-byte chars around the cut point must not split.
        let text = "é".repeat(MAX_TEXT_BYTES); // 2 bytes each
        let capped = cap_text(text, "");
        assert!(capped.contains("[truncated"));
        // Must be valid UTF-8 by construction; also check no panic occurred
        // and the notice does not carry a dangling hint separator.
        assert!(!capped.contains("; ]"));
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    /// The tool policy of the admin of a test: an exact entry for each
    /// `process` step and SSH command of the experiment and game day files
    /// in `folder`, as they are now.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the tools take the policy as a run takes it, also when it was not taken"
    )]
    pub(crate) fn tools_in(folder: &std::path::Path) -> tumult_exec::TakenPolicy {
        Ok(tumult_test_utils::tool_policy_for_folder(folder))
    }

    /// [`tools_in`] `folder`, with `hosts` in `http_hosts` too: an admin
    /// lists the host of the URL of an `oha` load.
    pub(crate) fn tools_in_with_hosts(
        folder: &std::path::Path,
        hosts: &[&str],
    ) -> std::sync::Arc<tumult_core::tool_policy::ToolPolicy> {
        let home = tempfile::tempdir().expect("a home for the policy");
        let file = home.path().join(".tumult").join("tools.toon");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let policy = tumult_core::tool_policy::PolicyFile {
            http_hosts: hosts.iter().map(|host| (*host).to_string()).collect(),
            ..Default::default()
        };
        std::fs::write(&file, policy.to_toon().unwrap()).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
        tumult_test_utils::allow_steps_in_folder(home.path(), folder);
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(file),
        };
        std::sync::Arc::new(
            tumult_core::tool_policy::ToolPolicy::load(&reader).expect("the policy of the test"),
        )
    }

    /// The tool policy of a server, in a file in `dir`, that allows the
    /// process step `/bin/echo value-of-the-server` and lists the
    /// variables `env_names` and the secret folders `folders`.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the tools take the policy as a run takes it, also when it was not taken"
    )]
    pub(crate) fn listing(
        dir: &std::path::Path,
        env_names: &[&str],
        folders: &[&std::path::Path],
    ) -> tumult_exec::TakenPolicy {
        use std::os::unix::fs::PermissionsExt as _;
        let filled = tumult_core::types::Provider::Process {
            path: "/bin/echo".into(),
            arguments: vec!["value-of-the-server".into()],
            env: std::collections::HashMap::new(),
            timeout_s: None,
        };
        let file = tumult_core::tool_policy::PolicyFile {
            allow_steps: tumult_core::tool_policy::AllowedStep::exactly(&filled)
                .into_iter()
                .collect(),
            env_names: env_names.iter().map(ToString::to_string).collect(),
            secret_sources: folders.iter().map(|f| f.display().to_string()).collect(),
            ..Default::default()
        };
        let path = dir.join("listing.toon");
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(path),
        };
        Ok(std::sync::Arc::new(
            tumult_core::tool_policy::ToolPolicy::load(&reader).unwrap(),
        ))
    }

    /// [`tools_in`] the folder of the experiment at `path`, kept for the
    /// rest of the test run. An experiment that is not there has no step
    /// to allow.
    pub(crate) fn tools_beside(path: &str) -> &'static tumult_exec::TakenPolicy {
        let path = std::path::Path::new(path);
        let policy = match path.parent().filter(|_| path.is_file()) {
            Some(folder) => tools_in(folder),
            None => Ok(std::sync::Arc::new(
                tumult_core::tool_policy::ToolPolicy::without_file(),
            )),
        };
        Box::leak(Box::new(policy))
    }

    /// The process-wide environment lock, while the listings of the
    /// process show the bundled plugins and the plugin folders of a test.
    /// The listings show the bundled plugins only again when it drops.
    pub(crate) struct PluginsGuard {
        env: tumult_test_utils::EnvGuard,
    }

    impl std::ops::Deref for PluginsGuard {
        type Target = tumult_test_utils::EnvGuard;

        fn deref(&self) -> &Self::Target {
            &self.env
        }
    }

    impl std::ops::DerefMut for PluginsGuard {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.env
        }
    }

    impl Drop for PluginsGuard {
        fn drop(&mut self) {
            tumult_plugin::discovery::set_listed_admin_folders(Vec::new());
        }
    }

    /// Let the listings show each plugin folder in `path`, as an admin
    /// allows it with its digest now, for the life of the returned guard.
    ///
    /// The guard is the process-wide environment lock, so a test that changes
    /// more variables does it through the returned guard instead of taking a
    /// second one.
    pub(crate) fn plugin_path_guard(path: &std::path::Path) -> PluginsGuard {
        let env = tumult_test_utils::EnvGuard::lock();
        let admin = if path.is_dir() {
            tumult_test_utils::plugin_folders_in(path)
                .into_iter()
                .map(|folder| {
                    let digest = tumult_plugin::tree::folder_digest(&folder)
                        .expect("the digest of a plugin folder");
                    (folder, digest)
                })
                .collect()
        } else {
            Vec::new()
        };
        tumult_plugin::discovery::set_listed_admin_folders(admin);
        PluginsGuard { env }
    }

    /// Point plugin discovery at a catalog written into `dir`, one script
    /// plugin per `(name, actions)`, and at an empty home, for the life of
    /// the returned guard.
    pub(crate) fn catalog_guard(
        dir: &std::path::Path,
        plugins: &[(&str, &[&str])],
    ) -> PluginsGuard {
        let catalog = dir.join("catalog");
        for (name, actions) in plugins {
            let manifest = tumult_plugin::manifest::ScriptPluginManifest {
                name: (*name).into(),
                version: "0.1.0".into(),
                description: "test catalog".into(),
                actions: actions
                    .iter()
                    .map(|action| tumult_plugin::manifest::ScriptAction {
                        name: (*action).into(),
                        script: format!("actions/{action}.sh").into(),
                        description: "test action".into(),
                        arguments: Vec::new(),
                        programs: Vec::new(),
                        on_a_service: tumult_plugin::manifest::OnAService::default(),
                        entry_names: None,
                        docker_socket: false,
                    })
                    .collect(),
                probes: vec![],
            };
            let plugin_dir = catalog.join(name);
            std::fs::create_dir_all(&plugin_dir).unwrap();
            let toon = tumult_core::toon::write(&manifest).unwrap();
            std::fs::write(plugin_dir.join("plugin.toon"), toon).unwrap();
        }
        let mut env = plugin_path_guard(&catalog);
        env.set("HOME", dir.join("home"));
        env
    }

    /// An action named `name` that calls `function` of the script plugin
    /// `plugin`.
    pub(crate) fn script_action(
        name: &str,
        plugin: &str,
        function: &str,
    ) -> tumult_core::types::Activity {
        tumult_core::types::Activity {
            name: name.into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Script {
                plugin: plugin.into(),
                function: function.into(),
                arguments: std::collections::HashMap::new(),
                timeout_s: None,
            },
            ..Default::default()
        }
    }

    /// The journal of run `id` of `title`, whose method ran the actions
    /// `method` and whose rollbacks ran the actions `rollbacks`, by
    /// activity name.
    pub(crate) fn journal_of(
        id: &str,
        title: &str,
        status: tumult_core::types::ExperimentStatus,
        method: &[&str],
        rollbacks: &[&str],
    ) -> tumult_core::types::Journal {
        use tumult_core::types::{ActivityResult, ActivityStatus, ActivityType, SpanId, TraceId};
        let ran = |names: &[&str]| -> Vec<ActivityResult> {
            names
                .iter()
                .map(|name| ActivityResult {
                    name: (*name).into(),
                    activity_type: ActivityType::Action,
                    status: ActivityStatus::Succeeded,
                    started_at_ns: 1,
                    duration_ms: 1,
                    output: None,
                    error: None,
                    trace_id: TraceId::empty(),
                    span_id: SpanId::empty(),
                })
                .collect()
        };
        let mut journal: tumult_core::types::Journal = serde_json::from_value(serde_json::json!({
            "experiment_title": title,
            "experiment_id": id,
            "status": "completed",
            "started_at_ns": 1,
            "ended_at_ns": 2,
            "duration_ms": 1,
            "method_results": [],
            "rollback_results": [],
        }))
        .unwrap();
        journal.status = status;
        journal.method_results = ran(method);
        journal.rollback_results = ran(rollbacks);
        journal
    }

    /// The mark that every secret of [`lake_with_secrets`] holds. No answer
    /// of a tool may carry it.
    pub(crate) const SECRET_MARK: &str = "LEAKED";

    /// The mark that the text of the incident of a tool holds in
    /// [`lake_with_incidents`]. No SQL of a caller may read it.
    pub(crate) const TOOL_TEXT: &str = "TOLD-BY-A-TOOL";
    /// The mark of the text of the report to an authority there. A Viewer
    /// may not read it.
    pub(crate) const REPORT_TEXT: &str = "TOLD-TO-AN-AUTHORITY";

    /// A lake in `dir` with an incident of a tool, `P1`, and a report of the
    /// incident `INC-1` to an authority. Both have a text.
    pub(crate) fn lake_with_incidents(dir: &std::path::Path) {
        use tumult_lake::{IncidentSource, IncidentStatus, OutsideFacts, PostMortem};

        let store = tumult_lake::Store::open(&dir.join("lake.duckdb")).unwrap();
        let writer = store.writer().unwrap();
        let of_a_tool = tumult_lake::ToolIncident {
            reference: "P1".into(),
            title: format!("{TOOL_TEXT} title"),
            status: IncidentStatus::Over,
            severity: Some("P1".into()),
            link: None,
            services: vec!["shop".into()],
            started_at_ns: 1_794_960_000_000_000_000,
            ended_at_ns: None,
            changed_at_ns: 1_794_960_000_000_000_000,
            post_mortem: PostMortem::Text(format!("{TOOL_TEXT} cause")),
        };
        let feed = tumult_lake::ConnectorFeed {
            connector: "pager".into(),
            environment: "staging".into(),
            feed: "incidents".into(),
            ..tumult_lake::ConnectorFeed::default()
        };
        let read = tumult_lake::OutsideRead {
            seen_ns: 1_794_960_000_000_000_000,
            asked_ns: 1_794_960_000_000_000_000,
            facts: OutsideFacts::Incidents {
                source: IncidentSource::PagerDuty,
                seen: vec![of_a_tool],
                every: None,
                asked: Vec::new(),
            },
        };
        writer.keep_outside(&feed, Some(&read)).unwrap();
        let file = serde_json::json!({
            "format": "tumult.incidents/v1", "lei": "529900T8BM49AURSDO55",
            "period": {"from": "2026-01-01", "to": "2026-12-31"},
            "incidents": [{"reports": [{
                "submitted_at": "2026-03-02T12:30:00Z",
                "its": {"1.1": "initial_notification", "2.1": "INC-1",
                    "2.4": format!("{REPORT_TEXT} title")},
                "records": [{"at": "2026-03-02T08:20:00Z",
                    "text": format!("{REPORT_TEXT} record")}],
            }]}],
        });
        let file = tumult_core::compliance::incidents::parse(&file.to_string()).unwrap();
        let import = tumult_lake::IncidentImport {
            import_id: "import-1".into(),
            source_format: tumult_core::compliance::incidents::SourceFormat::TumultV1,
            file_sha256: "abc".into(),
            imported_by: "ada".into(),
            imported_at_ns: 1,
        };
        writer.record_incident_import(&import, &file).unwrap();
    }

    /// A lake in `dir` with a secret in each private table a caller would
    /// go for: the password hash of a user, the hashes of a session and of
    /// an API token, and the signing key and address of a webhook. The view
    /// `user_passwords` reads the password hashes, as a view that someone
    /// added to the lake would. Returns the path of the lake.
    pub(crate) fn lake_with_secrets(dir: &std::path::Path) -> std::path::PathBuf {
        let path = dir.join("lake.duckdb");
        let store = tumult_lake::Store::open(&path).unwrap();
        let writer = store.writer().unwrap();
        writer
            .create_user(&tumult_lake::UserRow {
                id: "u-1".into(),
                username: "alice".into(),
                password_hash: format!("{SECRET_MARK}-password-hash"),
                role: "admin".into(),
                must_change: false,
                disabled: false,
                created_at_ns: 1,
            })
            .unwrap();
        writer
            .create_session(&tumult_lake::SessionRow {
                id_hash: format!("{SECRET_MARK}-session-hash"),
                user_id: "u-1".into(),
                created_at_ns: 1,
                expires_at_ns: i64::MAX,
            })
            .unwrap();
        writer
            .create_token(&tumult_lake::TokenRow {
                id: "t-1".into(),
                user_id: "u-1".into(),
                name: "deploy".into(),
                token_hash: format!("{SECRET_MARK}-token-hash"),
                created_at_ns: 1,
                last_used_at_ns: None,
                revoked: false,
                expires_at_ns: None,
                kind: tumult_lake::TOKEN_FOR_API.into(),
                environment: None,
            })
            .unwrap();
        writer
            .create_webhook(&tumult_lake::WebhookRow {
                id: "w-1".into(),
                name: "chat".into(),
                url: format!("https://hooks.example.org/{SECRET_MARK}-path"),
                secret: format!("{SECRET_MARK}-signing-key"),
                events: vec![],
                enabled: true,
                created_by: None,
                created_at_ns: 1,
            })
            .unwrap();
        drop((writer, store));
        let store = tumult_lake::AnalyticsStore::open(&path).unwrap();
        store
            .__connection()
            .execute_batch(
                "CREATE VIEW user_passwords AS SELECT username, password_hash FROM users",
            )
            .unwrap();
        path
    }

    /// Change the plugin `name` of the catalog of [`catalog_guard`] in
    /// `dir` after the admin allowed it: the listings leave it out.
    pub(crate) fn change_after_it_was_allowed(dir: &std::path::Path, name: &str) {
        let manifest = dir.join("catalog").join(name).join("plugin.toon");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push('\n');
        std::fs::write(manifest, text).unwrap();
    }

    /// The process-wide environment lock, while the listings show the
    /// bundled plugins only.
    pub(crate) fn bundled_only_guard() -> PluginsGuard {
        let env = tumult_test_utils::EnvGuard::lock();
        tumult_plugin::discovery::set_listed_admin_folders(Vec::new());
        PluginsGuard { env }
    }

    /// Write a minimal valid experiment TOON file into `dir` and return its path.
    pub(crate) fn write_valid_experiment(dir: &std::path::Path) -> String {
        write_experiment(dir, &valid_experiment())
    }

    /// Write, as `test.toon` in `dir`, a valid experiment whose one action
    /// adds a line to the file `mark`, so a test can count its runs.
    pub(crate) fn write_marking_experiment(dir: &std::path::Path, mark: &std::path::Path) {
        let experiment = tumult_core::types::Experiment {
            method: vec![tumult_core::types::Activity {
                name: "mark".into(),
                activity_type: tumult_core::types::ActivityType::Action,
                provider: tumult_core::types::Provider::Process {
                    path: "sh".into(),
                    arguments: vec!["-c".into(), format!("echo run >> '{}'", mark.display())],
                    env: std::collections::HashMap::new(),
                    timeout_s: Some(5.0),
                },
                ..Default::default()
            }],
            ..valid_experiment()
        };
        write_experiment(dir, &experiment);
    }

    /// Write `experiment` as `test.toon` into `dir` and return its path.
    fn write_experiment(
        dir: &std::path::Path,
        experiment: &tumult_core::types::Experiment,
    ) -> String {
        let toon = tumult_core::toon::write(experiment).unwrap();
        let path = dir.join("test.toon");
        std::fs::write(&path, toon).unwrap();
        path.to_str().unwrap().to_string()
    }

    /// A minimal valid experiment: one action that echoes.
    fn valid_experiment() -> tumult_core::types::Experiment {
        tumult_core::types::Experiment {
            title: "MCP test experiment".into(),
            method: vec![tumult_core::types::Activity {
                name: "echo-action".into(),
                activity_type: tumult_core::types::ActivityType::Action,
                provider: tumult_core::types::Provider::Process {
                    path: "echo".into(),
                    arguments: vec!["hello".into()],
                    env: std::collections::HashMap::new(),
                    timeout_s: Some(5.0),
                },
                tolerance: None,
                pause_before_s: None,
                pause_after_s: None,
                background: false,
                label_selector: None,
                layer: None,
            }],
            ..Default::default()
        }
    }

    /// Run the minimal valid experiment and write its journal into `dir`.
    /// Returns the journal path. Ingestion is skipped.
    pub(crate) fn write_run_journal(dir: &std::path::Path) -> std::path::PathBuf {
        let exp_path = write_valid_experiment(dir);
        let journal_path = dir.join("journal.toon");
        run_to_journal(&exp_path, &journal_path);
        journal_path
    }

    /// Run the minimal valid experiment, named `title`, on the target
    /// `system` of the technology `technology`, and write its journal into
    /// `journals` as `<system>.toon`. Returns the journal path. The
    /// definition is kept out of `journals`, which holds journals only.
    pub(crate) fn write_run_journal_on(
        journals: &std::path::Path,
        title: &str,
        system: &str,
        technology: &str,
    ) -> std::path::PathBuf {
        let definitions = tempfile::TempDir::new().unwrap();
        let experiment = tumult_core::types::Experiment {
            title: title.into(),
            target: Some(tumult_core::types::ExperimentTarget {
                system: system.into(),
                technology: Some(technology.into()),
                environment: None,
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..valid_experiment()
        };
        let exp_path = write_experiment(definitions.path(), &experiment);
        let journal_path = journals.join(format!("{system}.toon"));
        run_to_journal(&exp_path, &journal_path);
        journal_path
    }

    /// Run the experiment at `exp_path` and write its journal to
    /// `journal_path`. Ingestion is skipped.
    fn run_to_journal(exp_path: &str, journal_path: &std::path::Path) {
        crate::tools::run_experiment(crate::tools::RunExperimentRequest {
            experiment_path: exp_path,
            rollback_strategy: "always",
            journal_path,
            force: false,
            store_path: "unused.duckdb",
            no_ingest: true,
            format: "toon",
            parent_context: None,
            slo_paths: &[],
            tool_policy: crate::tools::test_support::tools_beside(exp_path),
        })
        .unwrap();
    }
}
