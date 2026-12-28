//! The people in the text of an incident. Tumult keeps nobody's name or
//! e-mail address: the names that the tool itself gives, such as the one of
//! the person who took the incident, and every e-mail address leave the text
//! before anything else sees it. A name that only stands in the text can not
//! be known as one.

use tumult_graph::hidden::{is_blank, is_hidden};

/// What stands in the place of a name.
const SOMEBODY: &str = "(a person)";

/// What stands in the place of an e-mail address.
const SOME_ADDRESS: &str = "(an e-mail address)";

/// The shortest name that is looked for, in characters. A shorter one could
/// be a part of any word.
const SHORTEST_NAME: usize = 3;

/// `text` with its lines, with no character that a reader can not see, and
/// with none of `people` and no e-mail address in it.
pub(crate) fn without_people(text: &str, people: &[String]) -> String {
    let mut text = without_addresses(&shown(text));
    let mut names: Vec<String> = people
        .iter()
        .map(|name| shown(name).trim().to_owned())
        .filter(|name| name.chars().count() >= SHORTEST_NAME)
        .collect();
    // A name can hold another one: the longest goes first.
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    for name in &names {
        text = without_name(&text, name);
    }
    text
}

/// `text` with only what a reader can see. A line stays a line.
fn shown(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\n' => Some('\n'),
            c if !is_hidden(c) => Some(c),
            c if is_blank(c) => Some(' '),
            _ => None,
        })
        .collect()
}

/// `text` with [`SOMEBODY`] for each `name` that is no part of a longer word.
fn without_name(text: &str, name: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(name) {
        let (before, after) = (&rest[..at], &rest[at + name.len()..]);
        let is_part = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        // What went out before ends in what stood before `rest`.
        let last = before
            .chars()
            .next_back()
            .or_else(|| out.chars().next_back());
        out.push_str(before);
        if is_part(last) || is_part(after.chars().next()) {
            out.push_str(name);
        } else {
            out.push_str(SOMEBODY);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `text` with [`SOME_ADDRESS`] for each e-mail address.
fn without_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    for c in text.chars().chain([' ']) {
        if c.is_alphanumeric() || "@.!#$%&'*+-/=?^_`{|}~".contains(c) {
            word.push(c);
            continue;
        }
        out.push_str(&without_address(&word));
        word.clear();
        out.push(c);
    }
    // The space that ended the last word.
    out.pop();
    out
}

/// `word`, a run of characters that an address may have, without the address
/// in it. What only stands around the address, such as `**` or a dot at the
/// end of a sentence, stays.
fn without_address(word: &str) -> String {
    let is_around = |c: char| !c.is_alphanumeric();
    let inner = word.trim_matches(is_around);
    let is_address = inner
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'));
    if !is_address {
        return word.to_owned();
    }
    word.replacen(inner, SOME_ADDRESS, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(text: &str, people: &[&str]) -> String {
        let people: Vec<String> = people.iter().map(|name| (*name).to_owned()).collect();
        without_people(text, &people)
    }

    #[test]
    fn a_name_goes_wherever_it_stands_as_a_whole() {
        let people = ["Ada Example", "Bo Sample", "Ada Example Jones"];
        for (text, clean) in [
            ("Ada Example", "(a person)"),
            ("Ada Example, Bo Sample.", "(a person), (a person)."),
            ("@Ada Example's fix", "@(a person)'s fix"),
            ("Ada Example Jones", "(a person)"),
            ("Ada\u{200b} Example", "(a person)"),
            ("Ada Examples", "Ada Examples"),
            ("NAda Example", "NAda Example"),
            ("Ada ExampleAda Example", "Ada ExampleAda Example"),
            ("nobody", "nobody"),
            ("", ""),
        ] {
            assert_eq!(told(text, &people), clean, "{text}");
        }
    }

    #[test]
    fn a_name_of_two_characters_is_not_looked_for() {
        assert_eq!(
            told("Bo is a bot. Boe too", &["Bo", "Boe"]),
            "Bo is a bot. (a person) too"
        );
        assert_eq!(told("a b", &["", " "]), "a b");
    }

    #[test]
    fn an_address_goes_and_what_stands_around_it_stays() {
        for (text, clean) in [
            ("ask ada@example.com.", "ask (an e-mail address)."),
            ("**ada.b+c@mail.example.com**", "**(an e-mail address)**"),
            (
                "<ada@example.com>\nbo@example.org",
                "<(an e-mail address)>\n(an e-mail address)",
            ),
            ("\u{e5}sa@ex\u{e4}mple.se", "(an e-mail address)"),
            ("mailto:ada@example.com", "mailto:(an e-mail address)"),
            ("ada\u{200d}@example.com", "(an e-mail address)"),
            ("99.9% @ 10.00", "99.9% @ 10.00"),
            ("@ada and shop@localhost", "@ada and shop@localhost"),
        ] {
            assert_eq!(told(text, &[]), clean, "{text}");
        }
    }

    #[test]
    fn a_line_stays_a_line_and_what_nobody_sees_goes() {
        assert_eq!(told("# A\r\n\n- b\tc\u{202e}\u{1b}", &[]), "# A \n\n- b c ");
    }
}
