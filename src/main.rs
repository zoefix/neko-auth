//! neko-auth — a fully offline TOTP authenticator.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;

use neko_auth::app::{self, App, Explained};
use neko_auth::cli::{self, Command, ExportTarget, ImportSource};
use neko_auth::config::{self, Config};
use neko_auth::crypto::KdfParams;
use neko_auth::i18n::{self, Language};
use neko_auth::secrets::{self, Cancelled};
use neko_auth::vault::Vault;
use neko_auth::{paths, tui, ui};

fn main() -> ExitCode {
    // Before anything sensitive can reach memory: no core dumps, a private
    // umask for the files SQLite will create, and a panic hook that does not
    // print the payload.
    secrets::harden_process();
    secrets::install_panic_hook();

    #[cfg(feature = "clipboard")]
    if let Some(outcome) = hold_clipboard() {
        return outcome;
    }

    // Held for the whole run: the Windows console decodes output with its own
    // code page, and on a Chinese or Japanese system that is not UTF-8, so the
    // translated interface would arrive as mojibake. Restored on the way out.
    let _console = ui::use_utf8_console();

    match run() {
        Ok(code) => code,
        Err(e) if e.is::<Cancelled>() => {
            ui::gap();
            ExitCode::from(130) // the conventional code for an interrupted command
        }
        Err(e) => {
            if !e.is::<Explained>() {
                ui::error(&format!("{e:#}"));
            }
            ui::gap();
            ExitCode::FAILURE
        }
    }
}

/// The other half of `clipboard::hand_over` and `Held::guard`, which start this
/// program again with nothing to do but this.
///
/// Looked for here rather than by clap: it is not a command anyone should be
/// told about, and it needs neither a vault nor a config file.
#[cfg(feature = "clipboard")]
fn hold_clipboard() -> Option<ExitCode> {
    use neko_auth::clipboard;
    use std::time::Duration;

    let mut args = cli::arguments().skip(1);
    if args.next().as_deref() != Some(clipboard::HOLD) {
        return None;
    }
    let mut number = || args.next().and_then(|number| number.parse::<u64>().ok());
    let (seconds, change) = (number(), number());
    let done = match (seconds.map(Duration::from_secs), change) {
        (Some(timeout), Some(change)) => clipboard::stand_guard(change, timeout).is_ok(),
        (Some(timeout), None) => {
            clipboard::hold(Some(timeout).filter(|timeout| !timeout.is_zero())).is_ok()
        }
        (None, _) => false,
    };
    Some(if done {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn run() -> Result<ExitCode> {
    let config_path = paths::config_path()?;

    // Settle the language before clap can print help or an error, and before
    // any message is produced. The locale environment is the starting point so
    // that even a broken config file reports its own failure in the right
    // language.
    i18n::set_current(Language::from_environment().unwrap_or_default());
    let config = Config::load(&config_path);
    if let Ok(config) = &config {
        i18n::set_current(config.language());
        ui::dress(config.appearance(), config.animations);
    }
    let flag = cli::language_override(cli::arguments());
    if let Some(Ok(code)) = flag.as_deref().map(config::language_code) {
        i18n::set_current(i18n::resolve(code));
    }

    // Whatever is wrong with the settings can wait until it is known that they
    // matter: nobody should have to mend a file to be shown the help.
    let cli = match cli::parse_localized() {
        Ok(cli) => cli,
        Err(code) => return Ok(code),
    };
    let language = cli.lang.as_deref().map(config::language_code);
    let (language, config) = match (language.transpose(), config) {
        (Ok(language), Ok(config)) => (language, config),
        (Err(error), _) | (_, Err(error)) => {
            ui::gap();
            return Err(error);
        }
    };
    let started = Started {
        vault: cli.vault,
        config,
        config_path,
        language,
    };
    match cli.command {
        None if tui::is_possible() => started.open_panel(String::new())?,
        Some(Command::Watch { pattern }) if tui::is_possible() => {
            started.open_panel(pattern.unwrap_or_default())?;
        }
        command => {
            ui::gap();
            started.run_once(command)?;
            ui::gap();
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// What is known before anything has been asked or opened.
struct Started {
    vault: Option<PathBuf>,
    config: Config,
    config_path: PathBuf,
    /// The one asked for on the command line, by its proper name.
    language: Option<&'static str>,
}

impl Started {
    /// The panel takes care of everything itself, down to making the vault.
    fn open_panel(self, search: String) -> Result<()> {
        let vault_path = paths::vault_path(self.vault.as_deref())?;
        let mut config = self.config;
        if let Some(code) = self.language.filter(|_| !Vault::exists(&vault_path)) {
            config.language = code.to_string();
        }
        tui::run(tui::Start {
            vault_path: vault_path.clone(),
            config,
            config_path: self.config_path,
            search,
        })?;
        if Vault::exists(&vault_path) {
            ui::farewell(&i18n::locked_goodbye());
        }
        Ok(())
    }

    fn run_once(self, command: Option<Command>) -> Result<()> {
        match &command {
            // Answered before the vault is even located: someone who has just
            // installed and typed the command they remember has no vault yet,
            // and making them supply an email and password to be told the
            // command is gone would be the opposite of helpful.
            Some(Command::Update) => {
                ui::tell(&i18n::update_removed());
                return Ok(());
            }
            Some(Command::Config { key, value }) => {
                let (key, value) = (key.as_deref(), value.as_deref());
                return app::configure(&self.config, &self.config_path, key, value);
            }
            _ => {}
        }

        let vault_path = paths::vault_path(self.vault.as_deref())?;

        // `init` is the one command that runs without an existing vault.
        if let Some(Command::Init { kdf_profile }) = &command {
            return self.create_vault(&vault_path, kdf_profile.as_deref());
        }

        if !Vault::exists(&vault_path) {
            anyhow::bail!("{}", i18n::no_vault_here(&ui::path(&vault_path)));
        }
        let command = match command {
            None | Some(Command::Watch { .. }) => {
                anyhow::bail!("{}", i18n::panel_needs_terminal())
            }
            Some(command) => command,
        };

        let mut vault = Vault::open(&vault_path, self.config.idle_timeout())?;
        // `doctor` is about to say most of this itself, and more.
        let is_checkup = matches!(command, Command::Doctor);
        let mut warnings: Vec<String> = paths::close_to_others(&vault_path).into_iter().collect();
        if !is_checkup {
            warnings.extend(paths::permission_warning(&vault_path));
            warnings.extend((!vault.wal_active).then(i18n::wal_warning_startup));
        }
        warnings.iter().for_each(|warning| ui::warn(warning));
        if !warnings.is_empty() {
            ui::gap();
        }

        let suspicion = App::unlock_interactively(&mut vault, self.config.hide_email)?;
        ui::gap();
        if let Some(warning) = suspicion.filter(|_| !is_checkup) {
            ui::warn(&warning.to_string());
            ui::gap();
        }

        let mut app = App {
            vault,
            config: self.config,
            config_path: self.config_path,
        };
        let result = dispatch(&mut app, command);
        app.vault.close();
        result
    }

    fn create_vault(self, path: &Path, kdf_profile: Option<&str>) -> Result<()> {
        let kdf = match kdf_profile {
            Some(name) => KdfParams::by_name(name)
                .ok_or_else(|| anyhow::anyhow!("{}", i18n::unknown_kdf_profile(name)))?,
            None => self.config.kdf()?,
        };
        let mut config = self.config;
        if let Some(name) = kdf_profile {
            config.kdf_profile = name.to_string();
        }
        if let Some(code) = self.language {
            config.language = code.to_string();
        }
        App::init(path, config, kdf)?.close();
        Ok(())
    }
}

fn dispatch(app: &mut App, command: Command) -> Result<()> {
    match command {
        // Handled before the vault is opened.
        Command::Init { .. } | Command::Update | Command::Watch { .. } | Command::Config { .. } => {
            unreachable!()
        }

        Command::Ls { pattern } => app.list(pattern.as_deref()),
        Command::Get { name, copy } => app.get(&name, copy),
        Command::Add => app.add(),
        Command::Import { source } => match source {
            ImportSource::Uri { uri } => app.import_uri(uri.as_deref()),
            ImportSource::Qr { paths } => app.import_qr(&paths),
            ImportSource::File { path } => app.import_file(&path),
        },
        Command::Rm { name } => app.remove(&name),
        Command::Rename { name } => app.rename(&name),
        Command::Show { name } => app.show(&name),
        Command::Reveal { name } => app.reveal(&name),
        Command::Export { target } => match target {
            ExportTarget::Encrypted {
                path,
                same_password,
            } => app.export_encrypted(&path, same_password),
            ExportTarget::Plain { path } => app.export_plain(&path),
        },
        Command::Restore { path } => app.restore(&path),
        Command::ChangePassword => app.change_password(),
        Command::Doctor => app.doctor(),
    }
}
