//! Fuzz target: deserialize arbitrary bytes as a `tumult_core::types::Experiment`.
//!
//! The goal is to verify that `tumult_core::toon::read_plan` never panics (only
//! returns `Err`) for any input, with the reader of now and that of 3.1.1, and
//! that a round-trip on a successfully decoded value is stable.
//!
//! Run with:
//!   cargo fuzz run fuzz_experiment_deserialize

#![no_main]

use libfuzzer_sys::fuzz_target;
use tumult_core::types::Experiment;

fuzz_target!(|data: &[u8]| {
    // Reject non-UTF-8 input early; the decoder requires a valid string.
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };

    // Attempt to deserialize arbitrary bytes as an Experiment.
    // This must never panic; a decoding error is acceptable.
    let Ok(experiment) = tumult_core::toon::read_plan::<Experiment>(input) else {
        return;
    };

    // Round-trip: encode the decoded experiment and decode it again.
    // The result must be identical to the first decoded value.
    let encoded = tumult_core::toon::write(&experiment)
        .expect("re-encoding a decoded Experiment must not fail");
    let round_tripped = tumult_core::toon::read_current::<Experiment>(&encoded)
        .expect("decoding a freshly encoded Experiment must not fail");

    assert_eq!(
        format!("{experiment:?}"),
        format!("{round_tripped:?}"),
        "round-trip must produce an identical Experiment"
    );
});
