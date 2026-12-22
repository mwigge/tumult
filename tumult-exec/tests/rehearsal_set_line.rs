//! `set-line` of `tumult-rehearsal` counts the bytes it will really write,
//! every line it replaces, before it writes: the total of a run holds. The
//! script is the real one; the large file of the area is a sparse file the
//! test makes, so its size costs no disk.
#![cfg(target_os = "linux")]

mod bench;

use bench::Bench;

/// The most bytes the files of a run hold, in all.
const LIMIT: u64 = 1024 * 1_048_576;

/// The folder of the areas of the one run of the bench.
fn areas(bench: &Bench) -> std::path::PathBuf {
    for private in std::fs::read_dir(bench.path("")).unwrap().flatten() {
        let name = private.file_name().to_string_lossy().to_string();
        if !name.starts_with("tumult-run-plugins-") {
            continue;
        }
        for copy in std::fs::read_dir(private.path()).unwrap().flatten() {
            let areas = copy.path().join("run").join("rehearsal");
            if areas.is_dir() {
                return areas;
            }
        }
    }
    panic!("no folder of areas");
}

/// The bytes the areas hold, as the script counts them (du -sb).
fn held(areas: &std::path::Path) -> u64 {
    let output = std::process::Command::new("du")
        .arg("-sb")
        .arg(areas)
        .output()
        .expect("du");
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .and_then(|bytes| bytes.parse().ok())
        .expect("a size")
}

/// Leave the run room for `room` more bytes, with a sparse file.
fn leave_room(areas: &std::path::Path, room: u64) {
    let pad = areas.join("disk").join("pad");
    std::fs::File::create(&pad)
        .and_then(|file| file.set_len(0))
        .expect("the pad");
    let now = held(areas);
    std::fs::File::options()
        .write(true)
        .open(&pad)
        .and_then(|file| file.set_len(LIMIT - now - room))
        .expect("the pad");
}

#[test]
fn set_line_counts_every_line_it_replaces_before_it_writes() {
    let bench = Bench::new();
    let executor = bench::provided_only(std::collections::HashMap::new());
    let made = bench::script_with(
        &executor,
        "tumult-rehearsal",
        "write-file",
        &[("area", "disk"), ("name", "conf")],
    );
    assert!(made.success, "{made:?}");
    let areas = areas(&bench);
    let conf = areas.join("disk").join("conf");
    // 200 lines of the key: each gets the value of 128 bytes.
    let lines = "k=\n".repeat(200);
    std::fs::write(&conf, &lines).expect("the file");
    let value = "v".repeat(128);
    let written: u64 = 200 * (2 + 128 + 1);
    let set = || {
        bench::script_with(
            &executor,
            "tumult-rehearsal",
            "set-line",
            &[
                ("area", "disk"),
                ("name", "conf"),
                ("key", "k"),
                ("value", &value),
            ],
        )
    };

    // Room for far more than one line, and far less than the file.
    leave_room(&areas, written / 2);
    let refused = set();
    let kept = std::fs::read_to_string(&conf).expect("the file");
    leave_room(&areas, written + 64);
    let taken = set();
    let total = held(&areas);

    assert!(!refused.success, "{refused:?}");
    assert!(
        refused.error.unwrap_or_default().contains("1024 MiB"),
        "the refusal names the total"
    );
    assert_eq!(kept, lines);
    assert!(taken.success, "{taken:?}");
    assert_eq!(
        std::fs::read_to_string(&conf).expect("the file"),
        format!("k={value}\n").repeat(200)
    );
    assert!(total <= LIMIT, "the run holds {total} bytes");
}
