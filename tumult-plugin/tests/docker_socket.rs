//! The bundled functions that give the socket of Docker to a container as a
//! file declare it (`docker_socket: true`), and no other one does. A plan
//! with one of them is refused where Docker is reached over TCP.

use std::path::Path;

use tumult_plugin::manifest::ScriptPluginManifest;
use tumult_plugin::programs::starts_on;

/// Whether the text of a script gives a container the socket: `docker run`
/// with a volume of it.
fn mounts_the_socket(text: &str) -> bool {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .any(|line| line.contains("docker.sock"))
}

#[test]
fn a_bundled_function_declares_the_socket_when_its_script_mounts_it() {
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");
    let mut declared = Vec::new();
    for manifest in tumult_plugin::discovery::bundled().into_manifests() {
        let ScriptPluginManifest {
            name,
            actions,
            probes,
            ..
        } = manifest;
        let actions = actions
            .into_iter()
            .map(|a| (a.name, a.script, a.docker_socket));
        let probes = probes
            .into_iter()
            .map(|p| (p.name, p.script, p.docker_socket));
        for (function, script, socket) in actions.chain(probes) {
            let text = std::fs::read_to_string(plugins.join(&name).join(script)).unwrap();
            assert_eq!(socket, mounts_the_socket(&text), "{name}/{function}");
            if socket {
                declared.push(format!("{name}/{function}"));
            }
        }
    }
    assert_eq!(declared.len(), 10, "{declared:?}");
    assert!(declared.iter().all(|f| f.starts_with("tumult-pumba/")));
}

#[test]
fn a_manifest_that_does_not_name_the_socket_reads_as_before() {
    let text = "name: own\nversion: 0.1.0\ndescription: d\nactions[2]:\n  - name: a\n    \
                script: a.sh\n    description: d\n  - name: b\n    script: b.sh\n    \
                description: d\n    docker_socket: true\nprobes[1]:\n  - name: p\n    \
                script: p.sh\n    description: d\n    docker_socket: true\n";
    let manifest: ScriptPluginManifest = toon_format::decode_default(text).unwrap();

    assert!(!manifest.function("a").unwrap().docker_socket);
    assert!(manifest.function("b").unwrap().docker_socket);
    assert!(manifest.function("p").unwrap().docker_socket);
    let written = toon_format::encode_default(&manifest).unwrap();
    assert_eq!(written.matches("docker_socket").count(), 2, "{written}");
}

#[cfg(unix)]
#[test]
fn a_script_starts_docker_when_no_other_program_of_its_entry_is_there() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().as_os_str();
    let list = |entries: &[&str]| -> Vec<String> {
        entries.iter().map(|entry| (*entry).to_string()).collect()
    };

    assert!(starts_on("docker", &list(&["awk", "pumba|docker"]), path));
    assert!(starts_on("docker", &list(&["docker"]), path));
    assert!(!starts_on("docker", &list(&["awk"]), path));
    tumult_test_utils::write_executable(folder.path().join("docker"), "#!/bin/sh\n");
    assert!(starts_on("docker", &list(&["pumba|docker"]), path));
    tumult_test_utils::write_executable(folder.path().join("pumba"), "#!/bin/sh\n");
    assert!(!starts_on("docker", &list(&["pumba|docker"]), path));
    assert!(starts_on(
        "docker",
        &list(&["pumba|docker", "docker"]),
        path
    ));
}
