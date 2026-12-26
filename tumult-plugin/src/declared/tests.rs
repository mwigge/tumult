use std::collections::HashMap;

use super::*;

fn argument(name: &str, kind: ArgumentType) -> ScriptArgument {
    ScriptArgument {
        name: name.to_string(),
        kind,
        required: false,
        default: None,
        pattern: None,
        min: None,
        max: None,
        values: Vec::new(),
        description: String::new(),
        target: None,
        reached_from: None,
        port_of: None,
        absent: None,
    }
}

fn given(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect()
}

fn verdict(declared: &[ScriptArgument], pairs: &[(&str, &str)]) -> Result<(), String> {
    check_declared("p", "f", declared, &given(pairs), true).map_err(|refused| refused.to_string())
}

#[test]
fn a_declared_argument_passes_and_an_undeclared_one_is_refused_by_name() {
    let declared = [
        argument("host", ArgumentType::Text),
        argument("port", ArgumentType::Integer),
    ];
    assert_eq!(
        verdict(&declared, &[("host", "db"), ("port", "5432")]),
        Ok(())
    );
    assert_eq!(
        verdict(&declared, &[("host", "db"), ("hots", "db")]),
        Err("argument `hots`: p::f has no such argument. It takes: host, port".into())
    );
    assert_eq!(
        verdict(&[], &[("host", "db")]),
        Err("argument `host`: p::f takes no arguments. Remove it".into())
    );
}

#[test]
fn a_name_is_compared_as_written() {
    let declared = [argument("host", ArgumentType::Text)];
    assert!(verdict(&declared, &[("HOST", "db")]).is_err());
}

#[test]
fn the_folder_of_the_run_is_given_only_by_tumult() {
    for name in ["run_dir", "RUN_DIR"] {
        let declared = [argument(name, ArgumentType::Text)];
        assert_eq!(
            verdict(&declared, &[(name, "/etc")]),
            Err(format!(
                "argument `{name}`: only Tumult gives it, to each step of a run"
            ))
        );
    }
}

#[test]
fn a_configuration_value_and_a_secret_pass_without_a_declaration() {
    assert_eq!(
        verdict(&[], &[("config_region", "south"), ("SECRET_TOKEN", "x")]),
        Ok(())
    );
    assert!(verdict(&[], &[("configregion", "south")]).is_err());
}

#[test]
fn the_event_of_a_control_passes_without_a_declaration() {
    assert_eq!(
        verdict(
            &[],
            &[("control_event", "before"), ("CONTROL_ACTIVITY", "x")]
        ),
        Ok(())
    );
    assert!(verdict(&[], &[("control_other", "x")]).is_err());
}

#[test]
fn a_required_argument_must_be_given_with_a_value() {
    let mut host = argument("host", ArgumentType::Text);
    host.required = true;
    let declared = [host];
    let needs = Err("argument `host`: it is missing. Add it under arguments".to_string());
    assert_eq!(verdict(&declared, &[]), needs);
    assert_eq!(verdict(&declared, &[("host", "")]), needs);
    assert_eq!(verdict(&declared, &[("host", "db")]), Ok(()));
}

#[test]
fn an_empty_value_is_no_value() {
    let declared = [argument("port", ArgumentType::Integer)];
    assert_eq!(verdict(&declared, &[("port", "")]), Ok(()));
}

#[test]
fn a_value_still_to_fill_is_checked_only_once_it_is_filled() {
    let declared = [argument("port", ArgumentType::Integer)];
    let arguments = given(&[("port", "${port}")]);
    assert!(check_declared("p", "f", &declared, &arguments, false).is_ok());
    assert!(check_declared("p", "f", &declared, &arguments, true).is_err());
    let other = given(&[("other", "${port}")]);
    assert!(check_declared("p", "f", &declared, &other, false).is_err());
}

fn value(declaration: &ScriptArgument, text: &str) -> Result<(), String> {
    check_value(declaration, text)
}

#[test]
fn a_whole_number_holds_only_digits_after_an_optional_minus() {
    let port = argument("port", ArgumentType::Integer);
    for good in ["0", "5432", "-3"] {
        assert_eq!(value(&port, good), Ok(()), "{good}");
    }
    for bad in [
        "1; true",
        "1.5",
        "-",
        "",
        "+3",
        "--3",
        " 3",
        "3 ",
        "0x10",
        "99999999999999999999",
    ] {
        assert_eq!(
            value(&port, bad),
            Err("it must be a whole number".into()),
            "{bad}"
        );
    }
}

#[test]
fn a_range_holds_its_ends() {
    let mut port = argument("port", ArgumentType::Integer);
    port.min = Some(1);
    port.max = Some(10);
    assert_eq!(value(&port, "1"), Ok(()));
    assert_eq!(value(&port, "10"), Ok(()));
    assert_eq!(value(&port, "0"), Err("it must be at least 1".into()));
    assert_eq!(value(&port, "11"), Err("it must be at most 10".into()));
    let mut ratio = argument("ratio", ArgumentType::Number);
    ratio.min = Some(0);
    ratio.max = Some(1);
    assert_eq!(value(&ratio, "0.5"), Ok(()));
    assert_eq!(value(&ratio, "1.5"), Err("it must be at most 1".into()));
    assert_eq!(value(&ratio, "-0.5"), Err("it must be at least 0".into()));
}

#[test]
fn a_number_is_digits_with_an_optional_fraction() {
    let number = argument("n", ArgumentType::Number);
    for good in ["5", "0.5", "-2.25", "10"] {
        assert_eq!(value(&number, good), Ok(()), "{good}");
    }
    for bad in [
        ".5", "5.", "1.2.3", "1e3", "NaN", "inf", "--1", "-", "1;", "1. 5",
    ] {
        assert_eq!(
            value(&number, bad),
            Err("it must be a number such as 5 or 0.5".into()),
            "{bad}"
        );
    }
}

#[test]
fn a_boolean_is_true_or_false() {
    let flag = argument("flag", ArgumentType::Boolean);
    assert_eq!(value(&flag, "true"), Ok(()));
    assert_eq!(value(&flag, "false"), Ok(()));
    assert_eq!(value(&flag, "yes"), Err("it must be true or false".into()));
}

#[test]
fn a_duration_is_numbers_with_units() {
    let duration = argument("d", ArgumentType::Duration);
    for good in [
        "30", "30s", "500ms", "5m", "1h30m", "2h", "1.5s", "10us", "1h30",
    ] {
        assert_eq!(value(&duration, good), Ok(()), "{good}");
    }
    for bad in ["s", "30x", "30s;", "-5s", ".5s", "1..5s", "h1", "5s 3m"] {
        assert_eq!(
            value(&duration, bad),
            Err("it must be a duration such as 30, 30s, 5m or 1h30m".into()),
            "{bad}"
        );
    }
}

#[test]
fn a_choice_is_one_of_its_words() {
    let mut runtime = argument("runtime", ArgumentType::Choice);
    runtime.values = vec!["docker".into(), "podman".into()];
    assert_eq!(value(&runtime, "podman"), Ok(()));
    assert_eq!(
        value(&runtime, "dockerx"),
        Err("it must be one of: docker, podman".into())
    );
}

#[test]
fn a_pattern_must_match_the_whole_value() {
    let mut name = argument("name", ArgumentType::Text);
    name.pattern = Some("[a-z]+|[0-9]+".into());
    assert_eq!(value(&name, "abc"), Ok(()));
    assert_eq!(value(&name, "123"), Ok(()));
    assert_eq!(
        value(&name, "abc1"),
        Err("it must match [a-z]+|[0-9]+".into())
    );
    let mut broken = argument("name", ArgumentType::Text);
    broken.pattern = Some("(".into());
    assert_eq!(
        value(&broken, "abc"),
        Err("the manifest gives it a pattern that is not valid: (".into())
    );
}

#[test]
fn a_pattern_also_holds_for_a_typed_value() {
    let mut port = argument("port", ArgumentType::Integer);
    port.pattern = Some("[0-9]{4}".into());
    assert_eq!(value(&port, "5432"), Ok(()));
    assert_eq!(value(&port, "80"), Err("it must match [0-9]{4}".into()));
}

#[test]
fn each_kind_has_the_words_a_listing_shows() {
    let words: Vec<&str> = [
        ArgumentType::Text,
        ArgumentType::Integer,
        ArgumentType::Number,
        ArgumentType::Boolean,
        ArgumentType::Duration,
        ArgumentType::Choice,
        ArgumentType::Path,
    ]
    .into_iter()
    .map(ArgumentType::words)
    .collect();

    assert_eq!(
        words,
        [
            "text",
            "whole number",
            "number",
            "true or false",
            "duration",
            "one of a list",
            "file in the folder for files"
        ]
    );
}

#[test]
fn a_minus_before_zero_is_no_number_at_a_bound_of_zero() {
    let mut count = argument("count", ArgumentType::Integer);
    count.min = Some(0);
    let mut share = argument("share", ArgumentType::Number);
    share.min = Some(0);
    for (declaration, text) in [
        (&count, "-0"),
        (&count, "-00"),
        (&share, "-0"),
        (&share, "-0.0"),
    ] {
        assert_eq!(
            value(declaration, text),
            Err("it must be at least 0".to_string()),
            "{text}"
        );
    }
    assert_eq!(value(&count, "0"), Ok(()));
    assert_eq!(value(&share, "0.0"), Ok(()));
}

#[test]
fn a_duration_holds_its_bounds_in_seconds() {
    let mut duration = argument("duration", ArgumentType::Duration);
    duration.min = Some(1);
    duration.max = Some(3600);
    for good in ["1", "30s", "1h", "59m60s", "1000ms"] {
        assert_eq!(value(&duration, good), Ok(()), "{good}");
    }
    assert_eq!(
        value(&duration, "1h1s"),
        Err("it must be at most 3600".into())
    );
    assert_eq!(
        value(&duration, "500ms"),
        Err("it must be at least 1".into())
    );
}

/// A filled value may be a secret the operator lists: no refusal of a
/// value holds it, whatever rule refuses it.
#[test]
fn the_refusal_of_a_value_never_holds_the_value() {
    const VALUE: &str = "987654";
    let mut whole = argument("count", ArgumentType::Integer);
    whole.max = Some(10);
    let mut small = argument("count", ArgumentType::Integer);
    small.min = Some(1_000_000);
    let mut ratio = argument("ratio", ArgumentType::Number);
    ratio.max = Some(1);
    let mut wait = argument("wait", ArgumentType::Duration);
    wait.max = Some(60);
    let mut pick = argument("pick", ArgumentType::Choice);
    pick.values = vec!["a".into(), "b".into()];
    let mut shaped = argument("shaped", ArgumentType::Text);
    shaped.pattern = Some("[a-z]+".into());
    let flag = argument("flag", ArgumentType::Boolean);
    for declaration in [&whole, &small, &ratio, &wait, &pick, &shaped, &flag] {
        let refused = verdict(
            std::slice::from_ref(declaration),
            &[(declaration.name.as_str(), VALUE)],
        )
        .expect_err("the value is refused");
        assert!(!refused.contains(VALUE), "{}: {refused}", declaration.name);
    }
}
