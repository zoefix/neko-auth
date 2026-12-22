//! User settings, read from `config.toml`.

use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::i18n::{self, Language};
use crate::tui::Appearance;
use crate::{files, paths};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Seconds of inactivity before the keys are erased from memory. 0 disables.
    pub idle_lock_seconds: u64,
    /// Seconds before a copied code is wiped from the clipboard. 0 disables.
    pub clipboard_clear_seconds: u64,
    /// `interactive`, `moderate`, or `paranoid`.
    pub kdf_profile: String,
    // Settings that older versions wrote and this one no longer has. They are
    // still parsed, because `deny_unknown_fields` would otherwise refuse the
    // whole file — locking someone out of their own vault over a setting that
    // does not exist any more. None of them is written back out.
    //
    // `group_digits`: codes were once printed as `123 456`. Selecting one with
    // the mouse copied the space too, which had to be stripped by hand before
    // it could be pasted anywhere, so codes are now plain digits.
    //
    // `update_repo`: pointed `update` at a GitHub repository. The program no
    // longer updates itself and no longer opens a socket at all; upgrading is
    // the install script's job.
    //
    // `keep_scrollback`: ran the session on the ordinary screen, so that its
    // output stayed in the scrollback. There is no such output any more: the
    // panel draws over itself, and takes the whole screen to do it.
    #[serde(default, rename = "group_digits", skip_serializing)]
    _obsolete_group_digits: Option<bool>,
    #[serde(default, rename = "update_repo", skip_serializing)]
    _obsolete_update_repo: Option<String>,
    #[serde(default, rename = "keep_scrollback", skip_serializing)]
    _obsolete_keep_scrollback: Option<bool>,
    /// `auto`, `en`, `zh-Hans`, `zh-Hant`, or `ja`.
    pub language: String,
    /// `auto`, `dark`, or `light`. What the panel's colours are chosen for;
    /// `auto` asks the terminal.
    pub theme: String,
    /// Fades and other movement in the panel.
    pub animations: bool,

    /// Hide the email as it is typed, the way the password always is.
    ///
    /// Off by default: the address is never written to the vault either way,
    /// so hiding it guards only against someone reading your screen, and it
    /// makes a typo impossible to notice.
    pub hide_email: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            idle_lock_seconds: 300,
            clipboard_clear_seconds: 15,
            kdf_profile: "moderate".to_string(),
            _obsolete_group_digits: None,
            _obsolete_update_repo: None,
            _obsolete_keep_scrollback: None,
            // Follows the locale environment, which is what someone who never
            // opens this file will get.
            language: "auto".to_string(),
            theme: "auto".to_string(),
            animations: true,
            hide_email: false,
        }
    }
}

impl Config {
    /// Loads the config, falling back to defaults when the file is absent.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Config::default());
        }
        let shown = path.display().to_string();
        let bytes = files::read(path)?;
        let text =
            std::str::from_utf8(&bytes).map_err(|_| anyhow!("{}", i18n::err_not_text(&shown)))?;
        toml::from_str(text).with_context(|| i18n::err_config_invalid(&shown))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        paths::make_room_for(path)?;
        files::write_private(path, toml::to_string_pretty(self)?.as_bytes())
    }

    /// Changes one setting in the file. It is read again for that, so as not to
    /// undo what another window has changed since.
    pub fn change(path: &Path, key: &str, value: &str) -> Result<Self> {
        let mut config = Config::load(path)?;
        config.set(key, value)?;
        config.save(path)?;
        Ok(config)
    }

    pub fn idle_timeout(&self) -> Option<Duration> {
        (self.idle_lock_seconds > 0).then(|| Duration::from_secs(self.idle_lock_seconds))
    }

    pub fn clipboard_timeout(&self) -> Option<Duration> {
        (self.clipboard_clear_seconds > 0)
            .then(|| Duration::from_secs(self.clipboard_clear_seconds))
    }

    pub fn language(&self) -> Language {
        i18n::resolve(&self.language)
    }

    /// A theme nobody has heard of is only a matter of taste, so it is not
    /// worth refusing to start over.
    pub fn appearance(&self) -> Appearance {
        Appearance::parse(&self.theme).unwrap_or_default()
    }

    pub fn kdf(&self) -> Result<crate::crypto::KdfParams> {
        crate::crypto::KdfParams::by_name(&self.kdf_profile)
            .with_context(|| i18n::unknown_kdf_profile(&self.kdf_profile))
    }

    /// Applies a `key = value` edit.
    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        match key {
            "idle_lock_seconds" => self.idle_lock_seconds = seconds(value)?,
            "clipboard_clear_seconds" => self.clipboard_clear_seconds = seconds(value)?,
            "kdf_profile" => {
                crate::crypto::KdfParams::by_name(value)
                    .with_context(|| i18n::unknown_kdf_profile(value))?;
                self.kdf_profile = value.to_string();
            }
            "language" => self.language = language_code(value)?.to_string(),
            "hide_email" => self.hide_email = switch(value)?,
            "theme" => {
                let theme = Appearance::parse(value).with_context(|| i18n::unknown_theme(value))?;
                self.theme = theme.code().to_string();
            }
            "animations" => self.animations = switch(value)?,
            other => bail!("{}", i18n::unknown_setting(other)),
        }
        Ok(())
    }

    /// What a setting is set to, if there is one of this name.
    pub fn get(&self, key: &str) -> Option<String> {
        let mut entries = self.entries().into_iter();
        entries
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }

    pub fn entries(&self) -> Vec<(&'static str, String)> {
        vec![
            ("idle_lock_seconds", self.idle_lock_seconds.to_string()),
            (
                "clipboard_clear_seconds",
                self.clipboard_clear_seconds.to_string(),
            ),
            ("kdf_profile", self.kdf_profile.clone()),
            ("language", self.language.clone()),
            ("hide_email", self.hide_email.to_string()),
            ("theme", self.theme.clone()),
            ("animations", self.animations.to_string()),
        ]
    }
}

/// How a language is written in the config file, whatever name it goes by in
/// `value`. That may also be `auto`.
pub fn language_code(value: &str) -> Result<&'static str> {
    const AUTO: &str = "auto";
    if value.trim().eq_ignore_ascii_case(AUTO) {
        return Ok(AUTO);
    }
    let language = Language::parse(value).with_context(|| {
        let known = Language::ALL.map(Language::code);
        let known = [&[AUTO], &known[..]].concat();
        i18n::unknown_language(value, &known.join(&i18n::between_items()))
    })?;
    Ok(language.code())
}

fn seconds(value: &str) -> Result<u64> {
    let number = value.trim().parse().ok();
    number.with_context(|| i18n::not_a_number(value))
}

fn switch(value: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Ok(true),
        "false" | "off" | "no" | "0" => Ok(false),
        _ => bail!("{}", i18n::not_a_switch(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_through_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let original = Config::default();
        original.save(&path).unwrap();

        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.idle_lock_seconds, original.idle_lock_seconds);
        assert_eq!(loaded.kdf_profile, original.kdf_profile);
    }

    #[test]
    fn a_missing_file_yields_defaults() {
        let cfg = Config::load(Path::new("/nonexistent/neko/config.toml")).unwrap();
        assert_eq!(cfg.idle_lock_seconds, 300);
    }

    #[test]
    fn a_typo_in_a_setting_name_is_reported_rather_than_ignored() {
        // deny_unknown_fields: silently ignoring `idle_lock_second` would leave
        // the user believing they had changed a security setting.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "idle_lock_second = 60\n").unwrap();
        assert!(Config::load(&path).is_err());
    }

    #[test]
    fn zero_disables_the_timeouts() {
        let mut cfg = Config::default();
        cfg.set("idle_lock_seconds", "0").unwrap();
        cfg.set("clipboard_clear_seconds", "0").unwrap();
        assert!(cfg.idle_timeout().is_none());
        assert!(cfg.clipboard_timeout().is_none());
    }

    #[test]
    fn invalid_settings_are_refused() {
        let mut cfg = Config::default();
        assert!(cfg.set("kdf_profile", "ludicrous").is_err());
        assert!(cfg.set("idle_lock_seconds", "soon").is_err());
        assert!(cfg.set("nonexistent", "1").is_err());
        assert_eq!(cfg.kdf_profile, "moderate");
    }

    #[test]
    fn a_language_is_written_down_by_its_proper_name() {
        for (value, code) in [
            ("zh-Hant", "zh-Hant"),
            ("zh_TW.UTF-8", "zh-Hant"),
            (" zh-CN ", "zh-Hans"),
            ("JA", "ja"),
            ("Auto", "auto"),
        ] {
            assert_eq!(language_code(value).unwrap(), code, "{value}");
        }
        let error = language_code("klingon").unwrap_err().to_string();
        assert!(error.contains("zh-Hans"), "{error}");
        assert!(error.contains("auto"), "{error}");
    }

    #[test]
    fn a_switch_can_be_thrown_in_several_ways() {
        let mut cfg = Config::default();
        for (value, on) in [("off", false), ("Yes", true), ("0", false), ("true", true)] {
            cfg.set("animations", value).unwrap();
            assert_eq!(cfg.animations, on, "{value}");
        }
        let error = cfg.set("animations", "maybe").unwrap_err().to_string();
        assert!(error.contains("maybe"), "{error}");
    }

    #[test]
    fn a_config_written_by_an_older_version_still_loads() {
        // These settings are gone, and deny_unknown_fields would otherwise
        // refuse the file outright — locking the user out of their own vault
        // over settings that no longer exist.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "idle_lock_seconds = 300\ngroup_digits = true\n\
             update_repo = \"zoefix/neko-auth\"\nkeep_scrollback = true\n\
             language = \"ja\"\n",
        )
        .unwrap();

        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.language, "ja");
        // And none is written back out.
        cfg.save(&path).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("group_digits"));
        assert!(!written.contains("update_repo"));
        assert!(!written.contains("keep_scrollback"));
    }

    #[test]
    fn update_repo_is_neither_listed_nor_settable() {
        // The setting is accepted for compatibility only. Listing it, or
        // letting `config update_repo ...` succeed, would advertise an update
        // mechanism that no longer exists.
        let cfg = Config::default();
        assert!(!cfg.entries().iter().any(|(k, _)| *k == "update_repo"));
        assert!(cfg
            .clone()
            .set("update_repo", "someone/their-fork")
            .is_err());
    }

    #[test]
    fn a_theme_is_checked_when_set_but_never_stops_the_program() {
        let mut cfg = Config::default();
        cfg.set("theme", "Light").unwrap();
        assert_eq!(cfg.theme, "light");
        assert!(cfg.set("theme", "sepia").is_err());
        assert_eq!(cfg.appearance(), Appearance::Light);

        cfg.theme = "sepia".to_string();
        assert_eq!(cfg.appearance(), Appearance::Auto);
    }

    #[test]
    fn the_default_config_follows_the_locale() {
        assert_eq!(Config::default().language, "auto");
    }
}
