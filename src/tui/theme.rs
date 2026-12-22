//! Colour.
//!
//! The interface never paints the page: the terminal's own background stays,
//! transparency and all, and every neutral is *derived* from it. Text, hints
//! and borders are specified as contrast ratios rather than as fixed values,
//! so the hierarchy holds on black, on white, and on anything in between.
//!
//! Everything is authored in 24-bit colour. Terminals that cannot show it get
//! the finished frame quantised in [`Theme::finish`]; terminals with sixteen
//! colours get their own palette; `NO_COLOR` gets weight and shape alone.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0, 0, 0);
    pub const WHITE: Rgb = Rgb(255, 255, 255);

    /// `amount` of `other` over `self`: 0 is `self`, 1 is `other`.
    pub fn mix(self, other: Rgb, amount: f32) -> Rgb {
        let amount = amount.clamp(0.0, 1.0);
        let channel =
            |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
        Rgb(
            channel(self.0, other.0),
            channel(self.1, other.1),
            channel(self.2, other.2),
        )
    }

    /// The same brightness without the hue.
    fn grey(self) -> Rgb {
        let level = self.brightness().round() as u8;
        Rgb(level, level, level)
    }

    fn brightness(self) -> f32 {
        0.299 * f32::from(self.0) + 0.587 * f32::from(self.1) + 0.114 * f32::from(self.2)
    }

    /// WCAG relative luminance.
    pub fn luminance(self) -> f32 {
        let linear = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }

    /// WCAG contrast ratio, from 1 to 21.
    pub fn contrast(self, other: Rgb) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The faintest blend from `self` towards `ink` that still reaches `ratio`
    /// against `self`. Settles for `ink` itself when nothing does.
    fn ink(self, ink: Rgb, ratio: f32) -> Rgb {
        if ink.contrast(self) <= ratio {
            return ink;
        }
        let (mut low, mut high) = (0.0f32, 1.0f32);
        for _ in 0..12 {
            let middle = (low + high) / 2.0;
            if self.mix(ink, middle).contrast(self) < ratio {
                low = middle;
            } else {
                high = middle;
            }
        }
        self.mix(ink, high)
    }

    fn color(self) -> Color {
        Color::Rgb(self.0, self.1, self.2)
    }
}

/// What the terminal can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// `NO_COLOR`, or a terminal without any.
    Mono,
    Ansi,
    Indexed,
    True,
}

impl Depth {
    /// What a colour is going to end up as.
    fn shown(self, colour: Rgb) -> Rgb {
        match self {
            Depth::Indexed => indexed(nearest_index(colour)),
            _ => colour,
        }
    }

    /// `hue` nudged towards `pole` until it can be read on all of `fills`.
    fn legible(self, hue: Rgb, pole: Rgb, fills: &[Rgb]) -> Rgb {
        const ENOUGH: f32 = 4.6;
        let can_be_read = |ink: &Rgb| {
            let mut fills = fills.iter().map(|fill| self.shown(*fill));
            fills.all(|fill| self.shown(*ink).contrast(fill) >= ENOUGH)
        };
        (0..=20)
            .map(|step| hue.mix(pole, step as f32 / 20.0))
            .find(can_be_read)
            .unwrap_or(pole)
    }

    pub fn detect() -> Depth {
        Self::from_environment(|name| std::env::var(name).ok())
    }

    fn from_environment(var: impl Fn(&str) -> Option<String>) -> Depth {
        let get = |name: &str| var(name).filter(|value| !value.is_empty());
        let term = get("TERM").unwrap_or_default();

        if get("NO_COLOR").is_some() || term == "dumb" {
            return Depth::Mono;
        }
        if get("COLORTERM").is_some_and(|v| v == "truecolor" || v == "24bit") {
            return Depth::True;
        }
        // Windows Terminal announces itself this way, and the console host has
        // understood 24-bit sequences since 2017.
        if cfg!(windows) || get("WT_SESSION").is_some() {
            return Depth::True;
        }
        if term.contains("direct") || term.contains("kitty") || term.contains("ghostty") {
            return Depth::True;
        }
        if term.contains("256color") {
            return Depth::Indexed;
        }
        Depth::Ansi
    }
}

/// The setting: follow the terminal, or insist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    Auto,
    Dark,
    Light,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Auto, Appearance::Dark, Appearance::Light];

    pub fn code(self) -> &'static str {
        match self {
            Appearance::Auto => "auto",
            Appearance::Dark => "dark",
            Appearance::Light => "light",
        }
    }

    pub fn parse(value: &str) -> Option<Appearance> {
        let value = value.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|a| a.code() == value)
    }
}

/// Assumed when the setting insists and the terminal disagrees or is silent.
const DARK_PAGE: Rgb = Rgb(14, 14, 18);
const LIGHT_PAGE: Rgb = Rgb(255, 255, 255);

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    depth: Depth,
    /// The page, for blending towards. Never painted, and unknown when the
    /// terminal would not say.
    page: Option<Rgb>,

    pub text: Color,
    /// Supporting text. Comfortably readable.
    pub dim: Color,
    /// Hints and metadata. Still passes for small text.
    pub faint: Color,
    pub line: Color,
    pub line_strong: Color,
    /// Fill behind the selected row or card.
    pub raised: Color,

    pub gold: Color,
    pub mint: Color,
    pub coral: Color,
}

impl Theme {
    /// `page` is the terminal's reported background, if it reported one.
    pub fn new(depth: Depth, appearance: Appearance, page: Option<Rgb>) -> Theme {
        let is_dark = |page: Rgb| page.luminance() < 0.32;
        let page = match appearance {
            // The Windows console does not answer the question, and is dark
            // unless someone went out of their way.
            Appearance::Auto => page.or(cfg!(windows).then_some(DARK_PAGE)),
            // An explicit choice overrides the report only when they disagree;
            // otherwise the real background is the better thing to blend with.
            Appearance::Dark => Some(page.filter(|p| is_dark(*p)).unwrap_or(DARK_PAGE)),
            Appearance::Light => Some(page.filter(|p| !is_dark(*p)).unwrap_or(LIGHT_PAGE)),
        };

        match (depth, page) {
            (Depth::Mono, _) => Theme {
                depth,
                page: None,
                text: Color::Reset,
                dim: Color::Reset,
                faint: Color::Reset,
                line: Color::Reset,
                line_strong: Color::Reset,
                raised: Color::Reset,
                gold: Color::Reset,
                mint: Color::Reset,
                coral: Color::Reset,
            },
            // The terminal's own sixteen, which its theme already keeps legible
            // against whatever it draws them on.
            (Depth::Ansi, _) => Theme {
                depth,
                page: None,
                text: Color::Reset,
                dim: Color::Reset,
                faint: Color::DarkGray,
                line: Color::DarkGray,
                line_strong: Color::Reset,
                raised: Color::Reset,
                gold: Color::Yellow,
                mint: Color::Green,
                coral: Color::Red,
            },
            // Guessing wrong here would put white text on a white page. These
            // sit midway instead, and read acceptably on either.
            (_, None) => Theme {
                depth,
                page: None,
                text: Color::Reset,
                dim: Rgb(118, 118, 126).color(),
                faint: Rgb(128, 128, 136).color(),
                line: Rgb(140, 140, 148).color(),
                line_strong: Rgb(118, 118, 126).color(),
                raised: Color::Reset,
                gold: Rgb(186, 116, 0).color(),
                mint: Rgb(0, 142, 98).color(),
                coral: Rgb(222, 74, 58).color(),
            },
            (_, Some(page)) => {
                let dark = is_dark(page);
                let (ink, pole, gold, mint, coral) = if dark {
                    (
                        Rgb(246, 243, 236),
                        Rgb::WHITE,
                        Rgb(255, 200, 97),
                        Rgb(126, 224, 178),
                        Rgb(255, 133, 119),
                    )
                } else {
                    (
                        Rgb(22, 22, 28),
                        Rgb::BLACK,
                        Rgb(170, 98, 0),
                        Rgb(10, 122, 84),
                        Rgb(200, 50, 32),
                    )
                };
                let raised = page.mix(gold, if dark { 0.09 } else { 0.07 });
                let vivid = |hue| depth.legible(hue, pole, &[page, raised]).color();
                Theme {
                    depth,
                    page: Some(page),
                    text: page.ink(ink, 15.0).color(),
                    dim: page.ink(ink, 7.0).color(),
                    faint: page.ink(ink, 4.6).color(),
                    line: page.ink(ink, if dark { 1.75 } else { 1.45 }).color(),
                    line_strong: page.ink(ink, 3.0).color(),
                    raised: raised.color(),
                    gold: vivid(gold),
                    mint: vivid(mint),
                    coral: vivid(coral),
                }
            }
        }
    }

    /// Without colour, state has to be carried by weight and shape.
    pub fn is_mono(&self) -> bool {
        self.depth == Depth::Mono
    }

    /// The fonts of sixteen-colour consoles have no rounded corners.
    pub fn square_corners(&self) -> bool {
        self.depth == Depth::Ansi
    }

    /// Fading needs to know what to fade into; elsewhere, changes are instant.
    pub fn can_blend(&self) -> bool {
        self.page.is_some()
    }

    /// Whether neighbouring shades look like neighbours. In a palette of 256,
    /// a gradient falls apart into stripes of unrelated hues, and only greys
    /// are fine enough to fade with.
    pub fn has_gradients(&self) -> bool {
        self.can_blend() && self.depth == Depth::True
    }

    // -- styles ------------------------------------------------------------

    pub fn text(&self) -> Style {
        Style::new().fg(self.text)
    }

    pub fn strong(&self) -> Style {
        self.text().add_modifier(Modifier::BOLD)
    }

    pub fn dim(&self) -> Style {
        self.receding(self.dim)
    }

    pub fn faint(&self) -> Style {
        self.receding(self.faint)
    }

    pub fn line(&self) -> Style {
        self.receding(self.line)
    }

    pub fn line_strong(&self) -> Style {
        Style::new().fg(self.line_strong)
    }

    pub fn gold(&self) -> Style {
        Style::new().fg(self.gold)
    }

    pub fn mint(&self) -> Style {
        Style::new().fg(self.mint)
    }

    pub fn coral(&self) -> Style {
        Style::new().fg(self.coral)
    }

    /// A button that is not the obvious one to press.
    pub fn button(&self, lit: bool) -> Style {
        if lit {
            self.button_of(self.text)
        } else {
            self.button_of(self.dim)
        }
    }

    /// The same, but saying what kind of thing it does.
    pub fn button_of(&self, color: Color) -> Style {
        match (self.channels(self.line), self.channels(self.text)) {
            (Some(fill), Some(ink)) if self.can_blend() => {
                let color = self.channels(color).unwrap_or(ink);
                let color = self.depth.legible(color, ink, &[fill]);
                Style::new().fg(color.color()).bg(self.line)
            }
            _ => self.receding(color),
        }
    }

    /// The option in force, where it is not the one being looked at.
    pub fn chip(&self) -> Style {
        if self.can_blend() {
            self.strong().bg(self.line)
        } else {
            self.strong().add_modifier(Modifier::REVERSED)
        }
    }

    /// Falls back to the DIM attribute when there is no colour to recede with.
    fn receding(&self, color: Color) -> Style {
        let style = Style::new().fg(color);
        if color == Color::Reset {
            style.add_modifier(Modifier::DIM)
        } else {
            style
        }
    }

    /// A black cat, lightened just enough to be seen on a black page.
    pub fn fur(&self) -> Rgb {
        match self.page {
            Some(page) if page.luminance() < 0.32 => page.mix(Rgb(255, 250, 244), 0.17),
            Some(_) => Rgb(44, 41, 46),
            None => Rgb(84, 80, 88),
        }
    }

    // -- blending ----------------------------------------------------------

    /// `amount` of `to` over `from`. Anything unblendable switches at halfway.
    pub fn blend(&self, from: Color, to: Color, amount: f32) -> Color {
        match (self.channels(from), self.channels(to)) {
            (Some(a), Some(b)) => a.mix(b, amount).color(),
            _ if amount >= 0.5 => to,
            _ => from,
        }
    }

    /// `color` sunk into the page. 0 leaves it alone, 1 hides it.
    pub fn sink(&self, color: Color, amount: f32) -> Color {
        if amount <= 0.0 {
            return color;
        }
        match (self.channels(color), self.page) {
            (Some(rgb), Some(page)) => {
                let sunk = rgb.mix(page, amount);
                if self.has_gradients() {
                    sunk.color()
                } else {
                    sunk.grey().color()
                }
            }
            _ => color,
        }
    }

    fn channels(&self, color: Color) -> Option<Rgb> {
        match color {
            Color::Rgb(r, g, b) => Some(Rgb(r, g, b)),
            Color::Reset => self.page,
            _ => None,
        }
    }

    /// What to ask the terminal for, to get as near to `color` as it can come.
    pub fn nearest(&self, color: Color) -> Color {
        match color {
            Color::Rgb(r, g, b) if self.depth == Depth::Indexed => {
                Color::Indexed(nearest_index(Rgb(r, g, b)))
            }
            _ => color,
        }
    }

    /// Converts the finished frame to what the terminal can show.
    pub fn finish(&self, buffer: &mut Buffer) {
        if self.depth != Depth::Indexed {
            return;
        }
        // A frame has thousands of cells but only a handful of colours.
        let mut known: Vec<(Color, Color)> = Vec::new();
        let mut quantise = |color: Color| {
            if let Some((_, nearest)) = known.iter().find(|(from, _)| *from == color) {
                return *nearest;
            }
            let nearest = self.nearest(color);
            known.push((color, nearest));
            nearest
        };
        for cell in &mut buffer.content {
            cell.fg = quantise(cell.fg);
            cell.bg = quantise(cell.bg);
        }
    }
}

/// The entry of the xterm 256-colour palette that looks most like `colour`.
fn nearest_index(colour: Rgb) -> u8 {
    // Compared by brightness and hue, and not channel by channel, by which
    // gold is as near to green as it is to a darker gold.
    let parts = |rgb: Rgb| {
        let brightness = rgb.brightness();
        let hue = |channel: u8| f32::from(channel) - brightness;
        [brightness, hue(rgb.0), hue(rgb.2)]
    };
    let wanted = parts(colour);
    let distance = |index: &u8| -> f32 {
        let found = parts(indexed(*index));
        wanted.iter().zip(found).map(|(a, b)| (a - b).powi(2)).sum()
    };
    // The first sixteen belong to the terminal's theme and could be anything.
    (16..=255)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(16)
}

/// What an entry of that palette looks like, past the first sixteen: a cube of
/// 6×6×6 colours and then a finer ramp of greys.
fn indexed(index: u8) -> Rgb {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match index.checked_sub(232) {
        Some(grey) => {
            let level = 8 + 10 * grey;
            Rgb(level, level, level)
        }
        None => {
            let at = usize::from(index.saturating_sub(16));
            Rgb(STEPS[at / 36], STEPS[at / 6 % 6], STEPS[at % 6])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(color: Color) -> Rgb {
        match color {
            Color::Rgb(r, g, b) => Rgb(r, g, b),
            other => panic!("not 24-bit: {other:?}"),
        }
    }

    /// Backgrounds people actually use, light and dark.
    const PAGES: &[Rgb] = &[
        Rgb(0, 0, 0),
        Rgb(14, 14, 18),
        Rgb(30, 30, 30),    // VS Code dark
        Rgb(0, 43, 54),     // Solarized dark
        Rgb(40, 42, 54),    // Dracula
        Rgb(46, 52, 64),    // Nord
        Rgb(255, 255, 255), // Terminal.app
        Rgb(253, 246, 227), // Solarized light
        Rgb(239, 241, 245), // Catppuccin Latte
    ];

    #[test]
    fn every_text_colour_is_readable_on_every_background() {
        for page in PAGES {
            let theme = Theme::new(Depth::True, Appearance::Auto, Some(*page));
            for (name, color, minimum) in [
                ("text", theme.text, 9.0),
                ("dim", theme.dim, 6.5),
                ("faint", theme.faint, 4.5),
                ("gold", theme.gold, 4.5),
                ("mint", theme.mint, 4.5),
                ("coral", theme.coral, 4.5),
            ] {
                let ratio = rgb(color).contrast(*page);
                assert!(ratio >= minimum, "{name} on {page:?} is only {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn words_can_be_read_on_whatever_is_painted_behind_them() {
        for page in PAGES {
            for depth in [Depth::True, Depth::Indexed] {
                let theme = Theme::new(depth, Appearance::Auto, Some(*page));
                let seen = |color: Color| match theme.nearest(color) {
                    Color::Indexed(index) => indexed(index),
                    color => rgb(color),
                };
                let (gold, coral) = (theme.button_of(theme.gold), theme.button_of(theme.coral));
                let raised = Style::new().bg(theme.raised);
                for (name, style) in [
                    ("a button", theme.button(false)),
                    ("a lit button", theme.button(true)),
                    ("a golden button", gold),
                    ("a red button", coral),
                    ("a chosen option", theme.chip()),
                    ("a menu", raised.fg(theme.gold)),
                    ("beside it", raised.fg(theme.dim)),
                ] {
                    let ratio = seen(style.fg.unwrap()).contrast(seen(style.bg.unwrap()));
                    assert!(ratio >= 4.5, "{name} on {page:?} is only {ratio:.2}:1");
                }
            }
        }
    }

    #[test]
    fn the_hierarchy_never_inverts() {
        for page in PAGES {
            let theme = Theme::new(Depth::True, Appearance::Auto, Some(*page));
            let steps = [
                theme.line,
                theme.line_strong,
                theme.faint,
                theme.dim,
                theme.text,
            ];
            for pair in steps.windows(2) {
                assert!(
                    rgb(pair[0]).contrast(*page) < rgb(pair[1]).contrast(*page),
                    "{pair:?} are out of order on {page:?}"
                );
            }
        }
    }

    #[test]
    fn an_explicit_appearance_wins_over_a_report_that_disagrees() {
        let dark = Theme::new(Depth::True, Appearance::Dark, Some(Rgb::WHITE));
        assert!(rgb(dark.text).luminance() > 0.5);
        let light = Theme::new(Depth::True, Appearance::Light, Some(Rgb::BLACK));
        assert!(rgb(light.text).luminance() < 0.1);
        // Agreement keeps the real background to blend with.
        let solarized = Rgb(0, 43, 54);
        assert_eq!(
            Theme::new(Depth::True, Appearance::Dark, Some(solarized)).page,
            Some(solarized)
        );
    }

    /// A terminal that will not say what its background is could have any.
    #[cfg(not(windows))]
    #[test]
    fn an_unknown_background_gets_colours_that_work_on_both() {
        let theme = Theme::new(Depth::True, Appearance::Auto, None);
        assert_eq!(theme.text, Color::Reset, "the terminal's own ink");
        assert!(!theme.can_blend());
        for page in [Rgb::BLACK, Rgb::WHITE, Rgb(14, 14, 18), Rgb(253, 246, 227)] {
            for color in [theme.dim, theme.faint, theme.gold, theme.mint, theme.coral] {
                let ratio = rgb(color).contrast(page);
                assert!(ratio >= 3.0, "{color:?} on {page:?} is only {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn colour_depth_follows_the_environment() {
        let detect = |vars: &[(&str, &str)]| {
            Depth::from_environment(|name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_string())
            })
        };
        assert_eq!(
            detect(&[("TERM", "xterm-256color"), ("COLORTERM", "truecolor")]),
            Depth::True
        );
        assert_eq!(detect(&[("TERM", "xterm-ghostty")]), Depth::True);
        assert_eq!(
            detect(&[("COLORTERM", "truecolor"), ("NO_COLOR", "1")]),
            Depth::Mono
        );
        assert_eq!(detect(&[("TERM", "dumb")]), Depth::Mono);
        // The convention is that an *empty* NO_COLOR means nothing.
        assert_ne!(
            detect(&[("TERM", "xterm-256color"), ("NO_COLOR", "")]),
            Depth::Mono
        );
        #[cfg(not(windows))]
        {
            assert_eq!(detect(&[("TERM", "xterm-256color")]), Depth::Indexed);
            assert_eq!(detect(&[("TERM", "linux")]), Depth::Ansi);
        }
    }

    #[test]
    fn quantising_picks_the_grey_ramp_for_greys() {
        assert_eq!(nearest_index(Rgb(0, 0, 0)), 16);
        assert_eq!(nearest_index(Rgb(255, 255, 255)), 231);
        assert_eq!(nearest_index(Rgb(58, 58, 58)), 237);
        assert_eq!(nearest_index(Rgb(255, 215, 95)), 221);
    }

    #[test]
    fn quantising_keeps_gold_from_turning_green() {
        for page in [Rgb(14, 14, 18), Rgb::WHITE, Rgb(253, 246, 227)] {
            let theme = Theme::new(Depth::Indexed, Appearance::Auto, Some(page));
            for step in 0..=20 {
                let shade = rgb(theme.gold).mix(page, step as f32 / 20.0);
                let Rgb(r, g, _) = indexed(nearest_index(shade));
                assert!(r >= g, "{shade:?} on {page:?} became greenish");
            }
        }
    }

    #[test]
    fn a_frame_for_a_256_colour_terminal_contains_no_24_bit_colour() {
        use ratatui::layout::Rect;
        let theme = Theme::new(Depth::Indexed, Appearance::Dark, None);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 8, 1));
        buffer.set_string(0, 0, "neko", theme.gold().bg(theme.raised));
        theme.finish(&mut buffer);
        assert!(buffer
            .content
            .iter()
            .all(|cell| !matches!(cell.fg, Color::Rgb(..)) && !matches!(cell.bg, Color::Rgb(..))));
    }
}
