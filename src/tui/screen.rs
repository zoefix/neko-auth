//! The terminal as the rest of the interface sees it: frames go out, events
//! come in.

use std::io::{self, BufWriter, Stdout, Write};
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::Event;
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use crossterm::{execute, queue};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::Terminal;

use super::canvas::Canvas;
use super::events::Events;
use super::form::chase;
use super::stop::Stop;
use super::term::{self, Takeover};
use super::theme::{Appearance, Depth, Rgb, Theme};

/// Thirty frames a second, while something is moving.
pub const FRAME: Duration = Duration::from_millis(33);

/// Work quicker than this finishes before anyone could read that it began.
const PATIENCE: Duration = Duration::from_millis(120);

pub struct Screen {
    // Dropped in this order: the terminal flushes before it is given back.
    terminal: Terminal<CrosstermBackend<BufWriter<Out>>>,
    _takeover: Takeover,
    pub theme: Theme,
    depth: Depth,
    background: Option<Rgb>,
    pub motion: bool,
    pub events: Events,
    stop: Stop,
    /// The last frame, for finding out what is where, and for drawing on top
    /// of while work is under way.
    last: Option<Canvas>,
}

impl Screen {
    pub fn open(appearance: Appearance, motion: bool) -> Result<Screen> {
        let depth = Depth::detect();
        // Before anything else, so that no signal can end the program with the
        // terminal still taken over.
        let stop = Stop::default();
        stop.heed_signals();
        let mut takeover = Takeover::begin()?;
        let answer = match depth {
            Depth::Mono | Depth::Ansi => term::Answer::default(),
            Depth::Indexed | Depth::True => takeover.ask_background(),
        };
        let out = Out {
            stdout: io::stdout(),
            stop: stop.clone(),
        };
        let writer = BufWriter::with_capacity(64 * 1024, out);

        Ok(Screen {
            terminal: Terminal::new(CrosstermBackend::new(writer))?,
            _takeover: takeover,
            theme: Theme::new(depth, appearance, answer.background),
            depth,
            background: answer.background,
            motion,
            events: Events::new(answer.typed, answer.owed),
            stop,
            last: None,
        })
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.theme = Theme::new(self.depth, appearance, self.background);
    }

    /// Set when the system has asked the program to end, or when there is no
    /// terminal any more to go on in.
    pub fn should_stop(&self) -> bool {
        self.stop.is_raised()
    }

    // -- out ---------------------------------------------------------------

    /// A blank canvas the size of the window.
    pub fn canvas(&self) -> Canvas {
        let size = self.terminal.size().unwrap_or_default();
        Canvas::new(Rect::new(0, 0, size.width, size.height), self.theme)
    }

    pub fn show(&mut self, canvas: Canvas) {
        self.present(&canvas);
        self.last = Some(canvas);
    }

    fn present(&mut self, canvas: &Canvas) {
        // A terminal that cannot be drawn on is a terminal that is gone.
        if self.try_to_present(canvas).is_err() {
            self.stop.raise();
        }
    }

    fn try_to_present(&mut self, canvas: &Canvas) -> io::Result<()> {
        let mut finished = canvas.buf.clone();
        self.theme.finish(&mut finished);

        // Terminals that understand it swap the frame in whole.
        queue!(self.terminal.backend_mut(), BeginSynchronizedUpdate)?;
        self.terminal.draw(|frame| {
            // The window may have been resized since the canvas was made; the
            // next frame, moments away, will fit.
            if frame.area() == finished.area {
                *frame.buffer_mut() = finished;
            }
            if let Some(at) = canvas.cursor.filter(|at| frame.area().contains(*at)) {
                frame.set_cursor_position(at);
            }
        })?;
        execute!(self.terminal.backend_mut(), EndSynchronizedUpdate)
    }

    /// Repaints from nothing, in case something else drew on the terminal.
    pub fn repaint(&mut self) -> Result<()> {
        // `Terminal::clear` would ask where the cursor is, and wait for the
        // answer.
        let area = self.terminal.size()?.into();
        self.terminal.resize(area)?;
        Ok(())
    }

    /// Sends something to the terminal that is not part of the picture.
    #[cfg(feature = "clipboard")]
    pub fn write_raw(&mut self, sequence: &str) -> Result<()> {
        let out = self.terminal.backend_mut();
        out.write_all(sequence.as_bytes())?;
        Write::flush(out)?;
        Ok(())
    }

    /// The frame on screen, for finding out what is where.
    pub fn last(&self) -> Option<&Canvas> {
        self.last.as_ref()
    }

    // -- in ----------------------------------------------------------------

    /// The next event, or `None` if nothing happened within `wait`.
    pub fn next_event(&mut self, wait: Duration) -> Result<Option<Event>> {
        let event = self.events.next(wait)?;
        if matches!(event, Some(Event::Resize(..))) {
            // Nothing is where it was.
            self.last = None;
        }
        Ok(event)
    }

    // -- slow work ---------------------------------------------------------

    /// Runs something slow on another thread, keeping the screen alive.
    pub fn during<T: Send>(&mut self, words: &str, work: impl FnOnce() -> T + Send) -> Result<T> {
        let started = Instant::now();
        let result = std::thread::scope(|scope| {
            let worker = scope.spawn(work);
            while !worker.is_finished() {
                std::thread::sleep(Duration::from_millis(12));
                if started.elapsed() >= PATIENCE {
                    self.show_busy(words, started.elapsed() - PATIENCE);
                    std::thread::sleep(FRAME.saturating_sub(Duration::from_millis(12)));
                }
            }
            worker
                .join()
                .map_err(|panic| -> anyhow::Error { std::panic::resume_unwind(panic) })
        })?;
        self.events.catch_up()?;
        Ok(result)
    }

    fn show_busy(&mut self, words: &str, elapsed: Duration) {
        const TURNS: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        let Some(mut canvas) = self.last.clone() else {
            return;
        };
        canvas.cursor = None;
        if let Some(spot) = canvas.busy {
            let theme = canvas.theme;
            let turn = TURNS[(elapsed.as_millis() / 80) as usize % TURNS.len()];
            let area = spot.words;
            canvas.repeat(area.x, area.y, area.width, " ", Style::new());
            canvas.print(area.x, area.y, turn, theme.gold());
            let room = area.width.saturating_sub(2);
            canvas.print_fit(area.x + 2, area.y, room, words, theme.dim());
            if let Some(border) = spot.border.filter(|_| self.motion) {
                chase(&mut canvas, border, elapsed);
            }
        }
        self.present(&canvas);
    }
}

/// Standard output, for as long as there is someone at the other end.
///
/// Once the window has been closed every write fails. There is nobody to tell,
/// and trying to only makes it worse: a complaint on standard error, which is
/// gone as well, is a panic.
struct Out {
    stdout: Stdout,
    stop: Stop,
}

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.stdout.write(bytes) {
            Err(error) if error.kind() != io::ErrorKind::Interrupted => {
                self.stop.raise();
                Ok(bytes.len())
            }
            result => result,
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.stdout.flush().is_err() {
            self.stop.raise();
        }
        Ok(())
    }
}
