//! What clap would say by itself, in the language and the looks of the rest:
//! the help, and what is wrong with a command line.

use std::process::ExitCode;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Arg, Command, Error};

use crate::i18n;
use crate::ui::{self, Page, Section};

/// What clap exits with when it cannot make sense of a command line.
const MISUSED: u8 = 2;

/// Answers a command line that gives nothing to do.
pub fn answer(root: &Command, typed: &[String], error: &Error) -> ExitCode {
    let subject = Subject::of(root, typed);
    match error.kind() {
        ErrorKind::DisplayHelp => {
            ui::help(&subject.page());
            return ExitCode::SUCCESS;
        }
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => ui::usage(&subject.page()),
        _ => match subject.mistake(error) {
            Some(mistake) => {
                ui::gap();
                ui::error(&mistake);
                ui::hint(&i18n::usage_see_help(&format!("{} --help", subject.path)));
                ui::gap();
            }
            None => {
                let _ = error.print();
                return ExitCode::from(error.exit_code() as u8);
            }
        },
    }
    ExitCode::from(MISUSED)
}

/// The command that a command line is about.
struct Subject<'a> {
    root: &'a Command,
    command: &'a Command,
    /// All of what has to be typed to name it.
    path: String,
}

impl<'a> Subject<'a> {
    /// The deepest command that `typed` names, down to where it stops making
    /// sense.
    fn of(root: &'a Command, typed: &[String]) -> Subject<'a> {
        let mut subject = Subject {
            root,
            command: root,
            path: root.get_name().to_string(),
        };
        let mut typed = typed.iter();
        while let Some(word) = typed.next() {
            if let Some(option) = word.strip_prefix("--") {
                if subject.takes_value(option) {
                    typed.next();
                }
            } else if let Some(command) = subject.command.find_subcommand(word) {
                subject.command = command;
                subject.path = format!("{} {}", subject.path, command.get_name());
            }
        }
        subject
    }

    fn takes_value(&self, option: &str) -> bool {
        self.options()
            .any(|arg| arg.get_long() == Some(option) && arg.get_action().takes_values())
    }

    /// Its own options, and then the ones that can go with any command.
    fn options(&self) -> impl Iterator<Item = &'a Arg> {
        let everywhere = self.root.get_arguments().filter(|arg| arg.is_global_set());
        let own = self.command.get_arguments();
        own.filter(|arg| !arg.is_positional() && !arg.is_global_set())
            .chain(everywhere)
    }

    // -- help --------------------------------------------------------------

    fn page(&self) -> Page {
        let command = self.command;
        let is_root = std::ptr::eq(command, self.root);
        let (title, about) = if is_root {
            let title = format!("{} {}", self.path, env!("CARGO_PKG_VERSION"));
            (title, i18n::cli_about())
        } else {
            (self.path.clone(), purpose(command))
        };

        let arguments = command
            .get_positionals()
            .map(|arg| (placeholder(arg), explanation(arg)));
        let commands = command
            .get_subcommands()
            .filter(|command| !command.is_hide_set())
            .map(|command| (command.get_name().to_string(), purpose(command)));
        let version = is_root.then(|| ("-V, --version".to_string(), i18n::arg_version()));
        let options = self
            .options()
            .map(|arg| (flag(arg), explanation(arg)))
            .chain([("-h, --help".to_string(), i18n::arg_help())])
            .chain(version);

        let sections = [
            (i18n::help_arguments(), arguments.collect::<Vec<_>>()),
            (i18n::help_commands(), commands.collect()),
            (i18n::help_options(), options.collect()),
        ];
        Page {
            title,
            about,
            usage: self.usage(),
            sections: sections
                .into_iter()
                .filter(|(_, entries)| !entries.is_empty())
                .map(|(heading, entries)| Section { heading, entries })
                .collect(),
        }
    }

    fn usage(&self) -> String {
        let mut usage = format!("{} [{}]", self.path, i18n::value_options());
        for arg in self.command.get_positionals() {
            usage.push(' ');
            usage.push_str(&placeholder(arg));
        }
        if self.command.has_subcommands() {
            let command = i18n::value_command();
            usage.push_str(&if self.command.is_subcommand_required_set() {
                format!(" <{command}>")
            } else {
                format!(" [{command}]")
            });
        }
        usage
    }

    // -- mistakes ----------------------------------------------------------

    /// What is wrong, or `None` if that is too unusual to have words for.
    fn mistake(&self, error: &Error) -> Option<String> {
        let named = |kind| match error.get(kind)? {
            ContextValue::String(name) => Some(name.clone()),
            ContextValue::Strings(names) => names.first().cloned(),
            _ => None,
        };
        // `--lang <LANG>` is about `--lang`.
        let option = || {
            let option = named(ContextKind::InvalidArg)?;
            option.split(' ').next().map(str::to_string)
        };
        let mistake = match error.kind() {
            ErrorKind::InvalidSubcommand => {
                i18n::usage_unknown_command(&named(ContextKind::InvalidSubcommand)?)
            }
            ErrorKind::UnknownArgument => i18n::usage_unexpected(&option()?),
            ErrorKind::MissingRequiredArgument => {
                let needed = self.command.get_positionals();
                let needed: Vec<String> = needed
                    .filter(|arg| arg.is_required_set())
                    .map(placeholder)
                    .collect();
                i18n::usage_missing(&needed.join(" "))
            }
            ErrorKind::InvalidValue => i18n::usage_needs_value(&option()?),
            ErrorKind::TooManyValues => i18n::usage_takes_no_value(&option()?),
            ErrorKind::ArgumentConflict => i18n::usage_only_once(&option()?),
            ErrorKind::InvalidUtf8 => i18n::usage_not_text(),
            _ => return None,
        };
        let meant = named(ContextKind::SuggestedSubcommand)
            .or_else(|| named(ContextKind::SuggestedArg))
            .map(|name| i18n::usage_did_you_mean(&name));
        Some(match meant {
            Some(meant) => format!("{mistake}\n{meant}"),
            None => mistake,
        })
    }
}

fn purpose(command: &Command) -> String {
    let about = command.get_about().map(ToString::to_string);
    about.unwrap_or_default()
}

fn explanation(arg: &Arg) -> String {
    arg.get_help().map(ToString::to_string).unwrap_or_default()
}

/// `-c, --copy`, or `    --vault <file>`.
fn flag(arg: &Arg) -> String {
    let short = match arg.get_short() {
        Some(short) => format!("-{short}, "),
        None => "    ".to_string(),
    };
    let long = arg.get_long().unwrap_or_default();
    if arg.get_action().takes_values() {
        format!("{short}--{long} <{}>", value(arg))
    } else {
        format!("{short}--{long}")
    }
}

/// `<file>`, or `[file]` if it can be left out.
fn placeholder(arg: &Arg) -> String {
    let value = value(arg);
    let more = match arg.get_action() {
        clap::ArgAction::Append => "...",
        _ => "",
    };
    if arg.is_required_set() {
        format!("<{value}>{more}")
    } else {
        format!("[{value}]{more}")
    }
}

/// What to put in the place of a value. clap has names for them as well, but
/// takes nothing that is not known at compile time.
fn value(arg: &Arg) -> String {
    match arg.get_id().as_str() {
        "vault" | "path" => i18n::value_file(),
        "paths" => i18n::value_images(),
        "lang" => i18n::value_language(),
        "kdf_profile" => i18n::value_profile(),
        "name" => i18n::value_account(),
        "pattern" => i18n::value_text(),
        "uri" => i18n::value_link(),
        "key" => i18n::value_setting(),
        "value" => i18n::value_value(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::localized_command;
    use super::*;

    fn typed(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    fn path(line: &str) -> String {
        Subject::of(&localized_command(), &typed(line)).path
    }

    fn mistake(line: &str) -> Option<String> {
        let root = localized_command();
        let words = std::iter::once("neko-auth".to_string()).chain(typed(line));
        let error = root.clone().try_get_matches_from(words).unwrap_err();
        Subject::of(&root, &typed(line)).mistake(&error)
    }

    #[test]
    fn help_is_about_the_command_that_was_named() {
        assert_eq!(path(""), "neko-auth");
        assert_eq!(path("--help"), "neko-auth");
        assert_eq!(path("get --help"), "neko-auth get");
        assert_eq!(path("export encrypted -h"), "neko-auth export encrypted");
        assert_eq!(path("help export"), "neko-auth export");
        // By an alias, under its proper name.
        assert_eq!(path("remove --help"), "neko-auth rm");
        // A file that happens to be called like a command is not one.
        assert_eq!(path("--vault get ls --help"), "neko-auth ls");
        assert_eq!(path("--vault=x get --help"), "neko-auth get");
    }

    #[test]
    fn every_command_has_a_page_without_holes() {
        let root = localized_command();
        let groups = root.get_subcommands();
        let lines = groups.flat_map(|group| {
            let inner = group.get_subcommands();
            let inner = inner.map(|c| format!("{} {}", group.get_name(), c.get_name()));
            inner.chain([group.get_name().to_string()])
        });
        for line in lines {
            let page = Subject::of(&root, &typed(&line)).page();
            assert!(!page.about.is_empty(), "{line}");
            for (term, about) in page.sections.iter().flat_map(|s| &s.entries) {
                assert!(!about.is_empty(), "{line}: nothing about `{term}`");
            }
        }
    }

    #[test]
    fn usage_says_what_can_be_left_out() {
        let usage = |line| Subject::of(&localized_command(), &typed(line)).usage();
        assert_eq!(usage(""), "neko-auth [options] [command]");
        assert_eq!(usage("get"), "neko-auth get [options] <account>");
        assert_eq!(usage("ls"), "neko-auth ls [options] [text]");
        assert_eq!(usage("export"), "neko-auth export [options] <command>");
        assert_eq!(
            usage("import qr"),
            "neko-auth import qr [options] [images]..."
        );
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(
            mistake("gett").unwrap(),
            "there is no `gett` command\ndid you mean `get`?"
        );
        assert_eq!(mistake("get").unwrap(), "still missing: <account>");
        assert_eq!(mistake("ls a b").unwrap(), "`b` does not belong here");
        assert_eq!(
            mistake("get x --cop").unwrap(),
            "`--cop` does not belong here\ndid you mean `--copy`?"
        );
        assert_eq!(mistake("ls --lang").unwrap(), "`--lang` needs a value");
        assert_eq!(
            mistake("get x -c -c").unwrap(),
            "`--copy` can only be given once"
        );
    }
}
