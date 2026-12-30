//! `mcp` subcommand: transport enum and action arguments.

/// Transport for `tumult mcp serve`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum McpTransport {
    /// JSON-RPC over stdin/stdout (default)
    Stdio,
    /// MCP Streamable HTTP
    Http,
}

#[derive(clap::Subcommand, Debug)]
pub(crate) enum McpAction {
    /// Start the MCP server (stdio for local agents, HTTP for networked use)
    Serve {
        /// Transport mode
        #[arg(long, default_value_t = McpTransport::Stdio, value_enum)]
        transport: McpTransport,
        /// Bind address for the HTTP transport and health endpoint. Loopback by
        /// default; a bind that other machines reach (e.g. 0.0.0.0) needs
        /// `TUMULT_DAEMON_URL`.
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
        /// `TUMULT_MCP_AUTH_CONFIG`. A file that cannot be read stops the start.
        #[arg(long)]
        auth_config: Option<std::path::PathBuf>,
        /// Folder the tools read and write files in, links included (default:
        /// `TUMULT_MCP_WORKSPACE`, else the folder the server starts in). A path
        /// that is not a folder stops the start
        #[arg(long)]
        workspace: Option<std::path::PathBuf>,
        /// The tool policy file of the operator, read when
        /// /etc/tumult/tools.toon is not there; with both there the server
        /// does not start (default: `TUMULT_TOOL_POLICY`). A run uses only
        /// the tools Tumult provides and the entries of the file
        #[arg(long)]
        tool_policy: Option<std::path::PathBuf>,
    },
}
