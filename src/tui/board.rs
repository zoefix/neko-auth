//! Every account at once, as a grid of cards.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use super::canvas::{Canvas, Target};
use super::card::{self, Card};
use super::codes::Codes;
use super::grid::{comfortable_width, Grid, NARROWEST};
use super::motion::{ease_out, progress, Glide};
use crate::vault::Account;

type Id = [u8; 16];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

#[derive(Default)]
struct Glow {
    chosen: Glide,
    hovered: Glide,
    copied: Glide,
}

pub struct Board {
    accounts: Vec<Account>,
    /// Indices of the accounts that match, in order.
    shown: Vec<usize>,
    query: String,
    /// A position in `shown`.
    chosen: usize,
    /// Set while the account that was chosen is no longer there. What took its
    /// place has not been chosen by anyone.
    adrift: bool,
    grid: Grid,
    height: u16,
    scroll: Glide,
    scroll_goal: usize,
    glow: HashMap<Id, Glow>,
    opened: Instant,
}

/// Everything outside the board that affects how it looks.
pub struct Scene<'a> {
    pub codes: &'a Codes,
    pub now: u64,
    pub motion: bool,
}

impl Board {
    pub fn new() -> Board {
        Board {
            accounts: Vec::new(),
            shown: Vec::new(),
            query: String::new(),
            chosen: 0,
            adrift: false,
            grid: Grid::arrange(0, NARROWEST, 80, 20),
            height: 20,
            scroll: Glide::default(),
            scroll_goal: 0,
            glow: HashMap::new(),
            opened: Instant::now(),
        }
    }

    // -- contents ----------------------------------------------------------

    /// Replaces the accounts, staying on the one that was chosen. If that is
    /// gone, returns it.
    pub fn set_accounts(&mut self, accounts: Vec<Account>) -> Option<Account> {
        let chosen = self.chosen().cloned();
        self.accounts = accounts;
        self.glow
            .retain(|id, _| self.accounts.iter().any(|a| a.uuid == *id));
        self.filter();
        let gone = chosen.filter(|account| !self.choose_id(&account.uuid));
        self.adrift |= gone.is_some();
        gone
    }

    /// Forgets every name, for when the vault locks.
    pub fn clear(&mut self) {
        *self = Board::new();
    }

    /// Starts the cards arriving again.
    pub fn open(&mut self) {
        self.opened = Instant::now();
    }

    pub fn total(&self) -> usize {
        self.accounts.len()
    }

    pub fn shown(&self) -> impl Iterator<Item = &Account> {
        self.shown.iter().map(|index| &self.accounts[*index])
    }

    pub fn shown_count(&self) -> usize {
        self.shown.len()
    }

    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    pub fn search(&mut self, query: &str) {
        if self.query == query {
            return;
        }
        let narrowed = !query.is_empty();
        let chosen = self.chosen().map(|a| a.uuid);
        self.query = query.to_string();
        self.filter();
        if narrowed {
            self.chosen = self.best_match();
            self.adrift = false;
        } else if let Some(id) = chosen {
            self.choose_id(&id);
        }
        self.reveal_chosen();
        self.jump();
    }

    fn filter(&mut self) {
        self.shown = (0..self.accounts.len())
            .filter(|index| {
                let account = &self.accounts[*index];
                self.query.split_whitespace().all(|w| account.matches(w))
            })
            .collect();
        self.chosen = self.chosen.min(self.shown.len().saturating_sub(1));
    }

    /// Which match pressing Enter should mean: a service whose name starts
    /// that way beats one that merely contains it somewhere.
    fn best_match(&self) -> usize {
        let needle = self.query.trim().to_lowercase();
        let rank = |account: &Account| {
            let issuer = account.issuer.as_deref().unwrap_or("").to_lowercase();
            let label = account.label.to_lowercase();
            match () {
                _ if issuer == needle => 0,
                _ if issuer.starts_with(&needle) => 1,
                _ if label.starts_with(&needle) => 2,
                _ if issuer.contains(&needle) => 3,
                _ => 4,
            }
        };
        self.shown()
            .enumerate()
            .min_by_key(|(position, account)| (rank(account), *position))
            .map_or(0, |(position, _)| position)
    }

    // -- choosing ----------------------------------------------------------

    pub fn chosen(&self) -> Option<&Account> {
        self.shown
            .get(self.chosen)
            .filter(|_| !self.adrift)
            .map(|index| &self.accounts[*index])
    }

    /// Settles for whatever took the place of the account that is gone.
    pub fn choose_nearest(&mut self) {
        self.choose(self.chosen);
    }

    fn choose(&mut self, position: usize) {
        if position < self.shown.len() {
            self.chosen = position;
            self.adrift = false;
            self.reveal_chosen();
        }
    }

    /// Returns whether it is there to be chosen.
    pub fn choose_id(&mut self, id: &Id) -> bool {
        let position = self.shown().position(|account| account.uuid == *id);
        if let Some(position) = position {
            self.choose(position);
        }
        position.is_some()
    }

    pub fn step(&mut self, step: Step) {
        if self.shown.is_empty() {
            return;
        }
        let last = self.shown.len() - 1;
        let columns = self.grid.columns;
        let page = columns * usize::from((self.height / self.grid.pitch).max(1));
        let at = self.chosen;

        let next = match step {
            Step::Left => at.saturating_sub(1),
            Step::Right => at + 1,
            Step::Up if at < columns => at,
            Step::Up => at - columns,
            // Down from the last full row lands on the last card even when
            // the row below is too short to have one in this column.
            Step::Down if at / columns == last / columns => at,
            Step::Down => at + columns,
            Step::PageUp if at < page => at % columns,
            Step::PageUp => at - page,
            Step::PageDown => at + page,
            Step::First => 0,
            Step::Last => last,
        };
        self.choose(next.min(last));
    }

    // -- scrolling ---------------------------------------------------------

    fn furthest(&self) -> usize {
        self.grid
            .content(self.shown.len())
            .saturating_sub(self.height.into())
    }

    pub fn scroll_by(&mut self, lines: isize) {
        self.scroll_goal = self
            .scroll_goal
            .saturating_add_signed(lines)
            .min(self.furthest());
    }

    /// Brings the chosen card into view.
    pub fn reveal_chosen(&mut self) {
        let top = self.chosen / self.grid.columns * usize::from(self.grid.pitch);
        let bottom = top + usize::from(card::HEIGHT);
        let height = usize::from(self.height);
        if top < self.scroll_goal {
            self.scroll_goal = top;
        } else if bottom > self.scroll_goal + height {
            self.scroll_goal = bottom - height;
        }
        self.scroll_goal = self.scroll_goal.min(self.furthest());
    }

    /// Goes straight to where the view is headed, for when there is nothing to
    /// follow with the eye: the whole grid has just changed.
    fn jump(&mut self) {
        self.scroll = Glide::at(self.scroll_goal as f32);
    }

    // -- drawing -----------------------------------------------------------

    /// Fits the cards to the room they have. Called before every frame, since
    /// a window can change size at any moment.
    pub fn arrange(&mut self, room: Rect) {
        let grid = Grid::arrange(
            self.shown.len(),
            comfortable_width(self.shown()),
            room.width,
            room.height,
        );
        if grid != self.grid || room.height != self.height {
            self.grid = grid;
            self.height = room.height;
            self.reveal_chosen();
            self.jump();
        }
        self.scroll_goal = self.scroll_goal.min(self.furthest());
    }

    /// Moves everything that is on its way somewhere. Returns whether any of
    /// it still has further to go.
    pub fn advance(
        &mut self,
        elapsed: Duration,
        hovered: Option<Id>,
        copied: Option<&Id>,
        motion: bool,
    ) -> bool {
        const PACE: Duration = Duration::from_millis(45);
        const LINGER: Duration = Duration::from_millis(160);
        let elapsed = if motion {
            elapsed
        } else {
            Duration::from_secs(60)
        };

        let mut moving = self.scroll.approach(self.scroll_goal as f32, elapsed, PACE);
        for (position, index) in self.shown.iter().enumerate() {
            let id = self.accounts[*index].uuid;
            let glow = self.glow.entry(id).or_default();
            let on = |lit: bool| if lit { 1.0 } else { 0.0 };
            let just_copied = copied == Some(&id);

            moving |=
                glow.chosen
                    .approach(on(position == self.chosen && !self.adrift), elapsed, PACE);
            moving |= glow
                .hovered
                .approach(on(hovered == Some(id)), elapsed, PACE);
            let pace = if just_copied { PACE } else { LINGER };
            moving |= glow.copied.approach(on(just_copied), elapsed, pace);
        }
        moving || (motion && self.opened.elapsed() < self.arrival())
    }

    /// Cards arrive one after another, but the last is never kept waiting.
    fn arrival(&self) -> Duration {
        Duration::from_millis(420)
    }

    fn arrived(&self, position: usize, motion: bool) -> f32 {
        if !motion {
            return 1.0;
        }
        let delay = Duration::from_millis((position as u64 * 14).min(220));
        let since = self.opened.elapsed().saturating_sub(delay);
        ease_out(progress(since, Duration::from_millis(200)))
    }

    pub fn draw(&self, canvas: &mut Canvas, room: Rect, scene: &Scene<'_>) {
        let grid = &self.grid;
        if self.shown.is_empty() || room.is_empty() {
            return;
        }

        let scroll = (self.scroll.get().round() as usize).min(self.furthest());
        let pitch = usize::from(grid.pitch);
        let first_row = scroll / pitch;
        let rows = (usize::from(room.height) / pitch + 2).min(grid.rows(self.shown.len()));

        let mut layer = Canvas::new(
            Rect::new(0, 0, room.width, (rows * pitch) as u16),
            canvas.theme,
        );
        for row in 0..rows {
            for column in 0..grid.columns {
                let position = (first_row + row) * grid.columns + column;
                let Some(index) = self.shown.get(position) else {
                    break;
                };
                let (x, width) = grid.column(column);
                let area = Rect::new(x, (row * pitch) as u16, width, card::HEIGHT);
                self.draw_card(&mut layer, area, position, &self.accounts[*index], scene);
            }
        }
        canvas.stamp(&layer, (scroll - first_row * pitch) as u16, room);
        self.draw_more(canvas, room, scroll);
    }

    fn draw_card(
        &self,
        canvas: &mut Canvas,
        area: Rect,
        position: usize,
        account: &Account,
        scene: &Scene<'_>,
    ) {
        let glow = self.glow.get(&account.uuid);
        Card {
            issuer: account.issuer.as_deref(),
            label: &account.label,
            digits: account.params.digits,
            reading: scene.codes.read(account, scene.now),
            spaced: true,
            needle: &self.query,
            chosen: glow.map_or(0.0, |g| g.chosen.get()),
            hovered: glow.map_or(0.0, |g| g.hovered.get()),
            copied: glow.map_or(0.0, |g| g.copied.get()),
            motion: scene.motion,
        }
        .draw(canvas, area);
        canvas.sink(area, 1.0 - self.arrived(position, scene.motion));
        canvas.target(area, Target::Card(account.uuid));
    }

    /// Fades an edge that cuts through a card, and marks how far down the view
    /// is.
    fn draw_more(&self, canvas: &mut Canvas, room: Rect, scroll: usize) {
        let content = self.grid.content(self.shown.len());
        let height = usize::from(room.height);
        if content <= height {
            return;
        }
        let line = |y: u16| Rect::new(room.x, y, room.width, 1);
        let cuts = |edge: usize| {
            let into = edge % usize::from(self.grid.pitch);
            into != 0 && into < usize::from(card::HEIGHT)
        };
        if canvas.theme.has_gradients() {
            if scroll > 0 && cuts(scroll) {
                canvas.sink(line(room.y), 0.65);
                canvas.sink(line(room.y + 1), 0.3);
            }
            if scroll + height < content && cuts(scroll + height) {
                canvas.sink(line(room.bottom() - 1), 0.65);
                canvas.sink(line(room.bottom() - 2), 0.3);
            }
        }

        let size = (height * height / content).max(1);
        let travel = height - size;
        let top = scroll * travel / (content - height);
        let style = canvas.theme.line_strong();
        for y in top..top + size {
            canvas.put(room.right(), room.y + y as u16, "▐", style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Appearance, Depth, Theme};
    use super::*;
    use crate::otp::OtpParams;

    fn account(id: u8, issuer: &str, label: &str) -> Account {
        Account {
            uuid: [id; 16],
            issuer: (!issuer.is_empty()).then(|| issuer.to_string()),
            label: label.to_string(),
            params: OtpParams::default(),
            created_at: 0,
            updated_at: 0,
            notes: None,
            damaged: false,
        }
    }

    fn board(count: u8) -> Board {
        let mut board = Board::new();
        board.set_accounts(
            (0..count)
                .map(|n| account(n, &format!("Service {n:02}"), "zoe@example.com"))
                .collect(),
        );
        board
    }

    fn position_after(board: &mut Board, steps: &[Step]) -> usize {
        for step in steps {
            board.step(*step);
        }
        board.chosen
    }

    #[test]
    fn the_arrows_move_over_the_grid() {
        let mut board = board(8);
        board.arrange(Rect::new(0, 0, 76, 20));
        assert_eq!(board.grid.columns, 3);

        assert_eq!(position_after(&mut board, &[Step::Down, Step::Right]), 4);
        // The last row has two cards; the third column falls to the last one.
        assert_eq!(position_after(&mut board, &[Step::Right, Step::Down]), 7);
        assert_eq!(position_after(&mut board, &[Step::Down, Step::Right]), 7);
        assert_eq!(position_after(&mut board, &[Step::First, Step::Up]), 0);
        assert_eq!(position_after(&mut board, &[Step::Left]), 0);
        assert_eq!(position_after(&mut board, &[Step::Last]), 7);
    }

    #[test]
    fn an_empty_board_can_still_be_poked() {
        let mut board = Board::new();
        board.arrange(Rect::new(0, 0, 76, 20));
        for step in [Step::Down, Step::PageDown, Step::Last, Step::Left] {
            board.step(step);
        }
        board.scroll_by(5);
        assert!(board.chosen().is_none());
        assert!(!board.advance(Duration::from_secs(1), None, None, false));
    }

    #[test]
    fn the_view_follows_the_chosen_card() {
        let mut board = board(60);
        board.arrange(Rect::new(0, 0, 76, 20));
        board.step(Step::Last);
        assert_eq!(board.scroll_goal, board.furthest());
        board.step(Step::First);
        assert_eq!(board.scroll_goal, 0);
        board.scroll_by(isize::MAX);
        assert_eq!(board.scroll_goal, board.furthest());
        board.scroll_by(-1000);
        assert_eq!(board.scroll_goal, 0);
    }

    #[test]
    fn searching_prefers_a_service_that_starts_that_way() {
        let mut board = Board::new();
        board.set_accounts(vec![
            account(1, "Digital Ocean", "zoe"),
            account(2, "GitHub", "zoe"),
            account(3, "GitLab", "work"),
        ]);
        board.search("git");
        assert_eq!(board.shown_count(), 3);
        assert_eq!(board.chosen().unwrap().display(), "GitHub (zoe)");

        // Several words narrow together, in any order.
        board.search("work git");
        assert_eq!(board.shown_count(), 1);
        assert_eq!(board.chosen().unwrap().display(), "GitLab (work)");

        board.search("nothing");
        assert!(board.chosen().is_none());
        board.search("");
        assert_eq!(board.shown_count(), 3);
    }

    #[test]
    fn a_change_to_the_vault_keeps_the_chosen_account() {
        let mut board = board(5);
        board.arrange(Rect::new(0, 0, 76, 20));
        board.choose(3);
        let id = board.chosen().unwrap().uuid;

        let mut accounts = board.accounts().to_vec();
        accounts.remove(0);
        assert!(board.set_accounts(accounts).is_none());
        assert_eq!(board.chosen().unwrap().uuid, id);
    }

    #[test]
    fn nothing_takes_the_place_of_an_account_that_is_gone() {
        let mut board = board(5);
        board.arrange(Rect::new(0, 0, 76, 20));
        board.choose(3);
        let mut accounts = board.accounts().to_vec();
        let removed = accounts.remove(3);
        let gone = board.set_accounts(accounts.clone());
        assert_eq!(gone.unwrap().uuid, removed.uuid);
        assert!(board.chosen().is_none());

        // Not after looking again, either.
        assert!(board.set_accounts(accounts).is_none());
        assert!(board.chosen().is_none());

        board.choose_nearest();
        assert_eq!(board.chosen().unwrap().uuid, [4; 16]);
    }

    #[test]
    fn only_a_card_that_is_cut_off_fades() {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let mut board = board(60);
        let codes = Codes::default();
        let scene = Scene {
            codes: &codes,
            now: 0,
            motion: false,
        };
        let mut corners = |scroll: isize, height: u16| {
            let room = Rect::new(0, 0, 76, height);
            board.arrange(room);
            board.scroll_by(isize::MIN);
            board.scroll_by(scroll);
            board.advance(Duration::from_secs(1), None, None, false);
            let mut canvas = Canvas::new(Rect::new(0, 0, 78, height), theme);
            board.draw(&mut canvas, room, &scene);
            let line = canvas.theme.line().fg;
            [0, height - 1].map(|y| canvas.buf[(26, y)].style().fg == line)
        };
        assert_eq!(corners(5, 20), [true, true]);
        assert_eq!(corners(6, 20), [false, false]);
    }

    #[test]
    fn what_scrolls_out_of_view_cannot_be_pressed() {
        let mut board = board(60);
        let room = Rect::new(2, 2, 76, 20);
        board.arrange(room);
        board.step(Step::Last);
        board.advance(Duration::from_secs(1), None, None, false);

        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        let mut canvas = Canvas::new(Rect::new(0, 0, 80, 24), theme);
        let codes = Codes::default();
        let scene = Scene {
            codes: &codes,
            now: 0,
            motion: false,
        };
        board.draw(&mut canvas, room, &scene);

        assert!(canvas.text().contains("Service 59"));
        assert_eq!(canvas.place_of(Target::Card([0; 16])), None);
        for y in 0..24 {
            for x in 0..80 {
                if let Some(Target::Card(id)) = canvas.hit(x, y) {
                    assert!(room.contains((x, y).into()));
                    assert!(id[0] >= 48);
                }
            }
        }
    }
}
