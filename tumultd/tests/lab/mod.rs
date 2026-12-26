//! A daemon whose operator allows one plugin, with the scripts a test
//! writes, and what a test sees of the processes its steps leave.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;
use tumult_core::tool_policy::PolicyFile;

use crate::daemon::{add_user, write_policy, Daemon};

/// A folder with a lake, its users and the plugin `probe`.
pub struct Lab {
    dir: tempfile::TempDir,
    pub operator: String,
    pub admin: String,
    pub viewer: String,
}

impl Lab {
    /// The plugin `probe` with a function for each of `functions`, a name
    /// and its script. `@OUT@` in a script is a folder outside the run.
    pub fn new(functions: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let at = dir.path();
        let plugin = at.join("plugins/probe");
        std::fs::create_dir_all(plugin.join("actions")).expect("a plugin");
        std::fs::create_dir_all(at.join("out")).expect("a folder");
        let mut manifest = format!(
            "name: probe\nversion: 0.1.0\ndescription: probe\nauthor: test\n\nactions[{}]:\n",
            functions.len()
        );
        for (name, script) in functions {
            let script = script.replace("@OUT@", &at.join("out").display().to_string());
            std::fs::write(plugin.join(format!("actions/{name}.sh")), script).expect("a script");
            let entry = format!(
                "  - name: {name}\n    script: actions/{name}.sh\n    description: \"{name}\"\n    \
                 programs[9]: cat,mkdir,mkfifo,python3,rm,setsid,sh,sleep,touch\n"
            );
            manifest.push_str(&entry);
        }
        manifest += "\nprobes[0]:\n";
        std::fs::write(plugin.join("plugin.toon"), manifest).expect("the manifest");
        let home = at.join("policy");
        tumult_test_utils::allow_plugin_folders(&home, &[&plugin]);
        let listed = std::fs::read(home.join(".tumult/tools.toon")).expect("the policy");
        write_policy(at, &PolicyFile::from_bytes(&listed).expect("the policy"));
        let operator = add_user(at, "olga", "operator");
        let admin = add_user(at, "root", "admin");
        let viewer = add_user(at, "vera", "viewer");
        Self {
            dir,
            operator,
            admin,
            viewer,
        }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// The file `name` that a script writes outside the run.
    pub fn out(&self, name: &str) -> PathBuf {
        self.path().join("out").join(name)
    }

    /// The line a script writes to the file `name`, once it is there.
    pub async fn line_of(&self, name: &str) -> String {
        let begun = Instant::now();
        loop {
            let text = std::fs::read_to_string(self.out(name)).unwrap_or_default();
            if text.ends_with('\n') {
                return text.trim().to_string();
            }
            assert!(
                begun.elapsed() < Duration::from_secs(60),
                "no {name}: {}",
                std::fs::read_to_string(self.path().join("tumultd.log")).unwrap_or_default()
            );
            // sleep: poll interval of a bounded wait for the script.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The process whose pid a script writes to the file `name`.
    pub async fn process(&self, name: &str) -> Left {
        Left(self.line_of(name).await.parse().expect("a pid"))
    }

    /// Start a run whose method is `inject` and whose rollback is `undo`.
    pub async fn launch(&self, daemon: &Daemon) -> String {
        self.launch_with(daemon, "").await
    }

    /// [`Self::launch`], with `more` in the provider of the method.
    pub async fn launch_with(&self, daemon: &Daemon, more: &str) -> String {
        let step = |name: &str, function: &str, more: &str| {
            format!(
                "  - name: {name}\n    activity_type: action\n    provider:\n      type: script\n      \
                 plugin: probe\n      function: {function}\n{more}"
            )
        };
        let toon = format!(
            "title: probe\nmethod[1]:\n{}rollbacks[1]:\n{}",
            step("the-method", "inject", more),
            step("the-rollback", "undo", "")
        );
        daemon.launch(&self.operator, &self.admin, &toon).await
    }
}

/// A process a step left. It gets SIGKILL when the test ends.
pub struct Left(pub i32);

impl Left {
    /// Whether it runs and is no zombie.
    pub fn lives(&self) -> bool {
        std::fs::read_to_string(format!("/proc/{}/stat", self.0))
            .ok()
            .and_then(|stat| {
                let rest = stat.rsplit_once(')')?.1.trim_start().to_string();
                Some(!rest.starts_with('Z'))
            })
            .unwrap_or(false)
    }

    pub fn end(&self) {
        if self.0 > 1 && self.lives() {
            // SAFETY: a process this test started, by its pid.
            unsafe { libc::kill(self.0, libc::SIGKILL) };
        }
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        self.end();
    }
}

/// The events of the audit of the run.
pub fn audit(detail: &Value) -> Vec<&str> {
    detail["audit"]
        .as_array()
        .expect("the audit")
        .iter()
        .filter_map(|row| row["event"].as_str())
        .collect()
}
