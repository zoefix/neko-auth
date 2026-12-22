//! Laying out the rows of a dialog, whatever they are.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use super::draw::Density;
use super::{step, Control, Field, Tone};
use crate::text;
use crate::tui::canvas::{Canvas, Target};

/// How far the highlight of a row reaches past its text.
pub const BLEED: u16 = 1;

/// Between the longest label and the values.
pub const GAP: u16 = 3;

/// What goes at the far end of a field.
pub struct Aside {
    /// Several ways of putting it, the longest first.
    pub words: Vec<String>,
    pub tone: Tone,
    /// What pressing it does.
    pub target: Option<Target>,
}

/// Lays rows out from top to bottom, `BLEED` cells in from either side.
pub struct Painter {
    pub canvas: Canvas,
    pub y: u16,
    pub width: u16,
    pub labels: u16,
    /// How much room each dial has for its value. `None` for as much as that
    /// takes up.
    pub dials: Option<u16>,
    /// Whether fields have their label above them.
    pub stacked: bool,
    pub density: Density,
}

impl Painter {
    fn right(&self) -> u16 {
        BLEED + self.width
    }

    fn row(&self, y: u16) -> Rect {
        Rect::new(0, y, self.width + BLEED * 2, 1)
    }

    pub fn note(&mut self, words: &str, tone: Tone) {
        let style = tone.style(&self.canvas);
        let barred = matches!(tone, Tone::Heed | Tone::Danger | Tone::Good);
        let indent = if barred { 2 } else { 0 };
        for line in text::wrap_prose(words, self.width.saturating_sub(indent).into()) {
            if barred {
                self.canvas.put(BLEED, self.y, "▎", style);
            }
            self.canvas.print(BLEED + indent, self.y, &line, style);
            self.y += 1;
        }
    }

    pub fn aside(&mut self, lines: &[String]) {
        for line in lines {
            let style = self.canvas.theme.faint();
            self.canvas.print(BLEED, self.y, line, style);
            self.y += 1;
        }
    }

    pub fn fact(&mut self, label: &str, value: &str, tone: Tone) {
        // There is nothing to type, so a narrower column will do.
        const LEAST: u16 = 14;
        let style = tone.style(&self.canvas);
        let stacked = self.labels + GAP + LEAST > self.width;
        let x = self.label(label, self.canvas.theme.dim(), stacked);
        for line in text::wrap(value, (self.right() - x).into()) {
            self.canvas.print(x, self.y, &line, style);
            self.y += 1;
        }
    }

    /// Writes a label and returns where its value begins.
    fn label(&mut self, label: &str, style: Style, stacked: bool) -> u16 {
        self.canvas.print(BLEED, self.y, label, style);
        if stacked {
            self.y += 1;
            BLEED
        } else {
            BLEED + self.labels + GAP
        }
    }

    pub fn field(&mut self, field: &Field, row: usize, focused: bool, aside: Option<Aside>) {
        let theme = self.canvas.theme;
        let top = self.y;
        // Registered first, so that whatever is drawn on top of it wins.
        self.canvas.target(self.row(top), Target::Row(row));

        match &field.control {
            Control::Tick { on, aside } => self.tick(&field.label, *on, aside, focused),
            Control::Dial { options, at } => self.dial(&field.label, options, *at, row, focused),
            Control::Text(_) | Control::Choice { .. } => {
                let ink = if focused { theme.gold() } else { theme.dim() };
                let x = self.label(&field.label, ink, self.stacked);
                self.canvas.target(self.row(self.y), Target::Row(row));
                match &field.control {
                    Control::Text(input) => {
                        let end = aside.map_or(self.right(), |aside| self.aside_at_end(x, aside));
                        let room = end.saturating_sub(x);
                        if input.is_empty() {
                            self.canvas.print_fit(
                                x,
                                self.y,
                                room,
                                &field.placeholder,
                                theme.faint(),
                            );
                        }
                        input.draw(&mut self.canvas, x, self.y, room, focused);
                        self.y += 1;
                    }
                    Control::Choice { options, at } => self.choice(options, *at, x, row, focused),
                    _ => {}
                }
                if self.density == Density::Airy {
                    let style = if focused { theme.gold() } else { theme.line() };
                    self.canvas.repeat(BLEED, self.y, self.width, "─", style);
                    self.y += 1;
                }
            }
        }

        if field.is_explained_below() && (focused || self.density != Density::Tight) {
            self.aside(&text::wrap_prose(&field.about, self.width.into()));
        }
    }

    /// Puts something at the far end of the line that begins at `x`, and
    /// returns where the rest of it has to stop.
    fn aside_at_end(&mut self, x: u16, aside: Aside) -> u16 {
        /// What a secret takes up, with the cursor behind it.
        const ENOUGH: usize = 13;
        const BEFORE: usize = 2;
        let room = usize::from(self.right() - x);
        let fits = |words: &&String| text::width(words) + BEFORE + ENOUGH <= room;
        let Some(words) = aside.words.iter().find(fits) else {
            return self.right();
        };
        let style = aside.tone.style(&self.canvas);
        let start = self.canvas.print_right(self.right(), self.y, words, style);
        if let Some(target) = aside.target {
            let area = Rect::new(start - 1, self.y, self.right() + BLEED + 1 - start, 1);
            self.canvas.target(area, target);
        }
        start - BEFORE as u16
    }

    /// Marks the row that keys act on, the way the menus do.
    fn mark(&mut self) {
        let theme = self.canvas.theme;
        self.canvas.fill(self.row(self.y), theme.raised);
        self.canvas.put(0, self.y, "▎", theme.gold());
    }

    fn tick(&mut self, label: &str, on: bool, aside: &str, focused: bool) {
        let theme = self.canvas.theme;
        let y = self.y;
        if focused {
            self.mark();
        }
        let (mark, style) = if on {
            ("✓", theme.mint().add_modifier(Modifier::BOLD))
        } else {
            (" ", theme.faint())
        };
        let frame = if focused { theme.gold() } else { theme.faint() };
        self.canvas.print(BLEED, y, "[ ]", frame);
        self.canvas.put(BLEED + 1, y, mark, style);

        // What it is about matters more than what there is to say about it.
        let x = BLEED + 4;
        let room = usize::from(self.right().saturating_sub(x));
        let needed = text::width(label).min(16) + 2 + text::width(aside);
        let end = if aside.is_empty() || needed > room {
            self.right()
        } else {
            let quiet = if focused { theme.dim() } else { theme.faint() };
            self.canvas
                .print_right(self.right(), y, aside, quiet)
                .saturating_sub(2)
        };
        let ink = if on || focused {
            theme.text()
        } else {
            theme.dim()
        };
        self.canvas
            .print_fit(x, y, end.saturating_sub(x), label, ink);
        self.y += 1;
    }

    fn choice(&mut self, options: &[String], at: usize, left: u16, row: usize, focused: bool) {
        let theme = self.canvas.theme;
        let mut x = left;
        for (option, label) in options.iter().enumerate() {
            let most = usize::from(self.right().saturating_sub(left + 2));
            let words = format!(" {} ", text::fit(label, most));
            let width = text::width(&words) as u16;
            if x > left && x + width > self.right() {
                x = left;
                self.y += 1;
            }
            let style = match (option == at, focused) {
                (true, true) => theme
                    .gold()
                    .add_modifier(Modifier::REVERSED | Modifier::BOLD),
                (true, false) => theme.chip(),
                (false, _) => theme.dim(),
            };
            self.canvas.print(x, self.y, &words, style);
            self.canvas.target(
                Rect::new(x, self.y, width, 1),
                Target::Choice { row, option },
            );
            x += width + 1;
        }
        self.y += 1;
    }

    /// A label on the left, and on the right a value between two arrows.
    fn dial(&mut self, label: &str, options: &[String], at: usize, row: usize, focused: bool) {
        let theme = self.canvas.theme;
        let y = self.y;
        if focused {
            self.mark();
        }
        let value = options.get(at).map_or("", String::as_str);
        let wide = self.dials.unwrap_or_else(|| text::width(value) as u16);
        let end = self.right().saturating_sub(1);
        let start = end.saturating_sub(wide + 3).max(BLEED);

        let ink = if focused { theme.gold() } else { theme.dim() };
        let room = start.saturating_sub(BLEED + 1);
        self.canvas.print_fit(BLEED, y, room, label, ink);

        let ink = if focused {
            theme.strong()
        } else {
            theme.text()
        };
        let middle = Rect::new(start + 1, y, end.saturating_sub(start + 1), 1);
        self.canvas.print_centered(middle, y, value, ink);

        if options.len() > 1 {
            let ink = if focused { theme.gold() } else { theme.faint() };
            let next = |forward| Target::Choice {
                row,
                option: step(at, options.len(), forward),
            };
            // The value is the biggest thing to aim at, so it goes on as well.
            self.canvas.target(middle, next(true));
            for (x, symbol, forward) in [(start, "‹", false), (end, "›", true)] {
                self.canvas.put(x, y, symbol, ink);
                let area = Rect::new(x.saturating_sub(1), y, 3, 1);
                self.canvas.target(area, next(forward));
            }
        }
        self.y += 1;
    }
}
