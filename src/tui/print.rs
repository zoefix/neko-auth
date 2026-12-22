//! The panel's looks, for commands that print something and leave.
//!
//! Everything is drawn on a canvas as usual, and then written out as lines
//! that stay in the scrollback like any other output.

use std::time::Duration;

use crossterm::style::{ContentStyle, StyledContent};
use ratatui::backend::IntoCrossterm;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use super::canvas::Canvas;
use super::card::{self, Card};
use super::codes::Reading;
use super::door::remember_email;
use super::form::{Form, Tone};
use super::grid::{comfortable_width, Grid};
use super::theme::{Appearance, Depth, Theme};
use crate::otp::{self, OtpKind};
use crate::text;
use crate::vault::Account;

/// How far everything is set in from the edge of the window.
const MARGIN: u16 = 2;

/// Prose is easier to read in lines no longer than this.
const MEASURE: u16 = 76;

/// An account, and as much of its code as there is to be seen.
pub struct Listed<'a> {
    pub account: &'a Account,
    pub code: Shown<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown<'a> {
    Digits(&'a str),
    /// Counter-based. Such a code is used up by being seen, and nobody asks for
    /// all of them at once.
    Covered,
    /// There is none, since the account is damaged.
    Damaged,
}

#[derive(Clone, Copy)]
pub struct Printer {
    theme: Theme,
    /// Of the window, in cells.
    width: u16,
}

impl Printer {
    /// The terminal is not asked what its background is: the answer could come
    /// after the program has left, and end up as text at the shell's prompt.
    pub fn new(appearance: Appearance, width: u16) -> Printer {
        Printer {
            theme: Theme::new(Depth::detect(), appearance, None),
            width: width.max(1),
        }
    }

    // -- accounts ----------------------------------------------------------

    /// Accounts as cards, under a line that sums them up.
    pub fn cards(&self, listed: &[Listed<'_>], now: u64, count: &str, aside: &str) -> String {
        let room = self.room();
        let accounts = listed.iter().map(|entry| entry.account);
        let grid = Grid::arrange(listed.len(), comfortable_width(accounts), room, 0);

        let last = grid.columns.min(listed.len()).saturating_sub(1);
        let (x, width) = grid.column(last);
        let mut out = self.summary(count, aside, x + width);
        for row in listed.chunks(grid.columns) {
            let mut canvas = self.canvas(card::HEIGHT);
            for (column, entry) in row.iter().enumerate() {
                let (x, width) = grid.column(column);
                let area = Rect::new(MARGIN + x, 0, width, card::HEIGHT);
                self.draw_card(&mut canvas, area, entry, now);
            }
            out.push_str(&self.lines(&canvas));
        }
        out
    }

    /// One account on a card of its own, as wide as its name needs.
    pub fn card(&self, entry: &Listed<'_>, now: u64) -> String {
        let issuer = entry.account.issuer.as_deref().unwrap_or("");
        let name = text::width(issuer).max(text::width(&entry.account.label));
        let width = (name as u16).saturating_add(4).clamp(34, 52);
        let mut canvas = self.canvas(card::HEIGHT);
        let area = Rect::new(MARGIN, 0, width.min(self.room()), card::HEIGHT);
        self.draw_card(&mut canvas, area, entry, now);
        self.lines(&canvas)
    }

    fn draw_card(&self, canvas: &mut Canvas, area: Rect, entry: &Listed<'_>, now: u64) {
        let account = entry.account;
        let reading = match (entry.code, account.params.kind) {
            (Shown::Digits(digits), OtpKind::Totp { period }) => Reading::Live {
                digits,
                left: otp::seconds_remaining(now, period),
                age: Duration::ZERO,
            },
            (Shown::Digits(digits), OtpKind::Hotp { counter }) => {
                Reading::Spent { digits, counter }
            }
            (Shown::Covered, OtpKind::Hotp { counter }) => Reading::Sealed { counter },
            _ => Reading::Broken,
        };
        Card {
            issuer: account.issuer.as_deref(),
            label: &account.label,
            digits: account.params.digits,
            reading,
            // In one piece, since out here it is selected with the mouse, and
            // a space in the middle would be selected along with it.
            spaced: false,
            needle: "",
            chosen: 0.0,
            hovered: 0.0,
            copied: 0.0,
            motion: false,
        }
        .draw(canvas, area);
    }

    /// `▙▟ 12 accounts                                     refreshes in 22s`
    fn summary(&self, count: &str, aside: &str, width: u16) -> String {
        let mut canvas = self.canvas(2);
        let x = self.mark(&mut canvas);
        let end = canvas.print(x, 0, count, self.theme.strong());
        let needed = end + 3 + text::width(aside) as u16;
        let right = (MARGIN + width).max(needed);
        if right <= canvas.area().right() {
            canvas.print_right(right, 0, aside, self.theme.dim());
        }
        self.lines(&canvas)
    }

    // -- words -------------------------------------------------------------

    /// A heading for the whole of what follows.
    pub fn headline(&self, words: &str) -> String {
        let mut canvas = self.canvas(1);
        let x = self.mark(&mut canvas);
        canvas.print(x, 0, words, self.theme.strong());
        self.lines(&canvas)
    }

    /// A heading for a part of it.
    pub fn section(&self, words: &str) -> String {
        let mut canvas = self.canvas(1);
        canvas.print(MARGIN, 0, words, self.theme.strong());
        self.lines(&canvas)
    }

    /// Words behind a sign in the margin, wrapped to the window. Anything
    /// between backticks stands out instead of keeping them.
    pub fn remark(&self, sign: &str, tone: Tone, words: &str) -> String {
        let indent = match text::width(sign) as u16 {
            0 => 0,
            width => width + 1,
        };
        let most = self.room().min(MEASURE).saturating_sub(indent).max(2);
        let lines = text::wrap_prose(words, most.into());

        let mut canvas = self.canvas(lines.len() as u16);
        let style = tone.style(&canvas).add_modifier(Modifier::BOLD);
        canvas.print(MARGIN, 0, sign, style);

        let ink = match tone {
            Tone::Quiet => self.theme.dim(),
            _ => self.theme.text(),
        };
        let mut quoted = false;
        for (y, line) in lines.iter().enumerate() {
            let mut x = MARGIN + indent;
            for (part, words) in line.split('`').enumerate() {
                quoted ^= part > 0;
                let ink = if quoted { self.theme.strong() } else { ink };
                x = canvas.print(x, y as u16, words, ink);
            }
        }
        self.lines(&canvas)
    }

    /// Things to type under a heading, and beside each what it is for.
    pub fn list(&self, heading: &str, entries: &[(String, String)]) -> String {
        const LEFT: u16 = MARGIN * 2;
        const GAP: u16 = 3;
        const LEAST: u16 = 28;

        let mut title = self.canvas(1);
        let heading = heading.trim_end_matches([':', '：']);
        let gold = self.theme.gold().add_modifier(Modifier::BOLD);
        title.print(MARGIN, 0, heading, gold);
        let mut out = self.lines(&title);

        let widest = entries.iter().map(|(term, _)| text::width(term) as u16);
        let beside = LEFT + widest.max().unwrap_or(0) + GAP;
        let edge = self.width.saturating_sub(MARGIN);
        let room = |x: u16| usize::from(edge.saturating_sub(x).clamp(2, MEASURE));
        // Underneath instead, where there is not enough room beside them.
        let stacked = room(beside) < LEAST.into();
        for (term, about) in entries {
            let (terms, x) = if stacked {
                (break_at_spaces(term, room(LEFT)), LEFT + MARGIN)
            } else {
                (vec![term.clone()], beside)
            };
            let about = match about.as_str() {
                "" => Vec::new(),
                about => text::wrap_prose(about, room(x)),
            };
            let top = if stacked { terms.len() } else { 0 };
            let mut canvas = self.canvas((top + about.len()).max(terms.len()) as u16);
            for (y, term) in (0..).zip(&terms) {
                self.print_term(&mut canvas, LEFT, y, term);
            }
            for (y, line) in (top as u16..).zip(&about) {
                canvas.print(x, y, line, self.theme.text());
            }
            out.push_str(&self.lines(&canvas));
        }
        out
    }

    /// Something to type. What only stands for something else recedes.
    fn print_term(&self, canvas: &mut Canvas, mut x: u16, y: u16, term: &str) {
        for word in term.split_inclusive(' ') {
            let style = match word.starts_with(['<', '[']) {
                true => self.theme.dim(),
                false => self.theme.strong(),
            };
            x = canvas.print(x, y, word, style);
        }
    }

    /// A dialog, as something to read.
    pub fn sheet(&self, form: &Form) -> String {
        let sheet = form.sheet(self.theme, self.room());
        let area = sheet.area();
        let mut canvas = self.canvas(area.height);
        canvas.stamp(&sheet, 0, Rect { x: MARGIN, ..area });
        self.lines(&canvas)
    }

    /// The email a new vault will have to be opened with.
    pub fn remember(&self, email: &str) -> String {
        self.sheet(&remember_email(email))
    }

    /// The last thing to be seen of the panel.
    pub fn farewell(&self, words: &str) -> String {
        let mut canvas = self.canvas(1);
        let x = self.mark(&mut canvas);
        canvas.print(x, 0, words, self.theme.dim());
        self.lines(&canvas)
    }

    /// What comes before something the person types.
    pub fn prompt(&self, words: &str) -> String {
        format!(
            "{:1$}{2}",
            "",
            MARGIN.into(),
            self.paint(self.theme.dim(), words)
        )
    }

    /// What comes before a decision, and how to give it.
    pub fn question(&self, words: &str, hint: &str) -> String {
        let hint = match hint {
            "" => String::new(),
            hint => format!(" {} ", self.paint(self.theme.dim(), hint)),
        };
        let words = self.paint(self.theme.text(), words);
        format!("{}{words}{hint}", self.sign("?"))
    }

    /// One frame of the sign that something is under way.
    pub fn busy(&self, frame: usize, words: &str) -> String {
        const FRAMES: [&str; 8] = ["⣷", "⣯", "⣟", "⡿", "⢿", "⣻", "⣽", "⣾"];
        let words = self.paint(self.theme.dim(), &format!("{words}…"));
        format!("{}{words}", self.sign(FRAMES[frame % FRAMES.len()]))
    }

    fn sign(&self, sign: &str) -> String {
        let gold = self.theme.gold().add_modifier(Modifier::BOLD);
        format!("{:1$}{2} ", "", MARGIN.into(), self.paint(gold, sign))
    }

    // -- the page ----------------------------------------------------------

    fn room(&self) -> u16 {
        self.width.saturating_sub(MARGIN * 2).max(1)
    }

    fn canvas(&self, height: u16) -> Canvas {
        Canvas::new(Rect::new(0, 0, self.width, height), self.theme)
    }

    /// Draws the cat's ears and returns where the words after them begin.
    fn mark(&self, canvas: &mut Canvas) -> u16 {
        let gold = self.theme.gold().add_modifier(Modifier::BOLD);
        canvas.print(MARGIN, 0, "▙▟", gold) + 1
    }

    fn paint(&self, style: Style, words: &str) -> String {
        let shown = |color: Option<Color>| {
            color
                .filter(|color| *color != Color::Reset)
                .map(|color| self.theme.nearest(color))
        };
        let style = Style {
            fg: shown(style.fg),
            bg: shown(style.bg),
            underline_color: None,
            ..style
        };
        let style: ContentStyle = style.into_crossterm();
        if style == ContentStyle::new() {
            return words.to_string();
        }
        StyledContent::new(style, words).to_string()
    }

    fn lines(&self, canvas: &Canvas) -> String {
        let area = canvas.area();
        let mut out = String::new();
        for y in area.y..area.bottom() {
            let mut run = (Style::new(), String::new());
            let mut line = String::new();
            for (style, symbol) in canvas.row(y) {
                if style != run.0 {
                    line.push_str(&self.paint(run.0, &run.1));
                    run = (style, String::new());
                }
                run.1.push_str(symbol);
            }
            line.push_str(&self.paint(run.0, &run.1));
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }
}

/// Breaks something to type into lines without cutting any word of it.
fn break_at_spaces(term: &str, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in term.split_whitespace() {
        match lines.last_mut() {
            Some(line) if text::width(line) + 1 + text::width(word) <= most => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::otp::OtpParams;

    fn printer(width: u16) -> Printer {
        Printer {
            theme: Theme::new(Depth::True, Appearance::Dark, None),
            width,
        }
    }

    fn account(issuer: &str, label: &str) -> Account {
        Account {
            uuid: [0; 16],
            issuer: Some(issuer.to_string()),
            label: label.to_string(),
            params: OtpParams::default(),
            created_at: 0,
            updated_at: 0,
            notes: None,
            damaged: false,
        }
    }

    /// What is left once the colours are taken out.
    fn seen(printed: &str) -> String {
        let mut out = String::new();
        let mut rest = printed;
        while let Some((before, after)) = rest.split_once("\x1b[") {
            out.push_str(before);
            let end = after.find('m').expect("only colours are printed");
            assert!(after[..end]
                .chars()
                .all(|c| c.is_ascii_digit() || c == ';' || c == ':'));
            rest = &after[end + 1..];
        }
        out + rest
    }

    #[test]
    fn nothing_printed_is_wider_than_the_window() {
        let accounts = [
            account("GitHub", "zoe@example.com"),
            account("公司 VPN", "林美玲"),
            account("GitLab", "a.very.long.address@subdomain.example.co.uk"),
        ];
        let listed = accounts.each_ref().map(|account| Listed {
            account,
            code: Shown::Digits("482913"),
        });
        let form =
            Form::new("保險庫檢查").fact("檔案".into(), "~/a/long/path/vault.db", Tone::Plain);
        let entries = [(
            "--vault <file>".to_string(),
            "要使用的保險庫檔案".to_string(),
        )];

        for width in 1..130 {
            let printer = printer(width);
            for printed in [
                printer.cards(&listed, 0, "3 accounts", "refreshes in 22s"),
                printer.card(&listed[2], 0),
                printer.remark(
                    "!",
                    Tone::Heed,
                    "沒有保險庫。執行 `neko-auth init` 建立一個。",
                ),
                printer.sheet(&form),
                printer.list("選項：", &entries),
            ] {
                for line in seen(&printed).lines() {
                    assert!(text::width(line) <= width.into(), "{width}: `{line}`");
                }
            }
        }
    }

    #[test]
    fn a_printed_code_can_be_selected_in_one_go() {
        let account = account("GitHub", "zoe@example.com");
        let entry = Listed {
            account: &account,
            code: Shown::Digits("482913"),
        };
        assert!(seen(&printer(80).card(&entry, 0)).contains("482913"));
        assert!(seen(&printer(80).cards(&[entry], 0, "1", "")).contains("482913"));
    }

    #[test]
    fn a_covered_code_only_says_how_long_it_is_and_which_comes_next() {
        let mut account = account("Bank", "zoe");
        account.params.kind = OtpKind::Hotp { counter: 7 };
        let entry = Listed {
            account: &account,
            code: Shown::Covered,
        };
        let card = seen(&printer(80).cards(&[entry], 0, "1", ""));
        assert!(card.contains("•••••• ") && card.contains("#7"), "{card}");
    }

    #[test]
    fn a_name_cannot_drive_the_terminal() {
        let account = account("Git\x1b[2JHub", "zoe\x07\u{202E}@example.com");
        let entry = Listed {
            account: &account,
            code: Shown::Damaged,
        };
        // `seen` objects to anything that is not a colour.
        let card = seen(&printer(80).card(&entry, 0));
        assert!(!card.contains(['\x07', '\u{202E}']), "{card:?}");
    }

    #[test]
    fn words_between_backticks_stand_out_without_them() {
        let printed = printer(80).remark("", Tone::Plain, "run `neko-auth init` first");
        assert_eq!(seen(&printed), "  run neko-auth init first\n");
        assert!(
            printed.contains("\x1b[1mneko-auth init\x1b[0m"),
            "{printed:?}"
        );
    }

    #[test]
    fn what_can_be_typed_is_never_cut_in_the_middle_of_a_word() {
        assert_eq!(
            break_at_spaces("neko-auth ls [選項] [文字]", 18),
            ["neko-auth ls", "[選項] [文字]"]
        );
    }
}
