//! `tumult-hold`: a step that waits, and stops at once when the run is
//! stopped.
//!
//! `pause_before_s` and `pause_after_s` wait around a step that does
//! something else. `hold` is a step of its own: it shows in the journal
//! with its time, it can be the only step between a fault and a check, and
//! a stop of the run ends it at once.

use std::time::Duration;

use tumult_plugin::native::{NativeArgs, NativeArgument, NativeError, NativeExecutor};

/// The name of the plugin, as a step writes it.
pub const PLUGIN: &str = "tumult-hold";

/// The longest a hold may wait: one hour.
pub const MAX_HOLD: Duration = Duration::from_secs(3600);

const FUNCTIONS: &[&str] = &["hold"];

const ARGUMENTS: &[NativeArgument] = &[NativeArgument {
    name: "seconds",
    kind: "number",
    required: true,
    meaning: "how long to wait; more than 0 and at most 3600",
}];

/// The registry entry of `tumult-hold`. Without a stop it waits the whole
/// time; the executor of a run gives it the stop of the run.
pub struct HoldExecutor;

#[async_trait::async_trait(?Send)]
impl NativeExecutor for HoldExecutor {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        if function == "hold" {
            return ARGUMENTS;
        }
        &[]
    }

    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        let held = how_long(function, args)?;
        tokio::time::sleep(held).await;
        Ok(output(held))
    }
}

/// How long `hold` with `args` waits.
///
/// # Errors
///
/// Returns an error for another function, an argument it does not take,
/// and a time that is not more than 0 or is more than [`MAX_HOLD`].
pub(crate) fn how_long(function: &str, args: &NativeArgs) -> Result<Duration, NativeError> {
    if function != "hold" {
        return Err(NativeError::unknown_function(PLUGIN, function, FUNCTIONS));
    }
    if let Some(other) = args
        .keys()
        .filter(|key| *key != "seconds" && !tumult_core::tool_policy::is_a_control_argument(key))
        .min()
    {
        return Err(NativeError::invalid_argument(
            other.as_str(),
            "hold takes only seconds",
        ));
    }
    let bound = || {
        NativeError::invalid_argument(
            "seconds",
            format!(
                "expected a number more than 0 and at most {}",
                MAX_HOLD.as_secs()
            ),
        )
    };
    let seconds = args
        .get("seconds")
        .ok_or_else(|| NativeError::MissingArgument {
            argument: "seconds".into(),
        })?
        .as_f64()
        .ok_or_else(bound)?;
    let held = Duration::try_from_secs_f64(seconds).map_err(|_| bound())?;
    if held.is_zero() || held > MAX_HOLD {
        return Err(bound());
    }
    Ok(held)
}

/// The output of a hold that waited `held`.
pub(crate) fn output(held: Duration) -> String {
    serde_json::json!({ "held_s": held.as_secs_f64() }).to_string()
}
