//! Why an experiment file cannot be read, in words for the person who wrote
//! it. The decoder speaks of its own types and names no line for a wrong
//! field, so the line is looked up in the text of the file.

use crate::near::{did_you_mean, unknown_name};

/// What `reason`, the text of the decoder for the file `toon`, means to the
/// person who wrote the file. The words of the decoder come last when no
/// plainer ones are known.
pub(super) fn plain_words(toon: &str, reason: &str) -> String {
    let said = reason
        .strip_prefix("Deserialization error: ")
        .unwrap_or(reason);
    unknown_field(toon, said)
        .or_else(|| unknown_value(toon, said))
        .or_else(|| missing_field(said))
        .or_else(|| broken_line(said))
        .unwrap_or_else(|| other(said))
}

fn unknown_field(toon: &str, said: &str) -> Option<String> {
    let (field, known) = unknown_name(said, "unknown field `")?;
    let place = place_of(toon, |line| {
        key_of(line).is_some_and(|key| key.trim_matches('"') == field)
    });
    Some(format!(
        "the experiment has a field that Tumult does not know: '{field}'{place}. {}The fields it \
         can have there: {}",
        did_you_mean(field, known.iter().copied()),
        known.join(", ")
    ))
}

fn unknown_value(toon: &str, said: &str) -> Option<String> {
    let (value, known) = unknown_name(said, "unknown variant `")?;
    let place = place_of(toon, |line| {
        line.split_once(": ")
            .is_some_and(|(_, written)| written.trim().trim_matches('"') == value)
    });
    Some(format!(
        "the experiment has a value that Tumult does not know: '{value}'{place}. {}The values it \
         can have there: {}",
        did_you_mean(value, known.iter().copied()),
        known.join(", ")
    ))
}

fn missing_field(said: &str) -> Option<String> {
    let field = said.strip_prefix("missing field `")?.strip_suffix('`')?;
    Some(format!(
        "a part of the experiment has no '{field}', and it needs one. Add it. The page Experiment \
         format of the docs shows each part: https://tumult.rs/guides/experiment-format.html"
    ))
}

fn broken_line(said: &str) -> Option<String> {
    let rest = said.strip_prefix("Parse error at line ")?;
    let line: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some(format!(
        "line {line} does not fit the lines before it. Look at two things. The spaces at the \
         start of a line: each level is two spaces deeper. The number in brackets, as in \
         method[3]: it is the number of items below it. The reader of the file says: {said}"
    ))
}

fn other(said: &str) -> String {
    if said.ends_with("expected struct Experiment") {
        return "this is not an experiment: a first line such as 'title: My first test' is \
                missing. An example of a whole file: \
                https://tumult.rs/get-started/first-experiment.html"
            .to_string();
    }
    format!("the text of the experiment cannot be read. The reader of the file says: {said}")
}

/// Where `is_it` first holds in `toon`: ` (line 3)`, or ` (first on line 3)`
/// when more lines are like it. Nothing when no line is.
fn place_of(toon: &str, is_it: impl Fn(&str) -> bool) -> String {
    let mut lines = toon
        .lines()
        .enumerate()
        .filter(|(_, line)| is_it(line))
        .map(|(at, _)| at + 1);
    match (lines.next(), lines.next()) {
        (None, _) => String::new(),
        (Some(line), None) => format!(" (line {line})"),
        (Some(line), Some(_)) => format!(" (first on line {line})"),
    }
}

/// The key of a `key: value`, `key[3]:` or `- key: value` line.
fn key_of(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let line = line.strip_prefix("- ").unwrap_or(line);
    let end = line.find([':', '['])?;
    Some(&line[..end])
}

#[cfg(test)]
mod tests {
    use crate::engine::parse_experiment;

    const STEP: &str = "title: Check my shop\nmethod[1]:\n  - name: look\n    activity_type: \
                        probe\n    provider:\n      type: process\n      path: \"true\"\n";

    /// What a person reads for the file `toon`.
    fn said(toon: &str) -> String {
        parse_experiment(toon).unwrap_err().to_string()
    }

    #[test]
    fn a_wrong_field_is_named_with_its_line_and_the_field_it_was_meant_to_be() {
        let text = said(&STEP.replace("method[1]", "methods[1]"));

        assert!(
            text.starts_with(
                "the experiment has a field that Tumult does not know: 'methods' (line 2). Did \
                 you mean 'method'? The fields it can have there: version, title, "
            ),
            "{text}"
        );
    }

    #[test]
    fn a_wrong_field_of_many_steps_is_told_on_its_first_line() {
        let two = "title: t\nmethod[2]:\n  - name: a\n    activity_typ: probe\n  - name: b\n    \
                   activity_typ: probe\n";
        let text = said(two);

        assert!(
            text.contains("'activity_typ' (first on line 4). Did you mean 'activity_type'? "),
            "{text}"
        );
    }

    #[test]
    fn a_wrong_field_that_starts_an_item_is_found_behind_its_hyphen() {
        let text = said(&STEP.replace("- name: look", "- nme: look"));
        assert!(
            text.contains("'nme' (line 3). Did you mean 'name'? "),
            "{text}"
        );
    }

    #[test]
    fn a_step_says_its_layer_and_a_wrong_word_is_told_the_words_there_are() {
        use crate::types::Layer;
        let with = |word: &str| {
            STEP.replace(
                "activity_type: probe\n",
                &format!("activity_type: probe\n    layer: {word}\n"),
            )
        };
        for (word, layer) in [
            ("black", Layer::Black),
            ("grey", Layer::Grey),
            ("white", Layer::White),
            ("none", Layer::Nothing),
        ] {
            let read = parse_experiment(&with(word)).unwrap();
            assert_eq!(read.method[0].layer, Some(layer));
            assert!(crate::toon::write(&read)
                .unwrap()
                .contains(&format!("layer: {word}")));
        }

        let silent = parse_experiment(STEP).unwrap();
        assert_eq!(silent.method[0].layer, None);
        assert!(!crate::toon::write(&silent).unwrap().contains("layer"));

        let text = said(&with("gray"));
        assert!(
            text.contains("'gray' (line 5). Did you mean 'grey'? "),
            "{text}"
        );
        assert!(text.ends_with("black, grey, white, none"), "{text}");
    }

    #[test]
    fn a_wrong_value_is_named_with_its_line_and_the_values_there_are() {
        let text = said(&STEP.replace("type: probe", "type: prob"));
        assert_eq!(
            text,
            "the experiment has a value that Tumult does not know: 'prob' (line 4). Did you mean \
             'probe'? The values it can have there: action, probe"
        );
    }

    #[test]
    fn a_part_that_is_missing_is_named() {
        let text = said("title: t\nmethod[1]:\n  - name: a\n    provider:\n      type: process\n");
        assert!(
            text.starts_with("a part of the experiment has no 'path', and it needs one."),
            "{text}"
        );
    }

    #[test]
    fn a_line_with_wrong_spaces_or_a_wrong_count_is_named_with_the_two_causes() {
        for broken in [
            STEP.replace("    provider:", "   provider:"),
            STEP.replace("method[1]", "method[3]"),
        ] {
            let text = said(&broken);
            assert!(text.starts_with("line "), "{text}");
            assert!(text.contains("each level is two spaces deeper"), "{text}");
            assert!(text.contains("the number of items below it"), "{text}");
            assert!(text.contains("says: Parse error at line "), "{text}");
        }
    }

    #[test]
    fn a_text_that_is_no_experiment_says_so() {
        let text = said("just text\n");
        assert!(text.starts_with("this is not an experiment: "), "{text}");
    }

    #[test]
    fn a_reason_with_no_plain_words_keeps_those_of_the_reader() {
        let text = said(&STEP.replace("    provider:", "    pause_after_s: soon\n    provider:"));
        assert!(
            text.starts_with("the text of the experiment cannot be read. The reader"),
            "{text}"
        );
        assert!(text.contains("soon"), "{text}");
    }
}
