//! What comes in: keys, the mouse, and whatever is pasted.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind,
};

#[cfg(unix)]
use super::term;

/// Nobody types more characters than this at once.
const BY_HAND: usize = 3;

/// How long the next piece of a paste may take to turn up.
const GAP: Duration = Duration::from_millis(12);

type Source = Box<dyn FnMut(Duration) -> io::Result<Vec<Event>>>;

pub struct Events {
    source: Source,
    /// Those that have arrived but that nobody has acted on yet.
    waiting: VecDeque<Event>,
    /// Whether the window has the focus.
    watched: bool,
    /// Whether typing can do any harm, as it can once the vault is open.
    wary: bool,
    /// What was last pressed to get something done.
    pressed: Option<Press>,
    /// When something last opened or closed, until something else is pressed.
    turned: Option<Instant>,
    /// Whether the terminal still owes an answer about its background.
    owed: bool,
}

impl Events {
    /// `typed` is what has been typed already. `owed` is whether the terminal
    /// has been asked something that it has not answered.
    pub fn new(typed: Vec<Event>, owed: bool) -> Events {
        let mut listener = Listener::start();
        Events::from_source(Box::new(move |wait| listener.listen(wait)), typed, owed)
    }

    fn from_source(source: Source, typed: Vec<Event>, owed: bool) -> Events {
        Events {
            source,
            waiting: typed.into(),
            watched: true,
            wary: false,
            pressed: None,
            turned: None,
            owed,
        }
    }

    pub fn is_watched(&self) -> bool {
        self.watched
    }

    pub fn set_wary(&mut self, wary: bool) {
        self.wary = wary;
    }

    /// Says that something has just opened or closed.
    pub fn turn_page(&mut self) {
        self.turned = Some(Instant::now());
    }

    /// The next event, or `None` if nothing happened within `wait`.
    pub fn next(&mut self, wait: Duration) -> Result<Option<Event>> {
        if self.waiting.is_empty() {
            let mut events = self.listen(wait)?;
            if self.wary {
                self.wait_for_the_rest(&mut events)?;
                events = rejoin(events);
            }
            self.waiting.extend(events);
        }
        while let Some(event) = self.waiting.pop_front() {
            if !self.is_echo(&event) {
                return Ok(Some(event));
            }
        }
        Ok(None)
    }

    /// Whether an event was meant for what was there a moment ago: the second
    /// half of a double click, or an Enter that was held a little too long.
    fn is_echo(&mut self, event: &Event) -> bool {
        const ECHO: Duration = Duration::from_millis(300);
        let press = Press::of(event);
        let again = press.is_some() && press == self.pressed;
        if again && self.turned.is_some_and(|at| at.elapsed() < ECHO) {
            self.turn_page();
            return true;
        }
        if press.is_some() || is_typing(event) {
            self.pressed = press.or(self.pressed);
            self.turned = None;
        }
        false
    }

    /// A long paste comes in pieces.
    fn wait_for_the_rest(&mut self, events: &mut Vec<Event>) -> Result<()> {
        const LONGEST: Duration = Duration::from_secs(5);
        let started = Instant::now();
        let is_paste = |events: &[Event]| {
            let run = events.iter().rev().take_while(|e| character(e).is_some());
            run.take(BY_HAND + 1).count() > BY_HAND
        };
        while is_paste(events) && started.elapsed() < LONGEST {
            let more = self.listen(GAP)?;
            if more.is_empty() {
                break;
            }
            events.extend(more);
        }
        Ok(())
    }

    /// Sorts out what was pressed while nothing could respond.
    ///
    /// Typing ahead is a habit worth supporting. An extra Enter, though, is
    /// almost always impatience, and here it would copy whichever code came
    /// first — or use one up.
    pub fn catch_up(&mut self) -> Result<()> {
        let mut typed = self.waiting.iter().any(is_typing);
        let mut ahead = Vec::new();
        loop {
            let events = self.listen(Duration::ZERO)?;
            if events.is_empty() {
                break;
            }
            for event in events {
                let impatient = match &event {
                    Event::Key(key) => key.code == KeyCode::Enter && !typed,
                    Event::Mouse(_) => true,
                    _ => false,
                };
                if !impatient {
                    typed |= is_typing(&event);
                    ahead.push(event);
                }
            }
        }
        if self.wary {
            ahead = rejoin(ahead);
        }
        self.waiting.extend(ahead);
        Ok(())
    }

    fn listen(&mut self, wait: Duration) -> Result<Vec<Event>> {
        let mut events = (self.source)(wait)?;
        if self.owed && remove_answer(&mut events) {
            self.owed = false;
        }
        for event in &events {
            match event {
                Event::FocusLost => self.watched = false,
                // Someone who types is there, whatever the terminal says.
                Event::FocusGained | Event::Key(_) | Event::Paste(_) => self.watched = true,
                _ => {}
            }
        }
        Ok(events)
    }
}

/// Reads what comes in, on a thread of its own.
///
/// crossterm does not come back once the window has been closed, nor while the
/// second half of an escape sequence is outstanding. Meanwhile someone has to
/// keep the clock going, lock the vault on time, and find out that it is over.
///
/// The thread only reads when it is asked to, so that anything typed once the
/// panel is gone is left for the shell.
struct Listener {
    ask: mpsc::Sender<Duration>,
    answers: mpsc::Receiver<io::Result<Vec<Event>>>,
    /// Whether an answer is still to come.
    asked: bool,
}

impl Listener {
    fn start() -> Listener {
        let (ask, questions) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        std::thread::spawn(move || {
            for wait in questions {
                if answer.send(read(wait)).is_err() {
                    break;
                }
            }
        });
        Listener {
            ask,
            answers,
            asked: false,
        }
    }

    fn listen(&mut self, wait: Duration) -> io::Result<Vec<Event>> {
        /// What reading may take on top of waiting.
        const GRACE: Duration = Duration::from_millis(100);

        let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
        let mut patience = wait;
        if !self.asked {
            self.ask.send(wait).map_err(|_| gone())?;
            self.asked = true;
            patience += GRACE;
        }
        match self.answers.recv_timeout(patience) {
            Ok(events) => {
                self.asked = false;
                events
            }
            Err(RecvTimeoutError::Timeout) => Ok(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => Err(gone()),
        }
    }
}

/// Waits for something to happen, and reads whatever else is there already.
fn read(wait: Duration) -> io::Result<Vec<Event>> {
    const MOST: usize = 1024;
    let started = Instant::now();
    let mut events = Vec::new();
    while events.len() < MOST {
        let wait = if events.is_empty() {
            wait.saturating_sub(started.elapsed())
        } else {
            Duration::ZERO
        };
        if !event::poll(wait)? {
            break;
        }
        let event = event::read()?;
        let resized = matches!(event, Event::Resize(..));
        events.extend(Some(event).filter(is_meant));
        if resized {
            events.extend(overlooked()?);
        }
    }
    Ok(events)
}

/// What was typed in the very instant in which the window changed size.
/// crossterm is told about both at once, reports the size, and forgets the
/// rest until something else is typed.
#[cfg(unix)]
fn overlooked() -> io::Result<Vec<Event>> {
    if term::has_input() && !event::poll(Duration::ZERO)? {
        return Ok(term::read_input());
    }
    Ok(Vec::new())
}

#[cfg(not(unix))]
fn overlooked() -> io::Result<Vec<Event>> {
    Ok(Vec::new())
}

/// Windows reports keys coming up as well as going down.
fn is_meant(event: &Event) -> bool {
    !matches!(
        event,
        Event::Key(KeyEvent {
            kind: KeyEventKind::Release,
            ..
        })
    )
}

/// The character that a key stands for in a text, if any.
fn character(event: &Event) -> Option<char> {
    let Event::Key(key) = event else {
        return None;
    };
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        // AltGr arrives as both modifiers at once.
        KeyCode::Char(c) if control == alt => Some(c),
        KeyCode::Enter => Some('\n'),
        KeyCode::Tab => Some('\t'),
        _ => None,
    }
}

/// Puts back together whatever was pasted on a terminal that does not say so,
/// which includes all of them on Windows. Taken for typing, text copied from
/// some web page could run one command after another here.
fn rejoin(events: Vec<Event>) -> Vec<Event> {
    let mut out = Vec::with_capacity(events.len());
    let mut run = Vec::new();
    let finish = |run: &mut Vec<Event>, out: &mut Vec<Event>| {
        if run.len() > BY_HAND {
            out.push(Event::Paste(
                run.drain(..).filter_map(|e| character(&e)).collect(),
            ));
        } else {
            out.append(run);
        }
    };
    for event in events {
        if character(&event).is_some() {
            run.push(event);
        } else {
            finish(&mut run, &mut out);
            out.push(event);
        }
    }
    finish(&mut run, &mut out);
    out
}

/// Takes out what the terminal has to say about its background, if it says so
/// only now. To crossterm that is somebody typing `]11;rgb:…` with Alt held
/// down at either end.
fn remove_answer(events: &mut Vec<Event>) -> bool {
    let is = |event: &Event, c: char, modifiers: KeyModifiers| {
        matches!(event, Event::Key(key)
            if key.code == KeyCode::Char(c) && key.modifiers == modifiers)
    };
    let begins = |event: &Event| is(event, ']', KeyModifiers::ALT);
    let ends =
        |event: &Event| is(event, '\\', KeyModifiers::ALT) || is(event, 'g', KeyModifiers::CONTROL);
    let Some(start) = events.iter().position(begins) else {
        return false;
    };
    let rest = &events[start..];
    let length = rest.iter().position(ends).map_or(rest.len(), |at| at + 1);
    events.drain(start..start + length);
    true
}

/// The two ways of getting something done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Key,
    Button,
}

impl Press {
    fn of(event: &Event) -> Option<Press> {
        match event {
            Event::Key(key) if matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) => {
                Some(Press::Key)
            }
            Event::Mouse(mouse) if matches!(mouse.kind, MouseEventKind::Down(_)) => {
                Some(Press::Button)
            }
            _ => None,
        }
    }
}

fn is_typing(event: &Event) -> bool {
    matches!(event, Event::Key(_) | Event::Paste(_))
}

/// Whether an event is someone being there, rather than the window or a
/// passing pointer.
pub fn is_activity(event: &Event) -> bool {
    match event {
        Event::Key(_) | Event::Paste(_) => true,
        Event::Mouse(mouse) => !matches!(mouse.kind, MouseEventKind::Moved),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{MouseButton, MouseEvent};

    /// What is typed, with `⏎` for Enter and `⇥` for Tab.
    fn keys(text: &str) -> Vec<Event> {
        let key = |c| {
            let code = match c {
                '⏎' => KeyCode::Enter,
                '⇥' => KeyCode::Tab,
                c => KeyCode::Char(c),
            };
            Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
        };
        text.chars().map(key).collect()
    }

    fn click() -> Event {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        })
    }

    /// Each batch arrives on its own.
    fn events(batches: Vec<Vec<Event>>) -> Events {
        let mut batches = batches.into_iter();
        let source = move |_| Ok(batches.next().unwrap_or_default());
        Events::from_source(Box::new(source), Vec::new(), false)
    }

    fn all(events: &mut Events) -> Vec<Event> {
        std::iter::from_fn(|| events.next(Duration::ZERO).unwrap()).collect()
    }

    #[test]
    fn what_was_pasted_is_not_mistaken_for_typing() {
        let expected = vec![Event::Paste("/rm github\ny\n".into())];
        let pasted = vec![keys("/rm github⏎"), keys("y⏎")];
        let mut events = events(pasted.clone());
        events.set_wary(true);
        assert_eq!(all(&mut events), expected);

        // Not even while the panel was busy with something.
        let mut events = self::events(pasted);
        events.set_wary(true);
        events.catch_up().unwrap();
        assert_eq!(all(&mut events), expected);
    }

    #[test]
    fn what_was_typed_is_not_mistaken_for_a_paste() {
        let typed = [keys("g"), keys("it"), keys("⏎"), keys("/q⏎")];
        let mut events = events(typed.to_vec());
        events.set_wary(true);
        assert_eq!(all(&mut events), typed.concat());
    }

    #[test]
    fn before_the_vault_is_open_everything_is_typing() {
        let typed = keys("zoe@example.com⇥correct-horse⏎");
        assert_eq!(all(&mut events(vec![typed.clone()])), typed);
    }

    #[test]
    fn a_paste_keeps_its_place_among_other_events() {
        let mut batch = keys("ab");
        batch.push(click());
        batch.extend(keys("GEZD GNBV"));
        batch.push(Event::FocusLost);
        let mut events = events(vec![batch]);
        events.set_wary(true);
        let mut expected = keys("ab");
        expected.push(click());
        expected.push(Event::Paste("GEZD GNBV".into()));
        expected.push(Event::FocusLost);
        assert_eq!(all(&mut events), expected);
    }

    #[test]
    fn an_impatient_enter_is_dropped_but_typing_ahead_is_not() {
        let mut impatient = events(vec![vec![Event::FocusLost, Event::FocusGained], keys("⏎⏎")]);
        impatient.catch_up().unwrap();
        assert_eq!(
            all(&mut impatient),
            [Event::FocusLost, Event::FocusGained],
            "looking away does not make it any more deliberate"
        );

        let mut ahead = events(vec![vec![click()], keys("⏎"), keys("git⏎")]);
        ahead.catch_up().unwrap();
        assert_eq!(all(&mut ahead), keys("git⏎"));
    }

    #[test]
    fn what_was_meant_for_something_else_is_dropped() {
        for (press, other) in [(keys("⏎"), vec![click()]), (vec![click()], keys(" "))] {
            let turned = |rest: Vec<Event>| {
                let mut events = events(vec![press.clone(), rest]);
                assert!(events.next(Duration::ZERO).unwrap().is_some());
                events.turn_page();
                events
            };
            let twice = [press.clone(), press.clone(), vec![Event::FocusLost]].concat();
            assert_eq!(all(&mut turned(twice.clone())), [Event::FocusLost]);

            let mut late = turned(twice.clone());
            late.turned = Instant::now().checked_sub(Duration::from_secs(1));
            assert_eq!(all(&mut late), twice);

            // With something else in between, it is meant.
            let typed = [keys("git"), press.clone()].concat();
            assert_eq!(all(&mut turned(typed.clone())), typed);
            let twice_over = [other.clone(), other.clone()].concat();
            assert_eq!(all(&mut turned(twice_over.clone())), twice_over);
        }
    }

    #[test]
    fn the_focus_is_known_whoever_is_listening() {
        let mut events = events(vec![vec![Event::FocusLost], vec![Event::FocusGained]]);
        assert!(events.is_watched());
        events.next(Duration::ZERO).unwrap();
        assert!(!events.is_watched());
        events.catch_up().unwrap();
        assert!(events.is_watched());
    }

    #[test]
    fn a_late_answer_is_not_typed_into_anything() {
        let with = |c, modifiers| Event::Key(KeyEvent::new(KeyCode::Char(c), modifiers));
        for end in [
            with('\\', KeyModifiers::ALT),
            with('g', KeyModifiers::CONTROL),
        ] {
            let mut batch = keys("zo");
            batch.push(with(']', KeyModifiers::ALT));
            batch.extend(keys("11;rgb:1e1e/1e1e/2e2e"));
            batch.push(end);
            batch.extend(keys("e"));
            let mut events = events(vec![batch, keys("]")]);
            events.owed = true;
            assert_eq!(all(&mut events), keys("zoe]"));
        }
    }
}
