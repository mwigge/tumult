//! What a TOON text costs to read grows with its length, and not faster: a
//! short text must not take the memory or the time of the daemon. The tests
//! count each byte that is allocated and the time of the processor, so the
//! result is the same on a busy machine.
#![cfg(unix)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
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
            "a long name over short rows",
            rows(&format!("a[{n}]{{{}}}:", "n".repeat(n)), "  1", n),
        ),
        (
            "a name just short enough over short rows",
            rows(&format!("a[{n}]{{{}}}:", "n".repeat(60)), "  1", n),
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

#[test]
fn a_group_of_fields_and_too_long_names_are_refused_with_what_to_write() {
    let long = rows(
        &format!("k: 1\na[20000]{{{}}}:", "n".repeat(20_000)),
        "  1",
        20_000,
    );
    for (text, says) in [
        ("k: 1\na[1]{b{c}}:\n  1\n", "line 2 has a group of fields"),
        (
            "k: 1\na[1:]{b{c}}:\n  x: 1\n",
            "line 2 has a group of fields",
        ),
        (
            "k: 1\n\"a\"[1]{b,\"c}\"{d}}:\n  1,2\n",
            "line 2 has a group of fields",
        ),
        ("k: 1\na\\[1]{b{c}}:\n  1\n", "line 2 has a group of fields"),
        (long.as_str(), "the table on line 2 has too many rows"),
    ] {
        for error in [
            toon::read::<Value>(text).unwrap_err().to_string(),
            toon::read_plan::<Value>(text).unwrap_err().to_string(),
            PolicyFile::from_bytes(text.as_bytes()).unwrap_err(),
        ] {
            assert!(error.contains(says), "{error}");
            assert!(error.contains("`- name: value`"), "{error}");
        }
        assert_eq!(toon::old_form::<Value>(text), None);
    }
}

#[test]
fn braces_that_are_no_group_of_fields_are_read() {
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
        "\"a\\\"[1]{b{\":\n  c: 1\n",
        "a[2]: \"{{\",\"{a{b}}\"\n",
        "a[1]{\"b{\",\"{c\"}:\n  1,2\n",
        "a: \"\\\"[1]{b{c}}:\"\n",
        "a[1]{b}:\n  \"{x{y}}\"\nc[1]{d}:\n  2\n",
    ] {
        assert!(toon::read_current::<Value>(text).is_ok(), "{text}");
    }
}
