//! The cat.
//!
//! Drawn in half blocks, so one character cell holds two pixels, one above the
//! other. It watches while an email is typed and shuts its eyes for a password.

use std::time::Duration;

use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use super::canvas::Canvas;
use super::theme::{Rgb, Theme};

/// The head and ears. The eyes are painted on top.
const HEAD: [&str; 12] = [
    "..##............##..",
    "..###..........###..",
    ".#ii##........##ii#.",
    ".#iii##########iii#.",
    ".##################.",
    "####################",
    "####################",
    "####################",
    "####################",
    ".########nn########.",
    ".##################.",
    "...##############...",
];

pub const WIDTH: u16 = 20;
/// In rows of text. The last is hidden when the cat peers over something.
pub const HEIGHT: u16 = 6;

/// The left edges of the eyes, their top, and their size.
const EYES: [usize; 2] = [2, 12];
const EYES_TOP: usize = 4;
const EYE: (usize, usize) = (6, 5);
const PUPIL: (usize, usize) = (2, 3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eyes {
    /// Where the pupils are: -1, 0 or 1 each way.
    Open {
        across: i8,
        down: i8,
    },
    Shut,
}

impl Eyes {
    pub const AHEAD: Eyes = Eyes::Open { across: 0, down: 0 };

    /// Eyes that blink now and then.
    pub fn blinking(self, elapsed: Duration) -> Eyes {
        // Two unequal gaps, so that it does not look like clockwork.
        let at = elapsed.as_millis() % 7300;
        let blink = 3100..3230;
        let again = 6900..7030;
        if blink.contains(&at) || again.contains(&at) {
            Eyes::Shut
        } else {
            self
        }
    }
}

struct Coat {
    fur: Color,
    inner_ear: Color,
    eye: Option<Color>,
    pupil: Option<Color>,
    /// Where the light catches it.
    glint: Option<Color>,
    nose: Color,
}

impl Coat {
    fn new(theme: &Theme) -> Coat {
        let rgb = |c: Rgb| Color::Rgb(c.0, c.1, c.2);
        const AMBER: Rgb = Rgb(255, 200, 97);

        if theme.is_mono() {
            // One colour to work with, so the eyes are holes.
            return Coat {
                fur: Color::Reset,
                inner_ear: Color::Reset,
                eye: None,
                pupil: Some(Color::Reset),
                glint: Some(Color::Reset),
                nose: Color::Reset,
            };
        }
        if theme.square_corners() {
            return Coat {
                fur: Color::DarkGray,
                inner_ear: Color::DarkGray,
                eye: Some(Color::Yellow),
                pupil: Some(Color::Black),
                glint: Some(Color::White),
                nose: Color::DarkGray,
            };
        }
        let fur = theme.fur();
        Coat {
            fur: rgb(fur),
            inner_ear: rgb(fur.mix(Rgb(214, 134, 120), 0.32)),
            eye: Some(rgb(AMBER)),
            pupil: Some(rgb(Rgb(20, 17, 14))),
            glint: Some(rgb(Rgb(255, 246, 224))),
            nose: rgb(fur.mix(Rgb(230, 142, 128), 0.75)),
        }
    }

    fn pixel(&self, x: usize, y: usize, eyes: Eyes) -> Option<Color> {
        if let Some(painted) = self.eye_pixel(x, y, eyes) {
            return painted;
        }
        match HEAD[y].as_bytes()[x] {
            b'#' => Some(self.fur),
            b'i' => Some(self.inner_ear),
            b'n' => Some(self.nose),
            _ => None,
        }
    }

    /// `None` where there is no eye; `Some(None)` where an eye is a hole.
    fn eye_pixel(&self, x: usize, y: usize, eyes: Eyes) -> Option<Option<Color>> {
        let left = EYES
            .iter()
            .find(|left| (**left..**left + EYE.0).contains(&x))?;
        let (x, y) = (x - left, y.checked_sub(EYES_TOP).filter(|y| *y < EYE.1)?);
        let side = x == 0 || x == EYE.0 - 1;

        match eyes {
            Eyes::Shut => {
                let lid = if side { y == 3 } else { y == 2 };
                lid.then_some(self.eye)
            }
            Eyes::Open { .. } if side && (y == 0 || y == EYE.1 - 1) => None,
            Eyes::Open { across, down } => {
                let left = (2 + i32::from(across)) as usize;
                let top = (1 + i32::from(down)) as usize;
                let pupil =
                    (left..left + PUPIL.0).contains(&x) && (top..top + PUPIL.1).contains(&y);
                Some(match pupil {
                    true if (x, y) == (left, top) => self.glint,
                    true => self.pupil,
                    false => self.eye,
                })
            }
        }
    }
}

/// Draws the cat with its top left corner at `x`, `y`, showing `rows` of it.
pub fn draw(canvas: &mut Canvas, x: u16, y: u16, rows: u16, eyes: Eyes) {
    let coat = Coat::new(&canvas.theme);
    let mono = canvas.theme.is_mono();

    for row in 0..rows.min(HEIGHT) {
        for column in 0..WIDTH {
            let upper = coat.pixel(column.into(), usize::from(row) * 2, eyes);
            let lower = coat.pixel(column.into(), usize::from(row) * 2 + 1, eyes);
            let (symbol, style) = match (upper, lower) {
                (None, None) => continue,
                (Some(color), None) => ("▀", Style::new().fg(color)),
                (None, Some(color)) => ("▄", Style::new().fg(color)),
                (Some(a), Some(b)) if a == b && mono => ("█", Style::new()),
                // Painted as background too, so that a terminal with extra
                // line spacing does not show the page through the cat.
                (Some(a), Some(b)) if a == b => ("█", Style::new().fg(a).bg(a)),
                (Some(a), Some(b)) => ("▀", Style::new().fg(a).bg(b)),
            };
            canvas.put(x + column, y + row, symbol, style);
        }
    }
}

/// Draws the cat in the middle of `area`, at its top.
pub fn draw_centered(canvas: &mut Canvas, area: Rect, eyes: Eyes) {
    if area.width >= WIDTH {
        draw(
            canvas,
            area.x + (area.width - WIDTH) / 2,
            area.y,
            HEIGHT,
            eyes,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Appearance, Depth};
    use super::*;

    #[test]
    fn the_picture_is_the_size_it_says() {
        assert_eq!(HEAD.len(), usize::from(HEIGHT) * 2);
        for row in HEAD {
            assert_eq!(row.len(), usize::from(WIDTH), "{row}");
        }
    }

    #[test]
    fn the_pupils_stay_inside_the_eyes() {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let coat = Coat::new(&theme);
        for across in -1..=1 {
            for down in -1..=1 {
                let eyes = Eyes::Open { across, down };
                let dark = (0..12)
                    .flat_map(|y| (0..20).map(move |x| (x, y)))
                    .filter(|(x, y)| coat.pixel(*x, *y, eyes) == coat.pupil)
                    .count();
                // Both of them whole, but for the glint.
                assert_eq!(dark, 2 * (PUPIL.0 * PUPIL.1 - 1), "{eyes:?}");
            }
        }
    }

    #[test]
    fn shutting_its_eyes_hides_every_pupil() {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let coat = Coat::new(&theme);
        for y in 0..12 {
            for x in 0..20 {
                assert_ne!(coat.pixel(x, y, Eyes::Shut), coat.pupil);
            }
        }
    }

    #[test]
    fn it_can_be_drawn_without_any_colour() {
        let theme = Theme::new(Depth::Mono, Appearance::Auto, None);
        let mut canvas = Canvas::new(Rect::new(0, 0, 30, 8), theme);
        draw_centered(&mut canvas, Rect::new(0, 1, 30, 7), Eyes::AHEAD);
        let text = canvas.text();
        assert!(text.contains('█'));
        // The eyes are gaps in it rather than colours on it.
        assert!(text.lines().nth(4).unwrap().contains('▄') || text.contains('▀'));
    }
}
