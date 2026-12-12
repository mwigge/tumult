//! Colour theme and status-pill styling. Kept small and centralised so the
//! whole UI reads as one palette.

use ratatui::style::{Color, Modifier, Style};

use crate::logic::{StatusKind, Tone};

/// Accent used for the active tab, selection, and headings.
pub const ACCENT: Color = Color::Cyan;

/// Style for secondary text and inactive chrome: the terminal's own text
/// colour, dimmed. A fixed grey is unreadable on some palettes (bright black
/// is the background colour of Solarized dark), and a dimmed foreground
/// follows the terminal on a light and on a dark background alike.
#[must_use]
pub fn muted() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

/// Style for a freshly-arrived (new since last refresh) row: bold, with no
/// colour of its own, so that it reads on any background. The row also
/// carries [`NEW_MARK`], so the cue is not the weight alone.
#[must_use]
pub fn new_row_style() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

/// The mark of a freshly-arrived row, shown in the last column.
pub const NEW_MARK: &str = "+";

/// The colour of a tone.
#[must_use]
pub fn tone_color(tone: Tone) -> Color {
    match tone {
        Tone::Pass => Color::Green,
        Tone::Fail => Color::Red,
        Tone::Neutral => Color::Gray,
        Tone::Running => Color::Cyan,
    }
}

/// The colour associated with a status outcome.
#[must_use]
pub fn status_color(kind: StatusKind) -> Color {
    tone_color(kind.tone())
}

/// A bold, coloured style for a status pill.
#[must_use]
pub fn status_style(kind: StatusKind) -> Style {
    Style::default()
        .fg(status_color(kind))
        .add_modifier(Modifier::BOLD)
}

/// Style for the selected table row.
#[must_use]
pub fn selection_style() -> Style {
    Style::default()
        .fg(Color::Black)
        .bg(ACCENT)
        .add_modifier(Modifier::BOLD)
}

/// Style for the live indicator: green when live, muted when paused. The
/// label says LIVE or PAUSED, so the colour is not the only cue.
#[must_use]
pub fn live_style(live: bool) -> Style {
    if live {
        Style::default()
            .fg(Color::Green)
            .add_modifier(Modifier::BOLD)
    } else {
        muted()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muted_dims_the_text_colour_of_the_terminal_and_sets_none_of_its_own() {
        let style = muted();

        assert!(style.add_modifier.contains(Modifier::DIM));
        assert_eq!(style.fg, None);
        assert_eq!(style.bg, None);
    }

    #[test]
    fn a_new_row_is_bold_and_has_no_colour_of_its_own() {
        let style = new_row_style();

        assert!(style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(style.fg, None);
        assert_eq!(style.bg, None);
    }

    #[test]
    fn the_live_indicator_is_bold_green_when_live_and_muted_when_paused() {
        assert_eq!(live_style(true).fg, Some(Color::Green));
        assert!(live_style(true).add_modifier.contains(Modifier::BOLD));
        assert_eq!(live_style(false), muted());
    }
}
