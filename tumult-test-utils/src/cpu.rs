//! The work of a thread, measured so that other work does not count.

use std::time::Duration;

/// The processor time this thread has used so far.
///
/// For a test that bounds what some code costs. The time on a clock also
/// counts how long the thread waited for a processor, which on a busy
/// machine can be most of it.
///
/// # Panics
///
/// When the system does not tell.
#[must_use]
pub fn cpu_time_of_this_thread() -> Duration {
    let mut used = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `used` is a valid place for the answer.
    let asked = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut used) };
    assert_eq!(asked, 0, "ask for the processor time of the thread");
    Duration::new(
        used.tv_sec.try_into().expect("whole seconds"),
        used.tv_nsec.try_into().expect("a part of a second"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_a_thread_counts_its_work_and_not_its_sleep() {
        let begun = cpu_time_of_this_thread();
        // sleep: the time that must not count
        std::thread::sleep(Duration::from_millis(200));
        let slept = cpu_time_of_this_thread() - begun;
        while cpu_time_of_this_thread() - begun < Duration::from_millis(100) {
            std::hint::spin_loop();
        }

        assert!(slept < Duration::from_millis(100), "{slept:?}");
    }
}
