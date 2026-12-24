//! The comments of a policy file, kept when a command writes it again.

/// `new` with the comment lines of `was`, the text it takes the place of.
/// Each comment stays above the line it stood above. A comment of an item
/// that is gone, or that now stands in one line with the others, goes above
/// its list. A comment of a list that is gone goes to the end.
pub(super) fn keep_comments(was: &str, new: &str) -> String {
    let was: Vec<&str> = was.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let mut above: Vec<Vec<&str>> = vec![Vec::new(); new.len() + 1];
    for (at, comment) in was.iter().enumerate().filter(|(_, line)| is_comment(line)) {
        above[place_of(&was, at, &new).unwrap_or(new.len())].push(comment.trim());
    }
    let mut kept = Vec::new();
    for (at, comments) in above.iter().enumerate() {
        let line = new.get(at).copied();
        let indent = line.map_or(0, indent_of);
        kept.extend(
            comments
                .iter()
                .map(|comment| format!("{}{comment}", " ".repeat(indent))),
        );
        kept.extend(line.map(str::to_string));
    }
    kept.join("\n")
}

/// The line of `new` that the comment on line `at` of `was` goes above.
fn place_of(was: &[&str], at: usize, new: &[&str]) -> Option<usize> {
    let is_line = |line: &&&str| !line.trim().is_empty() && !is_comment(line);
    let below = was[at..].iter().find(is_line)?;
    let of_a_list = |lines: &[&str], name: &str| {
        lines
            .iter()
            .position(|line| indent_of(line) == 0 && !is_comment(line) && what(line) == name)
    };
    if indent_of(below) == 0 && indent_of(was[at]) == 0 {
        return of_a_list(new, &what(below));
    }
    let list = was[..at]
        .iter()
        .rev()
        .filter(is_line)
        .find(|line| indent_of(line) == 0)?;
    let header = of_a_list(new, &what(list))?;
    let items = new[header + 1..]
        .iter()
        .take_while(|line| indent_of(line) > 0);
    let item = items
        .enumerate()
        .find(|(_, line)| what(line) == what(below))
        .map(|(item, _)| header + 1 + item);
    item.or(Some(header))
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Whether `line` is a comment: 0.7 takes one after spaces only.
pub(super) fn is_comment(line: &str) -> bool {
    line.trim_start_matches(' ').starts_with('#')
}

/// What `line` is about, however it is written: the name of its list without
/// the count, or the item without its quotes and spaces.
fn what(line: &str) -> String {
    let line = line.trim();
    let end = line
        .find('[')
        .filter(|_| line.contains("]:") || line.ends_with(':'));
    let line = end.map_or(line, |end| &line[..end]);
    line.chars().filter(|c| !matches!(c, '"' | ' ')).collect()
}

#[cfg(test)]
mod tests {
    use super::keep_comments;

    #[test]
    fn a_comment_stays_above_its_list_and_its_item() {
        let was = "# the team of the shop owns this file\n\nhttp_hosts[2]:\n  # the shop\n  - \
                   \"shop:80\"\n  # the bank\n  - \"bank:80\"\n# clouds\ncloud[1]: \"aws/x\"\n# end\n";
        let new =
            "cloud[1]: aws/x\nhttp_hosts[3]:\n  - \"new:80\"\n  - \"shop:80\"\n  - \"bank:80\"";

        assert_eq!(
            keep_comments(was, new),
            "# clouds\ncloud[1]: aws/x\n# the team of the shop owns this file\nhttp_hosts[3]:\n  - \
             \"new:80\"\n  # the shop\n  - \"shop:80\"\n  # the bank\n  - \"bank:80\"\n# end"
        );
    }

    #[test]
    fn a_comment_of_an_item_that_is_gone_goes_above_its_list() {
        let was = "a[2]{x,y}:\n  # one\n  1,2\n  # two\n  # and more\n  3,4\n  # last\nb[1]: c\n";

        assert_eq!(
            keep_comments(was, "a[1]{x,y}:\n  3,4\nb[1]: c"),
            "# one\n# last\na[1]{x,y}:\n  # two\n  # and more\n  3,4\nb[1]: c"
        );
        assert_eq!(
            keep_comments(was, "a[2]: 1,3\nb[1]: c"),
            "# one\n# two\n# and more\n# last\na[2]: 1,3\nb[1]: c"
        );
        assert_eq!(
            keep_comments(was, "b[1]: c"),
            "b[1]: c\n# one\n# two\n# and more\n# last"
        );
    }

    #[test]
    fn a_text_with_no_comment_is_as_it_is_written() {
        assert_eq!(keep_comments("a: 1\nb: 2", "a: 3\nb: 4"), "a: 3\nb: 4");
    }
}
