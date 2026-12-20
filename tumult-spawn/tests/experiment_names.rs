//! What an experiment may set in the environment of a step, what the
//! operator may pass to it, and what a run never reads.

use tumult_spawn::environment::{a_run_never_reads, a_step_may_set, may_pass};

/// Names that change how a shell, a runtime, a tool, the C library, TLS or
/// a proxy behaves, or that Tumult and its telemetry read.
const KEPT_FROM_AN_EXPERIMENT: [&str; 44] = [
    "SHELLOPTS",
    "BASHOPTS",
    "PS4",
    "PROMPT_COMMAND",
    "CDPATH",
    "GLOBIGNORE",
    "HOME",
    "TMPDIR",
    "SHELL",
    "PERL5LIB",
    "PERL5OPT",
    "RUBYOPT",
    "RUBYLIB",
    "NODE_OPTIONS",
    "NODE_PATH",
    "PYTHONSTARTUP",
    "PYTHONHOME",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "GIT_SSH_COMMAND",
    "GIT_DIR",
    "SSH_AUTH_SOCK",
    "SSH_ASKPASS",
    "KUBECONFIG",
    "DOCKER_HOST",
    "DOCKER_CONFIG",
    "PGPASSFILE",
    "PGSERVICEFILE",
    "HOSTALIASES",
    "RES_OPTIONS",
    "LOCPATH",
    "NLSPATH",
    "GCONV_PATH",
    "TZDIR",
    "MALLOC_CHECK_",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "no_proxy",
    "K6_OUT",
    "OTEL_EXPORTER_OTLP_ENDPOINT",
];

#[test]
fn an_experiment_may_not_set_a_name_that_changes_how_a_program_behaves() {
    let set: Vec<&str> = KEPT_FROM_AN_EXPERIMENT
        .into_iter()
        .filter(|name| a_step_may_set(name))
        .collect();

    assert_eq!(set, Vec::<&str>::new());
    for name in [
        "RETRIES",
        "TARGET_URL",
        "PGHOST",
        "_X",
        "a1",
        "GITHUB",
        "TUMULT_KAFKA_BOOTSTRAP",
        "TUMULT_ENVIRONMENT",
    ] {
        assert!(a_step_may_set(name), "{name}");
    }
    for name in [
        "TUMULT_DAEMON_TOKEN",
        "TUMULT_LAKE_PATH",
        "LD_PRELOAD",
        "PATH",
    ] {
        assert!(!a_step_may_set(name), "{name}");
    }
}

#[test]
fn a_step_env_name_is_a_plain_variable_name() {
    for name in ["", "1A", "A B", "A=B", "A-B", "A.B", "\u{c5}", "A\n"] {
        assert!(!a_step_may_set(name), "{name:?}");
        assert!(!may_pass(name), "{name:?}");
    }
}

#[test]
fn the_operator_may_pass_the_names_kept_from_an_experiment_but_not_one_kept_from_every_run() {
    let refused: Vec<&str> = KEPT_FROM_AN_EXPERIMENT
        .into_iter()
        .filter(|name| !["HOME", "TMPDIR"].contains(name))
        .filter(|name| !may_pass(name))
        .collect();

    assert_eq!(refused, Vec::<&str>::new());
    for name in [
        "LD_PRELOAD",
        "DYLD_INSERT_LIBRARIES",
        "TUMULT_DAEMON_TOKEN",
        "PATH",
        "HOME",
        "TUMULT_TARGET_CMD",
        "TUMULT_ANYTHING",
        "KRONIKA_ORG_FILE",
        "OTEL_EXPORTER_OTLP_LOGS_HEADERS",
    ] {
        assert!(!may_pass(name), "{name}");
    }
    assert!(may_pass("TUMULT_ENVIRONMENT"));
}

#[test]
fn a_run_never_reads_a_variable_of_tumult_or_of_its_telemetry_export() {
    for name in [
        "OTEL_EXPORTER_OTLP_HEADERS",
        "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
        "OTEL_EXPORTER_OTLP_METRICS_HEADERS",
        "OTEL_EXPORTER_OTLP_LOGS_HEADERS",
        "OTEL_EXPORTER_OTLP_CLIENT_KEY",
        "OTEL_EXPORTER_OTLP_TRACES_CLIENT_KEY",
        "OTEL_EXPORTER_OTLP_METRICS_CLIENT_KEY",
        "OTEL_EXPORTER_OTLP_LOGS_CLIENT_KEY",
        "TUMULTD_EXECUTION_BINDINGS",
        "KRONIKA_ORG_FILE",
        "TUMULT_MCP_WORKSPACE",
        "TUMULT_CRITICALITY_FILE",
        "TUMULT_DAEMON_TOKEN",
    ] {
        assert!(a_run_never_reads(name), "{name}");
    }
    for family in ["TUMULT_", "TUMULTD_", "KRONIKA_"] {
        let name = format!("{family}NEW_SETTING");
        assert!(a_run_never_reads(&name), "{name}");
    }
    for name in [
        "TUMULT_ENVIRONMENT",
        "CHAOS_DB_HOST",
        "AWS_SECRET_ACCESS_KEY",
        "KUBECONFIG",
        "SSH_AUTH_SOCK",
        "DOCKER_HOST",
        "OTEL_EXPORTER_OTLP_ENDPOINT",
    ] {
        assert!(!a_run_never_reads(name), "{name}");
    }
}
