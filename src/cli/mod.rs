//! Command-line parsing for one-shot invocations.
//!
//! Running `neko-auth` with no subcommand opens the full-screen panel instead.
//! Every one-shot form that opens the vault asks for the master password.

mod help;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

use crate::i18n;

#[derive(Parser, Debug)]
#[command(name = "neko-auth", version)]
pub struct Cli {
    /// Vault file to use (default: the per-user data directory).
    #[arg(long, global = true, value_name = "PATH")]
    pub vault: Option<PathBuf>,

    /// Interface language: auto, en, zh-Hans, zh-Hant, ja.
    #[arg(long, global = true, value_name = "LANG")]
    pub lang: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create a new vault.
    Init {
        /// Key-derivation cost: interactive, moderate, or paranoid.
        #[arg(long, value_name = "PROFILE")]
        kdf_profile: Option<String>,
    },
    /// List accounts with their current codes.
    #[command(alias = "list")]
    Ls {
        /// Only show accounts matching this text.
        pattern: Option<String>,
    },
    /// Print the current code for one account.
    Get {
        /// Any part of the issuer or account name.
        name: String,
        /// Also copy the code to the clipboard.
        #[arg(short, long)]
        copy: bool,
    },
    /// Open the panel, already searching for something.
    Watch {
        /// Only show accounts matching this text.
        pattern: Option<String>,
    },
    /// Add one account, entering the secret at a hidden prompt.
    Add,
    /// Import accounts from a URI, a QR image, or a file.
    Import {
        #[command(subcommand)]
        source: ImportSource,
    },
    /// Show one account's settings, without its secret.
    Show { name: String },
    /// Change an account's issuer or label.
    Rename { name: String },
    /// Delete an account.
    #[command(alias = "remove")]
    Rm { name: String },
    /// Print an account's shared secret. Asks for confirmation.
    Reveal { name: String },
    /// Write a backup or an export.
    Export {
        #[command(subcommand)]
        target: ExportTarget,
    },
    /// Import accounts from an encrypted backup.
    Restore { path: PathBuf },
    /// Change the email and master password.
    #[command(alias = "passwd")]
    ChangePassword,
    /// Check the vault for damage.
    Doctor,
    /// Retired in 0.1.3; kept only to explain itself.
    ///
    /// Hidden, so it is absent from help and from completion, but still
    /// recognised: `neko-auth update` was the documented way to upgrade up to
    /// 0.1.2, and answering it with "unrecognized subcommand" would look like
    /// a broken install rather than a deliberate removal.
    #[command(hide = true, alias = "upgrade")]
    Update,
    /// Show or change settings.
    Config {
        /// Setting to change. Omit to list everything.
        key: Option<String>,
        /// New value. Omit to show just this setting.
        value: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ImportSource {
    /// A single otpauth:// URI. Omit it to be prompted with the echo off.
    Uri { uri: Option<String> },
    /// One or more images containing QR codes.
    ///
    /// A Google Authenticator export split across several codes must be given
    /// all at once, or as repeated imports before anything is stored.
    Qr { paths: Vec<PathBuf> },
    /// A text file of otpauth:// or otpauth-migration:// URIs, one per line.
    File { path: PathBuf },
}

#[derive(Subcommand, Debug)]
pub enum ExportTarget {
    /// An encrypted .nekobak archive.
    Encrypted {
        path: PathBuf,
        /// Protect the backup with the current master password instead of a
        /// new one.
        #[arg(long)]
        same_password: bool,
    },
    /// Unencrypted otpauth:// URIs. Requires a typed confirmation.
    Plain { path: PathBuf },
}

/// Builds the command with every description replaced by its translation.
///
/// clap's derive attributes only accept literals, so the English text in this
/// file is the source of truth and the active language is applied here, once,
/// before anything is rendered.
///
/// Whatever is changed moves to the end of the list, so the order of the
/// commands in here is the order they are listed in.
pub fn localized_command() -> clap::Command {
    Cli::command()
        .mut_arg("vault", |arg| arg.help(i18n::arg_vault()))
        .mut_arg("lang", |arg| arg.help(i18n::arg_lang()))
        .mut_subcommand("init", |sub| {
            sub.about(i18n::cmd_init())
                .mut_arg("kdf_profile", |arg| arg.help(i18n::arg_kdf_profile()))
        })
        .mut_subcommand("ls", |sub| {
            sub.about(i18n::cmd_ls())
                .mut_arg("pattern", |arg| arg.help(i18n::arg_pattern()))
        })
        .mut_subcommand("get", |sub| {
            sub.about(i18n::cmd_get())
                .mut_arg("name", |arg| arg.help(i18n::arg_name()))
                .mut_arg("copy", |arg| arg.help(i18n::arg_copy()))
        })
        .mut_subcommand("watch", |sub| {
            sub.about(i18n::cmd_watch())
                .mut_arg("pattern", |arg| arg.help(i18n::arg_pattern()))
        })
        .mut_subcommand("add", |sub| sub.about(i18n::cmd_add()))
        .mut_subcommand("import", |sub| {
            sub.about(i18n::cmd_import())
                .mut_subcommand("uri", |sub| {
                    sub.about(i18n::sub_import_uri())
                        .mut_arg("uri", |arg| arg.help(i18n::arg_uri()))
                })
                .mut_subcommand("qr", |sub| {
                    sub.about(i18n::sub_import_qr())
                        .mut_arg("paths", |arg| arg.help(i18n::arg_qr_paths()))
                })
                .mut_subcommand("file", |sub| {
                    sub.about(i18n::sub_import_file())
                        .mut_arg("path", |arg| arg.help(i18n::arg_import_file()))
                })
        })
        .mut_subcommand("show", |sub| about_one(sub, i18n::cmd_show()))
        .mut_subcommand("rename", |sub| about_one(sub, i18n::cmd_rename()))
        .mut_subcommand("rm", |sub| about_one(sub, i18n::cmd_rm()))
        .mut_subcommand("reveal", |sub| about_one(sub, i18n::cmd_reveal()))
        .mut_subcommand("export", |sub| {
            sub.about(i18n::cmd_export())
                .mut_subcommand("encrypted", |sub| {
                    sub.about(i18n::sub_export_encrypted())
                        .mut_arg("path", |arg| arg.help(i18n::arg_export_path()))
                        .mut_arg("same_password", |arg| arg.help(i18n::arg_same_password()))
                })
                .mut_subcommand("plain", |sub| {
                    sub.about(i18n::sub_export_plain())
                        .mut_arg("path", |arg| arg.help(i18n::arg_export_path()))
                })
        })
        .mut_subcommand("restore", |sub| {
            sub.about(i18n::cmd_restore())
                .mut_arg("path", |arg| arg.help(i18n::arg_backup_file()))
        })
        .mut_subcommand("change-password", |sub| sub.about(i18n::cmd_passwd()))
        .mut_subcommand("doctor", |sub| sub.about(i18n::cmd_doctor()))
        .mut_subcommand("update", |sub| sub.about(i18n::update_removed()))
        .mut_subcommand("config", |sub| {
            sub.about(i18n::cmd_config())
                .mut_arg("key", |arg| arg.help(i18n::arg_config_key()))
                .mut_arg("value", |arg| arg.help(i18n::arg_config_value()))
        })
}

/// For the commands that are given an account and nothing else.
fn about_one(command: clap::Command, about: String) -> clap::Command {
    command
        .about(about)
        .mut_arg("name", |arg| arg.help(i18n::arg_name()))
}

/// Parses the command line. If it asks for help, or makes no sense, that is
/// answered right away, and what comes back is what to exit with.
pub fn parse_localized() -> Result<Cli, ExitCode> {
    let command = localized_command();
    command
        .clone()
        .try_get_matches()
        .and_then(|matches| Cli::from_arg_matches(&matches))
        .map_err(|error| {
            let typed: Vec<String> = arguments().skip(1).collect();
            help::answer(&command, &typed, &error)
        })
}

/// The command line as text. What is not valid UTF-8 cannot be a command or
/// an option, and is left to clap to pass on or complain about.
pub fn arguments() -> impl Iterator<Item = String> {
    std::env::args_os().map(|arg| arg.to_string_lossy().into_owned())
}

/// Finds `--lang` before clap runs.
///
/// The language has to be settled before clap can render `--help` or an
/// argument error, and clap cannot tell us the value until after it has had a
/// chance to do both.
pub fn language_override<I, S>(args: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        if let Some(value) = arg.strip_prefix("--lang=") {
            return Some(value.to_string());
        }
        if arg == "--lang" {
            return args.next().map(|next| next.as_ref().to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_flag_is_found_in_either_form() {
        assert_eq!(
            language_override(["neko-auth", "--lang", "ja", "ls"]),
            Some("ja".to_string())
        );
        assert_eq!(
            language_override(["neko-auth", "--lang=zh-Hant"]),
            Some("zh-Hant".to_string())
        );
        assert_eq!(language_override(["neko-auth", "ls"]), None);
        // A trailing --lang with no value is left for clap to complain about.
        assert_eq!(language_override(["neko-auth", "--lang"]), None);
    }

    #[test]
    fn the_command_tree_is_valid_after_translation() {
        // mut_subcommand and mut_arg silently do nothing when a name is wrong,
        // so this asserts the structure clap actually built.
        localized_command().debug_assert();
    }

    #[test]
    fn translating_the_commands_leaves_them_in_order() {
        let names = |command: clap::Command| -> Vec<String> {
            let commands = command.get_subcommands();
            let shown = commands.filter(|command| !command.is_hide_set());
            shown.map(|command| command.get_name().into()).collect()
        };
        assert_eq!(names(localized_command()), names(Cli::command()));
    }
}
