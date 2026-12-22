//! The work of a thread, measured so that other work does not count.

use std::time::Duration;

/// Runs `work` on this thread, and gives its result and the processor time it
/// took. What `work` does on other threads does not count.
///
/// For a test that bounds what some code costs. The time on a clock also
/// counts how long the thread waited for a processor, which on a busy
/// machine can be most of it.
///
/// # Panics
///
/// When the system does not tell the processor time.
pub fn cpu_time_of<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let begun = used();
    let done = work();
    (done, used().saturating_sub(begun))
}

/// The processor time this thread has used so far.
fn used() -> Duration {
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
    fn the_time_of_some_work_counts_its_work_and_not_its_sleep() {
        // sleep: the time that must not count
        let ((), slept) = cpu_time_of(|| std::thread::sleep(Duration::from_millis(200)));
        let (sum, worked) =
            cpu_time_of(|| (0..5_000_000_u64).map(std::hint::black_box).sum::<u64>());

        assert!(slept < Duration::from_millis(100), "{slept:?}");
        assert!(worked > Duration::from_micros(100), "{worked:?} for {sum}");
    }
}
