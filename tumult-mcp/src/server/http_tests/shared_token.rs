//! A shared token names nobody. Over HTTP a server that is given one does not
//! start, and says what to do. Over stdio it has the role it had.

use super::{refused_start, EnvGuard, ServeOptions, Transport};

const TOKEN: &str = "a-shared-token-of-the-tests-0123456789";

/// What every refusal says: what to set, how a user gets a token, and that
/// stdio is as it was. It never tells the token.
fn assert_says_what_to_do(error: &str, setting: &str) {
    for words in [
        setting,
        "TUMULT_DAEMON_URL",
        "POST /api/tokens",
        "\"kind\": \"mcp\"",
        "Over stdio",
    ] {
        assert!(error.contains(words), "{words}: {error}");
    }
    assert!(!error.contains(TOKEN), "{error}");
}

fn auth_file(folder: &std::path::Path) -> std::path::PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let path = folder.join("mcp-auth.toml");
    let text = format!("[[tokens]]\ntoken = \"{TOKEN}\"\nrole = \"viewer\"\n");
    std::fs::write(&path, text).unwrap();
    path
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_token_stops_the_start_over_http_and_says_what_to_do() {
    let error = refused_start("TUMULT_MCP_TOKEN", TOKEN).await;
    assert_says_what_to_do(&error, "TUMULT_MCP_TOKEN");

    let files = tempfile::tempdir().unwrap();
    let file = auth_file(files.path());
    let error = refused_start("TUMULT_MCP_AUTH_CONFIG", file.to_str().unwrap()).await;
    assert_says_what_to_do(&error, "TUMULT_MCP_AUTH_CONFIG");
    // A file that nobody can read is no other case.
    let error = refused_start("TUMULT_MCP_AUTH_CONFIG", "/no/such/file.toml").await;
    assert_says_what_to_do(&error, "TUMULT_MCP_AUTH_CONFIG");
}

/// The options of a server that takes the port the system gives it.
fn options(transport: Transport, workspace: &std::path::Path) -> ServeOptions {
    ServeOptions {
        transport,
        port: 0,
        health_port: Some(0),
        workspace: Some(workspace.to_path_buf()),
        ..ServeOptions::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_auth_file_in_the_home_stops_the_start_over_http_beside_a_daemon_too() {
    let home = tempfile::tempdir().unwrap();
    let mut env = EnvGuard::lock();
    env.set("HOME", home.path());
    env.remove("TUMULT_MCP_TOKEN");
    env.remove("TUMULT_MCP_AUTH_CONFIG");
    env.set("TUMULT_DAEMON_URL", "http://127.0.0.1:1");
    auth_file(&home.path().join(".tumult"));

    let started = super::serve(options(Transport::Http, home.path()));
    let started = tokio::time::timeout(super::Duration::from_secs(5), started).await;

    let error = started.expect("the server stops").expect_err("refused");
    assert_says_what_to_do(&error.to_string(), "~/.tumult/mcp-auth.toml");
}

/// A setting with no value is not set: a compose file writes it like that.
#[test]
fn an_empty_setting_is_no_shared_token() {
    let home = tempfile::tempdir().unwrap();
    let mut env = EnvGuard::lock();
    env.set("HOME", home.path());
    env.set("TUMULT_MCP_TOKEN", "");
    env.set("TUMULT_MCP_AUTH_CONFIG", "");
    let set = crate::handler::McpAuth::shared_tokens_set;
    assert_eq!(set(), Vec::<&str>::new());
    env.set("TUMULT_MCP_TOKEN", TOKEN);
    assert_eq!(set(), ["TUMULT_MCP_TOKEN (or --token)"]);
    auth_file(&home.path().join(".tumult"));
    env.set("TUMULT_MCP_AUTH_CONFIG", "any");
    assert_eq!(set().len(), 3);
}
