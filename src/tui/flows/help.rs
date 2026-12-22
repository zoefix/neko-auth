//! What everything does.

use anyhow::Result;

use super::Panel;
use crate::i18n;
use crate::tui::form::{Form, Tone};
use crate::tui::stage::ask;

impl Panel {
    pub fn help(&mut self) -> Result<()> {
        let keys = [
            (i18n::key_click(), i18n::help_click()),
            ("Enter".to_string(), i18n::help_enter()),
            (i18n::key_typing(), i18n::help_typing()),
            ("↑ ↓ ← →".to_string(), i18n::help_arrows()),
            ("Tab".to_string(), i18n::help_tab()),
            ("/".to_string(), i18n::help_slash()),
            (i18n::key_dropping(), i18n::help_dropping()),
            ("Esc".to_string(), i18n::help_escape()),
        ];
        let selecting = selection_key().map(|key| (key.to_string(), i18n::help_selecting()));
        let mut form = Form::new(i18n::help_title());
        for (key, does) in keys.into_iter().chain(selecting) {
            form = form.fact(key, does, Tone::Plain);
        }
        let mut form = form
            .note(
                Tone::Quiet,
                format!(
                    "neko-auth {} · {}",
                    env!("CARGO_PKG_VERSION"),
                    i18n::help_offline()
                ),
            )
            .cancel(i18n::button_close());
        ask(self, &mut form, |_, _| Ok(())).map(drop)
    }
}

/// What to hold down for the terminal to do its own selecting, now that the
/// mouse belongs to the panel. `None` where there is no such key.
fn selection_key() -> Option<&'static str> {
    let program = std::env::var("TERM_PROGRAM").unwrap_or_default();
    match program.as_str() {
        "Apple_Terminal" => Some("fn"),
        "iTerm.app" => Some("Option"),
        // It has one, but only once a setting is changed.
        "vscode" if cfg!(target_os = "macos") => None,
        _ => Some("Shift"),
    }
}
