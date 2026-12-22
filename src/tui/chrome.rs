//! Everything around the cards: the header, the clock, the line at the bottom,
//! and the hints under it.

use std::fmt::{self, Display, Formatter};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use super::canvas::{inset, Canvas, Edge, Target};
use super::clip::Status;
use super::form::Tone;
use super::motion::{ease_out, progress};
use crate::otp::OtpKind;
use crate::vault::Account;
use crate::{i18n, text};

/// Below this there is no room for a single card and the words around it.
pub const SMALLEST: (u16, u16) = (26, 9);

/// Where everything goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub header: Rect,
    pub clock: Rect,
    pub cards: Rect,
    pub line: Rect,
    pub hints: Rect,
}

impl Layout {
    /// `None` if the window is too small to be of any use.
    ///
    /// An ordinary 24-line window gives every line it can to the cards. Taller
    /// ones get air, in the places where it does the most good first.
    pub fn of(area: Rect) -> Option<Layout> {
        if area.width < SMALLEST.0 || area.height < SMALLEST.1 {
            return None;
        }
        let spare = area.height.saturating_sub(24);
        let air = |wanted: u16| u16::from(spare >= wanted);
        let inside = inset(area, if area.width < 60 { 1 } else { 2 }, 0);
        let row = |y: u16| Rect {
            y,
            height: 1,
            ..inside
        };

        let header = row(area.y + air(3));
        let clock = row(header.y + 1);
        let hints = row(area.bottom() - 1 - air(5));
        let line = row(hints.y - 1 - air(6));
        let top = clock.y + 1 + air(1);
        let cards = Rect {
            y: top,
            height: (line.y - air(2)).saturating_sub(top),
            ..inside
        };
        Some(Layout {
            header,
            clock,
            cards,
            line,
            hints,
        })
    }
}

/// How much is left of the time step that most of the codes share.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub seconds: u32,
    /// From 1 down to 0.
    pub left: f32,
}

impl Clock {
    pub fn of(accounts: &[Account], now: Duration) -> Option<Clock> {
        let mut periods: Vec<u32> = accounts
            .iter()
            .filter(|account| !account.damaged)
            .filter_map(|account| match account.params.kind {
                OtpKind::Totp { period } => Some(period),
                OtpKind::Hotp { .. } => None,
            })
            .collect();
        periods.sort_unstable();
        let common = periods
            .chunk_by(|a, b| a == b)
            .max_by_key(|same| same.len())?[0];

        let length = u128::from(common.max(1)) * 1000;
        let left = length - now.as_millis() % length;
        Some(Clock {
            seconds: left.div_ceil(1000) as u32,
            left: left as f32 / length as f32,
        })
    }

    fn is_urgent(&self) -> bool {
        self.seconds <= super::card::URGENT
    }
}

pub fn header(canvas: &mut Canvas, area: Rect, count: &str, clock: Option<Clock>) {
    let theme = canvas.theme;
    let y = area.y;
    let gold = theme.gold().add_modifier(Modifier::BOLD);
    let x = canvas.print(area.x, y, "▙▟", gold);
    let x = canvas.print(x + 1, y, "neko-auth", theme.strong());

    let mut right = area.right();
    if let Some(clock) = clock {
        let style = if clock.is_urgent() {
            theme.coral()
        } else {
            theme.dim()
        };
        let left = i18n::seconds_left(clock.seconds);
        right = canvas.print_right(right, y, &left, style).saturating_sub(1);
    }
    canvas.print_fit(x + 3, y, right.saturating_sub(x + 3), count, theme.dim());
}

/// A line that drains from the right as the codes age. It moves by half a cell
/// at a time, and trails off behind, so that it reads as movement even from
/// the corner of an eye.
pub fn clock(canvas: &mut Canvas, area: Rect, clock: Option<Clock>) {
    let theme = canvas.theme;
    let halves = clock.map_or(0, |clock| {
        (clock.left * f32::from(area.width) * 2.0).ceil() as u16
    });
    let hot = match clock {
        Some(clock) if clock.is_urgent() => theme.coral,
        _ => theme.gold,
    };
    for column in 0..area.width {
        let filled = halves.saturating_sub(column * 2).min(2);
        let symbol = ["─", "╾", "━"][usize::from(filled)];
        let style = if filled == 0 {
            theme.line()
        } else {
            let along = f32::from(column * 2) / f32::from(halves.max(1));
            let trail = if theme.has_gradients() {
                0.72 * (1.0 - along)
            } else {
                0.0
            };
            theme.gold().fg(theme.sink(hot, trail))
        };
        canvas.put(area.x + column, area.y, symbol, style);
    }
}

/// Something the person can do, and the key that does it.
pub struct Hint {
    key: String,
    label: String,
    target: Option<Target>,
}

impl Hint {
    pub fn new(key: impl Into<String>, label: String, code: KeyCode) -> Hint {
        Hint {
            target: Some(Target::Key(code, KeyModifiers::NONE)),
            ..Hint::plain(key, label)
        }
    }

    /// A hint that is not a key to press.
    pub fn plain(key: impl Into<String>, label: String) -> Hint {
        Hint {
            key: key.into(),
            label,
            target: None,
        }
    }

    fn width(&self) -> u16 {
        text::width(&self.to_string()) as u16
    }
}

impl Display for Hint {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.key, self.label)
    }
}

/// As many hints as fit, with `aside` at the far end. They come with the most
/// useful first and the way out last, which are the two to keep.
pub fn hints(
    canvas: &mut Canvas,
    area: Rect,
    hints: &[Hint],
    hover: Option<Target>,
    aside: Option<&str>,
) {
    let theme = canvas.theme;
    let mut right = area.right();
    if let Some(aside) = aside {
        right = canvas
            .print_right(right, area.y, aside, theme.gold())
            .saturating_sub(2);
    }
    const GAP: u16 = 3;
    let mut hints: Vec<&Hint> = hints.iter().collect();
    let room = right.saturating_sub(area.x);
    let needed = |hints: &[&Hint]| hints.iter().map(|hint| hint.width() + GAP).sum::<u16>();
    while needed(&hints) > room + GAP {
        hints.remove(hints.len().saturating_sub(2));
    }
    let mut x = area.x;
    for hint in hints {
        let width = hint.width();
        let lit = hint.target.is_some() && hint.target == hover;
        let (key, label) = if lit {
            (theme.gold(), theme.text())
        } else {
            (theme.dim(), theme.faint())
        };
        let next = canvas.print(x, area.y, &hint.key, key);
        canvas.print(next + 1, area.y, &hint.label, label);
        if let Some(target) = hint.target {
            canvas.target(Rect::new(x, area.y, width, 1), target);
        }
        x += width + GAP;
    }
}

/// Says what is on the clipboard, at the right-hand end of a line, in no more
/// than `most` cells. Returns how many it took.
pub fn clipboard(canvas: &mut Canvas, area: Rect, most: u16, status: Status<'_>) -> u16 {
    let theme = canvas.theme;
    let (name, aside) = match status {
        Status::Clearing { name, left } => (name, Some(i18n::cleared_in(left))),
        Status::Staying { name } => (name, None),
        #[cfg(feature = "clipboard")]
        Status::Sent { name } => (name, Some(i18n::sent_to_terminal())),
    };
    let name = text::clean(name);
    let most = usize::from(most);
    let done = |name: &str| format!("✓ {}", i18n::copied_short(name));

    // The aside goes first when there is no room, and then part of the name.
    let aside = aside
        .map(|aside| format!("  {aside}"))
        .filter(|aside| text::width(&done("")) + 8 + text::width(aside) <= most)
        .unwrap_or_default();
    let room = most.saturating_sub(text::width(&done("")) + text::width(&aside));
    if room < 3 {
        return area.right() - canvas.print_right(area.right(), area.y, "✓", theme.mint());
    }
    let x = canvas.print_right(area.right(), area.y, &aside, theme.faint());
    let x = canvas.print_right(x, area.y, &done(&text::fit(&name, room)), theme.mint());
    area.right() - x
}

/// A message in the words of the panel: sentences, without the marks around
/// names and values, and with commands the way they are typed here.
pub fn phrase(message: &str) -> String {
    let lines: Vec<_> = message.split('\n').map(text::sentence).collect();
    let message = lines.join("\n");
    message.replace("`neko-auth ", "/").replace('`', "")
}

/// A message that goes away by itself.
pub struct Toast {
    text: String,
    tone: Tone,
    since: Instant,
    lasts: Duration,
}

impl Toast {
    pub fn new(tone: Tone, text: impl Into<String>) -> Toast {
        let text = phrase(&text.into());
        // Long enough to be read, with time to notice that it is there.
        let reading = Duration::from_millis(1800 + 65 * text::width(&text) as u64);
        let most = if matches!(tone, Tone::Danger | Tone::Heed) {
            Duration::from_secs(25)
        } else {
            Duration::from_secs(12)
        };
        Toast {
            text,
            tone,
            since: Instant::now(),
            lasts: reading.clamp(Duration::from_secs(3), most),
        }
    }

    pub fn is_over(&self) -> bool {
        self.since.elapsed() >= self.lasts
    }

    /// Whether it says what went wrong, to somebody who has since had time to
    /// see it and has gone on to something else.
    pub fn is_old_news(&self) -> bool {
        self.tone == Tone::Danger && self.since.elapsed() > Duration::from_secs(1)
    }

    pub fn is_moving(&self) -> bool {
        self.since.elapsed() < Duration::from_millis(200)
    }

    fn mark(&self) -> &'static str {
        match self.tone {
            Tone::Good => "✓ ",
            Tone::Danger | Tone::Heed => "! ",
            Tone::Plain | Tone::Quiet => "",
        }
    }

    /// Draws it at the end of the bottom line if it fits there, and otherwise
    /// in a box of its own above it.
    pub fn draw(&self, canvas: &mut Canvas, cards: Rect, line: Rect, free: u16, motion: bool) {
        let style = self.tone.style(canvas);
        let words = format!("{}{}", self.mark(), self.text);
        let arrived = if motion {
            ease_out(progress(self.since.elapsed(), Duration::from_millis(160)))
        } else {
            1.0
        };

        let area = if !words.contains('\n') && text::width(&words) <= usize::from(free) {
            let x = canvas.print_right(line.right(), line.y, &words, style);
            Rect::new(x, line.y, line.right() - x, 1)
        } else {
            // What happened, in its own colour, and what to do about it.
            let (news, advice) = words.split_once('\n').unwrap_or((&words, ""));
            let most = usize::from(cards.width.saturating_sub(6)).clamp(8, 58);
            let plain = canvas.theme.text();
            let mut lines: Vec<_> = text::wrap_prose(news, most)
                .into_iter()
                .map(|line| (line, style))
                .collect();
            if !advice.is_empty() {
                let advice = text::wrap_prose(advice, most).into_iter();
                lines.extend(advice.map(|line| (line, plain)));
            }
            lines.truncate(usize::from(cards.height.saturating_sub(2)).max(1));
            let widths = lines.iter().map(|(line, _)| text::width(line));
            let widest = widths.max().unwrap_or(0) as u16;
            let (width, height) = (widest + 6, lines.len() as u16 + 2);
            let area = Rect::new(
                cards.right().saturating_sub(width),
                cards.bottom().saturating_sub(height),
                width,
                height,
            );
            canvas.clear(area);
            canvas.outline(area, Edge::Round, style);
            for (row, (line, style)) in lines.iter().enumerate() {
                let y = area.y + 1 + row as u16;
                canvas.print(area.x + 3, y, line, *style);
            }
            area
        };
        canvas.sink(area, 0.8 * (1.0 - arrived));
        canvas.target(area, Target::Toast);
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Appearance, Depth, Theme};
    use super::*;
    use crate::otp::OtpParams;

    fn canvas(width: u16, height: u16) -> Canvas {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        Canvas::new(Rect::new(0, 0, width, height), theme)
    }

    fn accounts(periods: &[u32]) -> Vec<Account> {
        periods
            .iter()
            .map(|period| Account {
                uuid: [0; 16],
                issuer: None,
                label: String::new(),
                params: OtpParams {
                    kind: OtpKind::Totp { period: *period },
                    ..OtpParams::default()
                },
                created_at: 0,
                updated_at: 0,
                notes: None,
                damaged: false,
            })
            .collect()
    }

    #[test]
    fn nothing_overlaps_in_a_window_of_any_size() {
        for width in 0..140 {
            for height in 0..60 {
                let area = Rect::new(0, 0, width, height);
                let Some(layout) = Layout::of(area) else {
                    assert!(width < SMALLEST.0 || height < SMALLEST.1);
                    continue;
                };
                let rows = [
                    layout.header,
                    layout.clock,
                    layout.cards,
                    layout.line,
                    layout.hints,
                ];
                for pair in rows.windows(2) {
                    assert!(pair[0].bottom() <= pair[1].y, "{layout:?}");
                }
                assert!(layout.hints.bottom() <= height);
                assert!(layout.cards.height >= 5, "no room for a card: {layout:?}");
            }
        }
    }

    #[test]
    fn an_ordinary_window_holds_four_rows_of_cards() {
        let layout = Layout::of(Rect::new(0, 0, 80, 24)).unwrap();
        assert_eq!(layout.cards.height, 20);
        assert_eq!(layout.cards.width, 76);
    }

    #[test]
    fn the_clock_follows_what_most_accounts_share() {
        let at = |ms| Duration::from_millis(ms);
        let clock = Clock::of(&accounts(&[60, 30, 30]), at(10_000)).unwrap();
        assert_eq!(clock.seconds, 20);
        assert!((clock.left - 2.0 / 3.0).abs() < 0.001);
        // Rounded up, as the cards do, so that the two never disagree.
        assert_eq!(Clock::of(&accounts(&[30]), at(29_100)).unwrap().seconds, 1);
        assert_eq!(Clock::of(&accounts(&[30]), at(30_000)).unwrap().seconds, 30);
        assert_eq!(Clock::of(&[], at(0)), None);
    }

    #[test]
    fn the_clock_drains_from_the_right() {
        let drawn = |left| {
            let mut canvas = canvas(10, 1);
            let area = canvas.area();
            clock(&mut canvas, area, Some(Clock { seconds: 20, left }));
            canvas.text().trim_end().to_string()
        };
        assert_eq!(drawn(1.0), "━━━━━━━━━━");
        assert_eq!(drawn(0.55), "━━━━━╾────");
        assert_eq!(drawn(0.001), "╾─────────");
    }

    #[test]
    fn commands_are_named_the_way_they_are_typed_in_the_panel() {
        let message = "account `x` is damaged; run `neko-auth doctor`";
        assert_eq!(phrase(message), "Account x is damaged; run /doctor");
        // The name of the program itself is not a command.
        assert_eq!(phrase("neko-auth was here"), "neko-auth was here");
        assert_eq!(phrase("wrote it\nleft out: x"), "Wrote it\nLeft out: x");
    }

    #[test]
    fn hints_that_do_not_fit_are_left_out_whole() {
        let list = [
            Hint::new("Enter", "copy".into(), KeyCode::Enter),
            Hint::new("Tab", "more".into(), KeyCode::Tab),
            Hint::new("Esc", "leave".into(), KeyCode::Esc),
        ];
        let drawn = |width| {
            let mut canvas = canvas(width, 1);
            let area = canvas.area();
            hints(&mut canvas, area, &list, None, None);
            canvas
        };
        assert_eq!(drawn(40).text(), "Enter copy   Tab more   Esc leave\n");
        let enter = Target::Key(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(drawn(40).hit(3, 0), Some(enter));

        // What to do and how to leave are the last to go.
        assert_eq!(drawn(33).text(), "Enter copy   Tab more   Esc leave\n");
        assert_eq!(drawn(32).text(), "Enter copy   Esc leave\n");
        assert_eq!(drawn(21).text(), "Esc leave\n");
        assert_eq!(drawn(8).text(), "\n");
    }

    #[test]
    fn the_clipboard_is_described_in_whatever_room_there_is() {
        let status = Status::Clearing {
            name: "A service with a rather long name",
            left: 12,
        };
        for most in 1..70 {
            let mut canvas = canvas(70, 1);
            let area = canvas.area();
            let used = clipboard(&mut canvas, area, most, status);
            let text = canvas.text();
            assert!(text.contains('✓'), "{most}");
            assert_eq!(
                text::width(text.trim()),
                usize::from(used),
                "{most}: {text}"
            );
            assert!(used <= most);
        }
    }

    #[test]
    fn a_long_message_gets_a_box_of_its_own() {
        let layout = Layout::of(Rect::new(0, 0, 80, 24)).unwrap();
        let mut short = canvas(80, 24);
        Toast::new(Tone::Good, "saved").draw(&mut short, layout.cards, layout.line, 40, false);
        assert_eq!(short.place_of(Target::Toast).unwrap().y, layout.line.y);

        let mut long = canvas(80, 24);
        let toast = Toast::new(Tone::Danger, "word ".repeat(40));
        toast.draw(&mut long, layout.cards, layout.line, 40, false);
        let place = long.place_of(Target::Toast).unwrap();
        assert!(place.height > 2 && place.bottom() <= layout.line.y);
    }
}
