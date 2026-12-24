//! What a TOON text costs to read grows with its length, and not faster: a
//! short text must not take the memory or the time of the daemon. The tests
//! count each byte that is allocated and the time of the processor, so the
//! result is the same on a busy machine.
#![cfg(unix)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write as _;
use std::time::Duration;

use serde_json::Value;
use tumult_core::tool_policy::PolicyFile;
use tumult_core::toon;
use tumult_core::types::{Experiment, GameDay};

/// The allocator of the system, which counts for each thread.
struct Counted;

thread_local! {
    static HELD: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
    static TOTAL: Cell<usize> = const { Cell::new(0) };
}

fn note(size: isize) {
    let _ = HELD.try_with(|held| {
        held.set(held.get() + size);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(held.get())));
    });
    if let Ok(size) = usize::try_from(size) {
        let _ = TOTAL.try_with(|total| total.set(total.get() + size));
    }
}

fn signed(size: usize) -> isize {
    isize::try_from(size).unwrap_or(isize::MAX)
}

// SAFETY: each call goes to the allocator of the system as it came.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(signed(layout.size()));
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        note(-signed(layout.size()));
        System.dealloc(at, layout);
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

/// The time the processor gave to this thread.
fn processor_time() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a timespec of our own, and the call only writes it.
    #[allow(unsafe_code)]
    let said = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    assert_eq!(said, 0, "the clock of the thread");
    Duration::new(
        u64::try_from(time.tv_sec).unwrap(),
        u32::try_from(time.tv_nsec).unwrap(),
    )
}

/// What a piece of work took.
struct Cost {
    /// The most bytes it held at one time.
    held: usize,
    /// All the bytes it allocated.
    total: usize,
    time: Duration,
}

fn cost_of(work: impl FnOnce()) -> Cost {
    let before = HELD.with(Cell::get);
    PEAK.with(|peak| peak.set(before));
    TOTAL.with(|total| total.set(0));
    let from = processor_time();
    work();
    let time = processor_time().saturating_sub(from);
    let peak = PEAK.with(Cell::get) - before;
    Cost {
        held: usize::try_from(peak).unwrap_or(0),
        total: TOTAL.with(Cell::get),
        time,
    }
}

/// Every way a text gets to a reader, and the writer after it.
fn read_each_way(text: &str) {
    if let Ok(value) = toon::read::<Value>(text) {
        toon::write(&value).unwrap();
    }
    let _ = toon::read_plan::<Experiment>(text);
    let _ = toon::read_plan::<GameDay>(text);
    let _ = toon::read_plan::<Value>(text);
    let _ = toon::read_as_it_ran::<Value>(text, |_| true);
    let _ = toon::old_form::<Value>(text);
    let _ = PolicyFile::from_bytes(text.as_bytes());
}

fn rows(header: &str, row: &str, count: usize) -> String {
    format!("{header}\n{}", format!("{row}\n").repeat(count))
}

/// `head`, and then `count` lines that `line` makes.
fn rows_of(count: usize, line: impl Fn(usize) -> String, head: &str) -> String {
    let lines: Vec<String> = (0..count).map(line).collect();
    format!("{head}{}", lines.concat())
}

/// A text of each shape, about `n` lines or parts long. Each could cost more
/// than its length in one of the readers.
fn shapes(n: usize) -> Vec<(&'static str, String)> {
    let old = |text: String| format!("old:\n    x: 1\n{text}");
    let nested = |deep: usize| format!("{}x{}", "a{".repeat(deep), "}".repeat(deep));
    let names: Vec<String> = (0..n / 4).map(|i| format!("f{i}")).collect();
    let stairs = rows_of(200, |deep| format!("{}k{deep}:\n", "  ".repeat(deep)), "");
    vec![
        (
            "groups in the fields of a table",
            rows(&format!("a[{n}]{{{}}}:", nested(200)), "  1", n),
        ),
        (
            "a line of many texts that look like the names of a table",
            format!("a[{n}]: {}\n", vec!["\"]{a\""; n].join(",")),
        ),
        (
            "a long name over short rows",
            rows(&format!("a[{n}]{{{}}}:", "n".repeat(n)), "  1", n),
        ),
        (
            "a name just short enough over short rows",
            rows(&format!("a[{n}]{{{}}}:", "n".repeat(120)), "  1", n),
        ),
        (
            "a long name over short rows of an object",
            rows_of(
                n,
                |i| format!("  k{i}: 1\n"),
                &format!("a[{n}:]{{{}}}:\n", "n".repeat(n)),
            ),
        ),
        (
            "a long name over short rows, for the old reader",
            old(rows(&format!("a[{n}]{{{}}}:", "n".repeat(n)), "  1", n)),
        ),
        (
            "a long name over two lines, for the old reader",
            rows(&format!("a[{n}]{{\"{}\n{0}\"}}:", "n".repeat(n)), "  1", n),
        ),
        (
            "the same in comments, which the old reader takes for a table",
            rows(
                &format!("#a[{n}]{{x,\"{}\n#{0}\"}}:", "n".repeat(n)),
                "  #1,2",
                n,
            ),
        ),
        (
            "a table in comments",
            rows(&format!("#a[{n}]{{{}}}:", "n".repeat(n)), "  #1", n),
        ),
        (
            "a long name in a list of lists, for the old reader",
            rows(
                &format!("a[1]:\n  - [{n}]{{{}}}:", "n".repeat(n)),
                "    1",
                n,
            ),
        ),
        (
            "many fields and rows of one cell",
            rows(&format!("a[{n}]{{{}}}:", names.join(",")), "  1", n),
        ),
        (
            "many fields and one row",
            format!(
                "a[1]{{{}}}:\n  {}\n",
                names.join(","),
                vec!["1"; n / 4].join(",")
            ),
        ),
        ("many lists", rows_of(n, |i| format!("k{i}[2]: 1,2\n"), "")),
        (
            "many lists with a blank line between",
            rows_of(n, |i| format!("k{i}[2]: 1,2\n\n"), ""),
        ),
        (
            "many lists, for the old reader",
            old(rows_of(n, |i| format!("k{i}[2]: 1,2\n"), "")),
        ),
        ("blank lines", format!("a: 1\n{}b: 2\n", "\n".repeat(n))),
        ("comments", format!("a: 1\n{}b: 2\n", "# c\n".repeat(n))),
        (
            "a list of many items",
            rows(&format!("a[{n}]:"), "  - 1", n),
        ),
        (
            "a list of many objects",
            rows(&format!("a[{n}]:"), "  - b: 1\n    c: 2", n),
        ),
        ("a huge count", rows("a[99999999999999999999]:", "  - 1", n)),
        (
            "a huge count with fields",
            rows("a[4294967295]{b}:", "  1", n),
        ),
        ("stairs", stairs.repeat(n / 200)),
        (
            "lists in lists",
            rows_of(200, |deep| format!("{}- [1]:\n", "  ".repeat(deep)), ""),
        ),
        ("one long line", format!("a: {}\n", "x".repeat(n * 8))),
        (
            "one long quoted line",
            format!("a: \"{}\"\n", "\\n".repeat(n * 4)),
        ),
        (
            "a quote that never closes",
            format!("a: \"{}", "b: \\\"\n".repeat(n)),
        ),
        (
            "many quotes over two lines",
            rows_of(n, |i| format!("k{i}: \"a\nb\"\n"), ""),
        ),
        ("open brackets", "[".repeat(n * 8)),
        ("open braces", format!("a[1]{}", "{".repeat(n * 8))),
        ("colons", ":".repeat(n * 8)),
        ("hyphens", "- ".repeat(n * 4)),
        ("large numbers", rows_of(n, |i| format!("k{i}: 1e20\n"), "")),
    ]
}

/// What a reader may hold and what all of them may allocate for each byte of
/// a text. The highest measured here are 515 and 4,300.
const HELD_PER_BYTE: usize = 700;
const TOTAL_PER_BYTE: usize = 6_000;
/// A few objects and messages that do not grow with the text.
const FIXED: usize = 1 << 20;
/// For all the readers together, in a build with no optimizations. The highest
/// measured here is 15 microseconds.
const TIME_PER_BYTE: Duration = Duration::from_micros(100);

#[test]
fn the_cost_of_a_text_grows_with_its_length_and_not_faster() {
    for n in [2_000, 8_000] {
        for (name, text) in shapes(n) {
            let Cost { held, total, time } = cost_of(|| read_each_way(&text));
            let bytes = text.len();
            assert!(
                held <= FIXED + HELD_PER_BYTE * bytes,
                "{name}: held {held} for {bytes}"
            );
            assert!(
                total <= FIXED + TOTAL_PER_BYTE * bytes,
                "{name}: allocated {total} for {bytes}"
            );
            let most = TIME_PER_BYTE * u32::try_from(bytes).unwrap();
            assert!(time <= most, "{name}: {time:?} for {bytes}");
        }
    }
}

/// The reviewer of the reader measured 12 seconds for a plan of this size.
/// `text` read each way, and the most bytes that were held.
fn held_by(text: &str) -> usize {
    cost_of(|| read_each_way(text)).held
}

/// The rows of a table are counted whatever stands between them: the two
/// readers do not see the same lines as rows.
#[test]
fn no_line_between_a_header_and_its_rows_hides_them() {
    let n = 4_000;
    let name = "n".repeat(3 * n);
    let old = "q:\n    b: 1\n";
    let keyed = |first: &str| rows_of(n, |i| format!("  k{i}: 1\n"), first);
    let too_much: Vec<String> = [
        (
            "a comment",
            rows(&format!("a[{n}]{{{name}}}:\n#"), "  1", n),
        ),
        (
            "a comment, old",
            rows(&format!("{old}a[{n}]{{{name}}}:\n#"), "  1", n),
        ),
        (
            "a row like a header",
            rows(&format!("a[{n}]{{x,{name}}}:\n  1,{{:"), "  1,1", n - 1),
        ),
        (
            "a row like a header, old",
            rows(&format!("{old}a[{n}]{{x,{name}}}:"), "  1,{:", n),
        ),
        (
            "a keyed row like a header",
            keyed(&format!("a[{}:]{{{name}}}:\n  k: {{:\n", n + 1)),
        ),
        (
            "rows of an odd space",
            rows(&format!("a[{n}]{{{name}}}:"), "  \u{a0}", n),
        ),
        (
            "rows of an odd space, old",
            rows(&format!("{old}a[{n}]{{x,{name}}}:"), "  1,\u{a0}", n),
        ),
        (
            "a group of fields",
            rows(
                &format!("a[{n}]{{{}x{}}}:", "a{".repeat(60), "}".repeat(60)),
                "  1",
                n,
            ),
        ),
    ]
    .into_iter()
    .filter_map(|(what, text)| {
        let held = held_by(&text);
        let most = 4 * FIXED + HELD_PER_BYTE * text.len();
        (held > most).then(|| format!("{what}: held {held} for {}", text.len()))
    })
    .collect();
    assert!(too_much.is_empty(), "{}", too_much.join("\n"));
}

/// A generator of numbers that gives the same ones in each run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % most
    }

    fn one_of<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }
}

/// Lines that one of the readers may take for a row, a header, or nothing.
fn mixed(numbers: &mut Numbers) -> String {
    let long = "n".repeat(1_500 + numbers.below(3_000));
    let count = 500 + numbers.below(1_500);
    let name = match numbers.below(8) {
        0 => format!("\"{long}\""),
        1 => format!("x,{long}"),
        2 => format!("x,\"{long}\\\"}}:\""),
        3 => format!("\"n\n{long}\""),
        4 => format!("x\"y,\"n\nq[1]{{w{long}\",z"),
        5 => format!("b{{{long}}}"),
        6 => format!("x,\"b{{\",{long}"),
        _ => long,
    };
    let row = numbers.one_of(&[
        "  1",
        "  1,1",
        "  1,{:",
        "  \u{a0}",
        "  1,\u{a0}",
        "    1",
        "      1",
        "  1,1,1",
        "  #1",
        "  \"\"",
        "  - 1",
    ]);
    let odd = [
        "#",
        "# a[1]{b}:",
        "  #",
        "  1,{:",
        "  {:",
        "  a[1]{b}:",
        "\u{a0}",
        "  \u{a0}",
        "  \u{2028}{:",
        "\r",
        "  ",
        "",
        "\t{:",
        "b: 1",
        "  k: {:",
        "  1,\"{:\"",
        "\u{feff}",
        "a[0]{b}:",
    ];
    let mut text = numbers
        .one_of(&[
            "",
            "",
            "q:\n    b: 1\n",
            "q: \"a\nb\"\n",
            "#\n",
            "l[1]:\n  - ",
        ])
        .to_string();
    let end = numbers.one_of(&[":", ":", ":", ": ", " :", ":\r", ":\u{a0}"]);
    let gap = numbers.one_of(&["", "", "", " ", "\u{a0}"]);
    let form = numbers.one_of(&["", "", "|", ":"]);
    writeln!(text, "a[{count}{form}]{gap}{{{name}}}{end}").unwrap();
    let often = [0, 0, 1, 3, 40][numbers.below(5)];
    for at in 0..count {
        let first = at == 0 && numbers.below(2) == 0;
        if first || (often > 0 && numbers.below(100) < often) {
            text.push_str(numbers.one_of(&odd));
            text.push('\n');
        }
        if form == ":" {
            writeln!(text, "  k{at}: 1").unwrap();
        } else {
            text.push_str(row);
            text.push('\n');
        }
    }
    text
}

#[test]
fn no_mix_of_headers_rows_and_odd_lines_costs_more_than_its_length() {
    let mut numbers = Numbers(0x9e37_79b9_7f4a_7c15);
    let (mut old, mut new, mut read) = (0, 0, 0);
    for case in 0..2_500 {
        let text = mixed(&mut numbers);
        let held = held_by(&text);
        let start: String = text.chars().take(80).collect();
        assert!(
            held <= 4 * FIXED + HELD_PER_BYTE * text.len(),
            "case {case}, {start:?}: held {held} for {}",
            text.len()
        );
        // The mixes are only of use when the readers take some of them.
        let small = text.replace(&"n".repeat(1_000), "");
        old += usize::from(toon_format_05::decode_default::<Value>(&small).is_ok());
        new += usize::from(toon_format::decode_default::<Value>(&small).is_ok());
        read += usize::from(toon::read::<Value>(&small).is_ok());
    }
    assert!(
        old > 20 && new > 20 && read > 20,
        "taken by 0.5 {old}, by 0.7 {new}, read {read}"
    );
}

/// What Tumult writes, and what a person writes by hand, near the limit of
/// each way in: wide tables, and many short lines.
#[test]
fn an_honest_file_of_any_size_is_read() {
    let header = "probe_samples[N]{probe,phase,ts_ns,duration_ms,ok,status_code,response_bytes,retries,target}:";
    for bytes in [64_000, 250_000, 1_000_000] {
        let rows = bytes / 60;
        let row = "  \"orders-answer\",during,1794852772197197422,49,true,200,512,0,shop";
        let journal = rows_of(
            rows,
            |_| format!("{row}\n"),
            &format!("{}\n", header.replace('N', &rows.to_string())),
        );
        assert!(
            toon::read::<Value>(&journal).is_ok(),
            "a journal of {}",
            journal.len()
        );

        // A load file: one table, and a list with one number on each line.
        let items = bytes / 8;
        let load = rows_of(
            items,
            |i| format!("  - {}\n", i % 100),
            &format!("steps[{items}]:\n"),
        );
        let load = format!(
            "t[1]{{{}}}:\n  1,2,3,4\n{load}",
            "a_long_name_of_a_field,and_another_long_name,a_third_name_of_it,x"
        );
        assert!(
            toon::read_plan::<Value>(&load).is_ok(),
            "a load file of {}",
            load.len()
        );
    }
}

#[test]
fn a_large_plan_is_read_in_seconds_and_not_in_minutes() {
    let text = rows_of(
        12_000,
        |i| format!("        a{i}[2]: 1,2\n"),
        "title: t\nmethod[1]:\n  - name: s\n    activity_type: action\n    provider:\n      type: \
         native\n      plugin: p\n      function: f\n      arguments:\n        note: \"a\u{a0}b\"\n",
    );
    assert!(text.len() > 250_000, "{}", text.len());

    let cost = cost_of(|| {
        tumult_core::engine::parse_experiment(&text).unwrap();
    });

    let most = TIME_PER_BYTE * u32::try_from(text.len()).unwrap() / 5;
    assert!(cost.time <= most, "{:?} for {}", cost.time, text.len());
}

/// A long text without quotes can look like the names of a table.
#[test]
fn a_long_text_that_looks_like_names_is_told_to_be_put_in_quotes() {
    let list = "  - ok\n".repeat(1000);
    let text = format!("note: {}{{x}}:\nitems[1000]:\n{list}", "n".repeat(2000));
    let refused = toon::read::<Value>(&text).unwrap_err().to_string();
    assert!(refused.contains("line 1 "), "{refused}");
    assert!(refused.contains("put it in quotes"), "{refused}");
    let quoted = format!("note: \"{}{{x}}:\"\nitems[1000]:\n{list}", "n".repeat(2000));
    toon::read::<Value>(&quoted).unwrap();
}

#[test]
fn names_that_are_too_long_for_the_rows_are_refused_with_what_to_write() {
    let long = rows(
        &format!("k: 1\na[20000]{{{}}}:", "n".repeat(20_000)),
        "  1",
        20_000,
    );
    let groups = format!(
        "k: 1\na[20000]{{{}x{}}}:",
        "a{".repeat(200),
        "}".repeat(200)
    );
    for text in [long, rows(&groups, "  1", 20_000)] {
        for error in [
            toon::read::<Value>(&text).unwrap_err().to_string(),
            toon::read_plan::<Value>(&text).unwrap_err().to_string(),
            PolicyFile::from_bytes(text.as_bytes()).unwrap_err(),
        ] {
            assert!(
                error.starts_with("line 2 has the field names of a table"),
                "{error}"
            );
            assert!(error.contains("20002 lines"), "{error}");
            assert!(error.contains("`- name: value`"), "{error}");
        }
        assert_eq!(toon::old_form::<Value>(&text), None);
    }
}

/// A row has to fill each field, so names cost no more rows than are written.
#[test]
fn a_row_with_less_cells_than_fields_is_refused_by_both_readers() {
    for text in ["a[1]{b,c}:\n  1\n", "a[1:]{b,c}:\n  k: 1\n"] {
        assert!(
            toon_format::decode_default::<Value>(text).is_err(),
            "{text}"
        );
        assert!(
            toon_format_05::decode_default::<Value>(text).is_err(),
            "{text}"
        );
    }
}

/// The bound counts names on one line. 0.5 takes them over more lines, and is
/// then not asked, whatever stands around them.
#[test]
fn a_name_over_two_lines_is_never_given_to_the_old_reader() {
    for names in [
        "\"n\nm\"",
        "b,\"n\nm\"",
        "b|\"n\nm\"",
        "b\"c, \"n\nm\"",
        "\"b\", \"n\nm\"",
        "\"]{\",\"n\nq[1]{m\"",
        "b|\"c,\"n\nm\"",
        "\"b\\\"\",\"n\nm\"",
    ] {
        let by = if names.starts_with("b|\"n") { "|" } else { "" };
        let count = if names.contains(',') || by == "|" {
            "1,1"
        } else {
            "1"
        };
        let count = if by == "|" { "1|1" } else { count };
        let text = format!("q:\n    z: 1\na[1{by}]{{{names}}}:\n  {count}\n");
        assert!(
            toon_format_05::decode_default::<Value>(&text).is_ok(),
            "3.1.1 took it: {text}"
        );
        assert!(toon::read::<Value>(&text).is_err(), "{text}");
    }
}

#[test]
fn braces_in_a_file_of_a_normal_size_are_read() {
    // A long first line of an item with many lines below it is no table.
    let long = format!(
        "a[1]:\n  - b: \"{{{}}}\"\n{}",
        "x".repeat(5_000),
        rows_of(500, |i| format!("    k{i}: 1\n"), "")
    );
    assert!(toon::read_current::<Value>(&long).is_ok());
    // A small table may have long names over short cells.
    let small = rows(&format!("a[400]{{{}}}:", "n".repeat(100)), "  1", 400);
    assert!(toon::read_current::<Value>(&small).is_ok());
    // The keys after a table are none of its rows.
    let after = format!("a[1]{{{}}}:\n  1\n", "n".repeat(3_000));
    let after = rows_of(100, |i| format!("k{i}: 1\n"), &after);
    assert!(toon::read_current::<Value>(&after).is_ok());
    for text in [
        "a: \"[1]{b{c}}:\"\n",
        "a: x[1]{b{c}}\n",
        "a[1]{b{c}}:\n  1\n",
        "# note a[1]{b{c}}:\na: 1\n",
        "\"a\\\"[1]{b{\":\n  c: 1\n",
        "a[2]: \"{{\",\"{a{b}}\"\n",
        "a[1]{\"b{\",\"{c\"}:\n  1,2\n",
        "a: \"\\\"[1]{b{c}}:\"\n",
        "a[1]{b}:\n  \"{x{y}}\"\nc[1]{d}:\n  2\n",
    ] {
        assert!(toon::read_current::<Value>(text).is_ok(), "{text}");
    }
}
