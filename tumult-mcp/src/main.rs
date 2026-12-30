//! Tumult MCP Server binary: stdio and Streamable HTTP transports.
//!
//! Thin argument-parsing wrapper around [`tumult_mcp::server::serve`], which
//! owns the actual server wiring so `tumult-cli`'s `tumult mcp serve` and this
//! binary behave identically.

use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use tumult_mcp::server::{serve, ServeOptions, Transport};
use tumult_otel::logging::{self, LogOptions};

/// Drop guard that shuts the OpenTelemetry providers down on every exit path
/// from `main` — including `?` early returns — flushing pending spans and
/// metrics. Mirrors the guard in tumult-cli's `main`; `TumultTelemetry::
/// shutdown` takes `&self`, so `Drop` can call it directly.
struct TelemetryShutdown(tumult_otel::telemetry::TumultTelemetry);

impl Drop for TelemetryShutdown {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// Transport for the MCP server.
#[derive(ValueEnum, Clone, Copy, Debug)]
enum TransportArg {
    /// Newline-delimited JSON-RPC over stdin/stdout (default)
    Stdio,
    /// MCP Streamable HTTP transport
    Http,
}

/// Tumult MCP Server: stdio and Streamable HTTP transports.
#[derive(Parser, Debug)]
#[command(name = "tumult-mcp", version)]
struct Cli {
    /// Transport mode
    #[arg(long, default_value_t = TransportArg::Stdio, value_enum)]
    transport: TransportArg,
    /// Bind address for the HTTP transport and health endpoint
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    /// Port for the HTTP transport
    #[arg(long, default_value_t = 3100)]
    port: u16,
    /// Port for the /health endpoint (default: port + 1)
    #[arg(long)]
    health_port: Option<u16>,
    /// Over stdio only: require this bearer token (sets
    /// `TUMULT_MCP_TOKEN`). It has the role operator: every tool and
    /// resource request needs it, and `initialize` does not. Over HTTP the
    /// server does not start with it: set `TUMULT_DAEMON_URL`
    #[arg(long)]
    token: Option<String>,
    /// Over stdio only: path to a TOML auth config file granting per-token
    /// roles (viewer, operator, approver or admin). Overrides --token; sets
    /// `TUMULT_MCP_AUTH_CONFIG`. A file that cannot be read stops the start
    #[arg(long)]
    auth_config: Option<std::path::PathBuf>,
    /// Folder the tools read and write files in, links included (default:
    /// `TUMULT_MCP_WORKSPACE`, else the folder the server starts in). A path
    /// that is not a folder stops the start
    #[arg(long)]
    workspace: Option<std::path::PathBuf>,
    /// The tool policy file of the operator, read when
    /// /etc/tumult/tools.toon is not there; with both there the server does
    /// not start (default: `TUMULT_TOOL_POLICY`). A run uses only the tools
    /// Tumult provides and the entries of the file
    #[arg(long)]
    tool_policy: Option<std::path::PathBuf>,
}

impl From<Cli> for ServeOptions {
    fn from(cli: Cli) -> Self {
        // The auth flags are consumed by `McpAuth::load()` via the
        // environment when the handler is built — the same mechanism
        // `tumult mcp serve` uses. The config file takes priority when
        // both are given.
        if let Some(path) = &cli.auth_config {
            std::env::set_var("TUMULT_MCP_AUTH_CONFIG", path);
        }
        if let Some(token) = &cli.token {
            std::env::set_var("TUMULT_MCP_TOKEN", token);
        }
        Self {
            transport: match cli.transport {
                TransportArg::Stdio => Transport::Stdio,
                TransportArg::Http => Transport::Http,
            },
            host: cli.host,
            port: cli.port,
            health_port: cli.health_port,
            workspace: cli.workspace,
            tool_policy: cli.tool_policy,
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tumult_otel::tls::install_crypto_provider();
    let cli = Cli::parse();

    // Logs go to stderr, always: stdout carries the JSON-RPC framing of the
    // stdio transport. Same quiet-by-default policy as tumult-cli (`warn`
    // until an OTLP endpoint is configured, `RUST_LOG` overrides).
    let otel_config = tumult_otel::config::TelemetryConfig::from_env();
    if let Err(error) = logging::init(LogOptions::for_tool(&otel_config)) {
        logging::report_init_failure(&otel_config.service_name, &error);
        return ExitCode::FAILURE;
    }
    let args = ServeOptions::from(cli);

    // Initialize the OTel providers (traces, metrics, and the log bridge)
    // before serving, so `tumult-mcp` and `tumult mcp serve` behave
    // identically. Without an OTLP endpoint the providers degrade to noop.
    // The guard shuts the providers down (flushing) on every exit path.
    let _telemetry_guard =
        TelemetryShutdown(tumult_otel::telemetry::TumultTelemetry::new(otel_config));

    match serve(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            logging::log_fatal(&error);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_help_of_the_auth_file_names_the_four_roles() {
        use clap::CommandFactory;

        let help = Cli::command().render_long_help().to_string();
        for role in ["viewer", "operator", "approver", "admin"] {
            assert!(help.contains(role), "{role} is not in the help: {help}");
        }
    }

    #[test]
    fn cli_defaults_to_loopback_stdio() {
        let cli = Cli::try_parse_from(["tumult-mcp"]).unwrap();
        assert!(matches!(cli.transport, TransportArg::Stdio));
        assert_eq!(cli.host, "127.0.0.1");
        assert_eq!(cli.port, 3100);
        assert_eq!(cli.health_port, None);
        assert_eq!(cli.token, None);
        assert_eq!(cli.auth_config, None);

        let options = ServeOptions::from(cli);
        assert_eq!(options.transport, Transport::Stdio);
        assert_eq!(options.host, "127.0.0.1");
        assert_eq!(options.port, 3100);
        assert_eq!(options.health_port, None);
    }

    #[test]
    fn cli_maps_http_transport() {
        let cli = Cli::try_parse_from([
            "tumult-mcp",
            "--transport",
            "http",
            "--host",
            "0.0.0.0",
            "--port",
            "8080",
            "--health-port",
            "9090",
        ])
        .unwrap_or_else(|e| panic!("--transport http must parse: {e}"));
        assert!(matches!(cli.transport, TransportArg::Http));

        let options = ServeOptions::from(cli);
        assert_eq!(options.transport, Transport::Http);
        assert_eq!(options.host, "0.0.0.0");
        assert_eq!(options.port, 8080);
        assert_eq!(options.health_port, Some(9090));
    }

    #[test]
    fn cli_rejects_an_unknown_transport() {
        let err = Cli::try_parse_from(["tumult-mcp", "--transport", "grpc"])
            .expect_err("an unknown transport must be rejected");
        assert!(err.to_string().contains("grpc"), "got: {err}");
    }

    #[test]
    fn cli_rejects_the_name_of_the_removed_sse_transport() {
        let err = Cli::try_parse_from(["tumult-mcp", "--transport", "sse"])
            .expect_err("the SSE transport is gone, so its name must be rejected");
        assert!(err.to_string().contains("sse"), "got: {err}");
    }

    #[test]
    fn auth_flags_are_exported_through_the_environment() {
        // The auth flags reach `McpAuth::load()` via the environment, exactly
        // like `tumult mcp serve`. The config file takes priority.
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("auth.toml");
        // The conversion writes both variables; the guard puts them back.
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.remove("TUMULT_MCP_TOKEN")
            .remove("TUMULT_MCP_AUTH_CONFIG");
        let cli = Cli::try_parse_from([
            "tumult-mcp",
            "--token",
            "cli-test-token",
            "--auth-config",
            config.to_str().unwrap(),
        ])
        .unwrap();
        let options = ServeOptions::from(cli);
        assert_eq!(options.transport, Transport::Stdio);
        assert_eq!(
            std::env::var("TUMULT_MCP_TOKEN").as_deref(),
            Ok("cli-test-token"),
            "--token must be exported for McpAuth::load"
        );
        assert_eq!(
            std::env::var("TUMULT_MCP_AUTH_CONFIG").as_deref(),
            Ok(config.to_str().unwrap()),
            "--auth-config must be exported for McpAuth::load"
        );
    }
}
