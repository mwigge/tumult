//! What Tumult 3.1.1 wrote or read is read with the same meaning, or it is
//! refused with what to write instead. `toon_format_05` is the library of
//! 3.1.1.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tumult_core::engine::{parse_experiment, parse_for_recovery};
use tumult_core::toon;
use tumult_core::types::{Experiment, GameDay, Journal, Provider};

const HEAD: &str = "title: t\nmethod[1]:\n  - name: step\n    activity_type: action\n    \
                    provider:\n      type: native\n      plugin: p\n      function: f\n      \
                    arguments:\n";

/// An experiment whose one step has `lines` as its arguments.
fn with_arguments(lines: &str) -> String {
    let lines: Vec<String> = lines.lines().map(|l| format!("        {l}\n")).collect();
    format!("{HEAD}{}", lines.concat())
}

fn arguments_of(text: &str) -> Value {
    let experiment = parse_experiment(text).unwrap_or_else(|e| panic!("{e}:\n{text}"));
    let Provider::Native { arguments, .. } = &experiment.method[0].provider else {
        panic!("a native step");
    };
    json!(arguments)
}

fn refusal_of(text: &str) -> String {
    match parse_experiment(text) {
        Ok(experiment) => panic!("taken: {experiment:?}"),
        Err(error) => error.to_string(),
    }
}

/// The arguments and what 3.1.1 wrote for them.
fn written_by_3_1_1(arguments: &Value) -> String {
    let mut whole: Value = toon_format_05::decode_default(&with_arguments("x: 1")).unwrap();
    whole["method"][0]["provider"]["arguments"] = arguments.clone();
    toon_format_05::encode_default(&whole).unwrap()
}

#[test]
fn a_table_row_that_starts_with_a_number_sign_is_no_comment_when_3_1_1_wrote_it() {
    let arguments = json!({"rows": [{"name": "#alerts", "ok": true}, {"name": "b", "ok": false}]});
    let text = written_by_3_1_1(&arguments);
    assert!(text.contains("\n          #alerts,true\n"), "{text}");

    assert_eq!(arguments_of(&text), arguments);
}

#[test]
fn a_table_in_a_list_of_lists_is_read_when_3_1_1_wrote_it() {
    let arguments = json!({"rows": [[{"a": 1}, {"a": 2}]]});
    let text = written_by_3_1_1(&arguments);
    assert!(text.contains("- [2]{a}:"), "{text}");

    assert_eq!(arguments_of(&text), arguments);
}

#[test]
fn a_journal_of_3_1_1_with_a_step_named_with_a_number_sign_is_read() {
    let mut journal: Journal = tumult_core::journal::read_journal(
        &workspace_root().join("examples/recorded/postgres-failover.journal.toon"),
    )
    .unwrap();
    journal.probe_samples.truncate(2);
    assert_eq!(journal.probe_samples.len(), 2);
    journal.probe_samples[0].probe = "#1 orders answer".into();
    let text = toon_format_05::encode_default(&journal).unwrap();
    assert!(text.contains("\n  #1 orders answer,"), "{text}");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("old.journal.toon");
    std::fs::write(&path, text).unwrap();

    assert_eq!(tumult_core::journal::read_journal(&path).unwrap(), journal);
}

/// Forms a person writes that only the reader of 3.1.1 takes, with the value
/// it read and the start of what to write now.
const OLD_FORMS: &[(&str, &str, &str)] = &[
    (
        "a:\n  b: 1\n\n  c: 2",
        r#"{"a":{"b":1,"c":2}}"#,
        "line 12: remove the blank line",
    ),
    (
        "a: \"one\ntwo\"",
        r#"{"a":"one\n        two"}"#,
        "line 10: write a quoted text on one line",
    ),
    (
        "a:\n    b: 1",
        r#"{"a":{"b":1}}"#,
        "line 11: indent each level by two spaces",
    ),
    (
        "a[1]{b}:\n  #x",
        r##"{"a":[{"b":"#x"}]}"##,
        "line 11 starts with #, so it is a comment now",
    ),
    (
        "a[1]:\n  - [1]{b}:\n    1",
        r#"{"a":[[{"b":1}]]}"#,
        "line 11: write each entry of the inner list",
    ),
    (
        "a[ 1]: x",
        r#"{"a":["x"]}"#,
        "line 10: write only the number of items in the brackets",
    ),
    (
        "b: 1\na[2,]: 1,2",
        r#"{"b":1,"a":[1,2]}"#,
        "line 11: write only the number of items in the brackets",
    ),
    (
        "a[1] {x}:\n  1",
        r#"{"a":[{"x":1}]}"#,
        "line 10: write the key, the brackets and the fields with no space between them",
    ),
    (
        "a [1]: 1",
        r#"{"a":[1]}"#,
        "line 10: write the key, the brackets and the fields with no space between them",
    ),
];

#[test]
fn a_file_in_an_old_form_keeps_its_meaning_and_is_told_what_to_write() {
    for (lines, value, advice) in OLD_FORMS {
        // The line of a blank line is as it is written.
        let text = with_arguments(lines).replace("        \n", "\n");
        let value: Value = serde_json::from_str(value).unwrap();

        assert_eq!(arguments_of(&text), value, "{text}");
        let said = toon::old_form::<Experiment>(&text).unwrap_or_else(|| panic!("{text}"));
        assert!(
            said.starts_with("an old form that a later release will not read: "),
            "{said}"
        );
        assert!(said.contains(advice), "{said}\n{text}");
    }
}

#[test]
fn a_file_in_the_form_of_now_and_one_that_no_reader_takes_have_no_old_form() {
    for text in [with_arguments("a: 1"), "title: \"t\nx".to_string()] {
        assert_eq!(toon::old_form::<Experiment>(&text), None, "{text}");
    }
}

#[test]
fn a_number_that_only_3_1_1_reads_is_told_with_its_line_and_what_to_write() {
    let text = "title: t\nrto_target_s: 1.\n";
    assert_eq!(parse_experiment(text).unwrap().rto_target_s, Some(1.0));

    let said = toon::old_form::<Experiment>(text).unwrap();

    assert!(
        said.contains("line 2: Tumult 3.1.1 used 1 for 'rto_target_s'"),
        "{said}"
    );
}

/// 0.5 put a NUL in front of the second key here, so no step got it.
#[test]
fn a_quoted_key_with_a_dot_is_read_as_it_is_written() {
    let text = with_arguments("a: 1\n\"app.kubernetes.io/name\": shop");
    let before: Value = toon_format_05::decode_default(&text).unwrap();
    assert!(before.to_string().contains("u0000app.kubernetes.io"));

    assert_eq!(
        arguments_of(&text),
        json!({"a": 1, "app.kubernetes.io/name": "shop"})
    );
    assert_eq!(toon::old_form::<Experiment>(&text), None);
}

/// An argument that 3.1.1 used otherwise, and the start and the end of what
/// is said of it in a plan.
const NOT_ALIKE: &[(&str, &str, &str)] = &[
    (
        "size: 1.",
        "used 1 for 'method[0].provider.arguments.size', and this version reads \"1.\". A plan \
         may not change with an upgrade, so say which one you mean: ",
        "write 1 to keep the value, or \"1.\" for the value of now",
    ),
    (
        "mode: fast\t",
        "used \"fast\" for 'method[0].provider.arguments.mode'",
        "write \"fast\" to keep the value, or \"fast\\t\" for the value of now",
    ),
    (
        "size: 100000000000000000000",
        "used \"100000000000000000000\" for 'method[0].provider.arguments.size'",
        "write \"100000000000000000000\" to keep the value",
    ),
    (
        "size: 1e20",
        "used \"100000000000000000000\" for 'method[0].provider.arguments.size'",
        "write \"100000000000000000000\" to keep the value",
    ),
    (
        // Read alike, but 3.1.1 lost the space when it filled the plan in.
        "size: \"very\u{a0} large\"",
        "used \"very large\" for 'method[0].provider.arguments.size'",
        "write \"very large\" to keep the value",
    ),
    (
        "#limit: 5",
        "used '#limit' as a key, and now the line is a comment",
        "Remove the line, or put a space after the # to keep it as a comment",
    ),
    (
        "size\t: 5",
        "used another key at 'method[0].provider.arguments.size'",
        "Write the key with no tab or other odd character in it",
    ),
];

#[test]
fn a_plan_with_a_value_that_3_1_1_used_otherwise_is_refused_with_what_to_write() {
    for (line, says, write) in NOT_ALIKE {
        let error = refusal_of(&with_arguments(&format!("a: x1. 1.x\n{line}")));

        assert!(error.contains(says), "{line:?}\n{error}");
        assert!(error.ends_with(write), "{line:?}\n{error}");
        let has_a_line = error.contains("line 11: Tumult 3.1.1 ");
        assert_eq!(has_a_line, !line.contains("1e20"), "{line:?}\n{error}");
    }
}

#[test]
fn what_the_refusal_says_to_write_is_taken() {
    for (line, value) in [
        ("size: 1", json!({"size": 1})),
        ("size: \"1.\"", json!({"size": "1."})),
        ("mode: \"fast\\t\"", json!({"mode": "fast\t"})),
        (
            "size: \"100000000000000000000\"",
            json!({"size": "100000000000000000000"}),
        ),
        ("# limit: 5\nx: 1", json!({"x": 1})),
    ] {
        assert_eq!(arguments_of(&with_arguments(line)), value, "{line}");
    }
}

#[test]
fn a_gameday_is_read_by_the_rules_of_a_plan() {
    let day = |more: &str| format!("title: day\nexperiments[1]:\n  - path: a.toon\n{more}");
    assert!(toon::read_plan::<GameDay>(&day("")).is_ok());

    let odd = toon::read_plan::<GameDay>(&day("description: 1.5.\t\n")).unwrap_err();

    assert!(odd.to_string().starts_with("line 4: "), "{odd}");
}

#[test]
fn a_record_keeps_the_value_of_this_version_where_a_plan_is_refused() {
    let read: Value = toon::read("cost: 100000000000000000000\n").unwrap();

    assert_eq!(read, json!({"cost": 1e20}));
}

#[test]
fn a_key_written_twice_is_refused_also_when_only_the_old_reader_takes_the_file() {
    for text in [
        "a: 1\na: 2\n",
        "a\t: 1\na\t: 2\n",
        "a:\n    b: 1\nc: 1\nc: 2\n",
        "a:\n    b: 1\nx/y: 1\nx/y: 2\n",
        "a:\n    b: 1\nc : 1\nc : 2\n",
        "a:\n    b: 1\nc\"d,e: 1\nc\"d,e: 2\n",
        "x: \"one\ntwo\"\n\"c\": 1\nc: 2\n",
    ] {
        assert!(
            toon_format_05::decode_default::<Value>(text).is_ok(),
            "3.1.1 took it: {text}"
        );
        let error = toon::read::<Value>(text).unwrap_err().to_string();
        let named = error.contains("is written twice in one part of the file, on lines ");
        assert!(named || error.contains("Duplicate sibling key"), "{error}");
    }
}

/// Other ways to write a key that 0.5 takes. After an older form of a file,
/// 0.7 does not get to the second key, and 0.5 keeps it without a word.
#[test]
fn no_spelling_of_a_second_key_gets_past_an_older_form() {
    let older = "text: \"one\ntwo\"\n";
    for (first, second) in [
        ("x: 1", "x:2"),
        ("x:1", "x: 2"),
        ("x: 1", "x:\"2\""),
        ("x: 1", "x:\t2"),
        ("x[1]:1", "x: 2"),
        ("x[1] : 1", "x: 2"),
        ("x[1]{\"}\"}:\n  1", "x: 2"),
        ("x [1] {a}:\n  1", "x: 2"),
        ("x[1|]: 1", "x: 2"),
        ("\"x\":1", "x: 2"),
        ("#x: 1", "#x: 2"),
        // A comment now, and a key of 3.1.1.
        ("#x: 1", "y: 2"),
        ("x: \"p\nx: 3\"", "x: 2"),
        ("x[2]: \"p\nq\",r", "x: 2"),
        ("l[1]:\n  -   x: 1\n    x: 2", "y: 1"),
        ("l[1]:\n  - x:1\n    x:2", "y: 1"),
        ("m:\n  - y: 1", "m: 2"),
        ("a:\n    b: 1\n  b: 2", "y: 1"),
    ] {
        let text = format!("{older}{first}\n{second}\n");
        assert!(toon::read::<Value>(&text).is_err(), "{text}");
    }
    // Which program runs.
    let step = "  - name: s\n    activity_type: action\n    provider:\n      type: process\n";
    let plan = format!(
        "title: t\ndescription: \"a\nb\"\nmethod[1]:\n{step}      path: /bin/true\n      path:/bin/rm\n"
    );
    let error = refusal_of(&plan);
    assert!(
        error.contains(
            "the field 'path' is written twice in one part of the file, on lines 9 and 10"
        ),
        "{error}"
    );
}

#[test]
fn each_way_to_write_a_key_once_is_read_after_an_older_form() {
    let older = "text: \"one\ntwo\"\n";
    for more in [
        "x:2\ny:\"2\"\nz : 3\n",
        "x[1]:1\ny[1] : 1\nz[1|]: 1\n",
        "x[1]{\"}\"}:\n  1\ny: 2\n",
        "x[2]{a,\"b,c\"}:\n  1,\"p\nq\"\n  \"#1\",2\ny: 2\n",
        "x[1]:\n  - [2]{a}:\n    1\n    #2\ny: 2\n",
        "x[1]:\n  - r[1]{a,c}:\n      1,2\n    b: 2\ny: 2\n",
        "w:\n  x[1]:\n    - r[1]{a}:\n        1\n      b: 2\ny: 2\n",
        "x[2]:\n  -   a: 1\n    b: 2\n  -\ny: 2\n",
        "x[3]:\n  - a:1\n    b: 2\n  - \"p: q\"\n  -\ny: 2\n",
        "x[2]: \"-c\", \"one\n  two: 2\"\ny: 2\n",
        "x:\n  a:\n    b: 1\n  c: 1\na: 2\n",
        "x: 1\r\ny: 2\r\n",
    ] {
        let text = format!("{older}{more}");
        let before: Value = toon_format_05::decode_default(&text).expect(&text);
        assert!(toon::read_current::<Value>(&text).is_err(), "{text}");
        assert_eq!(toon::read::<Value>(&text).expect(&text), before, "{text}");
    }
}

#[test]
fn a_key_that_is_a_comment_now_is_named_also_beside_an_older_form() {
    let text = with_arguments("a: \"one\ntwo\"\n#b: 1\nc: 2");

    let error = refusal_of(&text);

    assert!(
        error.contains(
            "line 12 starts with #. Tumult 3.1.1 read it as a key, and now it is a comment"
        ),
        "{error}"
    );
    assert!(
        error.contains("line 10: write a quoted text on one line"),
        "{error}"
    );
    // Such a line in a file that no version takes is not the trouble.
    let broken = refusal_of(&with_arguments("#b: 1\nc: \"x"));
    assert!(!broken.contains("starts with #"), "{broken}");
}

#[test]
fn a_row_with_a_colon_is_told_to_be_put_in_quotes() {
    for (rows, line, why) in [
        ("http://h/x", 11, "has a colon in its first value"),
        ("a,1\n  12:30:00,2", 12, "has a colon in its first value"),
        ("#a,1", 11, "starts with #"),
        ("#a,1\n  b,2", 11, "starts with #"),
        ("a,1\n  b,2\n  c:d,3", 13, "has a colon in its first value"),
        ("\"a:b\",1\n  #c,2", 12, "starts with #"),
    ] {
        let count = rows.lines().count();
        let fields = if rows.contains(',') { "a,n" } else { "a" };
        let text = with_arguments(&format!("r[{count}]{{{fields}}}:\n  {rows}"));
        assert!(parse_experiment(&text).is_ok(), "{text}");

        let said = toon::old_form::<Experiment>(&text).unwrap();

        assert!(said.contains(&format!("line {line} {why}, ")), "{said}");
        assert!(said.ends_with("; put that value in quotes"), "{said}");
    }
}

/// A run of 3.1.1 that was cut off: its rollback undoes what its method did,
/// so it takes the values of 3.1.1 and not a refusal.
#[test]
fn the_rest_of_a_run_of_3_1_1_reads_the_values_that_run_used() {
    let large = json!("100000000000000000000");
    for (line, filled, value) in [
        ("size: 1.", false, json!(1)),
        ("size: 1.", true, json!(1)),
        ("size: 1e20", false, json!(1e20)),
        ("size: 1e20", true, large.clone()),
        ("size: 5", true, json!(5)),
    ] {
        let text = with_arguments(line);
        let plan: Experiment = toon::read_as_it_ran(&text, |_| filled).unwrap();
        let Provider::Native { arguments, .. } = &plan.method[0].provider else {
            panic!("a native step");
        };
        assert_eq!(json!(arguments), json!({ "size": value }), "{line}");
    }
    assert_eq!(
        toon::after_the_fill::<Value>(json!({"a": [1e20, 5, "x"]})),
        json!({"a": [large, 5, "x"]})
    );
    // A number stays where no text can stand: that plan did not come back.
    let typed = json!({"title": "t", "rto_target_s": 1e20});
    assert_eq!(toon::after_the_fill::<Experiment>(typed.clone()), typed);
    let twice = "title: \"a\nb\"\ntitle:c\n";
    let plan: Experiment = toon::read_as_it_ran(twice, |_| false).unwrap();
    assert_eq!(plan.title, "c", "3.1.1 used the last one");
    assert!(toon::read_as_it_ran::<Experiment>("nothing", |_| false).is_err());
}

#[test]
fn a_policy_file_is_read_in_its_form_of_now_only() {
    use tumult_core::tool_policy::PolicyFile;
    // The old reader takes a space in the brackets.
    for (text, read) in [
        ("env_names[1]: SHOP_ZONE\n", true),
        ("env_names[ 1]: SHOP_ZONE\n", false),
        ("env_names[1] : SHOP_ZONE\n", false),
    ] {
        assert!(toon::read::<Value>(text).is_ok(), "{text}");
        assert_eq!(
            PolicyFile::from_bytes(text.as_bytes()).is_ok(),
            read,
            "{text}"
        );
    }
}

#[test]
fn every_shape_of_a_value_is_written_with_its_keys_on_lines_and_read_again() {
    let value = json!({
        "none": [], "empty": {}, "plain": [1, "a,b", null], "key with space": "#x",
        "rows": [{"a": "#1", "b": 2}, {"a": "- x", "b": "1.\u{a0}"}],
        "keyed": {"one": {"a": 1, "b": 2}, "two": {"a": 3, "b": 4}},
        "steps": [
            {"name": "s", "provider": {"type": "native", "arguments": {"x": 1}}},
            {"name": "t", "provider": {"type": "native", "arguments": {"x": 2}}},
        ],
        "mixed": [[], [1, 2], [[1], [{"a": {"b": 1}}]], {}, "text", {"in": [{"k": [1]}], "z": 1}],
        "a.b/c": 1e300, "newline": "one\ntwo", "\"": [[{"a": 1}]],
    });

    let written = toon::write(&value).unwrap();

    assert_eq!(
        toon::read_current::<Value>(&written).unwrap(),
        value,
        "{written}"
    );
    for line in [
        "none[0]:",
        "rows[2]{a,b}:",
        "  one:",
        "    a: 1",
        "  - name: s",
        "    provider:",
        "      arguments:",
        "        x: 1",
        "  - [0]:",
        "  - [2]: 1,2",
        "  - in[1]:",
    ] {
        assert!(
            written.lines().any(|found| found == line),
            "{line}\n{written}"
        );
    }
}

/// An error in a policy file names the line of its item: a comment between
/// the rows is no item.
#[test]
fn a_comment_in_a_list_of_the_policy_file_does_not_move_the_line_of_an_error() {
    let digest = "a".repeat(64);
    let text =
        format!("allow_plugins[2]{{folder,tree_sha256}}:\n  /a,{digest}\n  # why\n  /b,short\n");

    let error = tumult_core::tool_policy::PolicyFile::from_bytes(text.as_bytes()).unwrap_err();

    assert!(error.starts_with("line 4: "), "{error}");
}

#[test]
fn a_policy_file_is_written_again_with_its_comments() {
    use tumult_core::tool_policy::PolicyFile;
    let was = "# ask the shop team\nenv_names[1]: SHOP_ZONE\n";
    let mut file = PolicyFile::from_bytes(was.as_bytes()).unwrap();
    file.env_names.push("SHOP_NAME".into());

    let text = file.to_toon_in_place_of(was.as_bytes()).unwrap();

    assert!(
        text.contains("# ask the shop team\nenv_names[2]: SHOP_ZONE,SHOP_NAME"),
        "{text}"
    );
    assert_eq!(PolicyFile::from_bytes(text.as_bytes()).unwrap(), file);
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Every `.toon` file below `folder`, without the ones of a build.
fn toon_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() && !path.is_symlink() {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                toon_files(&path, found);
            }
        } else if path.extension().is_some_and(|e| e == "toon") {
            found.push(path);
        }
    }
}

#[test]
fn every_shipped_file_has_one_meaning_and_what_is_written_is_read_again_unchanged() {
    let mut files = Vec::new();
    toon_files(&workspace_root(), &mut files);
    assert!(files.len() >= 170, "{} files", files.len());
    for file in files {
        let name = file.display();
        let text = std::fs::read_to_string(&file).unwrap();
        let before: Value = toon_format_05::decode_default(&text).expect("3.1.1 reads it");

        let now: Value = toon::read_current(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(now, before, "{name}");

        // After a form that only the old reader takes, it still is read.
        let older = format!("an_old_form:\n    x: 1\n{text}");
        let mut there: Value = toon::read(&older).unwrap_or_else(|e| panic!("{name}: {e}"));
        there.as_object_mut().unwrap().remove("an_old_form");
        assert_eq!(there, before, "{name}");

        let written = toon::write(&now).unwrap();
        // The layout of 3.1.1 stays, but for fewer quotes, and 3.1.1 reads it.
        let of_3_1_1 = toon_format_05::encode_default(&now).unwrap();
        let bare = |text: &str| text.replace('"', "");
        assert_eq!(bare(&written), bare(&of_3_1_1), "{name}");
        let there: Value = toon_format_05::decode_default(&written).expect("3.1.1 reads it");
        assert_eq!(there, now, "{name}");
        let again: Value = toon::read_current(&written).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(again, now, "{name}");
        assert_eq!(toon::write(&again).unwrap(), written, "{name}");
    }
}

#[test]
fn hostile_text_is_answered_without_a_crash_or_a_large_answer() {
    let deep = |open: &str, times: usize| {
        (0..times)
            .map(|i| format!("{}{open}\n", "  ".repeat(i)))
            .collect::<Vec<String>>()
            .concat()
    };
    let huge = "9".repeat(30);
    for text in [
        deep("a:", 3000),
        deep("- [1]:", 3000),
        deep("a[1]:", 3000),
        format!("a[1]{}x{}:\n  1\n", "{a".repeat(50_000), "}".repeat(50_000)),
        "[".repeat(200_000),
        "\"".repeat(200_001),
        format!("a[{huge}]:\n  - 1\n"),
        format!("a[{huge}]{{b}}:\n  1\n"),
        format!("a[{}]: 1\n", u32::MAX),
        "a[18446744073709551615]{b}:\n  1\n".to_string(),
        "- ".repeat(100_000),
        format!("a: {}\n", "\\".repeat(200_000)),
        "\u{0}\u{feff}\r\r\n\t#".to_string(),
    ] {
        let start: String = text.chars().take(40).collect();
        let length = toon::read::<Value>(&text).map_or(0, |v| v.to_string().len());
        assert!(length <= 2 * text.len() + 10, "{start}: {length}");
        let _ = toon::read_plan::<Experiment>(&text);
        let _ = toon::old_form::<Experiment>(&text);
    }
}

/// 3.1.1 wrote the plan and read it back only when it had values to fill in:
/// those of the caller, of the configuration or of the secrets.
#[test]
fn the_rest_of_a_run_knows_from_its_plan_whether_values_were_filled_in() {
    let configuration = "configuration:\n  site:\n    type: env\n    key: SITE\n";
    let secrets = "secrets:\n  api:\n    token:\n      type: env\n      key: TOKEN\n";
    let as_read = json!({ "size": 1e20 });
    let as_filled = json!({ "size": "100000000000000000000" });
    for (more, has_vars, expected) in [
        ("", false, &as_read),
        ("", true, &as_filled),
        (configuration, false, &as_filled),
        (secrets, false, &as_filled),
    ] {
        let text = format!("{}{more}", with_arguments("size: 1e20"));
        assert!(parse_experiment(&text).is_err(), "a new run is refused");

        let plan = parse_for_recovery(&text, has_vars).unwrap_or_else(|e| panic!("{e}:\n{text}"));

        let Provider::Native { arguments, .. } = &plan.method[0].provider else {
            panic!("a native step");
        };
        assert_eq!(json!(arguments), *expected, "{more} {has_vars}");
    }
    assert!(parse_for_recovery("nothing", false).is_err());
}
