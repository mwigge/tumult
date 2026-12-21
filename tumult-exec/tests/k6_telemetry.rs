//! With `otel_endpoint`, the k6 that `k6-start` of `tumult-loadtest` starts
//! sends its metrics there: it gets the output `opentelemetry` and the
//! `K6_OTEL_` settings that k6 reads. The k6 is a stand-in that writes what
//! it was given.
#![cfg(target_os = "linux")]

mod bench;

use std::time::{Duration, Instant};

use bench::Bench;

/// A k6 that writes its arguments to `k6.args` and the `K6_OTEL_`
/// variables of its environment to `k6.otel`, one per line, and exits.
fn recording_k6(bench: &Bench) {
    let k6 = bench.path("bin/k6");
    std::fs::remove_file(&k6).expect("the k6 of the bench");
    let args = bench.path("k6.args");
    let otel = bench.path("k6.otel");
    // The stand-in names the tools of the machine: the bench has no env
    // and no sort, and k6 starts with the system path.
    let [env, grep, sort, mv] = ["env", "grep", "sort", "mv"].map(|tool| {
        ["/usr/bin", "/bin"]
            .into_iter()
            .map(|folder| std::path::Path::new(folder).join(tool))
            .find(|path| path.exists())
            .expect("the tool on the machine")
    });
    std::fs::write(
        &k6,
        format!(
            "#!/bin/sh\n{env} | {grep} '^K6_OTEL_' | {sort} > {otel}.part\n\
             printf '%s\\n' \"$@\" > {args}\n{mv} {otel}.part {otel}\n",
            env = env.display(),
            grep = grep.display(),
            sort = sort.display(),
            mv = mv.display(),
            otel = otel.display(),
            args = args.display()
        ),
    )
    .expect("the stand-in");
    std::fs::set_permissions(&k6, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("mode");
}

/// The arguments and the `K6_OTEL_` variables of the k6 that one
/// `k6-start` step with `arguments` started.
fn start_k6(bench: &Bench, arguments: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
    recording_k6(bench);
    let executor = bench::on_the_cli();
    let mut all = vec![("k6_script", "examples/http-api.js")];
    all.extend_from_slice(arguments);

    let start = bench::script_with(&executor, "tumult-loadtest", "k6-start", &all);

    assert!(start.success, "{start:?}");
    let otel = bench.path("k6.otel");
    let begun = Instant::now();
    while !otel.exists() && begun.elapsed() < Duration::from_secs(5) {
        // sleep: the k6 starts in the background.
        std::thread::sleep(Duration::from_millis(20));
    }
    let read = |name: &str| -> Vec<String> {
        std::fs::read_to_string(bench.path(name))
            .expect("the k6 started")
            .lines()
            .map(str::to_string)
            .collect()
    };
    (read("k6.args"), read("k6.otel"))
}

/// The outputs of a k6 command line: each word after `--out`.
fn outputs(arguments: &[String]) -> Vec<&str> {
    arguments
        .windows(2)
        .filter(|pair| pair[0] == "--out")
        .map(|pair| pair[1].as_str())
        .collect()
}

#[test]
fn k6_start_sends_the_metrics_of_k6_to_the_otel_endpoint_over_grpc() {
    let bench = Bench::new();

    let (arguments, otel) = start_k6(&bench, &[("otel_endpoint", "http://127.0.0.1:4317")]);

    assert_eq!(outputs(&arguments)[1..], ["opentelemetry"]);
    assert_eq!(
        otel,
        [
            "K6_OTEL_EXPORTER_PROTOCOL=grpc",
            "K6_OTEL_GRPC_EXPORTER_ENDPOINT=127.0.0.1:4317",
            "K6_OTEL_GRPC_EXPORTER_INSECURE=true",
        ]
    );
}

#[test]
fn k6_start_takes_the_port_of_the_scheme_and_checks_the_certificate_of_https() {
    let bench = Bench::new();

    let (_, otel) = start_k6(&bench, &[("otel_endpoint", "https://127.0.0.1/v1")]);

    assert_eq!(
        otel,
        [
            "K6_OTEL_EXPORTER_PROTOCOL=grpc",
            "K6_OTEL_GRPC_EXPORTER_ENDPOINT=127.0.0.1:443",
        ]
    );
}

#[test]
fn k6_start_sends_no_metrics_without_an_otel_endpoint() {
    let bench = Bench::new();

    let (arguments, otel) = start_k6(&bench, &[]);

    assert_eq!(outputs(&arguments).len(), 1, "{arguments:?}");
    assert!(otel.is_empty(), "{otel:?}");
}
