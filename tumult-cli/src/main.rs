use std::io::IsTerminal;
use std::path::Path;
use std::process::ExitCode;

use tumult_cli::commands;
use tumult_cli::commands::{build_load_override, parse_var_args};

use anyhow::Context;
use clap::Parser;
use tumult_compliance::dora::oscal_catalog::ProfileKind;
use tumult_otel::logging::{self, LogOptions};

use cli::{
    AgenticAction, AutopilotAction, ChangeAction, ChaosGraphAction, Cli, Commands, ConnectorAction,
    DoraAction, DoraExport, GameDayAction, GateFailOn, GateFormatArg, GateRetestArg, GraphFormat,
    IncidentAction, ManualAction, ManualPlansAction, McpAction, McpTransport, OrgAction,
    OscalProfileArg, OutputFormat, PerfFailOnArg, RoiAction, RoiExportArgs, RollbackAction,
    RollbackStrategy, SloAction, StoreAction, ToolsAction, TopologyAction, TrendFormat,
};

mod cli;

/// Drop guard that flushes OpenTelemetry spans on every exit path from
/// `main` — including `?` early returns — so telemetry is not lost exactly
/// on the failed runs where it matters most. `TumultTelemetry::shutdown`
/// takes `&self`, so the guard can call it directly from `Drop`.
struct TelemetryShutdown(tumult_otel::telemetry::TumultTelemetry);

impl Drop for TelemetryShutdown {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tumult_otel::tls::install_crypto_provider();
    let cli = Cli::parse();

    // Diagnostics are structured events on stderr; stdout carries command
    // output only. Interactive runs stay quiet: without an OTLP endpoint the
    // level defaults to `warn`, with one it is `info`; `RUST_LOG` overrides
    // either.
    let otel_config = tumult_otel::config::TelemetryConfig::from_env();
    if let Err(error) = logging::init(LogOptions::for_tool(&otel_config)) {
        logging::report_init_failure(&otel_config.service_name, &error);
        return ExitCode::FAILURE;
    }

    // Initialize OpenTelemetry from environment. The guard flushes spans and
    // logs on every exit path below, including the fatal event.
    let _telemetry_guard =
        TelemetryShutdown(tumult_otel::telemetry::TumultTelemetry::new(otel_config));

    commands::list_the_plugins_a_run_may_use(shows_host_paths(&cli.command));
    match dispatch(cli.command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report_failure(&error, std::io::stderr().is_terminal());
            exit_code_for(&error)
        }
    }
}

/// Whether the texts of `command` name the folder of an admin plugin on
/// the host. The user of the CLI owns the host, so they do; the MCP server
/// the CLI runs names none to its callers.
fn shows_host_paths(command: &Commands) -> bool {
    !matches!(command, Commands::Mcp { .. })
}

/// Says why the command failed. Off a terminal, stderr is a log: the
/// `process.fatal` event says it, for the readers of that log. On a
/// terminal a person reads it: an outcome that the output of the command
/// already shows adds nothing, and any other error is one plain `error:`
/// line. The OTLP export gets the `process.fatal` event either way.
fn report_failure(error: &anyhow::Error, on_a_terminal: bool) {
    if !on_a_terminal {
        logging::log_fatal(error);
        return;
    }
    logging::export_fatal(error);
    if already_shown(error) {
        return;
    }
    tumult_cli::errln!(
        "error: {}",
        for_a_terminal(&logging::err(error).to_string())
    );
}

/// Whether the output of the command already shows `error`: a run that
/// did not complete or was not stored, a game day that did not pass, or an
/// SLO check that did not pass.
fn already_shown(error: &anyhow::Error) -> bool {
    error.is::<commands::NotCompleted>()
        || error.is::<commands::LeftBehind>()
        || error.is::<commands::NotStored>()
        || error.is::<commands::NotPassed>()
        || error.is::<commands::SloCheckFailed>()
}

/// `message` with each control character but the line break escaped, so a
/// message of many lines shows as lines and nothing in it can steer the
/// terminal.
fn for_a_terminal(message: &str) -> String {
    message
        .chars()
        .map(|c| {
            if c.is_control() && c != '\n' {
                return c.escape_default().to_string();
            }
            c.to_string()
        })
        .collect()
}

/// The exit code of a failed command: that of its verdict for a gate that
/// did not pass, the general failure otherwise.
fn exit_code_for(error: &anyhow::Error) -> ExitCode {
    commands::exit_code_of(error)
        .and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}

/// Prints the journal at `path` to stdout as pretty JSON
/// (`run --output-format json`).
fn print_journal_json(path: &Path) -> anyhow::Result<()> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read journal: {}", path.display()))?;
    let journal: tumult_core::types::Journal = tumult_core::toon::read(&content)
        .with_context(|| format!("failed to decode journal: {}", path.display()))?;
    let json = serde_json::to_string_pretty(&journal)
        .with_context(|| format!("failed to encode journal as JSON: {}", path.display()))?;
    tumult_cli::output::data(format_args!("{json}\n"));
    Ok(())
}

/// Dispatch a parsed command to its handler. Split from `main` so the wiring
/// (argument mapping, enum conversions, output shaping) is exercisable from
/// tests without spawning the binary.
#[allow(clippy::too_many_lines)]
async fn dispatch(command: Commands) -> anyhow::Result<()> {
    match command {
        Commands::Run {
            experiment,
            journal_path,
            force,
            dry_run,
            rollback_strategy,
            baseline_mode,
            no_ingest,
            output_format,
            vars,
            target_version,
            recovery_window,
            slos,
            load,
            load_script,
            load_vus,
            load_duration,
        } => {
            let strategy = match rollback_strategy {
                RollbackStrategy::Always => tumult_core::execution::RollbackStrategy::Always,
                RollbackStrategy::OnDeviation => {
                    tumult_core::execution::RollbackStrategy::OnDeviation
                }
                RollbackStrategy::Never => tumult_core::execution::RollbackStrategy::Never,
            };
            let var_map = parse_var_args(&vars)?;
            let load_override = build_load_override(load, load_script, load_vus, load_duration)?;
            let json = matches!(output_format, Some(OutputFormat::Json));
            if json {
                // Stdout is for the journal: what the run says goes to stderr.
                tumult_cli::output::keep_stdout_for_data();
            }
            let ended = commands::cmd_run_with_baseline_mode(
                &experiment,
                &journal_path,
                force,
                dry_run,
                strategy,
                !no_ingest,
                var_map,
                load_override,
                match baseline_mode {
                    // `skip` stays valid on the command line and runs as `full`.
                    cli::BaselineMode::Full | cli::BaselineMode::Skip => {
                        tumult_core::runner::BaselineMode::Full
                    }
                    cli::BaselineMode::Only => tumult_core::runner::BaselineMode::Only,
                },
                target_version.as_deref(),
                recovery_window,
                &slos,
            )
            .await;
            // A run that did not complete, or was not stored, wrote a
            // journal too. Any other error ended the run before it had one.
            let wrote_journal = ended.as_ref().map_or_else(
                |error| error.is::<commands::NotCompleted>() || error.is::<commands::NotStored>(),
                |()| true,
            );
            if json && wrote_journal {
                print_journal_json(&journal_path)?;
            }
            ended.map_err(|error| commands::name_the_file(error, &experiment))?;
        }
        Commands::Validate { experiment, vars } => {
            commands::cmd_validate(&experiment, &parse_var_args(&vars)?)
                .map_err(|error| commands::name_the_file(error, &experiment))?;
        }
        Commands::Discover { plugin } => {
            commands::cmd_discover(plugin.as_deref())?;
        }
        Commands::Init { plugin } => {
            commands::cmd_init(plugin.as_deref())?;
        }
        Commands::New { from, set, out } => {
            commands::cmd_new(from.as_deref(), &set, out.as_deref())?;
        }
        Commands::Templates => {
            commands::cmd_templates()?;
        }
        Commands::Analyze {
            journals,
            query,
            last,
            all,
        } => {
            commands::cmd_analyze(journals.as_deref(), query.as_deref(), last, all)?;
        }
        Commands::Export { journal, format } => {
            commands::cmd_export(&journal, format)?;
        }
        Commands::Compliance {
            journals,
            framework,
            sources,
        } => {
            commands::cmd_compliance(journals.as_deref(), framework, sources)?;
        }
        Commands::Trend {
            journals,
            metric,
            last,
            target,
            format,
        } => {
            commands::cmd_trend(
                &journals,
                &metric,
                last.as_deref(),
                target.as_deref(),
                matches!(format, TrendFormat::Json),
            )?;
        }
        Commands::Report {
            journal,
            output,
            format,
            trace_ui_base,
        } => {
            commands::cmd_report(
                &journal,
                output.as_deref(),
                format,
                trace_ui_base.as_deref(),
            )?;
        }
        Commands::Import { parquet_dir } => {
            commands::cmd_import(&parquet_dir)?;
        }
        Commands::Tools { action } => match action {
            ToolsAction::Install { tool, yes, dry_run } => {
                let options = commands::InstallOptions { yes, dry_run };
                commands::cmd_tools_install(&tool, options).await?;
            }
            ToolsAction::AllowStep {
                experiment,
                activity,
                vars,
                reason,
                policy,
                store_values_in_clear,
            } => commands::cmd_tools_allow_step(
                &experiment,
                &activity,
                &parse_var_args(&vars)?,
                &commands::AllowStepOptions {
                    reason: reason.as_deref(),
                    policy: policy.as_deref(),
                    store_values_in_clear: &store_values_in_clear,
                },
            )?,
            ToolsAction::AllowHost { host, policy } => {
                commands::cmd_tools_allow_host(&host, policy.as_deref())?;
            }
            ToolsAction::AllowPlugin {
                folder,
                reason,
                policy,
            } => commands::cmd_tools_allow_plugin(
                &folder,
                &commands::AllowPluginOptions {
                    reason: reason.as_deref(),
                    policy: policy.as_deref(),
                },
            )?,
            ToolsAction::AllowEnv { name, policy } => commands::cmd_tools_allow_name(
                commands::NameList::EnvNames,
                &name,
                policy.as_deref(),
            )?,
            ToolsAction::AllowSecretFolder { folder, policy } => {
                commands::cmd_tools_allow_secret_folder(&folder, policy.as_deref())?;
            }
            ToolsAction::AllowStepEnv { name, policy } => commands::cmd_tools_allow_name(
                commands::NameList::StepEnv,
                &name,
                policy.as_deref(),
            )?,
            ToolsAction::CheckHost { host, policy, seat } => {
                commands::cmd_tools_check_host(&host, policy.as_deref(), seat.into())?;
            }
            ToolsAction::AllowFunction {
                function,
                value,
                policy,
            } => {
                commands::cmd_tools_allow_function(
                    &function,
                    value.as_deref(),
                    &commands::AllowLoadFolderOptions {
                        policy: policy.as_deref(),
                    },
                )?;
            }
            ToolsAction::AllowTarget { target, policy } => {
                commands::cmd_tools_allow_target(&target, policy.as_deref())?;
            }
            ToolsAction::AllowCloud { function, policy } => {
                commands::cmd_tools_allow_cloud(&function, policy.as_deref())?;
            }
            ToolsAction::AllowLoadFolder { folder, policy } => {
                commands::cmd_tools_allow_load_folder(
                    &folder,
                    &commands::AllowLoadFolderOptions {
                        policy: policy.as_deref(),
                    },
                )?;
            }
        },
        Commands::Store { action } => match action {
            StoreAction::Stats => commands::cmd_store_stats()?,
            StoreAction::Backup { output } => commands::cmd_store_backup(&output)?,
            StoreAction::Export { output } => commands::cmd_store_export(&output)?,
            StoreAction::Restore { input, output } => commands::cmd_store_restore(&input, &output)?,
            StoreAction::Purge { older_than_days } => commands::cmd_store_purge(older_than_days)?,
            StoreAction::Path => commands::cmd_store_path()?,
            StoreAction::Migrate => commands::cmd_store_migrate().await?,
            StoreAction::ImportLegacy {
                analytics_db,
                kronika_db,
                store,
            } => commands::cmd_store_import_legacy(
                analytics_db.as_deref(),
                kronika_db.as_deref(),
                store.as_deref(),
            )?,
        },
        Commands::Recommend {
            goal,
            store_path,
            model,
            no_draft,
            format,
            agent,
            agent_model,
            agent_timeout,
            generate_experiments,
            limit,
        } => {
            let options = tumult_intelligence::RecommendOptions {
                store_path: match store_path {
                    Some(path) => path,
                    None => tumult_lake::AnalyticsStore::default_path()
                        .context("failed to determine analytics store path")?,
                },
                goal,
                model,
                include_draft: !no_draft,
                format: format.into(),
                limit: limit.map(usize::from),
            };
            let agent_args = agent.map(|agent| commands::AgentArgs {
                agent,
                model: agent_model,
                timeout_secs: agent_timeout,
                generate_dir: generate_experiments,
            });
            tumult_cli::outln!(
                "{}",
                commands::cmd_recommend(&options, agent_args.as_ref())?
            );
        }
        Commands::Agents => {
            tumult_cli::out!("{}", commands::cmd_agents());
        }
        Commands::Agentic { action } => match action {
            AgenticAction::ListPacks => {
                tumult_cli::out!("{}", commands::cmd_agentic_list_scenario_packs()?);
            }
            AgenticAction::Smoke { journal } => {
                tumult_cli::out!("{}", commands::cmd_agentic_smoke(&journal)?);
            }
            AgenticAction::Run { scenario, journal } => {
                tumult_cli::out!(
                    "{}",
                    commands::cmd_agentic_run_scenario(&scenario, &journal)?
                );
            }
            AgenticAction::Trajectory { pack, journal } => {
                tumult_cli::out!("{}", commands::cmd_agentic_trajectory(&pack, &journal)?);
            }
            AgenticAction::Replay { fixture, journal } => {
                tumult_cli::out!("{}", commands::cmd_agentic_replay(&fixture, &journal)?);
            }
            AgenticAction::Proxy {
                listen,
                upstream,
                scenario,
                journal,
                seed,
                client,
            } => {
                commands::cmd_agentic_proxy(
                    &listen,
                    &upstream,
                    &scenario,
                    journal.as_deref(),
                    seed,
                    &client,
                )
                .await?;
            }
            AgenticAction::RunLive {
                prompt,
                scenario,
                base_url,
                otlp,
                client,
            } => {
                tumult_cli::out!(
                    "{}",
                    commands::cmd_agentic_run_live(
                        &prompt,
                        &scenario,
                        &base_url,
                        otlp.as_deref(),
                        &client,
                    )?
                );
            }
        },
        Commands::GameDay { action } => match action {
            GameDayAction::Create {
                name,
                experiments,
                load,
                load_script,
                load_vus,
                framework,
            } => {
                commands::cmd_gameday_create(
                    &name,
                    &experiments,
                    load,
                    load_script.as_deref(),
                    load_vus,
                    framework,
                )?;
            }
            GameDayAction::Run {
                gameday,
                force,
                no_ingest,
                slos,
            } => {
                commands::cmd_gameday_run(&gameday, force, !no_ingest, &slos).await?;
            }
            GameDayAction::Analyze { gameday } => {
                commands::cmd_gameday_analyze(&gameday)?;
            }
        },
        Commands::Mcp { action } => match action {
            McpAction::Serve {
                transport,
                host,
                port,
                health_port,
                token,
                auth_config,
                workspace,
                tool_policy,
            } => {
                let transport = match transport {
                    McpTransport::Stdio => commands::McpTransportKind::Stdio,
                    McpTransport::Http => commands::McpTransportKind::Http,
                };
                let options = commands::McpServeOptions {
                    transport,
                    host,
                    port,
                    health_port,
                    workspace,
                    tool_policy,
                };
                commands::cmd_mcp_serve(options, token, auth_config).await?;
            }
        },
        Commands::ChaosGraph { action } => match action {
            ChaosGraphAction::Query {
                kind,
                filter,
                format,
                store,
            } => {
                commands::cmd_chaosgraph_query(
                    store.as_deref(),
                    &kind,
                    filter.as_deref(),
                    matches!(format, GraphFormat::Json),
                )?;
            }
            ChaosGraphAction::Neighbors {
                node,
                rel,
                depth,
                format,
                store,
            } => {
                commands::cmd_chaosgraph_neighbors(
                    store.as_deref(),
                    &node,
                    rel.as_deref(),
                    depth,
                    matches!(format, GraphFormat::Json),
                )?;
            }
            ChaosGraphAction::CoverageGaps {
                framework,
                domain,
                refresh,
                format,
                store,
            } => {
                commands::cmd_chaosgraph_coverage_gaps(
                    store.as_deref(),
                    framework.as_deref(),
                    domain.as_deref(),
                    refresh,
                    matches!(format, GraphFormat::Json),
                )?;
            }
        },
        Commands::Topology { action } => match action {
            TopologyAction::Import {
                path,
                source,
                store,
            } => {
                commands::cmd_topology_import(store.as_deref(), &path, &source, false)?;
            }
            TopologyAction::List { format, store } => {
                commands::cmd_topology_list(store.as_deref(), format.as_str())?;
            }
            TopologyAction::Remove { source, store } => {
                commands::cmd_topology_remove(store.as_deref(), &source)?;
            }
            TopologyAction::DiscoverK8s { namespace, output } => {
                commands::cmd_topology_discover_k8s(&namespace, output.as_deref()).await?;
            }
            TopologyAction::Suggest {
                range,
                source,
                output,
                daemon_url,
                store,
            } => {
                commands::cmd_topology_suggest(
                    range,
                    &source,
                    output.as_deref(),
                    daemon_url.as_deref(),
                    store.as_deref(),
                )
                .await?;
            }
            TopologyAction::Map {
                framework,
                control,
                format,
                no_recommend,
                limit,
                store,
            } => {
                commands::cmd_topology_map(
                    store.as_deref(),
                    framework.as_deref(),
                    control.as_deref(),
                    format.as_str(),
                    !no_recommend,
                    limit,
                )?;
            }
            TopologyAction::Lineage {
                framework,
                control,
                service,
                format,
                store,
            } => {
                commands::cmd_topology_lineage(
                    store.as_deref(),
                    framework.as_deref(),
                    control.as_deref(),
                    service.as_deref(),
                    format.as_str(),
                )?;
            }
            TopologyAction::Recommend {
                framework,
                limit,
                format,
                store,
            } => {
                commands::cmd_topology_recommend(
                    store.as_deref(),
                    framework.as_deref(),
                    limit,
                    format.as_str(),
                )?;
            }
        },
        Commands::Connector { action } => match action {
            ConnectorAction::List { file } => commands::cmd_connector_list(file.path)?,
            ConnectorAction::Check { name, file } => {
                commands::cmd_connector_check(&name, file.path).await?;
            }
        },
        Commands::Org { action } => match action {
            OrgAction::Check { file } => commands::cmd_org_check(&file)?,
        },
        Commands::Roi { action } => match action {
            RoiAction::Export(args) => roi_export(&args)?,
            RoiAction::Import {
                path,
                lei,
                json,
                daemon_url,
            } => {
                let daemon = commands::Daemon::connect(daemon_url.as_deref())?;
                commands::cmd_roi_import(&daemon, &path, lei.as_deref(), json).await?;
            }
            RoiAction::Remove {
                import_id,
                json,
                daemon_url,
            } => {
                let daemon = commands::Daemon::connect(daemon_url.as_deref())?;
                commands::cmd_roi_remove(&daemon, &import_id, json).await?;
            }
            RoiAction::Reconcile {
                lei,
                json,
                daemon_url,
            } => {
                let daemon = commands::Daemon::connect(daemon_url.as_deref())?;
                commands::cmd_roi_reconcile(&daemon, lei.as_deref(), json).await?;
            }
        },
        Commands::Dora { action } => match action {
            DoraAction::Export { export } => dispatch_dora_export(export).await?,
        },
        Commands::Slo { action } => match action {
            SloAction::Check {
                slo,
                journal,
                probes,
                json,
            } => commands::cmd_slo_check(&slo, &journal, &probes, json)?,
            SloAction::Suggest {
                service,
                range,
                json,
                daemon_url,
            } => {
                commands::cmd_slo_suggest(service.as_deref(), range, json, daemon_url.as_deref())
                    .await?;
            }
            // `--openslo` is required: OpenSLO is the one format yet.
            SloAction::Export { slo, out, .. } => commands::cmd_slo_export(&slo, out.as_deref())?,
            SloAction::Import { file, out, .. } => {
                commands::cmd_slo_import(&file, out.as_deref())?;
            }
        },
        Commands::Autopilot { action } => match action {
            AutopilotAction::Once {
                policy,
                execute,
                limit,
                store,
            } => {
                commands::cmd_autopilot_once(store.as_deref(), &policy, execute, limit)?;
            }
            AutopilotAction::Status {
                verdict,
                limit,
                format,
                store,
            } => {
                commands::cmd_autopilot_status(
                    store.as_deref(),
                    verdict.as_deref(),
                    limit,
                    matches!(format, GraphFormat::Json),
                )?;
            }
            AutopilotAction::Approve { id, policy, store } => {
                commands::cmd_autopilot_respond(store.as_deref(), &id, true, None, Some(&policy))?;
            }
            AutopilotAction::Deny { id, reason, store } => {
                commands::cmd_autopilot_respond(
                    store.as_deref(),
                    &id,
                    false,
                    reason.as_deref(),
                    None,
                )?;
            }
            AutopilotAction::NotifyChange {
                service,
                source,
                detail,
                store,
            } => {
                commands::cmd_autopilot_notify_change(
                    store.as_deref(),
                    &service,
                    &source,
                    detail.as_deref(),
                )?;
            }
            AutopilotAction::Export { dir, store } => {
                commands::cmd_autopilot_export(store.as_deref(), &dir)?;
            }
        },
        Commands::Gate {
            target,
            min_score,
            max_age_days,
            env,
            daemon_url,
            fail_on,
            retest,
            service_version,
            format,
            json,
        } => {
            let fail_on = match fail_on {
                GateFailOn::Fail => commands::FailOn::Fail,
                GateFailOn::Warn => commands::FailOn::Warn,
                GateFailOn::Never => commands::FailOn::Never,
            };
            let retest = retest.map(|setting| match setting {
                GateRetestArg::Off => commands::Retest::Off,
                GateRetestArg::Warn => commands::Retest::Warn,
                GateRetestArg::Fail => commands::Retest::Fail,
            });
            let format = match (json, format) {
                (true, _) | (false, GateFormatArg::Json) => commands::GateFormat::Json,
                (false, GateFormatArg::Text) => commands::GateFormat::Text,
                (false, GateFormatArg::Markdown) => commands::GateFormat::Markdown,
            };
            let ok = commands::cmd_gate(&commands::GateArgs {
                target: target.clone(),
                min_score,
                max_age_days,
                env,
                daemon_url,
                fail_on,
                retest,
                service_version,
                format,
            })
            .await?;
            if !ok {
                anyhow::bail!("gate did not pass for target {target}");
            }
        }
        Commands::Perf {
            target,
            probe,
            quantile,
            min_samples,
            min_runs,
            seed,
            margin_pct,
            env,
            baseline,
            candidate,
            range,
            include,
            store,
            daemon_url,
            fail_on,
            json,
        } => {
            let listed: Vec<_> = fail_on
                .iter()
                .map(|one| match one {
                    PerfFailOnArg::Regressed => commands::PerfFailOn::Regressed,
                    PerfFailOnArg::Inconclusive => commands::PerfFailOn::Inconclusive,
                    PerfFailOnArg::Never => commands::PerfFailOn::Never,
                })
                .collect();
            let fail_on = if listed.is_empty() {
                None
            } else {
                Some(commands::PerfFailOn::of(&listed).map_err(commands::usage_error)?)
            };
            commands::cmd_perf(&commands::PerfArgs {
                target,
                probe,
                quantile: quantile.map(|q| q.as_str().to_string()),
                min_samples,
                min_runs,
                seed,
                margin_pct,
                env,
                baseline,
                candidate,
                range,
                include_partial: include.is_some(),
                store,
                daemon_url,
                fail_on,
                json,
            })
            .await?;
        }
        Commands::Manual { daemon_url, action } => {
            dispatch_manual(daemon_url.as_deref(), action).await?;
        }
        Commands::Change { daemon_url, action } => {
            dispatch_change(daemon_url.as_deref(), action).await?;
        }
        Commands::Incident { daemon_url, action } => {
            dispatch_incident(daemon_url.as_deref(), action).await?;
        }
        Commands::Rollback { daemon_url, action } => {
            let daemon = commands::Daemon::connect(daemon_url.as_deref())?;
            match action {
                RollbackAction::Retry {
                    run_id,
                    close,
                    json,
                } => {
                    commands::cmd_rollback_retry(&daemon, &run_id, close, json).await?;
                }
            }
        }
        Commands::Tui {
            store,
            refresh_secs,
        } => {
            // The TUI draws on stdout: without a terminal there it cannot run.
            if !std::io::stdout().is_terminal() {
                return Err(commands::usage_error(
                    "tumult tui needs a terminal: run it in one, not with its output sent to \
                     a file or a pipe",
                ));
            }
            // The TUI drives crossterm on a blocking terminal loop; keep it off
            // the async reactor so the runtime stays responsive.
            tokio::task::spawn_blocking(move || tumult_tui::run(store, refresh_secs)).await??;
        }
    }

    Ok(())
}

/// Dispatch `tumult incident`: each subcommand is one request to the daemon.
async fn dispatch_incident(daemon_url: Option<&str>, action: IncidentAction) -> anyhow::Result<()> {
    let daemon = commands::Daemon::connect(daemon_url)?;
    match action {
        IncidentAction::Import {
            file,
            format,
            lei,
            submitted_at,
            reference,
            link,
            json,
        } => {
            let import = commands::IncidentImport {
                format: format.name(),
                leis: &lei,
                submitted_at: submitted_at.as_deref(),
                reference: reference.as_deref(),
                links: &link,
            };
            commands::cmd_incident_import(&daemon, &file, &import, json).await
        }
        IncidentAction::List { lei, json } => {
            commands::cmd_incident_list(&daemon, lei.as_deref(), json).await
        }
        IncidentAction::Show {
            lei,
            reference,
            json,
        } => commands::cmd_incident_show(&daemon, &lei, &reference, json).await,
        IncidentAction::Link {
            lei,
            reference,
            link,
            json,
        } => commands::cmd_incident_link(&daemon, &lei, &reference, &link, json).await,
        IncidentAction::Unlink {
            lei,
            reference,
            link,
            json,
        } => commands::cmd_incident_unlink(&daemon, &lei, &reference, &link, json).await,
    }
}

/// `tumult roi export`, and `tumult dora export roi`, which is the same
/// command.
fn roi_export(args: &RoiExportArgs) -> anyhow::Result<()> {
    commands::cmd_roi_export(&args.file, args.lei.as_deref(), args.out.as_deref())
}

/// Dispatch `tumult dora export`: one file each.
async fn dispatch_dora_export(export: DoraExport) -> anyhow::Result<()> {
    match export {
        DoraExport::Catalog { out } => commands::cmd_dora_export_catalog(out.as_deref()),
        DoraExport::Oscal { profile, out } => {
            let profile = profile.map(|arg| match arg {
                OscalProfileArg::Core => ProfileKind::Core,
                OscalProfileArg::Full => ProfileKind::Full,
            });
            commands::cmd_dora_export_oscal(profile, out.as_deref())
        }
        DoraExport::Results {
            lei,
            profile,
            env,
            year,
            daemon_url,
            out,
        } => {
            let query = commands::ResultsQuery {
                lei,
                profile,
                env,
                year,
            };
            commands::cmd_dora_export_results(&query, daemon_url.as_deref(), out.as_deref()).await
        }
        DoraExport::Roi(args) => roi_export(&args),
    }
}

/// Dispatch `tumult manual`: each subcommand is one request to the daemon.
async fn dispatch_manual(daemon_url: Option<&str>, action: ManualAction) -> anyhow::Result<()> {
    let daemon = commands::Daemon::connect(daemon_url)?;
    match action {
        ManualAction::List {
            status,
            exercise_type,
            target,
            from,
            to,
            format,
        } => {
            let filter = commands::list_filter(
                status,
                exercise_type,
                target,
                from.as_deref(),
                to.as_deref(),
            )?;
            commands::cmd_manual_list(&daemon, &filter, format.json()).await
        }
        ManualAction::Show { id, format } => {
            commands::cmd_manual_show(&daemon, &id, format.json()).await
        }
        ManualAction::Create { file, by } => {
            commands::cmd_manual_create(&daemon, &file, by.as_deref()).await
        }
        ManualAction::Submit {
            id,
            attestation,
            by,
        } => commands::cmd_manual_submit(&daemon, &id, attestation.as_deref(), by.as_deref()).await,
        ManualAction::SignOff {
            id,
            approve,
            reject: _,
            note,
            by,
        } => {
            commands::cmd_manual_sign_off(&daemon, &id, approve, note.as_deref(), by.as_deref())
                .await
        }
        ManualAction::Attach {
            id,
            file,
            link,
            label,
            by,
        } => match (file, link) {
            (_, Some(link)) => {
                commands::cmd_manual_attach_link(
                    &daemon,
                    &id,
                    &link,
                    label.as_deref(),
                    by.as_deref(),
                )
                .await
            }
            (Some(file), None) => {
                commands::cmd_manual_attach_file(&daemon, &id, &file, by.as_deref()).await
            }
            (None, None) => anyhow::bail!("attach needs a file or --link"),
        },
        ManualAction::Verify { id, format } => {
            commands::cmd_manual_verify(&daemon, &id, format.json()).await
        }
        ManualAction::Plans { action } => dispatch_manual_plans(&daemon, action).await,
    }
}

/// Dispatch `tumult change`: each subcommand is one request to the daemon.
async fn dispatch_change(daemon_url: Option<&str>, action: ChangeAction) -> anyhow::Result<()> {
    let daemon = commands::Daemon::connect(daemon_url)?;
    match action {
        ChangeAction::Record {
            service,
            service_version,
            previous_version,
            env,
            at,
            source,
            reference,
            substantive,
            by,
            json,
        } => {
            let change = commands::NewChange {
                service,
                service_version,
                previous_version,
                env,
                at,
                source,
                reference,
                substantive,
                by,
            };
            commands::cmd_change_record(&daemon, &change, json).await
        }
        ChangeAction::List {
            service,
            env,
            from,
            to,
            limit,
            json,
        } => {
            let query = commands::ChangeQuery {
                service,
                env,
                from,
                to,
                limit,
            };
            commands::cmd_change_list(&daemon, &query, json).await
        }
    }
}

/// Dispatch `tumult manual plans`.
async fn dispatch_manual_plans(
    daemon: &commands::Daemon,
    action: ManualPlansAction,
) -> anyhow::Result<()> {
    match action {
        ManualPlansAction::List {
            status,
            target,
            format,
        } => {
            commands::cmd_manual_plans_list(
                daemon,
                status.as_deref(),
                target.as_deref(),
                format.json(),
            )
            .await
        }
        ManualPlansAction::Show { id, format } => {
            commands::cmd_manual_plans_show(daemon, &id, format.json()).await
        }
        ManualPlansAction::Create { file, by } => {
            commands::cmd_manual_plans_create(daemon, &file, by.as_deref()).await
        }
        ManualPlansAction::Cancel { id, reason, by } => {
            commands::cmd_manual_plans_cancel(daemon, &id, reason.as_deref(), by.as_deref()).await
        }
    }
}

#[cfg(test)]
mod dispatch_tests;

#[cfg(test)]
mod host_path_tests {
    use clap::Parser as _;

    fn command_of(args: &[&str]) -> crate::cli::Commands {
        crate::cli::Cli::try_parse_from(args).unwrap().command
    }

    #[test]
    fn the_mcp_server_of_the_cli_names_no_folder_of_the_host() {
        assert!(!super::shows_host_paths(&command_of(&[
            "tumult", "mcp", "serve"
        ])));
    }

    #[test]
    fn the_other_commands_of_the_cli_name_the_folder_of_an_admin_plugin() {
        assert!(super::shows_host_paths(&command_of(&[
            "tumult", "discover"
        ])));
    }
}
