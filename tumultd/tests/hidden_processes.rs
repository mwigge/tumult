//! A process whose environment can not be read may come from a run: the run
//! waits for a person. It is the only test of its binary, and nextest runs
//! it alone (`.config/nextest.toml`): any other run at that time in the same
//! control group would see the hidden process too, and wait as well.
#![cfg(target_os = "linux")]

mod daemon;
mod lab;

use daemon::Daemon;
use lab::Lab;
use tumult_lake::run_state;

#[tokio::test(flavor = "multi_thread")]
async fn a_process_whose_environment_can_not_be_read_keeps_the_run_waiting() {
    for crash in [false, true] {
        let lab = Lab::new(&[
            (
                "inject",
                "setsid python3 -c 'import ctypes, os, time\n\
                 ctypes.CDLL(None).prctl(4, 0)\n\
                 open(\"@OUT@/left\", \"w\").write(str(os.getpid()) + \"\\n\")\n\
                 time.sleep(300)' >/dev/null 2>&1 </dev/null &\nsleep 2\n",
            ),
            ("undo", "exit 0\n"),
        ]);
        let daemon = Daemon::start(lab.path()).await;
        let run = lab.launch(&daemon).await;
        let left = lab.process("left").await;
        let daemon = if crash {
            daemon.crash();
            Daemon::start(lab.path()).await
        } else {
            daemon
        };

        let detail = daemon.settled(&lab.operator, &run).await;

        assert!(left.lives(), "{detail}");
        assert_eq!(
            detail["run"]["state"],
            run_state::ROLLBACK_PENDING,
            "crash: {crash}: {detail}"
        );
    }
}
