//! Settings. Each takes effect, and is saved, the moment it is changed.

use anyhow::Result;

use super::Panel;
use crate::config::{self, Config};
use crate::i18n::{self, Language};
use crate::tui::form::{Field, Form, Tone};
use crate::tui::stage::ask_live;
use crate::tui::Appearance;
use crate::{ops, text};

/// Seconds. Zero means never.
const LOCK_AFTER: [u64; 7] = [60, 120, 300, 600, 1800, 3600, 0];
const CLEAR_AFTER: [u64; 6] = [10, 15, 30, 60, 120, 0];
const PROFILES: [&str; 3] = ["interactive", "moderate", "paranoid"];

impl Panel {
    pub fn settings(&mut self, focus: &'static str) -> Result<()> {
        let mut form = self.settings_form();
        form.focus_on(focus);
        ask_live(
            self,
            &mut form,
            |panel, form, edited| match edited {
                Some(key) => {
                    let value = panel.setting_chosen(form, key);
                    let changed = panel.change_setting(key, &value);
                    // Everything on the dialog may now read differently, or
                    // if it could not be saved, has to read as before.
                    let mut again = panel.settings_form().already_open();
                    again.focus_on(key);
                    *form = again;
                    changed
                }
                None => Ok(()),
            },
            |_, _| Ok(()),
        )
        .map(drop)
    }

    fn settings_form(&self) -> Form {
        let config = &self.app.config;
        let at = |options: &[&str], value: &str| {
            let found = options.iter().position(|o| o.eq_ignore_ascii_case(value));
            found.unwrap_or(0)
        };
        let durations = |standard: &[u64], current: u64| {
            let steps = with_current(standard, current);
            let names = steps.iter().map(|seconds| duration(*seconds)).collect();
            let at = steps.iter().position(|s| *s == current).unwrap_or(0);
            (names, at)
        };
        let on_off = vec![i18n::switched_off(), i18n::switched_on()];

        let themes = vec![i18n::theme_auto(), i18n::theme_dark(), i18n::theme_light()];
        let mut languages = vec![i18n::language_auto()];
        languages.extend(Language::ALL.iter().map(|l| l.endonym().to_string()));
        let (locks, lock) = durations(&LOCK_AFTER, config.idle_lock_seconds);
        let (clears, clear) = durations(&CLEAR_AFTER, config.clipboard_clear_seconds);
        let strengths = vec![
            i18n::strength_interactive(),
            i18n::strength_moderate(),
            i18n::strength_paranoid(),
        ];

        Form::new(i18n::settings_title())
            .field(
                Field::dial(
                    "theme",
                    i18n::setting_theme(),
                    themes,
                    at(&Appearance::ALL.map(Appearance::code), &config.theme),
                )
                .about(i18n::about_theme()),
            )
            .field(
                Field::dial(
                    "language",
                    i18n::setting_language(),
                    languages,
                    // By whatever name someone has written it in the file.
                    at(
                        &language_codes(),
                        config::language_code(&config.language).unwrap_or_default(),
                    ),
                )
                .about(i18n::about_language()),
            )
            .field(
                Field::dial(
                    "animations",
                    i18n::setting_animations(),
                    on_off.clone(),
                    usize::from(config.animations),
                )
                .about(i18n::about_animations()),
            )
            .field(
                Field::dial("idle_lock_seconds", i18n::setting_lock(), locks, lock)
                    .about(i18n::about_lock()),
            )
            .field(
                Field::dial(
                    "clipboard_clear_seconds",
                    i18n::setting_clear(),
                    clears,
                    clear,
                )
                .about(i18n::about_clear()),
            )
            .field(
                Field::dial(
                    "hide_email",
                    i18n::setting_hide_email(),
                    on_off,
                    usize::from(config.hide_email),
                )
                .about(i18n::about_hide_email()),
            )
            .field(
                Field::dial(
                    "kdf_profile",
                    i18n::setting_strength(),
                    strengths,
                    at(&PROFILES, &config.kdf_profile),
                )
                .about(i18n::about_strength()),
            )
            .note(
                Tone::Quiet,
                i18n::settings_saved_to(&ops::tidy_path(&self.app.config_path)),
            )
            .cancel(i18n::button_close())
    }

    /// The dialog's choice, as it is written in the config file.
    fn setting_chosen(&self, form: &Form, key: &str) -> String {
        let config = &self.app.config;
        let at = form.chosen(key);
        match key {
            "theme" => Appearance::ALL[at].code().to_string(),
            "language" => language_codes()[at].to_string(),
            "idle_lock_seconds" => {
                with_current(&LOCK_AFTER, config.idle_lock_seconds)[at].to_string()
            }
            "clipboard_clear_seconds" => {
                with_current(&CLEAR_AFTER, config.clipboard_clear_seconds)[at].to_string()
            }
            "kdf_profile" => PROFILES[at].to_string(),
            _ => (at == 1).to_string(),
        }
    }

    /// Changes a setting, saves it, and makes it so.
    pub fn change_setting(&mut self, key: &str, value: &str) -> Result<()> {
        // Saved before it is applied: a setting that seemed to change and
        // quietly did not survive would be worse than an error.
        self.app.config = Config::change(&self.app.config_path, key, value)?;
        if key == "language" {
            i18n::set_current(self.app.config.language());
        }
        self.apply_config();
        Ok(())
    }

    pub fn apply_config(&mut self) {
        let config = &self.app.config;
        self.screen.motion = config.animations;
        self.screen.set_appearance(config.appearance());
        self.clip.set_timeout(config.clipboard_timeout());
        self.app.vault.set_idle_timeout(config.idle_timeout());
    }
}

fn language_codes() -> [&'static str; 5] {
    let [a, b, c, d] = Language::ALL.map(Language::code);
    ["auto", a, b, c, d]
}

/// The usual steps, plus whatever someone has written in the file themselves.
fn with_current(standard: &[u64], current: u64) -> Vec<u64> {
    let mut steps = standard.to_vec();
    if !steps.contains(&current) {
        let place = steps
            .iter()
            .position(|step| *step == 0 || *step > current)
            .unwrap_or(steps.len());
        steps.insert(place, current);
    }
    steps
}

fn duration(seconds: u64) -> String {
    match seconds {
        0 => i18n::never(),
        s if s % 3600 == 0 => i18n::hours(s / 3600),
        s if s % 60 == 0 => i18n::minutes(s / 60),
        s => i18n::seconds_left(u32::try_from(s).unwrap_or(u32::MAX)),
    }
}

/// How long the vault has been left alone for, in words.
pub fn idle_reason(seconds: u64) -> String {
    text::clean(&i18n::locked_after(&duration(seconds))).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_written_value_takes_its_place_among_the_usual_ones() {
        assert_eq!(with_current(&CLEAR_AFTER, 15), CLEAR_AFTER);
        assert_eq!(with_current(&CLEAR_AFTER, 45), [10, 15, 30, 45, 60, 120, 0]);
        assert_eq!(with_current(&CLEAR_AFTER, 3), [3, 10, 15, 30, 60, 120, 0]);
        // `never` stays at the far end.
        assert_eq!(
            with_current(&CLEAR_AFTER, 900),
            [10, 15, 30, 60, 120, 900, 0]
        );
    }

    #[test]
    fn durations_are_given_in_the_largest_whole_unit() {
        assert_eq!(duration(0), i18n::never());
        assert_eq!(duration(90), i18n::seconds_left(90));
        assert_eq!(duration(300), i18n::minutes(5));
        assert_eq!(duration(3600), i18n::hours(1));
    }
}
