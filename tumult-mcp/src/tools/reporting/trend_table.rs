//! The table of a trend, the same as `tumult trend` prints: one row a run,
//! each column as wide as its widest cell.

/// The widest line of a trend table, in characters: it fits a terminal of
/// 100 columns.
const TABLE_WIDTH: usize = 100;

/// The space between two columns of a trend table.
const GAP: &str = "  ";

/// The characters of a run id that a trend table shows. A run id is a
/// UUID, and its first 8 characters tell the runs of a trend apart. The
/// structured result has the whole id.
const SHORT_ID: usize = 8;

/// The lines of a table of `rows` under `headers`, the title last: each
/// column as wide as its widest cell, [`GAP`] apart. The title is cut, and
/// ends with `…`, so that a line fits [`TABLE_WIDTH`].
pub(super) fn table_lines(headers: &[&str], rows: &[Vec<String>]) -> Vec<String> {
    let header: Vec<String> = headers.iter().map(|h| (*h).to_string()).collect();
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let title = widths.len() - 1;
    let others: usize = widths[..title].iter().map(|w| w + GAP.len()).sum();
    let room = TABLE_WIDTH
        .saturating_sub(others)
        .max(header[title].chars().count());
    widths[title] = widths[title].min(room);

    let line = |cells: &[String]| {
        let cells: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(cell, &width)| format!("{:<width$}", cut(cell, width)))
            .collect();
        cells.join(GAP).trim_end().to_string()
    };
    let rule: Vec<String> = widths.iter().map(|&w| "-".repeat(w)).collect();
    let mut lines = vec![line(&header), rule.join(GAP)];
    lines.extend(rows.iter().map(|row| line(row)));
    lines
}

/// `text`, cut to `width` characters. When it is cut, its last character
/// is `…`.
fn cut(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// When a run started, in UTC, to the second.
pub(super) fn started(started_at_ns: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(started_at_ns)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// The first [`SHORT_ID`] characters of the id of a run.
pub(super) fn short_id(id: &str) -> String {
    id.chars().take(SHORT_ID).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_title_is_cut_so_that_a_line_fits_a_terminal() {
        let title = "t".repeat(200);
        let rows = vec![vec!["2026-01-01 00:00:00".to_string(), title]];
        let lines = table_lines(&["started (UTC)", "title"], &rows);

        assert_eq!(lines[2].chars().count(), TABLE_WIDTH);
        assert!(lines[2].ends_with("t…"), "{}", lines[2]);
        assert_eq!(lines[0], format!("started (UTC){}title", " ".repeat(8)));
    }

    #[test]
    fn a_short_title_is_kept_whole() {
        let rows = vec![vec!["a".to_string(), "short".to_string()]];
        let lines = table_lines(&["x", "title"], &rows);

        assert_eq!(lines, ["x  title", "-  -----", "a  short"]);
        assert_eq!(cut("abc", 3), "abc");
        assert_eq!(cut("abcd", 3), "ab…");
    }

    #[test]
    fn a_run_shows_its_start_and_the_head_of_its_id() {
        assert_eq!(started(86_400_000_000_000), "1970-01-02 00:00:00");
        assert_eq!(short_id("0123456789abcdef"), "01234567");
        assert_eq!(short_id("abc"), "abc");
    }
}
