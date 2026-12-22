//! How a dialog is drawn.

use std::time::Duration;

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use super::painter::{Aside, Painter, BLEED, GAP};
use super::{Control, Field, Focus, Form, Room, Row, Tone};
use crate::tui::canvas::{centered, BusySpot, Canvas, Edge, Target};
use crate::tui::motion::{ease_out, progress, shake};
use crate::tui::theme::Theme;
use crate::{i18n, text};

/// Between the border and what is in it.
const SIDES: u16 = 3;

/// The rows that surround what is in a dialog: the border and, while there is
/// room, blank lines above it, below it, and under the buttons.
const ROOMY: u16 = 6;
const SNUG: u16 = 3;

/// The least that a list is worth scrolling through.
const WORTHWHILE: u16 = 12;

impl Form {
    /// Draws the dialog and returns where it went.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        room: &Room,
        hover: Option<Target>,
        motion: bool,
    ) -> Rect {
        let Room {
            whole,
            best,
            headroom,
        } = *room;
        let width = self.width.min(whole.width);
        let sides = if width < 50 { 1 } else { SIDES };
        let inner = width.saturating_sub(2 + sides * 2).max(1);

        let most = whole.height.saturating_sub(headroom);
        let calm = best.height.saturating_sub(headroom);
        let (body, frame) = self.arrange(canvas.theme, inner, most, calm);
        let roomy = frame == ROOMY;
        let needed = body.height + frame;
        let (area, height, at_rest) = if needed > most {
            // It has to be scrolled in any case, and does not have to hide
            // everything else for that.
            let (area, height) = if calm >= WORTHWHILE {
                (best, calm)
            } else {
                (whole, most)
            };
            (area, height, height)
        } else {
            // An error makes it taller, which must not move the top of it.
            let at_rest = needed - body.error;
            let area = if at_rest <= calm { best } else { whole };
            (area, needed, at_rest)
        };
        let mut place = centered(area, width, headroom + at_rest);
        place.y = (place.y + headroom).min(whole.bottom() - height);
        place.height = height;
        if let Some((_, since)) = self.error.as_ref().filter(|_| motion) {
            place.x = place
                .x
                .saturating_add_signed(shake(since.elapsed()))
                .min(whole.right().saturating_sub(width));
        }

        self.frame(canvas, place);

        let view = Rect {
            x: place.x + 1 + sides,
            y: place.y + if roomy { 2 } else { 1 },
            width: inner,
            height: height.saturating_sub(frame),
        };
        self.scrolls = body.height > view.height;
        self.follow(&body, view.height);
        let bled = Rect {
            x: view.x - BLEED,
            width: view.width + BLEED * 2,
            ..view
        };
        canvas.stamp(&body.canvas, self.scroll, bled.intersection(place));
        if self.scrolls && view.height > 0 {
            self.mark_scroll(canvas, place, view, body.height);
        }

        let foot = Rect {
            y: place.bottom().saturating_sub(if roomy { 3 } else { 2 }),
            height: 1,
            ..view
        };
        let left = self.draw_buttons(canvas, foot, hover);
        canvas.busy = Some(BusySpot {
            words: Rect::new(foot.x, foot.y, left.saturating_sub(foot.x + 1), 1),
            border: Some(place),
        });

        if motion {
            let arrived = ease_out(progress(self.opened.elapsed(), Duration::from_millis(140)));
            canvas.sink(place, 0.85 * (1.0 - arrived));
        }
        place
    }

    /// The most generous layout that fits into `calm` rows, or if there is no
    /// such thing, into `most` of them. Also returns what goes around it.
    fn arrange(&self, theme: Theme, width: u16, most: u16, calm: u16) -> (Body, u16) {
        let mut second_best = None;
        for (density, frame) in [
            (Density::Airy, ROOMY),
            (Density::Plain, ROOMY),
            (Density::Snug, ROOMY),
            (Density::Snug, SNUG),
        ] {
            let body = self.body(theme, width, density);
            let height = body.height + frame;
            if height > most {
                continue;
            }
            if height - body.error <= calm {
                return (body, frame);
            }
            second_best = second_best.or(Some((body, frame)));
        }
        second_best.unwrap_or_else(|| (self.body(theme, width, Density::Tight), SNUG))
    }

    /// Draws it as something to print: nothing to press, and as tall as it has
    /// to be.
    pub fn sheet(&self, theme: Theme, width: u16) -> Canvas {
        let width = self.width.min(width);
        let sides = if width < 50 { 1 } else { SIDES };
        let inner = width.saturating_sub(2 + sides * 2).max(1);
        let body = self.body(theme, inner, Density::Plain);

        let place = Rect::new(0, 0, width, body.height + 4);
        let mut canvas = Canvas::new(place, theme);
        self.frame(&mut canvas, place);
        let to = Rect::new(1 + sides - BLEED, 2, inner + BLEED * 2, body.height);
        canvas.stamp(&body.canvas, 0, to.intersection(place));
        canvas
    }

    fn frame(&self, canvas: &mut Canvas, place: Rect) {
        let theme = canvas.theme;
        canvas.clear(place);
        canvas.outline(place, Edge::Round, theme.line_strong());
        if !self.title.is_empty() {
            let title = text::fit(&self.title, usize::from(place.width).saturating_sub(8));
            let title = format!(" {title} ");
            canvas.print(place.x + 2, place.y, &title, theme.strong());
        }
    }

    /// Keeps the focused row in view.
    fn follow(&mut self, body: &Body, height: u16) {
        let furthest = body.height.saturating_sub(height);
        if let Some((top, bottom)) = body.focus.filter(|_| self.following) {
            if top < self.scroll {
                self.scroll = top;
            } else if bottom > self.scroll + height {
                self.scroll = bottom - height;
            }
        }
        self.scroll = self.scroll.min(furthest);
    }

    fn mark_scroll(&self, canvas: &mut Canvas, place: Rect, view: Rect, content: u16) {
        let height = u32::from(view.height);
        let size = (height * height / u32::from(content)).max(1);
        let top = u32::from(self.scroll) * (height - size) / u32::from(content - view.height);
        let style = canvas.theme.dim();
        for y in top..top + size {
            let edge = place.right().saturating_sub(1);
            canvas.put(edge, view.y + y as u16, "▐", style);
        }
    }

    /// Returns where the first of them begins.
    fn draw_buttons(&self, canvas: &mut Canvas, foot: Rect, hover: Option<Target>) -> u16 {
        let theme = canvas.theme;
        let color = if self.danger { theme.coral } else { theme.gold };
        let mut buttons = vec![(Focus::Cancel, Target::Cancel, &self.cancel)];
        buttons.extend(
            (self.alternative.as_ref())
                .map(|label| (Focus::Alternative, Target::Alternative, label)),
        );
        buttons.extend((self.submit.as_ref()).map(|l| (Focus::Submit, Target::Submit, l)));

        // As much room around the words as there is, down to none.
        let least = |buttons: &[(Focus, Target, &String)]| {
            let words: usize = buttons.iter().map(|(.., label)| text::width(label)).sum();
            words + buttons.len() - 1
        };
        if least(&buttons) > foot.width.into() {
            buttons.retain(|(_, target, _)| *target != Target::Alternative);
        }
        let spare = usize::from(foot.width).saturating_sub(least(&buttons));
        let (pad, gap) = [(2, 2), (1, 2), (1, 1)]
            .into_iter()
            .find(|(pad, gap)| buttons.len() * pad * 2 + (buttons.len() - 1) * (gap - 1) <= spare)
            .unwrap_or((0, 1));

        let filled = |color: Color| {
            Style::new()
                .fg(color)
                .add_modifier(Modifier::REVERSED | Modifier::BOLD)
        };
        let mut right = foot.right();
        for (stop, target, label) in buttons.into_iter().rev() {
            let is_focused = self.focus == stop;
            let is_hovered = hover == Some(target);
            // Enter submits from any field, so that button stays lit unless
            // Enter would currently mean something else.
            let is_lit = is_focused
                || stop == Focus::Submit && (is_hovered || matches!(self.focus, Focus::Row(_)));
            let style = match (stop, is_lit) {
                (Focus::Cancel, true) => filled(theme.text),
                (Focus::Cancel, false) => theme.button(is_hovered),
                (_, true) => filled(color),
                (_, false) => theme.button_of(color),
            };
            let mark = if is_focused && pad > 0 { "▸" } else { "" };
            let words = format!("{mark:pad$}{label}{:pad$}", "");
            let start = canvas.print_right(right, foot.y, &words, style);
            canvas.target(Rect::new(start, foot.y, right - start, 1), target);
            right = start.saturating_sub(gap as u16);
        }
        right + gap as u16
    }

    fn body(&self, theme: Theme, width: u16, density: Density) -> Body {
        // Laid out twice: once onto nothing, to find out how tall it is.
        let lay_out = |height| {
            let area = Rect::new(0, 0, width + BLEED * 2, height);
            self.lay_out(Canvas::new(area, theme), width, density)
        };
        lay_out(lay_out(0).height)
    }

    /// How wide the widest option of any such control is.
    fn widest(&self, such: fn(&Control) -> bool) -> u16 {
        let options = self
            .fields()
            .filter_map(|field| match &field.control {
                Control::Choice { options, .. } | Control::Dial { options, .. } => {
                    such(&field.control).then_some(options)
                }
                _ => None,
            })
            .flatten();
        options.map(|option| text::width(option)).max().unwrap_or(0) as u16
    }

    /// How much room the values of the dials get if they are to line up.
    /// `None` if some label would have to be cut off for that.
    fn dials(&self, width: u16) -> Option<u16> {
        let is_dial = |control: &Control| matches!(control, Control::Dial { .. });
        let dials = self.widest(is_dial);
        let mut labels = self
            .fields()
            .filter(|field| is_dial(&field.control))
            .map(|field| text::width(&field.label) as u16);
        labels
            .all(|label| label + dials + 5 <= width)
            .then_some(dials)
    }

    fn lay_out(&self, canvas: Canvas, width: u16, density: Density) -> Body {
        // Those out of sight count as well: were the others to move over when
        // one turns up, there would be no telling what has changed.
        let labels = self
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Fact { label, .. } => Some(text::width(label)),
                Row::Field(field) => match field.control {
                    Control::Tick { .. } | Control::Dial { .. } => None,
                    _ => Some(text::width(&field.label)),
                },
                Row::Note { .. } => None,
            })
            .max()
            .unwrap_or(0) as u16;
        // Side by side only while the value still gets most of the line, and
        // nothing that there is to choose from has to be cut off.
        let widest = self.widest(|control| matches!(control, Control::Choice { .. }));
        let value = (widest + 2).max(20);

        let mut painter = Painter {
            canvas,
            y: 0,
            width,
            labels,
            dials: self.dials(width),
            stacked: labels + GAP + value > width,
            density,
        };
        let last_field = self
            .rows
            .iter()
            .rposition(|row| matches!(row, Row::Field(field) if !field.hidden));
        let mut focus = None;
        let mut before: Option<&Row> = None;

        for (index, row) in self.rows.iter().enumerate() {
            if row.is_hidden() {
                continue;
            }
            if let Some(before) = before {
                painter.y += gap(before, row, density);
            }
            let top = painter.y;
            let focused = self.focus == Focus::Row(index);
            match row {
                Row::Note { text, tone, .. } => painter.note(text, *tone),
                Row::Fact {
                    label, value, tone, ..
                } => painter.fact(label, value, *tone),
                Row::Field(field) => {
                    let aside = self.aside_of(field, index, focused);
                    painter.field(field, index, focused, aside);
                }
            }
            if focused {
                focus = Some((top, painter.y));
            }
            if last_field == Some(index) {
                self.explain_dial(&mut painter);
            }
            before = Some(row);
        }

        let undisturbed = painter.y;
        if let Some((message, _)) = &self.error {
            painter.y += u16::from(before.is_some());
            let top = painter.y;
            painter.note(message, Tone::Danger);
            // An error nobody can see may as well not have been shown.
            focus = Some((top, painter.y));
        }
        Body {
            height: painter.y,
            error: painter.y - undisturbed,
            canvas: painter.canvas,
            focus,
        }
    }

    /// What there is to say, or to press, at the far end of a field.
    fn aside_of(&self, field: &Field, row: usize, focused: bool) -> Option<Aside> {
        let Control::Text(input) = &field.control else {
            return None;
        };
        if input.is_empty() {
            return None;
        }
        if field.showable {
            let word = if input.is_revealed() {
                i18n::hide_key()
            } else {
                i18n::show_key()
            };
            let with_key = focused.then(|| format!("Ctrl+R {word}"));
            return Some(Aside {
                words: with_key.into_iter().chain([word]).collect(),
                tone: Tone::Quiet,
                target: Some(Target::Show(row)),
            });
        }
        let aside = |words: String, tone| Aside {
            words: vec![words],
            tone,
            target: None,
        };
        let length = input.as_str().chars().count();
        if length < field.least {
            let words = i18n::characters_short(field.least - length);
            return Some(aside(words, Tone::Quiet));
        }
        let first = self.find(field.repeats).map(|first| &first.control);
        matches!(first, Some(Control::Text(first)) if first.as_str() == input.as_str())
            .then(|| aside("✓".to_string(), Tone::Good))
    }

    /// Explains the focused dial below the last of them, in a space that is
    /// as tall as the longest explanation, so that nothing jumps about.
    fn explain_dial(&self, painter: &mut Painter) {
        let explanation = |row: &Row| match row {
            Row::Field(field) if matches!(field.control, Control::Dial { .. }) && !field.hidden => {
                text::wrap_prose(&field.about, painter.width.into())
            }
            _ => Vec::new(),
        };
        let lines = match self.focus {
            Focus::Row(row) => explanation(&self.rows[row]),
            _ => Vec::new(),
        };
        let height = match painter.density {
            Density::Tight => lines.len(),
            _ => self
                .rows
                .iter()
                .map(explanation)
                .map(|l| l.len())
                .max()
                .unwrap_or(0),
        };
        if height == 0 {
            return;
        }
        painter.y += u16::from(painter.density <= Density::Plain);
        let bottom = painter.y + height as u16;
        painter.aside(&lines);
        painter.y = bottom;
    }
}

/// How much air there is between the rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Density {
    /// Fields are underlined.
    Airy,
    /// They are not, but paragraphs are still set apart.
    Plain,
    Snug,
    /// Only the focused field is explained.
    Tight,
}

struct Body {
    canvas: Canvas,
    height: u16,
    /// How much of that is there only because of an error.
    error: u16,
    focus: Option<(u16, u16)>,
}

/// Blank lines between two rows. Things of a kind sit together.
fn gap(before: &Row, after: &Row, density: Density) -> u16 {
    let airy = density == Density::Airy;
    let is_tick = |field: &Field| matches!(field.control, Control::Tick { .. });
    match (before, after) {
        (Row::Field(before), Row::Field(after)) => {
            // Everything else is set apart by its underline.
            let apart = (is_tick(before) && !is_tick(after)) || before.is_explained_below();
            u16::from(airy && apart)
        }
        (Row::Fact { .. }, Row::Fact { .. }) => 0,
        (Row::Note { .. }, Row::Note { .. }) => u16::from(density <= Density::Plain),
        _ => 1,
    }
}

/// The light that runs around a dialog while something slow happens.
pub fn chase(canvas: &mut Canvas, border: Rect, elapsed: Duration) {
    const TAIL: usize = 14;
    const CELLS_PER_SECOND: f32 = 60.0;
    let theme = canvas.theme;
    if !theme.can_blend() || border.width < 2 || border.height < 2 {
        return;
    }
    let path = perimeter(border);
    let head = (elapsed.as_secs_f32() * CELLS_PER_SECOND) as usize;
    for step in 0..TAIL {
        let (x, y) = path[(head + path.len() * 2 - step) % path.len()];
        let glow = 1.0 - step as f32 / TAIL as f32;
        if canvas.area().contains((x, y).into()) {
            let cell = &mut canvas.buf[(x, y)];
            cell.fg = theme.blend(cell.fg, theme.gold, glow);
        }
    }
}

/// Every cell of a border once, clockwise from the top left.
fn perimeter(area: Rect) -> Vec<(u16, u16)> {
    let (right, bottom) = (area.right() - 1, area.bottom() - 1);
    let top = (area.x..right).map(|x| (x, area.y));
    let down = (area.y..bottom).map(|y| (right, y));
    let back = (area.x + 1..=right).rev().map(|x| (x, bottom));
    let up = (area.y + 1..=bottom).rev().map(|y| (area.x, y));
    top.chain(down).chain(back).chain(up).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::theme::{Appearance, Depth};

    #[test]
    fn a_sheet_is_as_tall_as_what_is_on_it() {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let form = Form::new("GitHub")
            .fact("Account".into(), "zoe@example.com", Tone::Plain)
            .fact("Type".into(), "TOTP", Tone::Plain);
        assert_eq!(
            form.sheet(theme, 40).text(),
            "\
╭─ GitHub ─────────────────────────────╮
│                                      │
│ Account   zoe@example.com            │
│ Type      TOTP                       │
│                                      │
╰──────────────────────────────────────╯
"
        );
        for width in 1..90 {
            form.sheet(theme, width);
        }
    }

    #[test]
    fn a_border_is_followed_all_the_way_round() {
        let path = perimeter(Rect::new(2, 1, 5, 3));
        assert_eq!(path.len(), 2 * (5 + 3) - 4);
        let mut seen = path.clone();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), path.len());
    }
}
