//! The surface everything is drawn on.
//!
//! A canvas records what was drawn *and* what can be pressed: each interactive
//! thing registers its rectangle as it is painted, so the mouse can never
//! disagree with the picture.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};

use super::command::Command;
use super::theme::Theme;
use crate::text;

/// What pressing a place on the screen does.
///
/// Cards and menu items go by what they are rather than by where: by the time
/// a press is dealt with, there may be something else in that place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The card of the account with this id.
    Card([u8; 16]),
    /// A row of a dialog.
    Row(usize),
    /// One of the options offered by a row.
    Choice {
        row: usize,
        option: usize,
    },
    /// Shows the secret in a row, or hides it again.
    Show(usize),
    /// A line of a menu.
    Item(Command),
    Submit,
    /// The other way of submitting.
    Alternative,
    Cancel,
    /// The same as pressing a key.
    Key(KeyCode, KeyModifiers),
    /// The same as typing a command.
    Run(Command),
    /// A message, which goes away when pressed.
    Toast,
    /// Around a dialog.
    Outside,
    /// Part of a dialog, but nothing in particular.
    Inert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Round,
    Heavy,
}

/// Where to show that work is under way: a line for the words, and the border
/// for the light that runs around it.
#[derive(Debug, Clone, Copy)]
pub struct BusySpot {
    pub words: Rect,
    pub border: Option<Rect>,
}

#[derive(Clone)]
pub struct Canvas {
    pub buf: Buffer,
    pub theme: Theme,
    pub cursor: Option<Position>,
    pub busy: Option<BusySpot>,
    hits: Vec<(Rect, Target)>,
}

impl Canvas {
    pub fn new(area: Rect, theme: Theme) -> Self {
        Canvas {
            buf: Buffer::empty(area),
            theme,
            cursor: None,
            busy: None,
            hits: Vec::new(),
        }
    }

    pub fn area(&self) -> Rect {
        self.buf.area
    }

    fn contains(&self, x: u16, y: u16) -> bool {
        self.area().contains(Position::new(x, y))
    }

    // -- text --------------------------------------------------------------

    /// Writes `text` and returns the column after it. Clipped, not wrapped.
    pub fn print(&mut self, x: u16, y: u16, text: &str, style: Style) -> u16 {
        if !self.contains(x, y) {
            return x;
        }
        let text = text::clean(text);
        self.buf.set_stringn(x, y, text, usize::MAX, style).0
    }

    /// Like [`print`](Self::print), shortening to `width` with an ellipsis.
    pub fn print_fit(&mut self, x: u16, y: u16, width: u16, text: &str, style: Style) -> u16 {
        self.print(x, y, &text::fit(text, width.into()), style)
    }

    /// Writes `text` so that it ends just before column `right`. Returns where
    /// it starts.
    pub fn print_right(&mut self, right: u16, y: u16, text: &str, style: Style) -> u16 {
        let x = right.saturating_sub(text::width(text) as u16);
        self.print(x, y, text, style);
        x
    }

    pub fn print_centered(&mut self, area: Rect, y: u16, text: &str, style: Style) {
        let text = text::fit(text, area.width.into());
        let x = area.x + (area.width - text::width(&text) as u16) / 2;
        self.print(x, y, &text, style);
    }

    pub fn repeat(&mut self, x: u16, y: u16, width: u16, symbol: &str, style: Style) {
        for column in x..x.saturating_add(width) {
            self.put(column, y, symbol, style);
        }
    }

    pub fn put(&mut self, x: u16, y: u16, symbol: &str, style: Style) {
        if self.contains(x, y) {
            self.buf[(x, y)].set_symbol(symbol).set_style(style);
        }
    }

    // -- shapes ------------------------------------------------------------

    pub fn outline(&mut self, area: Rect, edge: Edge, style: Style) {
        if area.width < 2 || area.height < 2 {
            return;
        }
        let [top_left, top_right, bottom_left, bottom_right, across, down] = match edge {
            Edge::Round if self.theme.square_corners() => ["┌", "┐", "└", "┘", "─", "│"],
            Edge::Round => ["╭", "╮", "╰", "╯", "─", "│"],
            Edge::Heavy => ["┏", "┓", "┗", "┛", "━", "┃"],
        };
        let (right, bottom) = (area.right() - 1, area.bottom() - 1);

        self.repeat(area.x + 1, area.y, area.width - 2, across, style);
        self.repeat(area.x + 1, bottom, area.width - 2, across, style);
        for y in area.y + 1..bottom {
            self.put(area.x, y, down, style);
            self.put(right, y, down, style);
        }
        self.put(area.x, area.y, top_left, style);
        self.put(right, area.y, top_right, style);
        self.put(area.x, bottom, bottom_left, style);
        self.put(right, bottom, bottom_right, style);
    }

    /// Blanks an area, taking its hit targets with it.
    pub fn clear(&mut self, area: Rect) {
        let area = area.intersection(self.area());
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                self.buf[(x, y)].reset();
            }
            // Clearing half of a wide character would leave the terminal to
            // draw the other half over the edge of whatever goes here.
            if area.x > self.area().x {
                let before = &mut self.buf[(area.x - 1, y)];
                if text::width(before.symbol()) > 1 {
                    before.set_symbol(" ");
                }
            }
        }
        self.target(area, Target::Inert);
    }

    pub fn fill(&mut self, area: Rect, color: Color) {
        let area = area.intersection(self.area());
        self.buf.set_style(area, Style::new().bg(color));
    }

    /// Fades an area into the page: 0 leaves it alone, 1 hides it.
    pub fn sink(&mut self, area: Rect, amount: f32) {
        if amount <= 0.0 {
            return;
        }
        let theme = self.theme;
        let area = area.intersection(self.area());
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let cell = &mut self.buf[(x, y)];
                if theme.can_blend() {
                    cell.fg = theme.sink(cell.fg, amount);
                    if cell.bg != Color::Reset {
                        cell.bg = theme.sink(cell.bg, amount);
                    }
                } else if amount >= 0.5 {
                    // Nothing to fade into, so everything is made equally
                    // quiet instead.
                    cell.set_style(theme.line());
                    cell.bg = Color::Reset;
                    cell.modifier
                        .remove(Modifier::BOLD | Modifier::REVERSED | Modifier::UNDERLINED);
                }
            }
        }
    }

    // -- interaction -------------------------------------------------------

    pub fn target(&mut self, area: Rect, target: Target) {
        let area = area.intersection(self.area());
        if !area.is_empty() {
            self.hits.push((area, target));
        }
    }

    /// The topmost thing at a position.
    pub fn hit(&self, x: u16, y: u16) -> Option<Target> {
        let at = Position::new(x, y);
        self.hits
            .iter()
            .rev()
            .find(|(area, _)| area.contains(at))
            .map(|(_, target)| *target)
    }

    /// The rectangle a target was drawn in.
    pub fn place_of(&self, target: Target) -> Option<Rect> {
        self.hits
            .iter()
            .rev()
            .find(|(_, candidate)| *candidate == target)
            .map(|(area, _)| *area)
    }

    // -- layers ------------------------------------------------------------

    /// Copies part of another canvas onto this one: its rows from `skip`
    /// onwards, as many as `to` has room for. Whatever would fall outside is
    /// neither drawn nor pressable.
    pub fn stamp(&mut self, layer: &Canvas, skip: u16, to: Rect) {
        let from = layer.area();
        let to = to.intersection(self.area());
        let rows = to.height.min(from.height.saturating_sub(skip));
        let columns = to.width.min(from.width);

        for dy in 0..rows {
            for dx in 0..columns {
                self.buf[(to.x + dx, to.y + dy)] =
                    layer.buf[(from.x + dx, from.y + skip + dy)].clone();
            }
        }

        let window = Rect::new(from.x, from.y + skip, columns, rows);
        let moved = |x: u16, y: u16| (x - window.x + to.x, y - window.y + to.y);
        for (area, target) in &layer.hits {
            let seen = area.intersection(window);
            if !seen.is_empty() {
                let (x, y) = moved(seen.x, seen.y);
                self.hits
                    .push((Rect::new(x, y, seen.width, seen.height), *target));
            }
        }
        if let Some(cursor) = layer.cursor.filter(|at| window.contains(*at)) {
            let (x, y) = moved(cursor.x, cursor.y);
            self.cursor = Some(Position::new(x, y));
        }
    }

    // -- reading back ------------------------------------------------------

    /// What a row shows, from left to right, a character at a time.
    pub fn row(&self, y: u16) -> impl Iterator<Item = (Style, &str)> {
        let area = self.area();
        let mut hidden = 0;
        (area.x..area.right()).filter_map(move |x| {
            // The second half of a wide character.
            if hidden > 0 {
                hidden -= 1;
                return None;
            }
            let cell = &self.buf[(x, y)];
            hidden = text::width(cell.symbol()).saturating_sub(1);
            Some((cell.style(), cell.symbol()))
        })
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        let area = self.area();
        let mut out = String::new();
        for y in area.y..area.bottom() {
            let line: String = self.row(y).map(|(_, symbol)| symbol).collect();
            out.push_str(line.trim_end_matches(' '));
            out.push('\n');
        }
        out
    }
}

/// `area` made smaller on each side.
pub fn inset(area: Rect, horizontal: u16, vertical: u16) -> Rect {
    Rect {
        x: area.x + horizontal.min(area.width / 2),
        y: area.y + vertical.min(area.height / 2),
        width: area.width.saturating_sub(horizontal * 2),
        height: area.height.saturating_sub(vertical * 2),
    }
}

/// How much of the `spare` height goes above something for it to sit slightly
/// above centre, which is where the eye expects it.
pub fn lead(spare: u16) -> u16 {
    (u32::from(spare) * 2 / 5) as u16
}

/// A rectangle of the given size in the middle of `area`, as [`lead`] has it.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + lead(area.height - height),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Appearance, Depth};
    use super::*;

    fn canvas(width: u16, height: u16) -> Canvas {
        Canvas::new(
            Rect::new(0, 0, width, height),
            Theme::new(Depth::True, Appearance::Dark, None),
        )
    }

    #[test]
    fn no_window_is_too_tall_for_the_middle_of_it() {
        assert_eq!(
            centered(Rect::new(0, 0, 80, 24), 60, 9),
            Rect::new(10, 6, 60, 9)
        );
        let middle = centered(Rect::new(0, 0, 1, u16::MAX), 60, 5);
        assert_eq!((middle.y, middle.width), (26_212, 1));
    }

    #[test]
    fn drawing_outside_is_ignored_rather_than_fatal() {
        let mut canvas = canvas(4, 2);
        assert_eq!(canvas.print(9, 0, "x", Style::new()), 9);
        canvas.print(0, 9, "x", Style::new());
        canvas.put(4, 0, "x", Style::new());
        canvas.outline(Rect::new(2, 0, 9, 9), Edge::Round, Style::new());
        canvas.clear(Rect::new(3, 1, 9, 9));
        canvas.sink(Rect::new(0, 0, 99, 99), 0.5);
        canvas.print(2, 0, "long text", Style::new());
        assert_eq!(canvas.text().lines().count(), 2);
    }

    #[test]
    fn the_last_thing_drawn_is_the_one_pressed() {
        let mut canvas = canvas(10, 4);
        canvas.target(Rect::new(0, 0, 10, 4), Target::Card([0; 16]));
        canvas.target(Rect::new(2, 1, 4, 2), Target::Submit);
        assert_eq!(canvas.hit(3, 1), Some(Target::Submit));
        assert_eq!(canvas.hit(0, 0), Some(Target::Card([0; 16])));
        assert_eq!(canvas.hit(10, 0), None);

        // A dialog drawn over a card must not let presses through.
        canvas.clear(Rect::new(0, 0, 10, 4));
        assert_eq!(canvas.hit(3, 1), Some(Target::Inert));
    }

    #[test]
    fn a_layer_is_clipped_along_with_what_can_be_pressed() {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let mut layer = Canvas::new(Rect::new(0, 0, 6, 5), theme);
        for y in 0..5 {
            layer.print(0, y, &format!("row {y}"), Style::new());
        }
        layer.target(Rect::new(0, 0, 6, 1), Target::Row(0));
        layer.target(Rect::new(0, 3, 6, 2), Target::Row(3));
        layer.cursor = Some(Position::new(2, 0));

        let mut canvas = canvas(10, 6);
        canvas.stamp(&layer, 2, Rect::new(1, 1, 6, 2));
        assert_eq!(canvas.text(), "\n row 2\n row 3\n\n\n\n");
        // Scrolled out of view: neither pressable nor holding the cursor.
        assert_eq!(canvas.place_of(Target::Row(0)), None);
        assert_eq!(canvas.cursor, None);
        // Half in view: pressable only where it shows.
        assert_eq!(canvas.place_of(Target::Row(3)), Some(Rect::new(1, 2, 6, 1)));
    }

    #[test]
    fn clearing_over_half_a_wide_character_removes_all_of_it() {
        let mut canvas = canvas(8, 1);
        canvas.print(0, 0, "公司公司", Style::new());
        canvas.clear(Rect::new(3, 0, 5, 1));
        assert_eq!(canvas.text(), "公\n");
    }
}
