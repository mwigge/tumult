//! A wait for something another process does.

use std::time::{Duration, Instant};

/// How long [`until`] waits. A busy machine needs a part of it; it is no
/// measure of how fast the code under test is.
const LIMIT: Duration = Duration::from_secs(60);

/// Waits until `done` is true, and says whether it came true within a
/// minute.
///
/// For an event that has no signal of its own, such as a file another
/// process writes or a process that ends. The test goes on as soon as it
/// happens, so the limit costs time only when it never does.
///
/// ```
/// let begun = std::time::Instant::now();
/// assert!(tumult_test_utils::until(|| begun.elapsed().as_millis() > 20));
/// ```
#[must_use]
pub fn until(done: impl FnMut() -> bool) -> bool {
    until_within(LIMIT, done)
}

fn until_within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let begun = Instant::now();
    while !done() {
        if begun.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_ends_as_soon_as_its_event_comes() {
        let mut asked = 0;
        assert!(until(|| {
            asked += 1;
            asked == 3
        }));
        assert_eq!(asked, 3);
    }

    #[test]
    fn a_wait_for_an_event_that_never_comes_ends_at_its_limit() {
        assert!(!until_within(Duration::from_millis(50), || false));
    }
}
