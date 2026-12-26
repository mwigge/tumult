//! Each function of a native plugin declares every argument it reads, and
//! reads every argument it declares, so the judge, which refuses a name a
//! function does not declare, and the tool read the same names.
//!
//! This is a text match over the source of each executor, not a parser.
//! The code of a function is its arm of the `match function` in `execute`,
//! with the functions of the same file that the arm calls, and theirs in
//! turn. A read is a call of one of the readers below with the name as a
//! literal. What it can not see:
//! - a name built at run time, or passed through a variable to a reader;
//! - a read in another file, or behind a trait or a function pointer;
//! - a read in a function of the same name as one the arm calls, which it
//!   counts for that arm too.
//!
//! Reads in `execute` before its `match function` would belong to no one
//! function, so the test refuses them.

use std::collections::{BTreeMap, BTreeSet};

/// The source of the executor of each native plugin that reads its
/// arguments by name, without its tests.
const SOURCES: [(&str, &str); 5] = [
    (
        "tumult-cloud",
        include_str!("../../tumult-cloud/src/native.rs"),
    ),
    ("tumult-ssh", include_str!("../../tumult-ssh/src/native.rs")),
    (
        "tumult-kubernetes",
        include_str!("../../tumult-kubernetes/src/native.rs"),
    ),
    ("tumult-net", include_str!("../../tumult-net/src/native.rs")),
    (
        "tumult-windows",
        include_str!("../../tumult-windows/src/native.rs"),
    ),
];

/// The spans of the functions of a file, by name.
type Bodies = BTreeMap<String, Vec<(usize, usize)>>;

/// The source without its tests.
fn code_of(source: &str) -> &str {
    source
        .split("#[cfg(test)]\nmod tests")
        .next()
        .unwrap_or_default()
}

/// `code` with the text of each comment, string and character literal
/// blanked, at the same offsets, so a brace in one counts for nothing.
fn blanked(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut out = bytes.to_vec();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let after = |skip: usize, close: &[u8]| {
            at + skip
                + rest[skip..]
                    .windows(close.len())
                    .position(|w| w == close)
                    .map_or(rest.len() - skip, |found| found + close.len())
        };
        let end = if rest.starts_with(b"//") {
            after(2, b"\n") - 1
        } else if rest.starts_with(b"/*") {
            after(2, b"*/")
        } else if rest.starts_with(b"r#\"") {
            after(3, b"\"#")
        } else if rest[0] == b'"' {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            end + 1
        } else if rest[0] == b'\'' && (rest.get(2) == Some(&b'\'') || rest.get(1) == Some(&b'\\')) {
            after(2, b"'")
        } else {
            at += 1;
            continue;
        };
        let end = end.min(bytes.len());
        for byte in &mut out[at..end] {
            if *byte != b'\n' && byte.is_ascii() {
                *byte = b' ';
            }
        }
        at = end;
    }
    String::from_utf8(out).expect("only ASCII bytes were changed")
}

/// The offset after the brace that closes the one at `open` of `blank`.
fn closing(blank: &str, open: usize) -> usize {
    let mut depth = 0;
    for (at, byte) in blank.bytes().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    panic!("no closing brace");
}

/// The body of each function of the blanked code `blank`, by name.
fn functions(blank: &str) -> Bodies {
    let definition = regex_lite::Regex::new(r"\bfn\s+(\w+)\b[^{;]*\{").expect("a pattern");
    let mut bodies = Bodies::new();
    for found in definition.captures_iter(blank) {
        let open = found.get(0).expect("a match").end() - 1;
        bodies
            .entry(found[1].to_string())
            .or_default()
            .push((open, closing(blank, open)));
    }
    bodies
}

/// The names the span `start..end` of `code` reads with the readers of the
/// arguments of a step, but not in a comment or a string: where `blank`,
/// the blanked code, still has the reader.
fn names_read(code: &str, blank: &str, start: usize, end: usize) -> BTreeSet<String> {
    let reads = regex_lite::Regex::new(
        r#"(?:\barg_str|\barg_opt_str|\barg_float|\barg_addr|\bseconds_of|\bas_ms|\bas_usize|\bas_prob|\barg_num(?:::<\w+>)?|\barg_num_or_digits(?:::<\w+>)?|\bargs\.get)\(\s*(?:args,\s*)?"([a-z_0-9]+)""#,
    )
    .expect("a pattern");
    reads
        .captures_iter(&code[start..end])
        .filter(|found| {
            let at = start + found.get(0).expect("a match").start();
            blank.as_bytes()[at] == code.as_bytes()[at]
        })
        .map(|found| found[1].to_string())
        .collect()
}

/// The names read by the span `span` of `code` and by each function of the
/// file it calls, and theirs in turn.
fn reads_from(code: &str, blank: &str, bodies: &Bodies, span: (usize, usize)) -> BTreeSet<String> {
    let call = regex_lite::Regex::new(r"\b(\w+)\s*(?:::<[^>]*>)?\s*\(").expect("a pattern");
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut spans = vec![span];
    let mut read = BTreeSet::new();
    while let Some((start, end)) = spans.pop() {
        read.extend(names_read(code, blank, start, end));
        for found in call.captures_iter(&blank[start..end]) {
            let name = &found[1];
            if name == "execute" || seen.contains(name) {
                continue;
            }
            if let Some(found_bodies) = bodies.get(name) {
                seen.insert(name.to_string());
                spans.extend(found_bodies.iter().copied());
            }
        }
    }
    read
}

/// An arm of the `match function` of `execute`: the functions it is for,
/// and its span.
type Arm = (Vec<String>, (usize, usize));

/// The arms of the `match function` of `execute`, or of the `run` it hands a
/// step to, and the span of that function before the match.
fn arms(code: &str, blank: &str, bodies: &Bodies) -> (Vec<Arm>, (usize, usize)) {
    let (open, close) = ["execute", "run"]
        .iter()
        .filter_map(|name| bodies.get(*name))
        .flatten()
        .copied()
        .find(|(open, close)| blank[*open..*close].contains("match function {"))
        .expect("a function that matches the function");
    let start = blank[open..close]
        .find("match function {")
        .map(|at| open + at)
        .expect("execute has a match function");
    let match_open = start + "match function ".len();
    let match_close = closing(blank, match_open);
    let constants: BTreeMap<String, String> =
        regex_lite::Regex::new(r#"const\s+([A-Z_]+)\s*:\s*&str\s*=\s*"([a-z_0-9]+)""#)
            .expect("a pattern")
            .captures_iter(code)
            .map(|found| (found[1].to_string(), found[2].to_string()))
            .collect();
    let head = regex_lite::Regex::new(
        r#"(?m)^\s*((?:"[a-z_0-9]+"|[A-Z_]+|_)(?:\s*\|\s*(?:"[a-z_0-9]+"|[A-Z_]+))*)\s*=>"#,
    )
    .expect("a pattern");
    // An arm head is at the first depth of the match.
    let depth_at = |at: usize| {
        blank.as_bytes()[match_open..at]
            .iter()
            .fold(0_i32, |depth, byte| match byte {
                b'{' => depth + 1,
                b'}' => depth - 1,
                _ => depth,
            })
    };
    let heads: Vec<(usize, Vec<String>)> = head
        .captures_iter(&code[match_open..match_close])
        .map(|found| {
            let whole = found.get(0).expect("a match");
            let names = found[1]
                .split('|')
                .map(str::trim)
                .filter(|name| *name != "_")
                .map(|name| {
                    constants
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| name.trim_matches('"').to_string())
                })
                .collect();
            (match_open + whole.start(), names)
        })
        .filter(|(at, _)| depth_at(*at) == 1)
        .collect();
    let arms = heads
        .iter()
        .enumerate()
        .map(|(n, (at, names))| {
            let end = heads.get(n + 1).map_or(match_close, |next| next.0);
            (names.clone(), (*at, end))
        })
        .collect();
    (arms, (open, start))
}

#[test]
fn each_native_function_reads_the_names_it_declares_and_no_other() {
    let registry = tumult_exec::native_registry();
    for (plugin, source) in SOURCES {
        let native = registry.get(plugin).expect("a registered plugin");
        let code = code_of(source);
        let blank = blanked(code);
        let bodies = functions(&blank);
        let (arms, before) = arms(code, &blank, &bodies);
        assert_eq!(
            reads_from(code, &blank, &bodies, before),
            BTreeSet::new(),
            "{plugin}: execute reads before its match, for no one function"
        );
        for function in native.functions() {
            let read: BTreeSet<String> = arms
                .iter()
                .filter(|(names, _)| names.iter().any(|name| name == function))
                .flat_map(|(_, span)| reads_from(code, &blank, &bodies, *span))
                .collect();
            let declared: BTreeSet<String> = native
                .arguments(function)
                .iter()
                .map(|argument| argument.name.to_string())
                .collect();
            assert!(!read.is_empty(), "{plugin}::{function}: no read found");
            assert_eq!(
                read, declared,
                "{plugin}::{function}: the names read and declared"
            );
            for (target, _) in native.targets(function) {
                assert!(
                    declared.contains(*target),
                    "{plugin}::{function} does not declare its target {target}"
                );
            }
        }
    }
}

#[test]
fn the_walk_sees_an_arm_and_its_helpers_and_no_comment_or_string() {
    let code = r#"
const RUN: &str = "run";
fn execute(function: &str, args: &NativeArgs) {
    // arg_str(args, "in_a_comment") {
    let _ = "{ arg_str(args, \"in_a_string\") }";
    match function {
        "a" | "b" => {
            let _ = arg_str(args, "x");
            helper(args)
        }
        RUN => other(args),
        _ => '}',
    }
}
fn helper(args: &NativeArgs) { let _ = arg_num::<u32>(args, "y"); deeper(args) }
fn deeper(args: &NativeArgs) { let _ = arg_opt_str(args, "z"); }
fn other(args: &NativeArgs) { let _ = arg_float(args, "w"); }
"#;
    let blank = blanked(code);
    let bodies = functions(&blank);
    let (arms, before) = arms(code, &blank, &bodies);
    assert!(reads_from(code, &blank, &bodies, before).is_empty());
    let reads: Vec<(Vec<String>, BTreeSet<String>)> = arms
        .iter()
        .map(|(names, span)| (names.clone(), reads_from(code, &blank, &bodies, *span)))
        .collect();
    let set = |names: &[&str]| names.iter().map(|n| (*n).to_string()).collect();
    assert_eq!(
        reads,
        [
            (
                vec!["a".to_string(), "b".to_string()],
                set(&["x", "y", "z"])
            ),
            (vec!["run".to_string()], set(&["w"])),
            (Vec::new(), set(&[])),
        ]
    );
}
