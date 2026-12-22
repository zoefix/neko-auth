//! Running a dialog over whatever is on screen.

use std::time::Duration;

use anyhow::Result;
use crossterm::event::{Event, MouseButton, MouseEventKind};
use ratatui::layout::Rect;
use zeroize::Zeroizing;

use super::canvas::{Canvas, Target};
use super::events::is_activity;
use super::form::{Form, Reply, Room};
use super::screen::{Screen, FRAME};

/// Something a dialog can be shown over.
pub trait Stage {
    fn screen(&mut self) -> &mut Screen;

    /// Draws what is behind the dialog, and says where that can go.
    fn backdrop(&mut self, canvas: &mut Canvas) -> Room;

    /// Draws whatever goes with the dialog, once it is known where it went.
    fn finish(&mut self, canvas: &mut Canvas, dialog: Rect, form: &Form, hover: Option<Target>);

    /// Whatever has to happen while time passes. `false` closes the dialog.
    fn carry_on(&mut self) -> bool;

    /// How long until something needs drawing even if nobody touches anything.
    fn until_next(&self) -> Duration;

    /// Called whenever someone turns out to be there.
    fn stir(&mut self) {}

    /// Called when the window has come to the front. Until then, things may
    /// have changed in another one.
    fn refocused(&mut self) {}
}

/// Shows a dialog until it is submitted successfully (`true`) or left
/// (`false`). An error from `submit` is shown in the dialog, which stays open.
pub fn ask<S: Stage>(
    stage: &mut S,
    form: &mut Form,
    submit: impl FnMut(&mut S, &mut Form) -> Result<()>,
) -> Result<bool> {
    ask_live(stage, form, |_, _, _| Ok(()), submit)
}

/// Like [`ask`], also calling `update` whenever a field has been edited, with
/// its name, and before every drawing, without one.
pub fn ask_live<S: Stage>(
    stage: &mut S,
    form: &mut Form,
    update: impl FnMut(&mut S, &mut Form, Option<&'static str>) -> Result<()>,
    submit: impl FnMut(&mut S, &mut Form) -> Result<()>,
) -> Result<bool> {
    stage.screen().events.turn_page();
    let submitted = show(stage, form, update, submit);
    stage.screen().events.turn_page();
    submitted
}

fn show<S: Stage>(
    stage: &mut S,
    form: &mut Form,
    mut update: impl FnMut(&mut S, &mut Form, Option<&'static str>) -> Result<()>,
    mut submit: impl FnMut(&mut S, &mut Form) -> Result<()>,
) -> Result<bool> {
    let mut hover = None;
    loop {
        if !stage.carry_on() {
            return Ok(false);
        }
        update(stage, form, None)?;
        paint(stage, form, hover);

        let mut wait = stage.until_next();
        if stage.screen().motion && form.is_moving() {
            wait = wait.min(FRAME);
        }
        // Everything already waiting is dealt with before drawing again, so
        // that a burst of it stays quick. Presses of the mouse are judged
        // against what was on screen all the same.
        while let Some(event) = stage.screen().next_event(wait)? {
            wait = Duration::ZERO;
            if is_activity(&event) {
                stage.stir();
            }
            match respond(stage, form, event, &mut hover) {
                Reply::Nothing => {}
                Reply::Changed(id) => {
                    if let Err(error) = update(stage, form, Some(id)) {
                        form.fail(format!("{error:#}"));
                    }
                }
                Reply::Cancel => return Ok(false),
                Reply::Submit => {
                    form.forgive();
                    form.settle();
                    paint(stage, form, hover);
                    match submit(stage, form) {
                        Ok(()) => return Ok(true),
                        Err(error) => form.fail(format!("{error:#}")),
                    }
                    break;
                }
            }
        }
    }
}

fn paint<S: Stage>(stage: &mut S, form: &mut Form, hover: Option<Target>) {
    let motion = stage.screen().motion;
    let mut canvas = stage.screen().canvas();
    let room = stage.backdrop(&mut canvas);
    let whole = canvas.area();
    canvas.target(whole, Target::Outside);
    let dialog = form.draw(&mut canvas, &room, hover, motion);
    stage.finish(&mut canvas, dialog, form, hover);
    stage.screen().show(canvas);
}

fn respond<S: Stage>(
    stage: &mut S,
    form: &mut Form,
    event: Event,
    hover: &mut Option<Target>,
) -> Reply {
    match event {
        Event::Key(key) => return form.press(&key),
        Event::Paste(text) => return form.paste(&Zeroizing::new(text)),
        Event::Mouse(mouse) => {
            *hover = stage
                .screen()
                .last()
                .and_then(|canvas| canvas.hit(mouse.column, mouse.row));
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    return hover.map_or(Reply::Nothing, |target| form.click(target));
                }
                MouseEventKind::ScrollDown => form.scroll_by(3),
                MouseEventKind::ScrollUp => form.scroll_by(-3),
                _ => {}
            }
        }
        // Where the pointer is now, nobody knows.
        Event::Resize(..) => *hover = None,
        Event::FocusGained => stage.refocused(),
        _ => {}
    }
    Reply::Nothing
}
