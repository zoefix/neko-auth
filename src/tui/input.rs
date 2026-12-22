//! One line of editable text.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::{Zeroize, Zeroizing};

use super::canvas::Canvas;
use super::parse;
use crate::{crypto, text};
use ratatui::layout::Position;

/// Long enough for a one-QR Google export; short enough to be allocated once,
/// so that growing never leaves a copy of a secret behind in freed memory.
const LIMIT: usize = 16 * 1024;

/// Dots shown for a secret, however long it is. Matching the real length would
/// tell anyone watching how long the password is.
const DOTS: usize = 12;

/// Which end of a text to show when there is no room for all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    Start,
    /// The end says more, as it does for a path.
    End,
}

pub struct Input {
    text: Zeroizing<String>,
    /// Byte offset, always on a grapheme boundary.
    cursor: usize,
    secret: bool,
    /// Whether the person has asked to see the secret.
    revealed: bool,
    pub kept: Kept,
    /// The dot that is lit. Another one after every edit, so that something is
    /// seen to happen.
    lit: usize,
    /// Whether it has served its purpose, so that whatever is typed next takes
    /// its place.
    spent: bool,
}

impl Input {
    pub fn new(text: &str) -> Input {
        let mut input = Input {
            text: Zeroizing::new(String::with_capacity(LIMIT)),
            cursor: 0,
            secret: false,
            revealed: false,
            kept: Kept::Start,
            lit: 0,
            spent: false,
        };
        input.set(text);
        input
    }

    pub fn secret() -> Input {
        let mut input = Input::new("");
        input.secret = true;
        input
    }

    /// Whether the text must not be seen. A link holds a key, whatever kind of
    /// field it ended up in.
    pub fn is_secret(&self) -> bool {
        !self.revealed && (self.secret || parse::is_link(&self.text))
    }

    pub fn is_revealed(&self) -> bool {
        self.revealed
    }

    pub fn reveal(&mut self, revealed: bool) {
        self.revealed = revealed;
        self.cursor = self.text.len();
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Leaves the text there to be read, but not to be added to.
    pub fn spend(&mut self) {
        self.spent = !self.text.is_empty();
        self.cursor = self.text.len();
    }

    pub fn is_spent(&self) -> bool {
        self.spent
    }

    pub fn set(&mut self, text: &str) {
        self.clear();
        self.insert(text);
    }

    pub fn clear(&mut self) {
        self.text.zeroize();
        self.cursor = 0;
        self.spent = false;
        self.stir();
    }

    /// Lights another dot, and never the next one: how far it has come would
    /// give away how much was typed.
    fn stir(&mut self) {
        let step = crypto::random_bytes::<1>().map_or(1, |[byte]| usize::from(byte));
        self.lit = (self.lit + 1 + step % (DOTS - 1)) % DOTS;
    }

    /// Inserts at the cursor, dropping anything that is not text.
    pub fn insert(&mut self, text: &str) {
        if self.spent {
            self.clear();
        }
        for c in text.chars().filter(|c| !c.is_control()) {
            if self.text.len() + c.len_utf8() > LIMIT {
                break;
            }
            self.text.insert(self.cursor, c);
            self.cursor += c.len_utf8();
        }
        self.stir();
    }

    /// Inserts words of their own, which must not run into those around them.
    pub fn insert_apart(&mut self, text: &str) {
        let is_word = |c: char| !c.is_whitespace();
        if self.text[..self.cursor].ends_with(is_word) {
            self.insert(" ");
        }
        self.insert(text);
        if self.text[self.cursor..].starts_with(is_word) {
            self.insert(" ");
        }
    }

    /// Applies an editing key. Returns whether the text changed.
    pub fn press(&mut self, key: &KeyEvent) -> bool {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        if self.is_secret() {
            // Moving around inside something invisible only leads to typing in
            // the wrong place, so a secret is edited from its end.
            self.cursor = self.text.len();
            match key.code {
                KeyCode::Char('u' | 'w') if control => return self.delete(0, self.text.len()),
                KeyCode::Backspace if control || alt => return self.delete(0, self.text.len()),
                KeyCode::Char(_) if control == alt => {}
                KeyCode::Backspace => {}
                _ => return false,
            }
        }

        match key.code {
            KeyCode::Char('a') if control => self.cursor = 0,
            KeyCode::Char('e') if control => self.cursor = self.text.len(),
            KeyCode::Char('u') if control => return self.delete(0, self.cursor),
            KeyCode::Char('k') if control => return self.delete(self.cursor, self.text.len()),
            KeyCode::Char('w') if control => return self.delete(self.word_before(), self.cursor),
            KeyCode::Char('b') if alt => self.cursor = self.word_before(),
            KeyCode::Char('f') if alt => self.cursor = self.word_after(),
            // AltGr arrives as both modifiers at once, and types a character.
            KeyCode::Char(c) if control == alt => {
                let before = (self.text.len(), self.spent);
                self.insert(c.encode_utf8(&mut [0; 4]));
                return (self.text.len(), self.spent) != before;
            }
            KeyCode::Backspace if control || alt => {
                return self.delete(self.word_before(), self.cursor)
            }
            KeyCode::Backspace => return self.delete(self.step_back(), self.cursor),
            KeyCode::Delete => return self.delete(self.cursor, self.step_on()),
            KeyCode::Left if control || alt => self.cursor = self.word_before(),
            KeyCode::Right if control || alt => self.cursor = self.word_after(),
            KeyCode::Left => self.cursor = self.step_back(),
            KeyCode::Right => self.cursor = self.step_on(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => {}
        }
        false
    }

    fn delete(&mut self, from: usize, to: usize) -> bool {
        if from >= to {
            return false;
        }
        // `drain` would leave the old tail in the spare capacity.
        let mut kept = Zeroizing::new(String::with_capacity(LIMIT));
        kept.push_str(&self.text[..from]);
        kept.push_str(&self.text[to..]);
        self.text = kept;
        self.cursor = from;
        self.spent = false;
        self.stir();
        true
    }

    fn step_back(&self) -> usize {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn step_on(&self) -> usize {
        self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.cursor, |g| self.cursor + g.len())
    }

    fn word_before(&self) -> usize {
        let trimmed = self.text[..self.cursor].trim_end_matches(is_gap);
        trimmed
            .char_indices()
            .rev()
            .find(|(_, c)| is_gap(*c))
            .map_or(0, |(at, c)| at + c.len_utf8())
    }

    fn word_after(&self) -> usize {
        let rest = &self.text[self.cursor..];
        let word = rest.trim_start_matches(is_gap);
        let start = rest.len() - word.len();
        let length = word.find(is_gap).unwrap_or(word.len());
        self.cursor + start + length
    }

    /// Draws the text in `width` cells, scrolled so the cursor stays in view.
    pub fn draw(&self, canvas: &mut Canvas, x: u16, y: u16, width: u16, focused: bool) {
        let theme = canvas.theme;
        if self.is_secret() {
            self.draw_dots(canvas, x, y, width, focused);
            return;
        }

        let (text, before) = self.legible();
        if !focused {
            let shown = match self.kept {
                Kept::Start => text::fit(&text, width.into()),
                Kept::End => text::fit_end(&text, width.into()),
            };
            canvas.print(x, y, &shown, theme.text());
            return;
        }

        let window = Window::over(&text, before, width.into());
        let ink = if self.spent {
            theme.dim()
        } else {
            theme.strong()
        };
        canvas.print(x, y, &window.text, ink);
        if window.more_before {
            canvas.put(x, y, "‹", theme.faint());
        }
        if window.more_after {
            canvas.put((x + width).saturating_sub(1), y, "›", theme.faint());
        }
        canvas.cursor = Some(Position::new(x + window.cursor as u16, y));
    }

    fn draw_dots(&self, canvas: &mut Canvas, x: u16, y: u16, width: u16, focused: bool) {
        let theme = canvas.theme;
        let dots = if self.is_empty() { 0 } else { DOTS as u16 };
        for dot in 0..dots.min(width) {
            let style = if focused && usize::from(dot) == self.lit {
                theme.gold()
            } else if focused {
                theme.text()
            } else {
                theme.dim()
            };
            canvas.put(x + dot, y, "•", style);
        }
        if focused {
            canvas.cursor = Some(Position::new(x + dots.min(width.saturating_sub(1)), y));
        }
    }

    /// The text as it is to be read, and how many cells of it come before the
    /// cursor. A key is easier to compare with four characters at a time.
    fn legible(&self) -> (Zeroizing<String>, usize) {
        let is_key = self.secret && self.text.bytes().all(|b| b.is_ascii_alphanumeric());
        if is_key {
            let shown = Zeroizing::new(text::in_fours(&self.text));
            return (shown, self.cursor + self.cursor / 4);
        }
        let before = text::width(&self.text[..self.cursor]);
        (self.text.clone(), before)
    }
}

/// The part of a line that is in view while it is being edited.
struct Window {
    text: Zeroizing<String>,
    /// Counted from the start of the window.
    cursor: usize,
    more_before: bool,
    more_after: bool,
}

impl Window {
    /// `before` is how many cells of the text come before the cursor. A mark at
    /// either end takes up a cell where there is more.
    fn over(text: &str, before: usize, width: usize) -> Window {
        let whole = text::width(text);
        let mut passed = 0;
        let under = text
            .graphemes(true)
            .map(text::width)
            .find(|cells| {
                passed += cells;
                passed > before
            })
            .unwrap_or(1);

        let is_cut = whole.max(before + under) > width && width > 1;
        let more_after = is_cut && before + under < whole;
        let end = width - usize::from(more_after);
        let room = end.saturating_sub(under);
        let more_before = is_cut && before > room;
        // What has to go for the cursor to be the last thing in view.
        let skip = if more_before { before - room } else { 0 };

        let mut shown = Zeroizing::new(String::with_capacity(text.len() + 2));
        let mut hidden = 0;
        let mut used = 0;
        for grapheme in text.graphemes(true) {
            let cells = text::width(grapheme);
            if hidden < skip + usize::from(more_before) {
                hidden += cells;
                // The mark, and the rest of a wide character cut in half.
                used = hidden.saturating_sub(skip);
                continue;
            }
            if shown.is_empty() {
                shown.push_str(&" ".repeat(used));
            }
            used += cells;
            if used > end {
                break;
            }
            shown.push_str(grapheme);
        }
        Window {
            text: shown,
            cursor: before.saturating_sub(skip).min(width.saturating_sub(1)),
            more_before,
            more_after,
        }
    }
}

fn is_gap(c: char) -> bool {
    c.is_whitespace() || matches!(c, '/' | '.' | '@' | '-' | '_' | ',' | ':')
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Appearance, Depth, Theme};
    use super::*;
    use ratatui::layout::Rect;

    fn press(input: &mut Input, code: KeyCode) -> bool {
        input.press(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn press_with(input: &mut Input, code: KeyCode, modifiers: KeyModifiers) -> bool {
        input.press(&KeyEvent::new(code, modifiers))
    }

    fn drawn(input: &Input, width: u16) -> (String, Option<Position>) {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let mut canvas = Canvas::new(Rect::new(0, 0, width, 1), theme);
        input.draw(&mut canvas, 0, 0, width, true);
        (canvas.text().trim_end().to_string(), canvas.cursor)
    }

    #[test]
    fn what_is_typed_takes_the_place_of_what_is_done_with() {
        let press = |input: &mut Input, code| input.press(&KeyEvent::from(code));
        let mut input = Input::new("git");
        input.spend();
        assert!(input.is_spent());
        assert!(press(&mut input, KeyCode::Char('a')));
        press(&mut input, KeyCode::Char('w'));
        assert_eq!(input.as_str(), "aw");

        // Unless it is being corrected.
        input.spend();
        press(&mut input, KeyCode::Backspace);
        press(&mut input, KeyCode::Char('z'));
        assert_eq!(input.as_str(), "az");

        input.clear();
        input.spend();
        assert!(!input.is_spent(), "there is nothing to be done with");
    }

    #[test]
    fn typing_goes_in_at_the_cursor() {
        let mut input = Input::new("GitHb");
        press(&mut input, KeyCode::Left);
        assert!(press(&mut input, KeyCode::Char('u')));
        assert_eq!(input.as_str(), "GitHub");
        assert!(press(&mut input, KeyCode::Backspace));
        assert!(press(&mut input, KeyCode::Delete));
        assert_eq!(input.as_str(), "GitH");
        // Nothing left to delete is not a change.
        assert!(!press(&mut input, KeyCode::Delete));
    }

    #[test]
    fn the_cursor_moves_by_whole_characters() {
        let mut input = Input::new("公e\u{301}司");
        press(&mut input, KeyCode::Left);
        press(&mut input, KeyCode::Backspace);
        assert_eq!(input.as_str(), "公司", "the accent goes with its letter");
    }

    #[test]
    fn words_can_be_skipped_and_deleted() {
        let mut input = Input::new("zoe@example.com");
        press_with(&mut input, KeyCode::Char('w'), KeyModifiers::CONTROL);
        assert_eq!(input.as_str(), "zoe@example.");
        press_with(&mut input, KeyCode::Left, KeyModifiers::ALT);
        press_with(&mut input, KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(input.as_str(), "zoe@");
        press_with(&mut input, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert!(input.is_empty());
    }

    #[test]
    fn shortcuts_are_not_typed_but_altgr_is() {
        let mut input = Input::new("");
        press_with(&mut input, KeyCode::Char('x'), KeyModifiers::CONTROL);
        press_with(&mut input, KeyCode::Char('x'), KeyModifiers::ALT);
        assert!(input.is_empty());
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        press_with(&mut input, KeyCode::Char('@'), altgr);
        assert_eq!(input.as_str(), "@");
    }

    #[test]
    fn pasted_line_breaks_do_not_end_up_in_the_text() {
        let mut input = Input::new("");
        input.insert("GEZD\r\nGNBV\x1b");
        assert_eq!(input.as_str(), "GEZDGNBV");
    }

    #[test]
    fn a_secret_shows_neither_itself_nor_its_length() {
        let mut short = Input::secret();
        short.insert("a");
        let mut long = Input::secret();
        long.insert("correct horse battery staple");
        assert_eq!(drawn(&short, 40), drawn(&long, 40));
        assert_eq!(drawn(&short, 40).0, "•".repeat(DOTS));

        assert_eq!(drawn(&Input::secret(), 40).0, "", "empty looks empty");
    }

    #[test]
    fn the_lit_dot_does_not_count_what_was_typed() {
        let lit_after = |typed: &str| {
            let mut input = Input::secret();
            for c in typed.chars() {
                let before = input.lit;
                press(&mut input, KeyCode::Char(c));
                assert_ne!(input.lit, before, "something has to happen");
            }
            input.lit
        };
        let places: std::collections::BTreeSet<usize> =
            (0..64).map(|_| lit_after("hunter2")).collect();
        assert!(places.len() > 3, "{places:?}");
    }

    #[test]
    fn a_secret_can_be_looked_at_when_asked_for() {
        let mut input = Input::secret();
        input.insert("GEZDGNBVGY3TQOJQ");
        input.reveal(true);
        let (text, cursor) = drawn(&input, 40);
        assert_eq!(text, "GEZD GNBV GY3T QOJQ");
        assert_eq!(cursor, Some(Position::new(20, 0)));
        press(&mut input, KeyCode::Home);
        press(&mut input, KeyCode::Right);
        press(&mut input, KeyCode::Delete);
        assert_eq!(input.as_str(), "GZDGNBVGY3TQOJQ");
        assert_eq!(drawn(&input, 40).1, Some(Position::new(1, 0)));

        input.reveal(false);
        assert_eq!(drawn(&input, 40).0, "•".repeat(DOTS));
    }

    #[test]
    fn a_secret_is_edited_from_its_end() {
        let mut input = Input::secret();
        input.insert("hunter2");
        press(&mut input, KeyCode::Home);
        press(&mut input, KeyCode::Left);
        press(&mut input, KeyCode::Backspace);
        press(&mut input, KeyCode::Char('3'));
        assert_eq!(input.as_str(), "hunter3");
        assert!(press_with(
            &mut input,
            KeyCode::Char('w'),
            KeyModifiers::CONTROL
        ));
        assert!(input.is_empty());
    }

    #[test]
    fn a_link_is_a_secret_wherever_it_is_typed() {
        let mut input = Input::new("");
        input.insert("otpauth://totp/GitHub?secret=GEZDGNBVGY3TQOJQ");
        assert!(input.is_secret());
        assert_eq!(drawn(&input, 40).0, "•".repeat(DOTS));
        assert!(!Input::new("GitHub").is_secret());
    }

    #[test]
    fn a_secret_never_reallocates() {
        let mut input = Input::secret();
        let before = input.text.as_ptr();
        input.insert(&"x".repeat(LIMIT * 2));
        assert_eq!(input.text.len(), LIMIT);
        assert_eq!(input.text.as_ptr(), before);
    }

    #[test]
    fn long_text_scrolls_to_keep_the_cursor_visible() {
        let mut input = Input::new("a-rather-long-account-name");
        let (text, cursor) = drawn(&input, 10);
        assert_eq!(text, "‹unt-name");
        assert_eq!(cursor, Some(Position::new(9, 0)));

        press(&mut input, KeyCode::Home);
        let (text, cursor) = drawn(&input, 10);
        assert_eq!(text, "a-rather-›");
        assert_eq!(cursor, Some(Position::new(0, 0)));

        for _ in 0..12 {
            press(&mut input, KeyCode::Right);
        }
        let (text, cursor) = drawn(&input, 10);
        assert_eq!(text, "‹her-long›");
        assert_eq!(cursor, Some(Position::new(8, 0)));
    }

    #[test]
    fn the_cursor_is_always_on_what_comes_after_it() {
        let whole = "公司内部 a very long name e\u{301} 系統";
        for width in 0..40 {
            let mut input = Input::new(whole);
            press(&mut input, KeyCode::Home);
            for grapheme in whole.graphemes(true) {
                let theme = Theme::new(Depth::True, Appearance::Dark, None);
                let mut canvas = Canvas::new(Rect::new(0, 0, width.max(1), 1), theme);
                input.draw(&mut canvas, 0, 0, width, true);
                let at = canvas.cursor.unwrap();
                assert!(at.x < width.max(1), "{width}: {at}");
                if width > 4 {
                    let under = canvas.buf[(at.x, 0)].symbol();
                    let cut = text::width(grapheme) > 1 && under == " ";
                    assert!(under == grapheme || cut, "{width}: {under:?}");
                }
                press(&mut input, KeyCode::Right);
            }
        }
    }

    #[test]
    fn a_path_is_known_by_its_end() {
        let mut input = Input::new("/Users/neko/Desktop/backup.nekobak");
        input.kept = Kept::End;
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let mut canvas = Canvas::new(Rect::new(0, 0, 16, 1), theme);
        input.draw(&mut canvas, 0, 0, 16, false);
        assert_eq!(canvas.text().trim_end(), "…/backup.nekobak");
    }
}
