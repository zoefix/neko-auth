//! Everything the panel can be told to do, and the names it answers to.

use super::parse;
use crate::i18n;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Copy,
    /// Uses up a counter-based code even though one is showing.
    Next,
    Search,
    Add,
    Import,
    Details,
    Rename,
    Delete,
    Reveal,
    Export,
    Restore,
    Settings,
    Language,
    Password,
    Checkup,
    Lock,
    Help,
    Leave,
    /// `update`, which this program no longer does.
    Retired,
}

impl Command {
    /// Whether it acts on one account, so that anything typed after it is a
    /// search for that account.
    pub fn takes_account(self) -> bool {
        matches!(
            self,
            Command::Copy
                | Command::Search
                | Command::Details
                | Command::Rename
                | Command::Delete
                | Command::Reveal
        )
    }
}

pub struct Entry {
    pub command: Command,
    pub name: &'static str,
    pub describe: fn() -> String,
}

const fn entry(command: Command, name: &'static str, describe: fn() -> String) -> Entry {
    Entry {
        command,
        name,
        describe,
    }
}

/// What the menu lists, in order.
///
/// One list rather than names beside a `match`: the two drifted apart once
/// already, and the stray name silently inherited the wrong description.
pub const LISTED: &[Entry] = &[
    entry(Command::Add, "add", i18n::do_add),
    entry(Command::Import, "import", i18n::do_import),
    entry(Command::Details, "show", i18n::do_show),
    entry(Command::Rename, "rename", i18n::do_rename),
    entry(Command::Delete, "rm", i18n::do_delete),
    entry(Command::Reveal, "reveal", i18n::do_reveal),
    entry(Command::Export, "export", i18n::do_export),
    entry(Command::Restore, "restore", i18n::do_restore),
    entry(Command::Settings, "config", i18n::do_settings),
    entry(Command::Language, "lang", i18n::do_language),
    entry(Command::Password, "passwd", i18n::do_password),
    entry(Command::Checkup, "doctor", i18n::do_checkup),
    entry(Command::Lock, "lock", i18n::do_lock),
    entry(Command::Help, "help", i18n::do_help),
    entry(Command::Leave, "exit", i18n::do_leave),
];

/// Names that work without being offered: the other ways people spell things,
/// and commands that the panel itself has replaced.
const UNLISTED: &[(&str, Command)] = &[
    ("get", Command::Copy),
    ("copy", Command::Copy),
    ("ls", Command::Search),
    ("list", Command::Search),
    ("watch", Command::Search),
    ("new", Command::Add),
    ("remove", Command::Delete),
    ("delete", Command::Delete),
    ("backup", Command::Export),
    ("settings", Command::Settings),
    ("language", Command::Language),
    ("password", Command::Password),
    ("change-password", Command::Password),
    ("quit", Command::Leave),
    ("q", Command::Leave),
    ("?", Command::Help),
    ("update", Command::Retired),
    ("upgrade", Command::Retired),
];

pub fn named(name: &str) -> Option<Command> {
    let name = name.to_ascii_lowercase();
    let listed = LISTED.iter().map(|entry| (entry.name, entry.command));
    listed
        .chain(UNLISTED.iter().copied())
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, command)| command)
}

/// The commands worth offering for what has been typed so far: first those
/// whose name starts that way, then those that merely mention it, in whatever
/// language is on screen.
pub fn matching(typed: &str) -> Vec<&'static Entry> {
    let typed = typed.to_lowercase();
    let starts = |entry: &&Entry| entry.name.starts_with(&typed);
    let mentions = |entry: &&Entry| {
        entry.name.contains(&typed) || (entry.describe)().to_lowercase().contains(&typed)
    };
    let mut found: Vec<&Entry> = LISTED.iter().filter(starts).collect();
    found.extend(LISTED.iter().filter(|e| !starts(e)).filter(mentions));
    found
}

/// What the line at the bottom of the panel currently means.
#[derive(Debug, PartialEq, Eq)]
pub enum Line<'a> {
    /// Words to look for among the accounts.
    Search(&'a str),
    /// A command whose name is still being typed.
    Naming(&'a str),
    /// A command, and what follows it.
    Ordered { name: &'a str, rest: &'a str },
}

pub fn read(line: &str) -> Line<'_> {
    let Some(order) = line.strip_prefix(['/', ':']) else {
        return Line::Search(line);
    };
    match order.trim_start().split_once(char::is_whitespace) {
        Some((name, rest)) => Line::Ordered {
            name,
            rest: rest.trim_start(),
        },
        None => Line::Naming(order.trim_start()),
    }
}

/// What the accounts on screen should be narrowed to while `line` is typed.
pub fn search_in(line: &str) -> &str {
    match read(line) {
        // A link is on its way to being imported, and matches nothing.
        Line::Search(text) if parse::is_link(text) => "",
        Line::Search(text) => text,
        Line::Naming(_) => "",
        Line::Ordered { name, rest } => {
            let about_one = named(name).is_some_and(Command::takes_account);
            if about_one {
                rest.trim_matches('"')
            } else {
                ""
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(typed: &str) -> Vec<&'static str> {
        matching(typed).iter().map(|entry| entry.name).collect()
    }

    #[test]
    fn a_slash_offers_every_command() {
        assert_eq!(read("/"), Line::Naming(""));
        assert_eq!(names("").len(), LISTED.len());
        // So does one with something after it that cannot be seen.
        assert_eq!(read("/ "), Line::Naming(""));
        let (name, rest) = ("add", "x");
        assert_eq!(read("/ add x"), Line::Ordered { name, rest });
    }

    #[test]
    fn the_menu_narrows_as_more_is_typed() {
        assert_eq!(names("re")[..3], ["rename", "reveal", "restore"]);
        assert_eq!(names("doc"), ["doctor"]);
        assert!(names("zzz").is_empty());
        // By what it does, for anyone who does not know the name.
        assert!(names("clipboard").is_empty());
        assert_eq!(names("settings"), ["config"]);
    }

    #[test]
    fn every_command_answers_to_its_own_name() {
        for entry in LISTED {
            assert_eq!(named(entry.name), Some(entry.command));
            assert_eq!(named(&entry.name.to_uppercase()), Some(entry.command));
        }
        assert_eq!(named("nonsense"), None);
        assert_eq!(named(""), None);
    }

    #[test]
    fn no_name_means_two_things() {
        let mut all: Vec<&str> = LISTED.iter().map(|entry| entry.name).collect();
        all.extend(UNLISTED.iter().map(|(name, _)| *name));
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn update_is_answered_but_never_offered() {
        // Someone typing the command they remember gets an explanation rather
        // than "unknown command", but it is not presented as something to do.
        assert_eq!(named("update"), Some(Command::Retired));
        assert_eq!(named("upgrade"), Some(Command::Retired));
        assert!(!names("").contains(&"update"));
        assert!(names("up").iter().all(|name| !name.starts_with("up")));
    }

    #[test]
    fn typing_a_name_after_a_command_searches_for_it() {
        assert_eq!(search_in("git"), "git");
        assert_eq!(search_in("/show git hub"), "git hub");
        assert_eq!(search_in("/rename \"ACME Co\""), "ACME Co");
        assert_eq!(search_in(":rm git"), "git");
        assert_eq!(search_in("/show"), "");
        assert_eq!(search_in("/import qr.png"), "");
        assert_eq!(search_in("/nonsense git"), "");
        assert_eq!(search_in("otpauth://totp/x"), "");
    }
}
