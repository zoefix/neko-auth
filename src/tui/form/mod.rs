//! Dialogs: a title, some words, some things to fill in, and two buttons.

mod draw;
mod painter;

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use secrecy::SecretString;
use zeroize::Zeroizing;

use super::canvas::{Canvas, Target};
use super::chrome::{phrase, Hint};
use super::input::{Input, Kept};
use super::parse;
use crate::i18n;

pub use draw::chase;

const WIDTH: u16 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Quiet,
    /// Worth reading before going on.
    Heed,
    /// Something can be lost here.
    Danger,
    Good,
}

impl Tone {
    pub fn style(self, canvas: &Canvas) -> Style {
        let theme = canvas.theme;
        match self {
            Tone::Plain => theme.text(),
            Tone::Quiet => theme.dim(),
            Tone::Heed => theme.gold(),
            Tone::Danger => theme.coral(),
            Tone::Good => theme.mint(),
        }
    }
}

enum Control {
    Text(Input),
    /// Every option in view.
    Choice {
        options: Vec<String>,
        at: usize,
    },
    /// One option in view, with a way to the next: for lists too long to lay
    /// out side by side.
    Dial {
        options: Vec<String>,
        at: usize,
    },
    Tick {
        on: bool,
        aside: String,
    },
}

pub struct Field {
    id: &'static str,
    label: String,
    control: Control,
    placeholder: String,
    /// A line of explanation.
    about: String,
    hidden: bool,
    /// What to say if it is left empty. Nothing where that is fine.
    needed: String,
    /// The fewest characters it takes.
    least: usize,
    /// The field that has to be filled in the same way.
    repeats: &'static str,
    /// Whether a secret in it may be looked at.
    showable: bool,
}

impl Field {
    fn new(id: &'static str, label: String, control: Control) -> Field {
        Field {
            id,
            label,
            control,
            placeholder: String::new(),
            about: String::new(),
            hidden: false,
            needed: String::new(),
            least: 0,
            repeats: "",
            showable: false,
        }
    }

    pub fn text(id: &'static str, label: String, value: &str) -> Field {
        Field::new(id, label, Control::Text(Input::new(value)))
    }

    pub fn secret(id: &'static str, label: String) -> Field {
        Field::new(id, label, Control::Text(Input::secret()))
    }

    pub fn choice(id: &'static str, label: String, options: Vec<String>, at: usize) -> Field {
        Field::new(id, label, Control::Choice { options, at })
    }

    pub fn dial(id: &'static str, label: String, options: Vec<String>, at: usize) -> Field {
        Field::new(id, label, Control::Dial { options, at })
    }

    pub fn tick(id: &'static str, label: String, on: bool, aside: String) -> Field {
        Field::new(id, label, Control::Tick { on, aside })
    }

    pub fn placeholder(mut self, text: impl Into<String>) -> Field {
        self.placeholder = text.into();
        self
    }

    pub fn about(mut self, text: String) -> Field {
        self.about = text;
        self
    }

    pub fn hidden(mut self) -> Field {
        self.hidden = true;
        self
    }

    pub fn needed(mut self, otherwise: String) -> Field {
        self.needed = otherwise;
        self
    }

    pub fn at_least(mut self, count: usize) -> Field {
        self.least = count;
        self.placeholder(i18n::at_least_characters(count))
    }

    pub fn repeating(mut self, id: &'static str) -> Field {
        self.repeats = id;
        self
    }

    pub fn showable(mut self) -> Field {
        self.showable = true;
        self
    }

    /// For a path, of which the last part says the most.
    pub fn by_its_end(mut self) -> Field {
        if let Control::Text(input) = &mut self.control {
            input.kept = Kept::End;
        }
        self
    }

    /// What is wrong with it, looking at nothing else.
    fn complaint(&self) -> Option<String> {
        let Control::Text(input) = &self.control else {
            return None;
        };
        let is_blank = if input.is_secret() {
            input.is_empty()
        } else {
            input.as_str().trim().is_empty()
        };
        if is_blank {
            return (!self.needed.is_empty()).then(|| self.needed.clone());
        }
        let length = input.as_str().chars().count();
        (length < self.least).then(|| i18n::password_too_short(self.least))
    }

    /// Dials share one place for their explanations; see `explain_dial`.
    fn is_explained_below(&self) -> bool {
        !self.about.is_empty() && !matches!(self.control, Control::Dial { .. })
    }
}

enum Row {
    Note {
        id: &'static str,
        text: String,
        tone: Tone,
        hidden: bool,
    },
    Fact {
        id: &'static str,
        label: String,
        value: Zeroizing<String>,
        tone: Tone,
        hidden: bool,
    },
    Field(Field),
}

impl Row {
    fn is_hidden(&self) -> bool {
        match self {
            Row::Note { hidden, .. } | Row::Fact { hidden, .. } => *hidden,
            Row::Field(field) => field.hidden,
        }
    }

    fn id(&self) -> &'static str {
        match self {
            Row::Note { id, .. } | Row::Fact { id, .. } => id,
            Row::Field(field) => field.id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Row(usize),
    Cancel,
    Alternative,
    Submit,
}

/// What the person did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Nothing,
    Changed(&'static str),
    Submit,
    Cancel,
}

/// Where a dialog can go.
pub struct Room {
    pub whole: Rect,
    /// Where it hides nothing that matters. It is put here if it fits.
    pub best: Rect,
    /// How many rows to keep free above it, for whatever is to sit on top.
    pub headroom: u16,
}

pub struct Form {
    title: String,
    rows: Vec<Row>,
    focus: Focus,
    submit: Option<String>,
    /// Another way of submitting.
    alternative: Option<String>,
    /// Whether that was the one used.
    took_alternative: bool,
    cancel: String,
    danger: bool,
    /// Whether Enter should mean the way out to begin with.
    hesitant: bool,
    /// Whether a click next to it leaves it alone.
    steady: bool,
    error: Option<(String, Instant)>,
    opened: Instant,
    width: u16,
    /// Rows scrolled out of view, when the window is too short.
    scroll: u16,
    scrolls: bool,
    /// Whether the view should go to the focused row, which it should after a
    /// key press and should not after a turn of the wheel.
    following: bool,
}

impl Form {
    pub fn new(title: impl Into<String>) -> Form {
        Form {
            title: title.into(),
            rows: Vec::new(),
            focus: Focus::Submit,
            submit: None,
            alternative: None,
            took_alternative: false,
            cancel: i18n::button_cancel(),
            danger: false,
            hesitant: false,
            steady: false,
            error: None,
            opened: Instant::now(),
            width: WIDTH,
            scroll: 0,
            scrolls: false,
            following: true,
        }
    }

    // -- building ----------------------------------------------------------

    pub fn note(self, tone: Tone, text: impl Into<String>) -> Form {
        self.note_as("", tone, text)
    }

    /// A note that can be shown and hidden by name.
    pub fn note_as(mut self, id: &'static str, tone: Tone, text: impl Into<String>) -> Form {
        self.rows.push(Row::Note {
            id,
            text: phrase(&text.into()),
            tone,
            hidden: false,
        });
        self
    }

    pub fn fact(self, label: String, value: impl Into<String>, tone: Tone) -> Form {
        self.fact_as("", label, value, tone)
    }

    /// A read-only line that can be changed by name.
    pub fn fact_as(
        mut self,
        id: &'static str,
        label: String,
        value: impl Into<String>,
        tone: Tone,
    ) -> Form {
        self.rows.push(Row::Fact {
            id,
            label,
            value: Zeroizing::new(value.into()),
            tone,
            hidden: false,
        });
        self
    }

    pub fn field(mut self, field: Field) -> Form {
        self.rows.push(Row::Field(field));
        self
    }

    pub fn submit(mut self, label: String) -> Form {
        self.submit = Some(label);
        self.focus = self.first_focus();
        self
    }

    /// Names the way out. On a dialog with nothing to submit, that is also
    /// what Enter means.
    pub fn cancel(mut self, label: String) -> Form {
        self.cancel = label;
        if self.submit.is_none() {
            self.focus = self.first_focus();
        }
        self
    }

    /// A second thing to do, next to the first.
    pub fn alternative(mut self, label: String) -> Form {
        self.alternative = Some(label);
        self
    }

    /// Makes the way out what Enter means until the person moves off it.
    pub fn hesitant(mut self) -> Form {
        self.hesitant = true;
        self.focus = self.first_focus();
        self
    }

    /// For something that cannot be undone.
    pub fn danger(mut self) -> Form {
        self.danger = true;
        self.hesitant()
    }

    /// For a dialog with nothing behind it to go back to: a stray click must
    /// not end the program, nor put away what is only shown once.
    pub fn steady(mut self) -> Form {
        self.steady = true;
        self
    }

    /// Skips the entrance, for a dialog that replaces itself.
    pub fn already_open(mut self) -> Form {
        self.settle();
        self
    }

    /// Ends the entrance early, before a picture that will stay up for a while.
    pub fn settle(&mut self) {
        self.opened = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or(self.opened);
    }

    pub fn width(mut self, width: u16) -> Form {
        self.width = width;
        self
    }

    fn first_focus(&self) -> Focus {
        let first = self.focusable().next();
        match first {
            Some(row) => Focus::Row(row),
            None if self.hesitant || self.submit.is_none() => Focus::Cancel,
            None => Focus::Submit,
        }
    }

    // -- reading and changing ----------------------------------------------

    fn fields(&self) -> impl Iterator<Item = &Field> {
        self.rows.iter().filter_map(|row| match row {
            Row::Field(field) => Some(field),
            _ => None,
        })
    }

    fn find(&self, id: &str) -> Option<&Field> {
        self.fields().find(|field| field.id == id)
    }

    fn find_mut(&mut self, id: &str) -> Option<&mut Field> {
        self.rows.iter_mut().find_map(|row| match row {
            Row::Field(field) if field.id == id => Some(field),
            _ => None,
        })
    }

    pub fn value(&self, id: &str) -> &str {
        match self.find(id).map(|field| &field.control) {
            Some(Control::Text(input)) => input.as_str().trim(),
            _ => "",
        }
    }

    /// A password, exactly as typed: spaces at either end are part of it.
    pub fn password(&self, id: &str) -> SecretString {
        match self.find(id).map(|field| &field.control) {
            Some(Control::Text(input)) => SecretString::from(input.as_str().to_string()),
            _ => SecretString::from(String::new()),
        }
    }

    pub fn chosen(&self, id: &str) -> usize {
        match self.find(id).map(|field| &field.control) {
            Some(Control::Choice { at, .. } | Control::Dial { at, .. }) => *at,
            _ => 0,
        }
    }

    /// Whether the ticks of this name are on, in order.
    pub fn ticks(&self, id: &str) -> Vec<bool> {
        self.fields()
            .filter(|field| field.id == id)
            .filter_map(|field| match field.control {
                Control::Tick { on, .. } => Some(on),
                _ => None,
            })
            .collect()
    }

    pub fn is_ticked(&self, id: &str) -> bool {
        self.ticks(id).first() == Some(&true)
    }

    /// Whether it was submitted by the second of the two ways.
    pub fn took_alternative(&self) -> bool {
        self.took_alternative
    }

    pub fn tick_all(&mut self, id: &str, ticked: bool) {
        for row in &mut self.rows {
            if let Row::Field(Field {
                id: own,
                control: Control::Tick { on, .. },
                ..
            }) = row
            {
                if *own == id {
                    *on = ticked;
                }
            }
        }
    }

    pub fn set(&mut self, id: &str, value: &str) {
        if let Some(Control::Text(input)) = self.find_mut(id).map(|f| &mut f.control) {
            input.set(value);
        }
    }

    pub fn show(&mut self, id: &str, shown: bool) {
        for row in self.rows.iter_mut().filter(|row| row.id() == id) {
            match row {
                Row::Note { hidden, .. } | Row::Fact { hidden, .. } => *hidden = !shown,
                Row::Field(field) => field.hidden = !shown,
            }
        }
        if let Focus::Row(row) = self.focus {
            if !self.can_focus(row) {
                self.focus = self.first_focus();
            }
        }
    }

    pub fn set_fact(&mut self, id: &str, new: impl Into<String>, new_tone: Tone) {
        for row in &mut self.rows {
            if let Row::Fact {
                id: own,
                value,
                tone,
                ..
            } = row
            {
                if *own == id {
                    *value = Zeroizing::new(new.into());
                    *tone = new_tone;
                    return;
                }
            }
        }
    }

    #[cfg(test)]
    pub fn fact_of(&self, wanted: &str) -> &str {
        let mut facts = self.rows.iter().filter_map(|row| match row {
            Row::Fact { id, value, .. } if *id == wanted => Some(value.as_str()),
            _ => None,
        });
        facts.next().unwrap_or_default()
    }

    pub fn focus_on(&mut self, id: &str) {
        let row = self
            .rows
            .iter()
            .position(|row| matches!(row, Row::Field(field) if field.id == id));
        if let Some(row) = row.filter(|row| self.can_focus(*row)) {
            self.focus = Focus::Row(row);
        }
    }

    /// Whether the field being filled in is one nobody should be watching.
    pub fn is_private(&self) -> bool {
        match self.focus {
            Focus::Row(row) => matches!(
                &self.rows[row],
                Row::Field(Field { control: Control::Text(input), .. }) if input.is_secret()
            ),
            _ => false,
        }
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        let message = phrase(&message.into());
        self.error = Some((message, Instant::now()));
        self.following = true;
    }

    pub fn forgive(&mut self) {
        self.error = None;
    }

    /// Whether anything on the dialog is still moving.
    pub fn is_moving(&self) -> bool {
        let recent = |since: &Instant| since.elapsed() < Duration::from_millis(400);
        recent(&self.opened) || self.error.as_ref().is_some_and(|(_, since)| recent(since))
    }

    /// Whether walking away would lose something typed.
    fn is_disposable(&self) -> bool {
        !self
            .fields()
            .any(|field| matches!(&field.control, Control::Text(input) if !input.is_empty()))
    }

    // -- moving about ------------------------------------------------------

    fn can_focus(&self, row: usize) -> bool {
        matches!(&self.rows[row], Row::Field(field) if !field.hidden)
    }

    fn focusable(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.rows.len()).filter(|row| self.can_focus(*row))
    }

    fn move_focus(&mut self, forward: bool) {
        let mut stops: Vec<Focus> = self.focusable().map(Focus::Row).collect();
        stops.extend(self.button_stops());
        let at = stops.iter().position(|s| *s == self.focus).unwrap_or(0);
        self.focus = stops[step(at, stops.len(), forward)];
    }

    /// From left to right.
    fn button_stops(&self) -> impl Iterator<Item = Focus> {
        let alternative = self.alternative.as_ref().map(|_| Focus::Alternative);
        let submit = self.submit.as_ref().map(|_| Focus::Submit);
        [Some(Focus::Cancel), alternative, submit]
            .into_iter()
            .flatten()
    }

    /// Submits, unless there is still something to put right.
    fn try_to(&mut self, alternative: bool) -> Reply {
        let wrong = self.focusable().find_map(|row| match &self.rows[row] {
            Row::Field(field) => field.complaint().map(|words| (row, words)),
            _ => None,
        });
        if let Some((row, words)) = wrong {
            self.focus = Focus::Row(row);
            self.fail(words);
            return Reply::Nothing;
        }
        self.took_alternative = alternative;
        Reply::Submit
    }

    /// Enter in one field goes to the next that still needs filling in, and
    /// submits from the last.
    fn advance(&mut self) -> Reply {
        let row = match self.focus {
            Focus::Row(row) => row,
            Focus::Cancel => return Reply::Cancel,
            other => return self.try_to(other == Focus::Alternative),
        };
        if let Some(words) = self.focused_field().and_then(|field| field.complaint()) {
            self.fail(words);
            return Reply::Nothing;
        }
        match self.next_blank(row) {
            Some(next) => {
                self.focus = Focus::Row(next);
                Reply::Nothing
            }
            None => self.try_to(false),
        }
    }

    /// The next field after `row` that still needs filling in.
    fn next_blank(&self, row: usize) -> Option<usize> {
        self.focusable().filter(|r| *r > row).find(|r| {
            matches!(&self.rows[*r], Row::Field(Field { control: Control::Text(input), .. })
                if input.is_empty())
        })
    }

    /// What the keys would do now.
    pub fn hints(&self) -> Vec<Hint> {
        let label = |label: &String| label.to_lowercase();
        let cancel = label(&self.cancel);
        let submit = self.submit.as_ref().map(label);
        let enter = match self.focus {
            Focus::Row(row) if self.next_blank(row).is_some() => Some(i18n::hint_next()),
            Focus::Row(_) | Focus::Submit => submit.clone(),
            Focus::Alternative => self.alternative.as_ref().map(label),
            Focus::Cancel => None,
        };
        let enter = enter.map(|does| Hint::new("Enter", does, KeyCode::Enter));
        let control = match self.focus {
            Focus::Row(row) => match &self.rows[row] {
                Row::Field(field) => Some(&field.control),
                _ => None,
            },
            _ => None,
        };

        let mut hints = Vec::new();
        match control {
            Some(Control::Tick { on, .. }) => {
                let does = if *on {
                    i18n::hint_untick()
                } else {
                    i18n::hint_tick()
                };
                hints.push(Hint::new(i18n::key_space(), does, KeyCode::Char(' ')));
                hints.extend(enter);
                hints.push(Hint::plain("↑↓", i18n::hint_move()));
            }
            Some(Control::Choice { .. } | Control::Dial { .. }) => {
                hints.push(Hint::plain("←→", i18n::hint_change()));
                hints.extend(enter);
                hints.push(Hint::plain("↑↓", i18n::hint_move()));
            }
            Some(Control::Text(_)) => {
                hints.extend(enter);
                hints.push(Hint::new("Tab", i18n::hint_move(), KeyCode::Tab));
            }
            None => {
                hints.extend(enter);
                if self.answers_to_letters() {
                    let yes = submit.map(|does| Hint::new("Y", does, KeyCode::Char('y')));
                    hints.extend(yes.filter(|_| self.focus == Focus::Cancel));
                }
                if self.submit.is_some() {
                    hints.push(Hint::plain("←→", i18n::hint_choose()));
                }
                if self.scrolls {
                    hints.push(Hint::plain("↑↓", i18n::hint_scroll()));
                }
            }
        }
        hints.push(Hint::new("Esc", cancel, KeyCode::Esc));
        hints
    }

    /// Whether there is nothing to type into, so that a letter can only be the
    /// answer to a question.
    fn answers_to_letters(&self) -> bool {
        self.danger && self.focusable().next().is_none()
    }

    fn focused_field(&mut self) -> Option<&mut Field> {
        match self.focus {
            Focus::Row(row) => match &mut self.rows[row] {
                Row::Field(field) => Some(field),
                _ => None,
            },
            _ => None,
        }
    }

    // -- input -------------------------------------------------------------

    pub fn press(&mut self, key: &KeyEvent) -> Reply {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        self.following = true;
        match key.code {
            KeyCode::Esc => return Reply::Cancel,
            KeyCode::Char('c' | 'd') if control => return Reply::Cancel,
            KeyCode::Char('y' | 'Y') if self.answers_to_letters() => return self.try_to(false),
            KeyCode::Char('n' | 'N') if self.answers_to_letters() => return Reply::Cancel,
            KeyCode::Char('r') if control => {
                self.show_secret();
                return Reply::Nothing;
            }
            KeyCode::Down | KeyCode::Up if self.focusable().next().is_none() => {
                self.scroll_by(if key.code == KeyCode::Down { 1 } else { -1 });
                return Reply::Nothing;
            }
            KeyCode::Tab | KeyCode::Down => {
                self.move_focus(true);
                return Reply::Nothing;
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.move_focus(false);
                return Reply::Nothing;
            }
            KeyCode::PageDown => {
                self.scroll_by(6);
                return Reply::Nothing;
            }
            KeyCode::PageUp => {
                self.scroll_by(-6);
                return Reply::Nothing;
            }
            KeyCode::Enter => return self.advance(),
            KeyCode::Left | KeyCode::Right if !matches!(self.focus, Focus::Row(_)) => {
                let buttons: Vec<Focus> = self.button_stops().collect();
                let at = buttons.iter().position(|b| *b == self.focus).unwrap_or(0);
                self.focus = buttons[step(at, buttons.len(), key.code == KeyCode::Right)];
                return Reply::Nothing;
            }
            _ => {}
        }

        let Some(field) = self.focused_field() else {
            return Reply::Nothing;
        };
        let id = field.id;
        let changed = match &mut field.control {
            Control::Text(input) => input.press(key),
            Control::Choice { options, at } | Control::Dial { options, at } => {
                let next = match key.code {
                    KeyCode::Left => step(*at, options.len(), false),
                    KeyCode::Right | KeyCode::Char(' ') => step(*at, options.len(), true),
                    _ => *at,
                };
                std::mem::replace(at, next) != next
            }
            Control::Tick { on, .. } => match key.code {
                KeyCode::Char(' ') => {
                    *on = !*on;
                    true
                }
                _ => false,
            },
        };
        if changed {
            self.forgive();
            Reply::Changed(id)
        } else {
            Reply::Nothing
        }
    }

    /// Pasted text goes into the focused field, or the first one that takes
    /// text.
    pub fn paste(&mut self, pasted: &str) -> Reply {
        let text_rows: Vec<usize> = self
            .focusable()
            .filter(|row| {
                matches!(&self.rows[*row], Row::Field(field)
                    if matches!(field.control, Control::Text(_)))
            })
            .collect();
        let start = match self.focus {
            Focus::Row(row) => text_rows.iter().position(|r| *r == row).unwrap_or(0),
            _ => 0,
        };
        let Some(first) = text_rows.get(start) else {
            return Reply::Nothing;
        };
        self.forgive();

        if let Some(links) = parse::links(pasted) {
            self.focus = Focus::Row(*first);
            // The next part of an export may well join the one before it.
            if let Some(input) = self.focused_text() {
                input.insert_apart(&links.in_one_line());
            }
            if links.mended {
                self.fail(i18n::link_was_mended());
            }
        } else {
            // A password manager may fill in several fields at once, with a tab
            // from each to the next. What is left over in the end is dropped:
            // it could be a password, and the last field one that shows it.
            for (row, piece) in text_rows[start..].iter().zip(pasted.split('\t')) {
                self.focus = Focus::Row(*row);
                if let Some(input) = self.focused_text() {
                    input.insert(piece);
                }
            }
        }
        Reply::Changed(self.rows[*first].id())
    }

    fn focused_text(&mut self) -> Option<&mut Input> {
        match &mut self.focused_field()?.control {
            Control::Text(input) => Some(input),
            _ => None,
        }
    }

    /// Shows the secret being entered, or hides it again.
    fn show_secret(&mut self) {
        if let Some(Field {
            showable: true,
            control: Control::Text(input),
            ..
        }) = self.focused_field()
        {
            input.reveal(!input.is_revealed());
        }
    }

    pub fn click(&mut self, target: Target) -> Reply {
        match target {
            Target::Submit => self.try_to(false),
            Target::Alternative => self.try_to(true),
            Target::Cancel => Reply::Cancel,
            Target::Key(code, modifiers) => self.press(&KeyEvent::new(code, modifiers)),
            Target::Outside if self.is_disposable() && !self.steady => Reply::Cancel,
            Target::Show(row) if self.can_focus(row) => {
                self.focus = Focus::Row(row);
                self.show_secret();
                Reply::Nothing
            }
            Target::Row(row) if self.can_focus(row) => {
                self.focus = Focus::Row(row);
                match self.focused_field() {
                    Some(Field {
                        id,
                        control: Control::Tick { on, .. },
                        ..
                    }) => {
                        *on = !*on;
                        Reply::Changed(id)
                    }
                    _ => Reply::Nothing,
                }
            }
            Target::Choice { row, option } if self.can_focus(row) => {
                self.focus = Focus::Row(row);
                match self.focused_field() {
                    Some(Field {
                        id,
                        control: Control::Choice { at, .. } | Control::Dial { at, .. },
                        ..
                    }) if *at != option => {
                        *at = option;
                        Reply::Changed(id)
                    }
                    _ => Reply::Nothing,
                }
            }
            _ => Reply::Nothing,
        }
    }

    pub fn scroll_by(&mut self, rows: i16) {
        self.scroll = self.scroll.saturating_add_signed(rows);
        self.following = false;
    }
}

/// The next of `count` things in a circle, or the one before.
fn step(at: usize, count: usize, forward: bool) -> usize {
    match forward {
        true if at + 1 < count => at + 1,
        true => 0,
        false => at.checked_sub(1).unwrap_or(count.saturating_sub(1)),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::layout::Rect;

    use super::super::canvas::centered;
    use super::super::theme::{Appearance, Depth, Theme};
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn focused(form: &Form) -> Option<&'static str> {
        match form.focus {
            Focus::Row(row) => Some(form.rows[row].id()),
            _ => None,
        }
    }

    fn typed(form: &mut Form, text: &str) {
        for c in text.chars() {
            form.press(&key(KeyCode::Char(c)));
        }
    }

    fn login() -> Form {
        Form::new("Unlock")
            .field(Field::text("email", "Email".into(), "").placeholder("you@example.com"))
            .field(Field::secret("password", "Password".into()))
            .submit("Unlock".into())
    }

    fn drawn(form: &mut Form, width: u16, height: u16) -> Canvas {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let mut canvas = Canvas::new(Rect::new(0, 0, width, height), theme);
        let whole = canvas.area();
        let room = Room {
            whole,
            best: whole,
            headroom: 0,
        };
        form.draw(&mut canvas, &room, None, false);
        canvas
    }

    #[test]
    fn enter_walks_through_empty_fields_and_then_submits() {
        let mut form = login();
        typed(&mut form, "zoe@example.com");
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Nothing);
        assert_eq!(focused(&form), Some("password"));
        typed(&mut form, "hunter2");
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Submit);
        assert_eq!(form.value("email"), "zoe@example.com");
    }

    #[test]
    fn a_dangerous_dialog_starts_on_the_way_out() {
        let mut form = Form::new("Delete").submit("Delete".into()).danger();
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Cancel);
        form.press(&key(KeyCode::Right));
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Submit);
    }

    #[test]
    fn passwords_keep_their_spaces_and_names_do_not() {
        use secrecy::ExposeSecret;
        let mut form = login();
        typed(&mut form, " zoe ");
        form.press(&key(KeyCode::Tab));
        typed(&mut form, " p w ");
        assert_eq!(form.value("email"), "zoe");
        assert_eq!(form.password("password").expose_secret(), " p w ");
    }

    #[test]
    fn a_password_is_not_drawn() {
        let mut form = login();
        form.press(&key(KeyCode::Tab));
        typed(&mut form, "hunter2");
        let text = drawn(&mut form, 80, 24).text();
        assert!(!text.contains("hunter2"));
        assert!(text.contains("••••"));
    }

    #[test]
    fn focus_goes_round_in_both_directions() {
        let mut form = login();
        for expected in [Some("password"), None, None, Some("email")] {
            form.press(&key(KeyCode::Tab));
            assert_eq!(focused(&form), expected);
        }
        form.press(&key(KeyCode::BackTab));
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Submit);
    }

    #[test]
    fn hidden_fields_are_skipped() {
        let mut form = Form::new("Export")
            .field(Field::choice(
                "how",
                "Protect with".into(),
                vec!["login".into(), "other".into()],
                0,
            ))
            .field(Field::secret("password", "Password".into()).hidden())
            .submit("Export".into());
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Submit);
        assert_eq!(form.press(&key(KeyCode::Right)), Reply::Changed("how"));

        form.show("password", true);
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Nothing);
        assert_eq!(focused(&form), Some("password"));
        form.show("password", false);
        assert_eq!(focused(&form), Some("how"));
    }

    #[test]
    fn everything_drawn_can_be_clicked() {
        let mut form = login();
        let canvas = drawn(&mut form, 80, 24);
        let row = canvas.place_of(Target::Row(1)).unwrap();
        let target = canvas.hit(row.x + 5, row.y).unwrap();
        form.click(target);
        assert_eq!(focused(&form), Some("password"));

        let button = canvas.place_of(Target::Submit).unwrap();
        assert_eq!(
            form.click(canvas.hit(button.x, button.y).unwrap()),
            Reply::Submit
        );
    }

    #[test]
    fn clicking_away_never_loses_what_was_typed() {
        let mut form = login();
        assert_eq!(form.click(Target::Outside), Reply::Cancel);
        typed(&mut form, "z");
        assert_eq!(form.click(Target::Outside), Reply::Nothing);
    }

    #[test]
    fn a_stray_click_does_not_close_what_there_is_no_way_back_to() {
        let mut form = login().steady();
        assert_eq!(form.click(Target::Outside), Reply::Nothing);
        assert_eq!(form.click(Target::Cancel), Reply::Cancel);
    }

    #[test]
    fn options_go_round() {
        for field in [Field::choice, Field::dial] {
            let options = vec!["a".into(), "b".into()];
            let mut form = Form::new("Settings").field(field("x", "X".into(), options, 0));
            form.focus_on("x");
            for expected in [1, 0, 1] {
                assert_eq!(form.press(&key(KeyCode::Char(' '))), Reply::Changed("x"));
                assert_eq!(form.chosen("x"), expected);
            }
            form.press(&key(KeyCode::Right));
            assert_eq!(form.chosen("x"), 0);
            form.press(&key(KeyCode::Left));
            assert_eq!(form.chosen("x"), 1);
        }
        let mut form = Form::new("").field(Field::dial("x", "X".into(), vec!["a".into()], 0));
        form.focus_on("x");
        assert_eq!(form.press(&key(KeyCode::Right)), Reply::Nothing);
    }

    #[test]
    fn what_is_missing_is_pointed_out_before_anything_slow_happens() {
        let mut form = Form::new("Unlock")
            .field(Field::text("email", "Email".into(), "").needed("no email".into()))
            .field(
                Field::secret("password", "Password".into())
                    .needed(i18n::password_too_short(8))
                    .at_least(8),
            )
            .submit("Unlock".into());
        let complaint = |form: &Form| form.error.as_ref().map(|(words, _)| words.clone());

        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Nothing);
        assert_eq!(complaint(&form).as_deref(), Some("No email"));
        form.press(&key(KeyCode::Tab));
        typed(&mut form, "short");
        // The first thing wrong, wherever the focus is.
        assert_eq!(form.click(Target::Submit), Reply::Nothing);
        assert_eq!(focused(&form), Some("email"));

        typed(&mut form, "zoe@example.com");
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Nothing);
        assert_eq!(focused(&form), Some("password"));
        let short = i18n::password_too_short(8);
        assert_eq!(complaint(&form), Some(phrase(&short)));
        typed(&mut form, " enough");
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Submit);
    }

    #[test]
    fn there_can_be_two_things_to_do() {
        let mut form = Form::new("Key")
            .submit("Copy link".into())
            .alternative("Copy key".into())
            .hesitant();
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Cancel);
        form.press(&key(KeyCode::Right));
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Submit);
        assert!(form.took_alternative());
        form.press(&key(KeyCode::Tab));
        assert_eq!(form.press(&key(KeyCode::Enter)), Reply::Submit);
        assert!(!form.took_alternative());

        for width in 26..80 {
            let canvas = drawn(&mut form, width, 12);
            for button in [Target::Cancel, Target::Submit] {
                assert!(canvas.place_of(button).is_some(), "{width}: {button:?}");
            }
        }
        assert!(drawn(&mut form, 40, 12)
            .place_of(Target::Alternative)
            .is_some());
    }

    #[test]
    fn one_link_after_another_makes_two() {
        let mut form = Form::new("").field(Field::text("source", String::new(), ""));
        form = form.submit(String::new());
        for part in ["one", "two"] {
            form.paste(&format!("otpauth-migration://offline?data={part}"));
        }
        assert_eq!(parse::links(form.value("source")).unwrap().found.len(), 2);
    }

    #[test]
    fn fields_filled_in_together_do_not_run_into_each_other() {
        use secrecy::ExposeSecret;
        let mut form = login();
        form.paste("zoe@example.com\thunter2\r\n");
        assert_eq!(form.value("email"), "zoe@example.com");
        assert_eq!(form.password("password").expose_secret(), "hunter2");
        assert_eq!(focused(&form), Some("password"));

        // With nowhere for the password to go, it is not shown instead.
        let mut form = Form::new("Rename").field(Field::text("name", "Name".into(), ""));
        form.focus_on("name");
        assert_eq!(form.paste("zoe\thunter2"), Reply::Changed("name"));
        assert_eq!(form.value("name"), "zoe");
    }

    #[test]
    fn a_link_pasted_in_pieces_is_whole_and_comes_with_a_warning() {
        let link = "otpauth://totp/A:one?secret=JBSWY3DPEHPK3PXP";
        let mut form = Form::new("Add").field(Field::secret("secret", "Key".into()));
        form.focus_on("secret");
        form.paste(link);
        assert_eq!(form.value("secret"), link);
        assert!(form.error.is_none());

        form.set("secret", "");
        form.paste(&format!("{}\n{}", &link[..36], &link[36..]));
        assert_eq!(form.value("secret"), link);
        assert!(form.error.is_some());
    }

    #[test]
    fn a_secret_is_shown_only_where_that_is_offered() {
        let reveal = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);
        let mut form = Form::new("Add")
            .field(Field::secret("secret", "Key".into()).showable())
            .field(Field::secret("password", "Password".into()))
            .submit("Add".into());
        typed(&mut form, "GEZDGNBV");
        assert!(!drawn(&mut form, 80, 24).text().contains("GEZD"));
        form.press(&reveal);
        assert!(drawn(&mut form, 80, 24).text().contains("GEZD GNBV"));
        let button = drawn(&mut form, 80, 24).place_of(Target::Show(0));
        assert!(button.is_some());
        form.click(Target::Show(0));
        assert!(!drawn(&mut form, 80, 24).text().contains("GEZD"));

        form.focus_on("password");
        typed(&mut form, "hunter2");
        form.press(&reveal);
        assert!(!drawn(&mut form, 80, 24).text().contains("hunter2"));
    }

    #[test]
    fn a_dialog_goes_where_it_hides_nothing_that_matters() {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let whole = Rect::new(0, 0, 80, 24);
        let best = Rect::new(0, 2, 80, 20);
        let place = |form: &mut Form, whole: Rect| {
            let mut canvas = Canvas::new(whole, theme);
            let best = best.intersection(whole);
            let room = Room {
                whole,
                best,
                headroom: 0,
            };
            form.draw(&mut canvas, &room, None, false)
        };
        for count in [1, 5, 12, 40] {
            let tick = |_| Field::tick("x", "Site".into(), true, String::new());
            let form = Form::new("List").submit("Import".into());
            let mut form = (0..count).map(tick).fold(form, Form::field);
            let before = place(&mut form, whole);
            assert_eq!(before.intersection(best), before, "{count}");
            // What goes wrong does not move it.
            form.fail("no");
            assert_eq!(place(&mut form, whole).y, before.y, "{count}");
        }

        // Where there is little room, it needs all of it.
        let mut form = login().note(Tone::Plain, "And a line.\n".repeat(20));
        let small = Rect::new(0, 0, 80, 12);
        assert_eq!(place(&mut form, small), centered(small, form.width, 12));
    }

    #[test]
    fn the_hints_are_about_what_is_being_filled_in() {
        let hints = |form: &Form| {
            let hints = form.hints();
            let hints: Vec<String> = hints.iter().map(Hint::to_string).collect();
            hints.join(" · ")
        };
        let mut form = login()
            .field(Field::tick("x", "X".into(), true, String::new()))
            .field(Field::dial("y", "Y".into(), vec!["a".into()], 0));
        assert_eq!(hints(&form), "Enter next · Tab move · Esc cancel");
        typed(&mut form, "zoe@example.com");
        form.press(&key(KeyCode::Enter));
        assert_eq!(hints(&form), "Enter unlock · Tab move · Esc cancel");
        form.press(&key(KeyCode::Tab));
        assert_eq!(
            hints(&form),
            "Space untick · Enter unlock · ↑↓ move · Esc cancel"
        );
        form.press(&key(KeyCode::Char(' ')));
        assert!(hints(&form).starts_with("Space tick · "));
        form.press(&key(KeyCode::Tab));
        assert_eq!(
            hints(&form),
            "←→ change · Enter unlock · ↑↓ move · Esc cancel"
        );

        let question = Form::new("Delete?").submit("Delete".into()).danger();
        assert_eq!(hints(&question), "Y delete · ←→ choose · Esc cancel");
        let notice = Form::new("Help").cancel("Close".into());
        assert_eq!(hints(&notice), "Esc close");
    }

    #[test]
    fn a_dialog_taller_than_the_window_scrolls_to_the_focused_field() {
        let mut form = Form::new("Long").note(Tone::Heed, "word ".repeat(120));
        for id in ["a", "b", "c", "d", "e", "f"] {
            form = form.field(Field::text(id, id.to_uppercase(), id));
        }
        let mut form = form.submit("Go".into());
        for id in ["a", "f", "c"] {
            form.focus_on(id);
            let canvas = drawn(&mut form, 60, 16);
            assert!(canvas.cursor.is_some(), "`{id}` is out of view");
            assert!(canvas.place_of(Target::Submit).is_some());
        }
    }

    #[test]
    fn an_error_is_shown_until_something_is_changed() {
        let mut form = login();
        form.fail("wrong password");
        assert!(drawn(&mut form, 80, 24).text().contains("Wrong password"));
        typed(&mut form, "x");
        assert!(!drawn(&mut form, 80, 24).text().contains("Wrong password"));
    }

    #[test]
    fn it_fits_in_any_window_without_falling_over() {
        for width in (1..90).step_by(7) {
            for height in 1..26 {
                let mut form = login();
                form.fail("something went wrong");
                drawn(&mut form, width, height);
            }
        }
    }
}
