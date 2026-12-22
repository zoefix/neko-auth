//! A list to pick from, floating over the cards.

use ratatui::layout::Rect;
use ratatui::style::Modifier;

use super::canvas::{Canvas, Edge, Target};
use super::codes::Reading;
use super::command::{self, Command};
use crate::{i18n, text};

struct Item {
    command: Command,
    name: String,
    about: String,
}

pub struct Menu {
    title: String,
    items: Vec<Item>,
    at: usize,
    /// The first item in view, when they do not all fit.
    top: usize,
}

impl Menu {
    /// The commands that match what has been typed after the slash. Those that
    /// are about one account say that it is `account`.
    pub fn commands(typed: &str, account: Option<&str>) -> Menu {
        let items = command::matching(typed).into_iter().map(|entry| {
            let about = (entry.describe)();
            let whose = account.filter(|_| entry.command.takes_account());
            Item {
                command: entry.command,
                name: format!("/{}", entry.name),
                about: match whose {
                    Some(name) => format!("{about} · {}", text::fit(name, 20)),
                    None => about,
                },
            }
        });
        Menu::new(String::new(), items.collect())
    }

    /// What can be done with one account, going by what its card shows. That
    /// is not much if it is damaged.
    pub fn actions(name: &str, reading: Reading<'_>) -> Menu {
        let item = |command, name: String, key: &str| Item {
            command,
            name,
            about: key.to_string(),
        };
        let sound = reading != Reading::Broken;
        let counted = matches!(reading, Reading::Sealed { .. } | Reading::Spent { .. });
        let items = [
            (sound, item(Command::Copy, i18n::act_copy(), "Enter")),
            (counted, item(Command::Next, i18n::act_next(), "")),
            (true, item(Command::Details, i18n::act_details(), "")),
            (sound, item(Command::Rename, i18n::act_rename(), "F2")),
            (sound, item(Command::Reveal, i18n::act_reveal(), "")),
            (true, item(Command::Delete, i18n::act_delete(), "Del")),
        ];
        let possible = items.into_iter().filter(|(possible, _)| *possible);
        Menu::new(name.to_string(), possible.map(|(_, item)| item).collect())
    }

    fn new(title: String, items: Vec<Item>) -> Menu {
        Menu {
            title,
            items,
            at: 0,
            top: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn chosen(&self) -> Option<Command> {
        self.items.get(self.at).map(|item| item.command)
    }

    /// The chosen command as it would be typed.
    pub fn completion(&self) -> Option<&str> {
        self.items.get(self.at).map(|item| item.name.as_str())
    }

    /// Returns whether it is there to be chosen.
    pub fn choose(&mut self, command: Command) -> bool {
        let found = self.items.iter().position(|item| item.command == command);
        if let Some(index) = found {
            self.at = index;
        }
        found.is_some()
    }

    /// Goes round, so that the last item is one step above the first.
    pub fn step(&mut self, forward: bool) {
        let count = self.items.len();
        if count > 0 {
            self.at = (self.at + if forward { 1 } else { count - 1 }) % count;
        }
    }

    fn size(&self, most: Rect) -> (u16, u16) {
        let widest = |of: fn(&Item) -> &String| {
            self.items
                .iter()
                .map(|i| text::width(of(i)))
                .max()
                .unwrap_or(0) as u16
        };
        let content = widest(|item| &item.name) + 3 + widest(|item| &item.about);
        let width = (content + 6).max(28).min(most.width);
        let height = (self.items.len() as u16 + 2).min(most.height);
        (width, height)
    }

    /// Draws the menu with its bottom left corner at the bottom left of
    /// `room`, growing upwards.
    pub fn draw_above(&mut self, canvas: &mut Canvas, room: Rect) {
        let (width, height) = self.size(room);
        self.draw(
            canvas,
            Rect::new(room.x, room.bottom() - height, width, height),
        );
    }

    /// Draws the menu next to whatever it is about: below it if there is room
    /// there, above it otherwise.
    pub fn draw_beside(&mut self, canvas: &mut Canvas, room: Rect, about: Rect) {
        let (width, height) = self.size(room);
        let x = about.x.min(room.right() - width).max(room.x);
        let y = if about.bottom() + height <= room.bottom() {
            about.bottom()
        } else if about.y >= room.y + height {
            about.y - height
        } else {
            room.bottom() - height
        };
        self.draw(canvas, Rect::new(x, y, width, height));
    }

    fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        if area.height < 3 || area.width < 8 {
            return;
        }
        let theme = canvas.theme;
        let rows = usize::from(area.height - 2);
        self.top = self
            .top
            .min(self.at)
            .max((self.at + 1).saturating_sub(rows))
            .min(self.items.len().saturating_sub(rows));

        canvas.clear(area);
        canvas.outline(area, Edge::Round, theme.line_strong());
        if !self.title.is_empty() {
            let title = text::fit(&self.title, usize::from(area.width - 6));
            canvas.print(area.x + 2, area.y, &format!(" {title} "), theme.strong());
        }

        let names = self
            .items
            .iter()
            .map(|i| text::width(&i.name))
            .max()
            .unwrap_or(0) as u16;
        let listed = self.title.is_empty();
        for (row, item) in self.items.iter().skip(self.top).take(rows).enumerate() {
            let index = self.top + row;
            let y = area.y + 1 + row as u16;
            let line = Rect::new(area.x + 1, y, area.width - 2, 1);
            let chosen = index == self.at;

            let (name, about) = if chosen {
                canvas.fill(line, theme.raised);
                canvas.put(line.x, y, "▎", theme.gold());
                let bold = Modifier::BOLD;
                (theme.gold().add_modifier(bold), theme.text())
            } else {
                (theme.text(), theme.dim())
            };
            let left = line.x + 2;
            let right = line.right() - 1;
            canvas.print_fit(left, y, right - left, &item.name, name);
            if listed {
                let x = left + names + 3;
                canvas.print_fit(x, y, right.saturating_sub(x), &item.about, about);
            } else if chosen {
                canvas.print_right(right, y, &item.about, theme.dim());
            } else {
                canvas.print_right(right, y, &item.about, theme.faint());
            }
            canvas.target(line, Target::Item(item.command));
        }

        if self.items.len() > rows {
            let size = (rows * rows / self.items.len()).max(1);
            let top = self.top * (rows - size) / (self.items.len() - rows);
            for y in top..top + size {
                canvas.put(area.right() - 1, area.y + 1 + y as u16, "▐", theme.dim());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Appearance, Depth, Theme};
    use super::*;

    fn canvas(width: u16, height: u16) -> Canvas {
        let theme = Theme::new(Depth::True, Appearance::Dark, None);
        Canvas::new(Rect::new(0, 0, width, height), theme)
    }

    #[test]
    fn a_command_about_one_account_says_which() {
        let menu = Menu::commands("", Some("GitHub"));
        for item in &menu.items {
            let named = item.about.ends_with(" · GitHub");
            assert_eq!(named, item.command.takes_account(), "{}", item.name);
        }
    }

    #[test]
    fn nothing_is_offered_that_cannot_be_done() {
        let offered = |reading| {
            let items = Menu::actions("GitHub", reading).items.into_iter();
            items.map(|item| item.command).collect::<Vec<_>>()
        };
        let live = Reading::Live {
            digits: "482913",
            left: 12,
            age: std::time::Duration::ZERO,
        };
        assert!(offered(live).contains(&Command::Copy));
        assert!(!offered(live).contains(&Command::Next));
        assert!(offered(Reading::Sealed { counter: 7 }).contains(&Command::Next));
        assert_eq!(
            offered(Reading::Broken),
            [Command::Details, Command::Delete]
        );
    }

    #[test]
    fn it_goes_round_at_either_end() {
        let mut menu = Menu::commands("re", None);
        assert_eq!(menu.completion(), Some("/rename"));
        menu.step(true);
        assert_eq!(menu.completion(), Some("/reveal"));
        menu.step(false);
        menu.step(false);
        assert_ne!(menu.completion(), Some("/rename"));
        menu.step(true);
        assert_eq!(menu.completion(), Some("/rename"));

        let mut nothing = Menu::commands("zzz", None);
        nothing.step(true);
        assert!(nothing.is_empty() && nothing.chosen().is_none());
    }

    #[test]
    fn only_what_is_listed_can_be_chosen() {
        let mut menu = Menu::commands("re", None);
        assert!(menu.choose(Command::Restore));
        assert_eq!(menu.chosen(), Some(Command::Restore));
        assert!(!menu.choose(Command::Lock));
        assert_eq!(menu.chosen(), Some(Command::Restore));
    }

    #[test]
    fn a_short_window_scrolls_to_what_is_chosen() {
        let mut menu = Menu::commands("", Some("GitHub"));
        for expected in command::LISTED {
            let mut canvas = canvas(60, 8);
            let room = canvas.area();
            menu.draw_above(&mut canvas, room);
            assert!(canvas.place_of(Target::Item(expected.command)).is_some());
            menu.step(true);
        }
    }

    #[test]
    fn it_stays_inside_the_window_wherever_it_is_opened() {
        for x in [0, 30, 58] {
            for y in [0, 6, 13] {
                let mut canvas = canvas(80, 18);
                let room = canvas.area();
                let mut menu = Menu::actions("GitHub (zoe)", Reading::Sealed { counter: 0 });
                menu.draw_beside(&mut canvas, room, Rect::new(x, y, 22, 5));
                for item in &menu.items {
                    assert!(canvas.place_of(Target::Item(item.command)).is_some());
                }
            }
        }
    }

    #[test]
    fn windows_too_small_for_it_are_survived() {
        for width in 0..20 {
            for height in 0..5 {
                let mut canvas = canvas(width, height);
                let room = canvas.area();
                Menu::commands("", Some("GitHub")).draw_above(&mut canvas, room);
                Menu::actions("GitHub", Reading::Broken).draw_beside(&mut canvas, room, room);
            }
        }
    }
}
