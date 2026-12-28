//! What a suggested test does, for a person who never read a manual: what
//! happens to which service and for how long, when the test passes, and its
//! steps. The words are made here once. The API, the pages, `tumult recommend`
//! and the tools for agents all show these. No name of a function, a plugin
//! or a rule is in them.

use serde::Serialize;

use super::draft::{Planned, Reads, SetArgument};
use super::fit::{Ending, FitEntry};

/// A test in words, with the values that it runs with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// What it does, such as `Freeze shop for 4 seconds`, with no full stop.
    pub does: String,
    /// When it passes, such as `It must be back within 10 seconds.`
    pub passes: String,
    /// What a run of it does, one step after the other.
    pub steps: Vec<String>,
}

/// The words of the fault `entry` on `label` with the arguments `set`. The
/// outage it plans is `planned`, and its check reads `reads`.
///
/// # Errors
///
/// Returns the reason when no words say what the fault does.
pub(super) fn of_a_fault(
    entry: &FitEntry,
    label: &str,
    set: &[SetArgument],
    planned: Option<Planned>,
    reads: Reads,
) -> Result<Summary, String> {
    let does = does(entry, label, set, planned).ok_or_else(|| {
        format!(
            "nothing says in plain words what {} does, so Tumult does not suggest it",
            entry.id()
        )
    })?;
    let (now, not, again) = match reads {
        Reads::Health => (
            format!("{label} is healthy"),
            "it is not healthy",
            "it is not back",
        ),
        Reads::ContainerState => (
            format!("the container of {label} runs"),
            "it does not run",
            "it does not run again",
        ),
    };
    let look = match planned {
        Some(planned) => format!(
            "Look at {label} all the time. The test stops when {again} within {} of the start of \
             step 2.",
            lasts(planned.back_within_s)
        ),
        None => format!("Look at {label} all the time. The test stops when {not}."),
    };
    let ends = match entry.ending {
        Some(Ending::Rollback { .. }) => "When the test stops early, Tumult undoes the change too.",
        _ => "The change ends by itself, also when the test stops early.",
    };
    Ok(Summary {
        passes: passes(planned, reads),
        steps: vec![
            format!("Check that {now}. If it is not, the test ends here and changes nothing."),
            format!("{does}."),
            look,
            ends.to_string(),
        ],
        does,
    })
}

/// The words of a load on `label` that lasts `seconds`. At most `errors_percent`
/// of its requests may fail, and 95 of 100 have `slowest_ms` for an answer.
pub(super) fn of_a_load(
    label: &str,
    seconds: f64,
    errors_percent: f64,
    slowest_ms: f64,
) -> Summary {
    let does = format!(
        "Send {label} the traffic of its busiest minute for {}",
        lasts(seconds)
    );
    let passes = format!(
        "At most {errors_percent} of 100 requests may fail, and 95 of 100 must be answered within \
         {}.",
        lasts(slowest_ms / 1_000.0)
    );
    Summary {
        steps: vec![
            format!(
                "Check that {label} answers. If it does not, the test ends here and sends nothing."
            ),
            format!("{does}."),
            format!("Look at {label} all the time. The test stops when it does not answer."),
            format!("Count the errors and measure the answers. {passes}"),
        ],
        does,
        passes,
    }
}

/// What `entry` does to `label`; `None` for a fault with no words here.
fn does(
    entry: &FitEntry,
    label: &str,
    set: &[SetArgument],
    planned: Option<Planned>,
) -> Option<String> {
    let value = |name: &str| {
        let set = set.iter().find(|one| one.name == name);
        let declared = || {
            let argument = entry.arguments.iter().find(|one| one.name == name)?;
            argument.default.as_deref()
        };
        set.map(|one| one.value.as_str()).or_else(declared)
    };
    let number = |name: &str| value(name)?.parse::<f64>().ok();
    let down = planned.map(|planned| lasts(planned.down_s));
    Some(match (entry.plugin.as_str(), entry.function.as_str()) {
        ("tumult-containers", "pause-container") | ("tumult-db-redis", "simulate-hang") => {
            format!("Freeze {label} for {}", down?)
        }
        ("tumult-containers", "kill-container") => {
            format!(
                "Stop {label} without warning, and start it again after {}",
                down?
            )
        }
        ("tumult-db-redis", "block-clients") => {
            format!("Make everyone who uses {label} wait for {}", down?)
        }
        ("tumult-db-postgres", "exhaust-connections") => {
            let (connections, them) = match value("connection_count")? {
                "1" => ("1 connection".to_string(), "it"),
                count => (format!("{count} connections"), "them"),
            };
            let held = lasts(number("duration")?);
            format!("Open {connections} to {label} and hold {them} for {held}")
        }
        ("tumult-db-postgres" | "tumult-db-mysql", "kill-connections") => {
            let which = match value("only_idle") {
                Some("true") => "idle",
                _ => "open",
            };
            format!("Close all {which} connections to {label} once")
        }
        ("tumult-db-postgres", "inject-latency") => {
            let takes = lasts(number("latency_ms")? / 1_000.0);
            format!("Run one query on {label} that takes {takes}")
        }
        ("tumult-db-postgres" | "tumult-db-mysql", "lock-table") => {
            let table = value("pg_table").or_else(|| value("mysql_table"))?;
            let held = lasts(number("duration")?);
            format!("Lock the table {table} of {label} for {held}")
        }
        ("tumult-kubernetes", "pod_network_latency") => {
            let slow = lasts(number("duration_s")?);
            format!("Slow down the network of one pod of {label} for {slow}")
        }
        ("tumult-kubernetes", "pod_stress") => {
            let busy = lasts(number("duration_s")?);
            format!("Keep the CPU of one pod of {label} busy for {busy}")
        }
        _ => return None,
    })
}

/// When a test passes whose check reads `reads`.
fn passes(planned: Option<Planned>, reads: Reads) -> String {
    let Some(planned) = planned else {
        return match reads {
            Reads::Health => "It must stay healthy.",
            Reads::ContainerState => "Its container must keep running.",
        }
        .to_string();
    };
    let what = match reads {
        Reads::ContainerState => "Its container must run again",
        Reads::Health if planned.hangs => "It must answer again",
        Reads::Health => "It must be back",
    };
    format!("{what} within {}.", lasts(planned.back_within_s))
}

/// `seconds` as a person says it: `4 seconds`, `100 milliseconds` or `2
/// minutes`.
fn lasts(seconds: f64) -> String {
    let (many, one) = if seconds < 1.0 {
        ((seconds * 1_000.0).round(), "millisecond")
    } else if seconds >= 60.0 && seconds % 60.0 == 0.0 {
        (seconds / 60.0, "minute")
    } else {
        (seconds, "second")
    };
    let ending = if (many - 1.0).abs() < f64::EPSILON {
        ""
    } else {
        "s"
    };
    format!("{many} {one}{ending}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::FitTable;

    #[test]
    fn a_time_is_told_in_the_unit_that_a_person_uses() {
        for (seconds, told) in [
            (0.001, "1 millisecond"),
            (0.1, "100 milliseconds"),
            (1.0, "1 second"),
            (1.5, "1.5 seconds"),
            (59.0, "59 seconds"),
            (60.0, "1 minute"),
            (90.0, "90 seconds"),
            (120.0, "2 minutes"),
        ] {
            assert_eq!(lasts(seconds), told);
        }
    }

    #[test]
    fn a_fault_with_no_words_is_refused_by_its_name() {
        let table = FitTable::bundled().unwrap();
        let mut entry = table
            .entry("tumult-kubernetes", "pod_stress")
            .unwrap()
            .clone();
        entry.function = "something-new".into();
        let refused = of_a_fault(&entry, "shop", &[], None, Reads::Health).unwrap_err();
        assert!(
            refused.contains("tumult-kubernetes::something-new"),
            "{refused}"
        );
    }

    /// The check of a container that a fault does not take down.
    #[test]
    fn a_test_of_a_container_that_stays_up_says_that_it_must_keep_running() {
        assert_eq!(
            passes(None, Reads::ContainerState),
            "Its container must keep running."
        );
    }
}
