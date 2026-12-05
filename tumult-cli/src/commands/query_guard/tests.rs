//! Tests of the guard of `tumult analyze --query`: what it blanks, read
//! the way the tokenizer of `DuckDB` reads a query. The tests of
//! `tests/analyze_query.rs` run the same queries on a lake.

use super::*;

/// What the guard reads of `sql`, with its strings, names and comments
/// blanked.
fn blanked(sql: &str) -> String {
    blank_quoted(sql.as_bytes()).unwrap_or_else(|e| panic!("{sql}: {e}"))
}

#[test]
fn a_string_keeps_its_quotes_and_loses_its_words() {
    for (sql, words) in [
        ("SELECT 'load' AS x", "SELECT '    ' AS x"),
        ("SELECT 'it''s' AS x", "SELECT '     ' AS x"),
        ("SELECT '\u{e9}' AS x", "SELECT '  ' AS x"),
        // A string with a prefix keeps the prefix and its closing quote.
        ("SELECT x'4C', N'ab', b'1'", "SELECT x   ', N   ', b  '"),
    ] {
        assert_eq!(blanked(sql), words, "{sql}");
    }
}

#[test]
fn a_backslash_escapes_a_quote_only_in_an_e_string() {
    for (sql, words) in [
        ("SELECT 'a\\' AS load", "SELECT '  ' AS load"),
        ("SELECT E'a\\'b' AS x", "SELECT E     ' AS x"),
        ("SELECT e'a\\\\' AS load", "SELECT e    ' AS load"),
        // An `e` at the end of a word starts no E string.
        ("SELECT ae'a\\' AS load", "SELECT ae'  ' AS load"),
    ] {
        assert_eq!(blanked(sql), words, "{sql}");
    }
}

#[test]
fn a_quoted_name_keeps_its_quotes_and_loses_its_words() {
    assert_eq!(
        blanked("SELECT \"lo\"\"ad\", `x`, `a``b` FROM t"),
        "SELECT \"      \", ` `, `    ` FROM t"
    );
}

#[test]
fn a_semicolon_stays_in_a_string_and_in_a_comment() {
    assert_eq!(blanked("SELECT 'a;b'"), "SELECT ' ; '");
    assert_eq!(blanked("SELECT 1 -- a;b"), "SELECT 1     ; ");
    assert_eq!(blanked("SELECT $$lo;ad$$"), "SELECT $   ;   $");
}

#[test]
fn a_comment_is_blanked_whole_to_the_end_of_its_line_or_of_its_last_close() {
    for (sql, words) in [
        ("SELECT 1 -- load\nFROM t", "SELECT 1         FROM t"),
        ("SELECT 1 -- load\rFROM t", "SELECT 1         FROM t"),
        ("SELECT 1 -- load", "SELECT 1        "),
        (
            "SELECT 1 /* a /* load */ b */ AS n",
            "SELECT 1                      AS n",
        ),
        ("SELECT 1 /**/ AS load", "SELECT 1      AS load"),
        ("SELECT 1 /*/ load */ AS n", "SELECT 1             AS n"),
        ("SELECT 1 -/* load */ AS n", "SELECT 1 -           AS n"),
        // A `/` alone starts no comment.
        ("SELECT 4 / 2, 'load'", "SELECT 4 / 2, '    '"),
    ] {
        assert_eq!(blanked(sql), words, "{sql}");
    }
}

#[test]
fn a_dollar_string_ends_at_its_own_tag() {
    for (sql, words) in [
        ("SELECT $$load$$", "SELECT $      $"),
        ("SELECT $t_1$load$t_1$", "SELECT $            $"),
        ("SELECT $t$a$$b$t$ AS x", "SELECT $        $ AS x"),
        ("SELECT $$$load$$", "SELECT $       $"),
        ("SELECT x,$$load$$", "SELECT x,$      $"),
        ("SELECT $\u{100}$load$\u{100}$", "SELECT $          $"),
        // `$$` after a word is part of the word, and `$1` is a parameter.
        ("SELECT a$$, load, b$$", "SELECT a$$, load, b$$"),
        ("SELECT $1$ AS load $1$", "SELECT $1$ AS load $1$"),
        ("SELECT $a load$", "SELECT $a load$"),
        ("SELECT 1, $", "SELECT 1, $"),
        ("SELECT $1, 'x'", "SELECT $1, ' '"),
    ] {
        assert_eq!(blanked(sql), words, "{sql}");
    }
}

#[test]
fn a_string_after_a_number_starts_where_the_number_steps_back_to() {
    for (sql, words) in [
        // The number is `1`: `e'...'` is an E string.
        ("SELECT 1e'a\\'b'", "SELECT 1e     '"),
        ("1e'a\\'b'", "1e     '"),
        ("SELECT 1_0e'a\\'b'", "SELECT 1_0e     '"),
        ("SELECT 1.e5e'a\\'b'", "SELECT 1.e5e     '"),
        ("SELECT .5e5e'a\\'b'", "SELECT .5e5e     '"),
        ("SELECT 1e+.e5e'a\\'b'", "SELECT 1e+.e5e     '"),
        // The number is `1e5`, and a `$` after it starts a string.
        ("SELECT 1e5$$load$$", "SELECT 1e5$      $"),
        ("SELECT 1$$load$$", "SELECT 1$      $"),
        // A word comes after the number: `'...'` is a plain string.
        ("SELECT 1._0e'a\\' AS load", "SELECT 1._0e'  ' AS load"),
        ("SELECT 1_e5e'a\\' AS load", "SELECT 1_e5e'  ' AS load"),
        ("SELECT 1ee5e'a\\' AS load", "SELECT 1ee5e'  ' AS load"),
        ("SELECT .e5e'a\\' AS load", "SELECT .e5e'  ' AS load"),
        ("SELECT 12", "SELECT 12"),
    ] {
        assert_eq!(blanked(sql), words, "{sql}");
    }
}

#[test]
fn a_string_a_name_or_a_comment_that_is_not_closed_is_an_error() {
    for sql in [
        "SELECT 'load",
        "SELECT 'it''",
        "SELECT E'a\\'",
        "SELECT \"load",
        "SELECT 1 /* load",
        "SELECT 1 /* a /* load */",
        "SELECT 1 /*/",
        "SELECT $$load",
        "SELECT $t$load$x$",
    ] {
        let error = blank_quoted(sql.as_bytes()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the query has a string, a quoted name or a comment that is not closed",
            "{sql}"
        );
    }
}

#[test]
fn the_check_takes_a_guard_word_in_a_string_and_refuses_one_outside() {
    check_query("SELECT count(*) FROM probe_samples WHERE probe_name = 'load.p95'").unwrap();
    check_query("-- a note\nSELECT 1 AS \"set\"").unwrap();

    let error = check_query("SELECT 'a' AS x, 1 AS load").unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid input: query contains a forbidden keyword: LOAD"
    );
}

#[test]
fn the_check_refuses_a_unicode_space_anywhere() {
    for (sql, code) in [
        ("SELECT\u{a0}1", "00A0"),
        ("SELECT '\u{2007}'", "2007"),
        ("\u{feff}SELECT 1", "FEFF"),
    ] {
        let error = check_query(sql).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("the query holds a Unicode space (U+{code}); write it with plain spaces"),
            "{sql}"
        );
    }
}
