//! One account.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use std::time::Duration;

use super::canvas::{inset, Canvas, Edge};
use super::codes::{grouped, Reading};
use super::motion::{ease_out, progress};
use crate::{i18n, text};

pub const HEIGHT: u16 = 5;

/// The last stretch, when it is quicker to wait for the next code than to race
/// this one into a form.
pub const URGENT: u32 = 5;

/// How long new digits take to settle in.
const SETTLE: Duration = Duration::from_millis(260);

pub struct Card<'a> {
    pub issuer: Option<&'a str>,
    pub label: &'a str,
    pub digits: u32,
    pub reading: Reading<'a>,
    /// Whether the code has a space in the middle, for the eye.
    pub spaced: bool,
    /// What is being searched for, to be picked out in the name.
    pub needle: &'a str,
    /// Each from 0 to 1.
    pub chosen: f32,
    pub hovered: f32,
    pub copied: f32,
    pub motion: bool,
}

impl Card<'_> {
    pub fn draw(&self, canvas: &mut Canvas, area: Rect) {
        let theme = canvas.theme;

        let mut border = theme.blend(theme.line, theme.line_strong, self.hovered);
        border = theme.blend(border, theme.gold, self.chosen);
        border = theme.blend(border, theme.mint, self.copied);
        let edge = if theme.is_mono() && self.chosen >= 0.5 {
            Edge::Heavy
        } else {
            Edge::Round
        };
        canvas.outline(area, edge, Style::new().fg(border));

        let inside = inset(area, 2, 1);
        let (title, subtitle) = match self.issuer {
            Some(issuer) => (issuer, self.label),
            None => (self.label, ""),
        };
        self.name(canvas, inside, inside.y, title, theme.strong());
        self.name(canvas, inside, inside.y + 1, subtitle, theme.dim());
        self.code(canvas, inside);
    }

    fn name(&self, canvas: &mut Canvas, inside: Rect, y: u16, name: &str, style: Style) {
        let name = text::clean(name);
        let words = || self.needle.split_whitespace();
        // Why the card is there must not be in the part that is cut off.
        let shown = match words().find_map(|word| find(&name, word)) {
            Some((from, to)) => text::fit_around(&name, from, to, inside.width.into()),
            None => text::fit(&name, inside.width.into()),
        };
        canvas.print(inside.x, y, &shown, style);

        let found = canvas.theme.gold().add_modifier(Modifier::UNDERLINED);
        for word in words() {
            if let Some((from, to)) = find(&shown, word) {
                let x = inside.x + text::width(&shown[..from]) as u16;
                canvas.print(x, y, &shown[from..to], style.patch(found));
            }
        }
    }

    fn code(&self, canvas: &mut Canvas, inside: Rect) {
        let theme = canvas.theme;
        let y = inside.y + 2;
        let bold = Modifier::BOLD;
        let shown = |digits: &str| {
            if self.spaced {
                grouped(digits)
            } else {
                digits.to_string()
            }
        };

        let (code, aside, mut ink, mut aside_ink) = match self.reading {
            Reading::Live { digits, left, age } => {
                let urgent = left <= URGENT;
                // Only the one that is about to be copied. The others say how
                // long they have, and leave it at that.
                let wanted = self.chosen.max(self.hovered);
                let ink = if urgent {
                    theme.blend(theme.gold, theme.coral, wanted)
                } else {
                    theme.gold
                };
                let settled = if self.motion {
                    ease_out(progress(age, SETTLE))
                } else {
                    1.0
                };
                (
                    shown(digits),
                    i18n::seconds_left(left),
                    theme.sink(ink, 0.8 * (1.0 - settled)),
                    if urgent { theme.coral } else { theme.faint },
                )
            }
            Reading::Sealed { counter } => (
                shown(&"•".repeat(self.digits as usize)),
                format!("#{counter}"),
                theme.dim,
                theme.faint,
            ),
            Reading::Spent { digits, counter } => (
                shown(digits),
                format!("#{counter}"),
                theme.gold,
                theme.faint,
            ),
            Reading::Broken => (
                shown(&"?".repeat(self.digits as usize)),
                i18n::card_damaged(),
                theme.coral,
                theme.coral,
            ),
        };

        let copied = self.copied > 0.0;
        let aside = if copied {
            format!("✓ {}", i18n::copied())
        } else {
            aside
        };
        ink = theme.blend(ink, theme.mint, self.copied);
        if copied {
            aside_ink = theme.blend(theme.faint, theme.mint, self.copied);
        }

        canvas.print(inside.x, y, &code, Style::new().fg(ink).add_modifier(bold));

        // The code always wins; whatever sits beside it goes first.
        let room = usize::from(inside.width).saturating_sub(text::width(&code) + 1);
        if text::width(&aside) <= room {
            canvas.print_right(inside.right(), y, &aside, Style::new().fg(aside_ink));
        } else if copied && room >= 1 {
            canvas.print_right(inside.right(), y, "✓", Style::new().fg(aside_ink));
        }
    }
}

/// Finds `needle` in `haystack` regardless of case, as a byte range.
///
/// Compared character by character rather than on lowercased copies, whose
/// byte offsets need not line up with the original's.
fn find(haystack: &str, needle: &str) -> Option<(usize, usize)> {
    let needle = needle.to_lowercase();
    if needle.is_empty() {
        return None;
    }
    haystack.char_indices().find_map(|(from, _)| {
        let mut rest = needle.as_str();
        for (offset, c) in haystack[from..].char_indices() {
            let lower: String = c.to_lowercase().collect();
            rest = rest.strip_prefix(lower.as_str())?;
            if rest.is_empty() {
                return Some((from, from + offset + c.len_utf8()));
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Appearance, Depth, Theme};
    use super::*;

    fn card(reading: Reading<'_>) -> Card<'_> {
        Card {
            issuer: Some("GitHub"),
            label: "zoe@example.com",
            digits: 6,
            reading,
            spaced: true,
            needle: "",
            chosen: 0.0,
            hovered: 0.0,
            copied: 0.0,
            motion: false,
        }
    }

    fn live(digits: &str, left: u32) -> Reading<'_> {
        Reading::Live {
            digits,
            left,
            age: Duration::from_secs(1),
        }
    }

    fn render(card: &Card<'_>, width: u16, depth: Depth) -> Canvas {
        let theme = Theme::new(depth, Appearance::Dark, None);
        let mut canvas = Canvas::new(Rect::new(0, 0, width, HEIGHT), theme);
        card.draw(&mut canvas, Rect::new(0, 0, width, HEIGHT));
        canvas
    }

    #[test]
    fn a_card_shows_the_name_the_code_and_the_time_left() {
        let text = render(&card(live("482913", 22)), 28, Depth::True).text();
        assert_eq!(
            text,
            "\
╭──────────────────────────╮
│ GitHub                   │
│ zoe@example.com          │
│ 482 913              22s │
╰──────────────────────────╯
"
        );
    }

    #[test]
    fn a_code_can_be_left_in_one_piece() {
        let mut card = card(live("482913", 22));
        card.spaced = false;
        assert!(render(&card, 28, Depth::True).text().contains("│ 482913 "));
    }

    #[test]
    fn a_name_too_long_for_the_card_is_shortened_not_spilled() {
        let mut card = card(live("48291375", 7));
        card.label = "a.very.long.address@engineering.example.com";
        card.issuer = Some("株式会社とても長い名前のサービス");
        for line in render(&card, 24, Depth::True).text().lines() {
            assert_eq!(text::width(line), 24, "{line}");
        }
    }

    #[test]
    fn what_was_searched_for_can_be_seen_in_a_long_name() {
        let mut card = card(live("482913", 22));
        card.label = "a.very.long.address@engineering.example.com";
        for needle in ["very", "engineering", "example.com"] {
            card.needle = needle;
            let text = render(&card, 24, Depth::True).text();
            assert!(text.contains(needle), "{text}");
        }
    }

    #[test]
    fn an_account_without_an_issuer_uses_its_label_as_the_title() {
        let mut card = card(live("482913", 22));
        card.issuer = None;
        let text = render(&card, 28, Depth::True).text();
        assert!(text.lines().nth(1).unwrap().contains("zoe@example.com"));
        assert!(!text.lines().nth(2).unwrap().contains("zoe@example.com"));
    }

    #[test]
    fn a_counter_code_stays_covered_until_it_is_asked_for() {
        let text = render(&card(Reading::Sealed { counter: 7 }), 28, Depth::True).text();
        assert!(text.contains("••• •••"), "{text}");
        assert!(text.contains("#7"));

        let spent = Reading::Spent {
            digits: "482913",
            counter: 8,
        };
        let text = render(&card(spent), 28, Depth::True).text();
        assert!(text.contains("482 913") && text.contains("#8"), "{text}");
    }

    #[test]
    fn a_damaged_account_says_so_on_its_card() {
        let text = render(&card(Reading::Broken), 28, Depth::True).text();
        assert!(text.contains("??? ???"), "{text}");
        assert!(text.contains(&i18n::card_damaged()));
    }

    #[test]
    fn being_copied_is_said_in_words_and_not_only_in_colour() {
        let mut card = card(live("482913", 22));
        card.copied = 1.0;
        let text = render(&card, 28, Depth::Mono).text();
        assert!(text.contains(&format!("✓ {}", i18n::copied())), "{text}");
        // Too narrow for the words, but never silent.
        assert!(render(&card, 15, Depth::Mono).text().contains('✓'));
    }

    #[test]
    fn the_chosen_card_stands_out_without_colour() {
        let mut card = card(live("482913", 22));
        card.chosen = 1.0;
        assert!(render(&card, 28, Depth::Mono).text().contains('┏'));
        assert!(render(&card, 28, Depth::True).text().contains('╭'));
    }

    #[test]
    fn escape_sequences_in_a_name_are_not_drawn() {
        let mut card = card(live("482913", 22));
        card.label = "evil\x1b[2J";
        assert!(!render(&card, 28, Depth::True).text().contains('\x1b'));
    }

    #[test]
    fn matches_are_found_regardless_of_case() {
        assert_eq!(find("GitHub", "HUB"), Some((3, 6)));
        assert_eq!(find("GitHub", "x"), None);
        assert_eq!(find("GitHub", ""), None);
        // `İ` lowercases to two characters; offsets must survive that.
        assert_eq!(find("İstanbul", "stan"), Some((2, 6)));
        assert_eq!(find("公司 VPN", "vpn"), Some((7, 10)));
    }
}
