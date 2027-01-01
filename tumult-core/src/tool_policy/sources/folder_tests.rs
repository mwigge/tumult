//! One rule lists a secret folder and reads a file in it, for the layouts
//! of real deployments; and the folders that may never be listed.

use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::super::roots::{refused_root, Roots};
use super::{read_in, secret_folder_refusal_as};

fn mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// The user of this test, who stands for root or the user of the service.
fn me(dir: &Path) -> u32 {
    std::fs::metadata(dir).unwrap().uid()
}

/// Roots with nothing of Tumult in them.
fn no_roots() -> Roots {
    Roots {
        never: Vec::new(),
        homes: Vec::new(),
        own: Vec::new(),
    }
}

/// The layout of a Kubernetes secret volume in `dir`: a sticky folder
/// others may write, a folder per update, a `..data` link to the current
/// one and a link per key. Returns the mounted folder.
fn kubernetes_volume(dir: &Path) -> PathBuf {
    let volume = dir.join("volume");
    std::fs::create_dir(&volume).unwrap();
    let stamp = volume.join("..2026_12_20_10_00_00.123");
    std::fs::create_dir(&stamp).unwrap();
    std::fs::write(stamp.join("token"), "kubernetes-token").unwrap();
    mode(&stamp.join("token"), 0o644);
    mode(&stamp, 0o755);
    symlink("..2026_12_20_10_00_00.123", volume.join("..data")).unwrap();
    symlink("..data/token", volume.join("token")).unwrap();
    mode(&volume, 0o1777);
    volume
}

#[test]
fn a_kubernetes_secret_volume_is_listed_and_read() {
    let dir = tempfile::tempdir().unwrap();
    let volume = kubernetes_volume(dir.path());
    let me = me(dir.path());

    assert_eq!(secret_folder_refusal_as(&volume, me, &no_roots()), None);
    let read = read_in(&volume.join("token"), &[volume.as_path()], me, &no_roots());
    assert_eq!(read.as_deref(), Ok("kubernetes-token"));
}

/// Read the secret `token` of `folder` while `rotate` puts a new one there
/// 500 times, each with its number. The refusals that came back.
fn refused_while(folder: &Path, rotate: impl Fn(u32) + Sync) -> Vec<String> {
    let me = me(folder);
    std::thread::scope(|scope| {
        let admin = scope.spawn(|| {
            for n in 0..500 {
                rotate(n);
                // sleep: the time between two rotations, cut short
                std::thread::sleep(std::time::Duration::from_micros(300));
            }
        });
        let mut refused = Vec::new();
        while !admin.is_finished() {
            let read = read_in(&folder.join("token"), &[folder], me, &no_roots());
            refused.extend(read.err());
        }
        refused
    })
}

/// The kubelet makes a folder for each update, points `..data` to it and
/// removes the old one. A run that starts at that moment reads one of them.
#[test]
fn a_kubernetes_secret_that_is_rotated_while_it_is_read_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let volume = kubernetes_volume(dir.path());

    let refused = refused_while(&volume, |n| {
        let stamp = volume.join(format!("..stamp-{n}"));
        std::fs::create_dir(&stamp).unwrap();
        std::fs::write(stamp.join("token"), format!("token {n}")).unwrap();
        mode(&stamp.join("token"), 0o644);
        mode(&stamp, 0o755);
        let old = std::fs::read_link(volume.join("..data")).unwrap();
        symlink(format!("..stamp-{n}"), volume.join("..data_tmp")).unwrap();
        std::fs::rename(volume.join("..data_tmp"), volume.join("..data")).unwrap();
        std::fs::remove_dir_all(volume.join(old)).unwrap();
    });

    assert!(refused.is_empty(), "{}: {}", refused.len(), refused[0]);
}

#[test]
fn a_secret_file_that_is_replaced_while_it_is_read_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    mode(&folder, 0o700);
    let put = |n: u32| {
        let next = folder.join("next");
        std::fs::write(&next, format!("token {n}")).unwrap();
        mode(&next, 0o600);
        std::fs::rename(&next, folder.join("token")).unwrap();
    };
    put(0);

    let refused = refused_while(&folder, put);

    assert!(refused.is_empty(), "{}: {}", refused.len(), refused[0]);
}

/// A file that is not there, or never stands still, is refused in the end;
/// a rule that refuses it does so at once.
#[test]
fn a_secret_is_read_ten_times_at_most_and_a_refused_one_once() {
    use super::{read_until_it_stands, Unread};
    let read = |answer: fn(u32) -> Result<String, Unread>| {
        let mut reads = 0;
        let said = read_until_it_stands(|| {
            reads += 1;
            answer(reads)
        });
        (reads, said)
    };
    assert_eq!(
        read(|n| Err(Unread::Moved(format!("moved {n}")))),
        (10, Err("moved 10".into()))
    );
    assert_eq!(
        read(|n| if n == 10 {
            Ok("x".into())
        } else {
            Err(Unread::Moved("moved".into()))
        }),
        (10, Ok("x".into()))
    );
    assert_eq!(
        read(|_| Err(Unread::Refused("no".into()))),
        (1, Err("no".into()))
    );
    // A name that is gone may be back in a moment; no other fault is.
    let from = |kind: std::io::ErrorKind| Unread::from(std::io::Error::from(kind));
    assert!(matches!(
        from(std::io::ErrorKind::NotFound),
        Unread::Moved(_)
    ));
    assert!(matches!(
        from(std::io::ErrorKind::PermissionDenied),
        Unread::Refused(_)
    ));
}

/// Between the look at a name and the read of its target the link can be
/// replaced.
#[test]
fn a_link_that_is_none_by_now_was_replaced_and_is_read_again() {
    use super::Unread;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("..data");
    std::fs::write(&file, "x").unwrap();
    let no_link = std::fs::read_link(&file).unwrap_err();
    assert!(matches!(Unread::from(no_link), Unread::Moved(_)));
}

#[test]
fn a_name_in_a_sticky_folder_is_resolved_only_through_entries_of_root_or_the_service() {
    let dir = tempfile::tempdir().unwrap();
    let volume = kubernetes_volume(dir.path());
    let me = me(dir.path());
    // A folder below the sticky one that others may write: a name in it
    // could be replaced.
    let open = volume.join("open");
    std::fs::create_dir(&open).unwrap();
    std::fs::write(open.join("token"), "x").unwrap();
    mode(&open, 0o777);

    let refused = read_in(&open.join("token"), &[volume.as_path()], me, &no_roots()).unwrap_err();
    assert!(refused.contains("may be written by others"), "{refused}");
    // Seen by another user, the links and folders of the volume belong to
    // someone else: none of them is followed.
    let other = read_in(
        &volume.join("token"),
        &[volume.as_path()],
        me + 1,
        &no_roots(),
    );
    assert!(other
        .unwrap_err()
        .contains("owned by another user than root or the user of the service"));
}

#[test]
fn a_file_right_in_a_sticky_folder_others_may_write_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let volume = kubernetes_volume(dir.path());
    mode(&volume, 0o755);
    std::fs::write(volume.join("plain"), "x").unwrap();
    mode(&volume.join("plain"), 0o600);
    mode(&volume, 0o1777);

    let refused = read_in(
        &volume.join("plain"),
        &[volume.as_path()],
        me(dir.path()),
        &no_roots(),
    );

    assert!(
        refused
            .unwrap_err()
            .contains("that holds it may be written by others"),
        "a name there could be added by another user"
    );
}

#[test]
fn a_link_in_a_secret_folder_leads_nowhere_outside_it() {
    let dir = tempfile::tempdir().unwrap();
    let volume = kubernetes_volume(dir.path());
    std::fs::write(dir.path().join("outside"), "x").unwrap();
    mode(&volume, 0o755);
    symlink("../outside", volume.join("up")).unwrap();
    symlink(dir.path().join("outside"), volume.join("away")).unwrap();
    let me = me(dir.path());

    for name in ["up", "away"] {
        let refused = read_in(&volume.join(name), &[volume.as_path()], me, &no_roots());
        assert!(
            refused
                .unwrap_err()
                .contains("leads out of the secret folder"),
            "{name}"
        );
    }
}

#[test]
fn a_docker_swarm_secret_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = dir.path().join("secrets");
    std::fs::create_dir(&secrets).unwrap();
    std::fs::write(secrets.join("db_password"), "swarm-secret").unwrap();
    mode(&secrets.join("db_password"), 0o444);
    let me = me(dir.path());

    assert_eq!(secret_folder_refusal_as(&secrets, me, &no_roots()), None);
    let read = read_in(
        &secrets.join("db_password"),
        &[secrets.as_path()],
        me,
        &no_roots(),
    );
    assert_eq!(read.as_deref(), Ok("swarm-secret"));
}

#[test]
fn a_bind_mount_of_another_user_is_refused_by_the_owner_rule() {
    let dir = tempfile::tempdir().unwrap();
    let mount = dir.path().join("mount");
    std::fs::create_dir(&mount).unwrap();
    std::fs::write(mount.join("token"), "x").unwrap();
    let another = me(dir.path()) + 1;

    let listed = secret_folder_refusal_as(&mount, another, &no_roots()).unwrap();
    let read = read_in(
        &mount.join("token"),
        &[mount.as_path()],
        another,
        &no_roots(),
    );

    assert!(
        listed.contains("owned by another user than root or the user of the service"),
        "{listed}"
    );
    assert!(read
        .unwrap_err()
        .contains("owned by another user than root or the user of the service"));
}

#[test]
fn an_entry_matches_a_file_written_by_another_path_to_the_same_folder() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("run");
    std::fs::create_dir(&real).unwrap();
    let secrets = real.join("secrets");
    std::fs::create_dir(&secrets).unwrap();
    std::fs::write(secrets.join("token"), "same").unwrap();
    let alias = dir.path().join("var-run");
    symlink(&real, &alias).unwrap();
    let me = me(dir.path());
    let by_alias = alias.join("secrets");

    let written_by_alias = read_in(
        &by_alias.join("token"),
        &[secrets.as_path()],
        me,
        &no_roots(),
    );
    let listed_by_alias = read_in(
        &secrets.join("token"),
        &[by_alias.as_path()],
        me,
        &no_roots(),
    );

    assert_eq!(written_by_alias.as_deref(), Ok("same"));
    assert_eq!(listed_by_alias.as_deref(), Ok("same"));
}

#[test]
fn a_folder_of_the_system_a_home_or_a_folder_of_tumult_is_never_listed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home-of-the-service");
    let own = home.join(".tumult");
    std::fs::create_dir_all(&own).unwrap();
    let lake = dir.path().join("data").join("lake.duckdb");
    std::fs::create_dir_all(lake.parent().unwrap()).unwrap();
    let roots = Roots {
        never: ["/etc", "/home", "/root", "/var", "/run"]
            .map(PathBuf::from)
            .to_vec(),
        homes: vec![home.clone(), PathBuf::from("/home/*")],
        own: vec![own.clone(), lake.clone()],
    };

    for folder in [
        "/etc",
        "/home",
        "/root",
        "/var",
        "/run",
        "/home/someone",
        "/",
    ] {
        assert!(
            refused_root(Path::new(folder), &roots).is_some(),
            "{folder}"
        );
    }
    for folder in [
        home.as_path(),
        own.as_path(),
        dir.path(),
        lake.parent().unwrap(),
    ] {
        assert!(
            refused_root(folder, &roots).is_some(),
            "{}",
            folder.display()
        );
    }
    for folder in ["/etc/ssl/private", "/run/secrets", "/var/run/secrets/app"] {
        assert_eq!(refused_root(Path::new(folder), &roots), None, "{folder}");
    }
}

#[test]
fn a_file_of_tumult_is_not_read_even_in_a_listed_folder() {
    let dir = tempfile::tempdir().unwrap();
    let listed = dir.path().join("listed");
    let own = listed.join("files-of-tumult");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("token"), "x").unwrap();
    let roots = Roots {
        never: Vec::new(),
        homes: Vec::new(),
        own: vec![own.clone()],
    };

    let refused = read_in(
        &own.join("token"),
        &[listed.as_path()],
        me(dir.path()),
        &roots,
    );

    assert!(refused.unwrap_err().contains("a folder of Tumult itself"));
}

#[test]
fn the_roots_of_a_service_hold_its_home_and_the_files_its_settings_name() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    env.set("HOME", dir.path().to_str().unwrap());
    env.set("TUMULT_LAKE_PATH", "/srv/tumult/lake.duckdb");
    env.set("KRONIKA_TLS_KEY", "/srv/keys/tls.key");
    env.set("TUMULT_ENVIRONMENT", "production");

    let roots = Roots::of_this_service(Some(Path::new("/srv/policy/tools.toon")));

    for own in [
        dir.path().join(".tumult"),
        PathBuf::from("/etc/tumult/tools.toon"),
        PathBuf::from("/srv/tumult/lake.duckdb"),
        PathBuf::from("/srv/keys/tls.key"),
        PathBuf::from("/srv/policy/tools.toon"),
    ] {
        assert!(roots.own.contains(&own), "{}", own.display());
    }
    assert!(roots.homes.contains(&dir.path().to_path_buf()));
    assert!(roots.never.contains(&std::env::temp_dir()));
    assert!(refused_root(Path::new("/srv/keys"), &roots).is_some());
    assert!(refused_root(Path::new("/srv"), &roots).is_some());
    assert_eq!(refused_root(Path::new("/srv/secrets"), &roots), None);
    assert!(refused_root(Path::new("/etc/tumult"), &roots).is_some());
    assert_eq!(refused_root(Path::new("/etc/tumult/secrets"), &roots), None);
}

/// A chain of `count` links in `folder`, each to the next, the last to the
/// file `secret`. Returns the name of the first.
fn chain(folder: &Path, count: usize) -> PathBuf {
    for at in 1..count {
        symlink(
            format!("link-{}", at + 1),
            folder.join(format!("link-{at}")),
        )
        .unwrap();
    }
    symlink("secret", folder.join(format!("link-{count}"))).unwrap();
    folder.join("link-1")
}

#[test]
fn a_secret_is_read_through_at_most_forty_links() {
    let dir = tempfile::tempdir().unwrap();
    let me = me(dir.path());
    for (count, read) in [(40, true), (41, false)] {
        let folder = dir.path().join(format!("chain-{count}"));
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("secret"), "chained").unwrap();
        mode(&folder.join("secret"), 0o600);
        let first = chain(&folder, count);

        let got = read_in(&first, &[folder.as_path()], me, &no_roots());

        assert_eq!(got.is_ok(), read, "{count} links: {got:?}");
    }
}

#[test]
fn a_loop_of_links_in_a_secret_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("loop");
    std::fs::create_dir(&folder).unwrap();
    symlink("b", folder.join("a")).unwrap();
    symlink("a", folder.join("b")).unwrap();

    let got = read_in(
        &folder.join("a"),
        &[folder.as_path()],
        me(dir.path()),
        &no_roots(),
    );

    assert!(got.is_err_and(|reason| reason.contains("too many links")));
}

#[test]
fn the_roots_hold_the_key_files_of_the_exporter_in_every_signal_form() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let names = [
        ("OTEL_EXPORTER_OTLP_CLIENT_KEY", "/srv/otel/client.key"),
        (
            "OTEL_EXPORTER_OTLP_CLIENT_CERTIFICATE",
            "/srv/otel/client.crt",
        ),
        ("OTEL_EXPORTER_OTLP_CERTIFICATE", "/srv/otel/ca.crt"),
        (
            "OTEL_EXPORTER_OTLP_TRACES_CLIENT_KEY",
            "/srv/traces/client.key",
        ),
        (
            "OTEL_EXPORTER_OTLP_METRICS_CLIENT_CERTIFICATE",
            "/srv/metrics/client.crt",
        ),
        ("OTEL_EXPORTER_OTLP_LOGS_CERTIFICATE", "/srv/logs/ca.crt"),
    ];
    for (name, value) in names {
        env.set(name, value);
    }

    let roots = Roots::of_this_service(None);

    for (name, value) in names {
        assert!(roots.own.contains(&PathBuf::from(value)), "{name}");
        let folder = Path::new(value).parent().unwrap();
        assert!(refused_root(folder, &roots).is_some(), "{name}");
    }
}

#[test]
fn a_relative_path_of_a_setting_of_tumult_is_resolved_against_the_working_folder() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_LAKE_PATH", "data/lake.duckdb");
    env.set("KRONIKA_METRICS_DIR", "./metrics");
    env.set("TUMULT_ENVIRONMENT", "production");
    env.set("TUMULT_FILES_DIR", ".files");
    let working = std::env::current_dir().unwrap();

    let roots = Roots::of_this_service(None);

    assert!(roots.own.contains(&working.join("data/lake.duckdb")));
    assert!(roots.own.contains(&working.join("./metrics")));
    assert!(roots.own.contains(&working.join(".files")));
    assert!(!roots.own.contains(&working.join("production")));
    assert!(refused_root(&working.join("data"), &roots).is_some());
}

#[test]
fn the_roots_hold_the_default_lake_as_the_store_finds_it_without_a_home_variable() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.remove("HOME");
    env.remove("TUMULT_LAKE_PATH");

    let roots = Roots::of_this_service(None);

    let folder = crate::store::default_folder().expect("the home of the user");
    assert!(roots.own.contains(&folder), "{}", folder.display());
    assert_eq!(
        crate::store::default_lake_path(),
        Some(folder.join("lake.duckdb"))
    );
}

#[test]
fn an_own_path_that_is_not_there_yet_is_judged_by_its_nearest_parent() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let alias = dir.path().join("alias");
    symlink(&real, &alias).unwrap();
    let roots = Roots {
        own: vec![alias.join("later").join("lake.duckdb")],
        ..no_roots()
    };

    assert!(refused_root(&real.join("later"), &roots).is_some());
    assert!(refused_root(&real, &roots).is_some());
    assert_eq!(refused_root(&real.join("other"), &roots), None);
}

#[test]
fn a_folder_a_server_adds_to_its_roots_holds_no_secret_folder() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    let secrets = workspace.join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    mode(&secrets, 0o700);
    std::fs::write(secrets.join("token"), "t").unwrap();
    mode(&secrets.join("token"), 0o600);

    let policy_dir = dir.path().join("policy");
    std::fs::create_dir(&policy_dir).unwrap();
    let file = super::super::PolicyFile {
        secret_sources: vec![secrets.display().to_string()],
        ..Default::default()
    };
    let path = policy_dir.join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    mode(&path, 0o600);
    let policy = super::super::ToolPolicy::load(&super::super::Reader::Service {
        operator: Some(path),
    })
    .unwrap();

    let roots = Roots::of_this_service(None).with_own(&workspace);

    assert!(refused_root(&secrets, &roots).is_some());
    assert!(policy.read_secret_file(&secrets.join("token")).is_ok());
    // Whether a folder is listed says nothing of the file.
    for (path, listed) in [
        (secrets.join("token"), Ok(())),
        (secrets.join("gone"), Ok(())),
        (
            policy_dir.join("token"),
            Err(crate::tool_policy::SourceRule::FileNotInFolder),
        ),
    ] {
        assert_eq!(policy.lists_secret_file(&path), listed, "{path:?}");
    }
    let policy = policy.with_own_folder(&workspace);
    assert!(policy.read_secret_file(&secrets.join("token")).is_err());
}
