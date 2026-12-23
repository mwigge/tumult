//! What an executor says at the end of its run of what the steps left, and
//! what one says that has no policy file.
#![cfg(target_os = "linux")]

mod bench;

use bench::Bench;
use tumult_core::runner::{ActivityExecutor as _, NotEnded};
use tumult_core::types::{Activity, Provider};

/// A step that leaves a process, and prints its pid.
fn leaves_a_process() -> Activity {
    let script = "/usr/bin/setsid /usr/bin/sleep 60 >/dev/null 2>&1 & echo $!; /usr/bin/sleep 0.2";
    Activity {
        name: "leaves".into(),
        provider: Provider::Process {
            path: "/bin/sh".into(),
            arguments: vec!["-c".into(), script.into()],
            env: std::collections::HashMap::new(),
            timeout_s: Some(10.0),
        },
        ..Activity::default()
    }
}

/// An executor of the CLI whose policy lists the step.
fn an_executor(bench: &Bench) -> tumult_exec::ProviderExecutor {
    let entry = tumult_core::tool_policy::AllowedStep::exactly(&leaves_a_process().provider);
    let file = tumult_core::tool_policy::PolicyFile {
        allow_steps: vec![entry.expect("an entry")],
        ..bench::local_targets()
    };
    let path = bench.write("allowed.toon", &bench::with_calls(file));
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
        .expect("mode");
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let policy = tumult_core::tool_policy::ToolPolicy::load(&reader)
        .expect("the policy")
        .on_seat(tumult_core::tool_policy::Seat::Cli);
    tumult_exec::ProviderExecutor::new(
        std::sync::Arc::new(policy),
        std::collections::HashMap::new(),
    )
}

/// End the process `pid`, which a step of this test started, and wait until
/// it is gone.
fn end(pid: i32) {
    // SAFETY: a process this test started, by its pid.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    for _ in 0..200 {
        // SAFETY: signal 0 only asks.
        if unsafe { libc::kill(pid, 0) } != 0 {
            return;
        }
        // sleep: poll interval; its new parent reaps it a moment later.
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn the_end_of_a_run_tells_the_user_of_the_cli_which_process_a_step_left() {
    let bench = Bench::new();
    let executor = an_executor(&bench);
    assert_eq!(executor.end_own(), Ok(()), "no step ran");

    let ran = executor.execute(&leaves_a_process());
    let said = executor.end_own();
    let pid: i32 = ran
        .output
        .as_deref()
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap();
    end(pid);
    let after = executor.end_own();

    let Err(NotEnded::StillRuns(text)) = said else {
        panic!("{said:?}");
    };
    assert!(text.contains(&format!("{pid} (sleep)")), "{text}");
    assert_eq!(after, Ok(()), "nothing is left");
}

/// The recovery of a run looks for what it left also when no policy can be
/// taken. The caller of a service learns no pid.
#[test]
fn a_service_without_a_policy_still_says_what_a_run_left() {
    let bench = Bench::new();
    let of_the_run = an_executor(&bench);
    let traces = of_the_run.traces().unwrap().expect("traces");
    let ran = of_the_run.execute(&leaves_a_process());
    let pid: i32 = ran
        .output
        .as_deref()
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap();
    let no_policy =
        tumult_exec::executor_under(&Err("not taken".into()), std::collections::HashMap::new());

    let said = no_policy.end_left_behind(&traces);
    let without_a_claim = no_policy.count_claims(&traces);
    let sessions = traces.folder.join("0/run/sessions");
    std::fs::create_dir_all(&sessions).expect("the claims");
    std::fs::write(sessions.join("4242"), "1\n").expect("a claim");
    let with_a_claim = no_policy.count_claims(&traces);
    end(pid);

    let Err(NotEnded::StillRuns(text)) = said else {
        panic!("{said:?}");
    };
    assert!(!text.contains(&pid.to_string()), "{text}");
    assert_eq!((without_a_claim, with_a_claim), (0, 1));
    assert_eq!(no_policy.end_left_behind(&traces), Ok(()));
    no_policy.forget(&traces);
    let home = traces.home.expect("the folder of the home");
    assert!(!traces.folder.exists() && !home.exists(), "the run is over");
}

/// A service traces its run. A claimed session that does not show the run
/// keeps it waiting, and its claims outlive the executor until the run is over.
#[test]
fn the_claims_of_a_run_that_waits_outlive_its_executor_until_it_is_forgotten() {
    let _bench = Bench::new();
    for forgets_itself in [false, true] {
        let of_the_run = bench::provided_only(std::collections::HashMap::new());
        let traces = of_the_run.traces().unwrap().expect("traces");
        assert_eq!(traces.open_claims, None);
        assert_eq!(of_the_run.count_claims(&traces), 0);
        let mut session = std::process::Command::new("/usr/bin/setsid")
            .args(["/usr/bin/sleep", "60"])
            .env_clear()
            .spawn()
            .expect("a session that does not show the run");
        // sleep: setsid execs sleep, which then leads its session.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let sessions = traces.folder.join("0/run/sessions");
        std::fs::create_dir_all(&sessions).expect("the claims");
        std::fs::write(sessions.join(session.id().to_string()), "").expect("a claim");

        let said = of_the_run.end_own();
        let after = of_the_run.traces().unwrap().expect("traces");
        let holds = of_the_run.count_claims(&after);
        if forgets_itself {
            of_the_run.forget(&after);
        }
        drop(of_the_run);
        let kept = sessions.exists();
        let next = bench::provided_only(std::collections::HashMap::new());
        let said_later = next.end_left_behind(&after);
        next.forget(&after);
        let gone = !traces.folder.exists();
        session.kill().expect("end it");
        session.wait().expect("reap it");

        assert!(matches!(said, Err(NotEnded::Unknown(_))), "{said:?}");
        assert_eq!((after.open_claims, holds), (Some(1), 1));
        assert_eq!(kept, !forgets_itself);
        // Also of a folder that is gone: its claims counted.
        assert!(
            matches!(said_later, Err(NotEnded::Unknown(_))),
            "{said_later:?}"
        );
        assert!(gone);
    }
}
