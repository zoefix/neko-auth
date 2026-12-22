//! Dividing a width among cards.

use super::card;
use crate::text;
use crate::vault::Account;

pub const NARROWEST: u16 = 24;
const WIDEST: u16 = 40;

/// How the cards are laid out in the room available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub columns: usize,
    card: u16,
    /// How many columns, from the left, are one cell wider than that, so that
    /// the last one ends flush with everything above and below it.
    wider: u16,
    gap: u16,
    /// From the top of one row to the top of the next.
    pub pitch: u16,
}

impl Grid {
    /// Fits as many cards as possible: a comfortable width if everything then
    /// fits on one screen, and narrower cards rather than scrolling if not.
    pub fn arrange(count: usize, comfortable: u16, width: u16, height: u16) -> Grid {
        let gap = if width < 60 { 1 } else { 2 };
        let columns_at = |card: u16| usize::from(((width + gap) / (card + gap)).max(1));
        let lines_at = |columns: usize| count.div_ceil(columns) * usize::from(card::HEIGHT);

        let comfortable = comfortable.clamp(NARROWEST, 34);
        let columns = (NARROWEST..=comfortable)
            .rev()
            .map(columns_at)
            .find(|columns| lines_at(*columns) <= height.into())
            .unwrap_or_else(|| columns_at(NARROWEST));

        let (card, wider) = if columns == 1 {
            (width, 0)
        } else {
            let share = (width + gap) / columns as u16 - gap;
            let left_over = (width + gap) % columns as u16;
            if share < WIDEST {
                (share, left_over)
            } else {
                (WIDEST, 0)
            }
        };

        // A blank line between rows, when that costs nothing.
        let rows = count.div_ceil(columns);
        let airy = lines_at(columns) + rows.saturating_sub(1) <= height.into();
        Grid {
            columns,
            card,
            wider,
            gap,
            pitch: card::HEIGHT + u16::from(airy),
        }
    }

    /// Where a column begins, and how wide its cards are.
    pub fn column(&self, column: usize) -> (u16, u16) {
        let column = column as u16;
        let x = column * (self.card + self.gap) + column.min(self.wider);
        (x, self.card + u16::from(column < self.wider))
    }

    pub fn rows(&self, count: usize) -> usize {
        count.div_ceil(self.columns)
    }

    pub fn content(&self, count: usize) -> usize {
        match self.rows(count) {
            0 => 0,
            rows => (rows - 1) * usize::from(self.pitch) + usize::from(card::HEIGHT),
        }
    }
}

/// Wide enough for most names. One very long address should not widen every
/// card.
pub fn comfortable_width<'a>(accounts: impl Iterator<Item = &'a Account>) -> u16 {
    let mut widths: Vec<usize> = accounts
        .map(|a| text::width(&a.label).max(a.issuer.as_deref().map_or(0, text::width)))
        .collect();
    widths.sort_unstable();
    let typical = widths
        .get(widths.len().saturating_sub(1) * 4 / 5)
        .copied()
        .unwrap_or(0);
    (typical as u16).saturating_add(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_accounts_fit_on_an_ordinary_terminal() {
        // 80×24, less two lines above and two below.
        let grid = Grid::arrange(12, 24, 76, 20);
        assert_eq!(grid.columns, 3);
        assert!(grid.content(12) <= 20);
    }

    #[test]
    fn cards_narrow_before_they_scroll() {
        let roomy = Grid::arrange(6, 34, 102, 30);
        let tight = Grid::arrange(16, 34, 102, 20);
        assert!(tight.columns > roomy.columns);
        assert!(tight.content(16) <= 20);
    }

    #[test]
    fn one_account_too_many_does_not_cost_a_column() {
        for comfortable in [24, 28, 34] {
            for count in 1..100 {
                let fits = Grid::arrange(count, comfortable, 76, 20);
                let more = Grid::arrange(count + 1, comfortable, 76, 20);
                assert!(more.columns >= fits.columns, "{fits:?}, then {more:?}");
            }
        }
    }

    #[test]
    fn cards_never_leave_the_room_they_were_given() {
        for width in 20..260 {
            for count in [1, 2, 5, 12, 40, 200] {
                let grid = Grid::arrange(count, 30, width, 20);
                let (x, last) = grid.column(grid.columns - 1);
                let used = x + last;
                assert!(used <= width, "{grid:?} in {width}");
                assert!(used == width || grid.card == WIDEST, "{grid:?} in {width}");
                assert!(grid.card >= NARROWEST.min(width), "{grid:?} in {width}");
            }
        }
    }

    #[test]
    fn rows_breathe_only_when_that_costs_nothing() {
        assert_eq!(Grid::arrange(6, 24, 76, 11).pitch, 6);
        assert_eq!(Grid::arrange(6, 24, 76, 10).pitch, 5);
    }
}
