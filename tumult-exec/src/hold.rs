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
    meaning: "how long to wait; more than 0 and at most 3600; a var may fill it as text",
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
fn how_long(function: &str, args: &NativeArgs) -> Result<Duration, NativeError> {
    // A name the step gives may be filled in: no error names it.
    if function != "hold" {
        return Err(NativeError::Failed(
            "tumult-hold has no such function (it has hold)".into(),
        ));
    }
    let others = args
        .keys()
        .filter(|key| *key != "seconds" && !tumult_core::tool_policy::is_a_control_argument(key))
        .count();
    if others > 0 {
        let count = match others {
            1 => "1 argument".to_string(),
            more => format!("{more} arguments"),
        };
        return Err(NativeError::Failed(format!(
            "the step gives {count} that hold does not take; it takes only seconds"
        )));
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
    let given = args
        .get("seconds")
        .ok_or_else(|| NativeError::MissingArgument {
            argument: "seconds".into(),
        })?;
    let seconds = number_of(given).ok_or_else(bound)?;
    let held = Duration::try_from_secs_f64(seconds).map_err(|_| bound())?;
    if held.is_zero() || held > MAX_HOLD {
        return Err(bound());
    }
    Ok(held)
}

/// The number `value` holds: a JSON number, or a text of a plain decimal
/// number such as `30` or `0.5`, as a var fills it in.
fn number_of(value: &serde_json::Value) -> Option<f64> {
    let Some(text) = value.as_str() else {
        return value.as_f64();
    };
    let digits = text.chars().filter(char::is_ascii_digit).count();
    let dots = text.chars().filter(|c| *c == '.').count();
    // Only digits and one dot; the parse refuses a text with no digit.
    if dots > 1 || digits + dots != text.len() {
        return None;
    }
    text.parse().ok()
}

/// Whether `args` are what `hold` takes, as a run reads them: the check
/// before a run judges a step with the same code.
///
/// # Errors
///
/// As the run would refuse them.
pub fn check_arguments(function: &str, args: &NativeArgs) -> Result<(), NativeError> {
    how_long(function, args).map(drop)
}

/// The output of a hold that waited `held`.
fn output(held: Duration) -> String {
    serde_json::json!({ "held_s": held.as_secs_f64() }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(value: serde_json::Value) -> NativeArgs {
        let serde_json::Value::Object(map) = value else {
            panic!("arguments are an object");
        };
        map.into_iter().collect()
    }

    #[test]
    fn the_executor_names_its_plugin_function_and_argument() {
        assert_eq!(HoldExecutor.name(), "tumult-hold");
        assert_eq!(HoldExecutor.functions(), ["hold"]);
        assert!(HoldExecutor.probes().is_empty());
        let declared: Vec<&str> = HoldExecutor
            .arguments("hold")
            .iter()
            .map(|argument| argument.name)
            .collect();
        assert_eq!(declared, ["seconds"]);
        assert!(HoldExecutor.arguments("wait").is_empty());
    }

    #[test]
    fn a_hold_takes_a_time_up_to_its_bound_and_a_control_argument() {
        let at_the_bound = how_long("hold", &args(serde_json::json!({"seconds": 3600})));
        let with_a_control = how_long(
            "hold",
            &args(serde_json::json!({"seconds": 0.5, "control_event": "x"})),
        );

        assert_eq!(at_the_bound.unwrap(), MAX_HOLD);
        assert_eq!(with_a_control.unwrap(), Duration::from_millis(500));
    }

    /// A var fills a string: a plain decimal number in it is taken, with
    /// the same bounds.
    #[test]
    fn a_hold_takes_a_plain_decimal_number_that_a_var_filled() {
        for (text, held) in [("30", 30.0), ("0.5", 0.5), ("3600", 3600.0)] {
            let taken = how_long("hold", &args(serde_json::json!({ "seconds": text })));
            assert_eq!(taken.unwrap(), Duration::from_secs_f64(held), "{text}");
        }
    }

    #[test]
    fn a_hold_refuses_a_time_out_of_its_bounds_another_argument_or_function() {
        for seconds in [
            serde_json::json!(0),
            serde_json::json!(-1),
            serde_json::json!(3600.5),
            serde_json::json!(7200),
            serde_json::json!("7200"),
            serde_json::json!("0"),
            serde_json::json!("1e3"),
            serde_json::json!(" 10"),
            serde_json::json!("+10"),
            serde_json::json!("ten"),
            serde_json::json!("."),
            serde_json::json!(""),
            serde_json::json!(true),
        ] {
            let refused = how_long(
                "hold",
                &args(serde_json::json!({"seconds": seconds.clone()})),
            )
            .unwrap_err()
            .to_string();
            assert!(
                refused.starts_with("invalid argument `seconds`"),
                "{seconds}: {refused}"
            );
        }
        let other = how_long(
            "hold",
            &args(serde_json::json!({"seconds": 1, "Q7J9VZK3W8": 2})),
        )
        .unwrap_err()
        .to_string();
        let missing = how_long("hold", &args(serde_json::json!({}))).unwrap_err();
        let function = how_long("wait", &args(serde_json::json!({"seconds": 1}))).unwrap_err();

        assert_eq!(
            other,
            "the step gives 1 argument that hold does not take; it takes only seconds"
        );
        assert!(
            matches!(missing, NativeError::MissingArgument { .. }),
            "{missing}"
        );
        assert_eq!(
            function.to_string(),
            "tumult-hold has no such function (it has hold)"
        );
    }

    #[tokio::test]
    async fn a_hold_waits_and_says_how_long() {
        let output = HoldExecutor
            .execute("hold", &args(serde_json::json!({"seconds": 0.05})))
            .await
            .unwrap();

        assert_eq!(output, r#"{"held_s":0.05}"#);
    }
}
