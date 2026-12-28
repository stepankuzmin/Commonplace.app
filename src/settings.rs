//! What the user chose, kept in a JSON file of this app.

use crate::{document::write_atomically, theme::Theme};
use anyhow::Result;
use gpui::{App, Global, WindowAppearance};
use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub const PROVIDERS: [&str; 3] = ["OpenRouter", "Claude Code", "Codex"];
pub const PROMPTS: [&str; 3] = ["Explain", "ELI5", "Go deeper"];
const KEY_SERVICE: &str = "com.github.stepankuzmin.MindMapGPUI.OpenRouter";
const KEY_ACCOUNT: &str = "OpenRouter";
const NOT_FOUND: i32 = -25300;

pub struct Settings {
    values: Map<String, Value>,
    file: PathBuf,
    /// A key that the user did not want to keep in the Keychain.
    pub session_key: Option<String>,
}

impl Global for Settings {}

/// The colors on screen, which follow the theme setting and the system.
pub struct Look {
    pub theme: Theme,
}
impl Global for Look {}

/// Where this app keeps its files. The Swift app uses another folder.
pub fn folder() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/MindMap GPUI")
}

fn defaults(key: &str) -> Value {
    match key {
        "theme" => json!("System"),
        "readingSize" | "trackpadPanSpeed" => json!(100),
        "autoTidy" => json!(false),
        "foldMinutes" => json!(2),
        "provider" => json!("OpenRouter"),
        "model" => json!("deepseek/deepseek-v4-flash"),
        "sameQuestions" => json!(true),
        "questions" | "followQuestions" => json!(PROMPTS),
        _ => Value::Null,
    }
}

impl Settings {
    pub fn load(folder: &Path) -> Self {
        let file = folder.join("settings.json");
        let values = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { values, file, session_key: None }
    }

    /// Where the canvases without a file of their own and the undo history are.
    pub fn folder(&self) -> PathBuf {
        self.file.parent().unwrap_or(Path::new("/")).into()
    }

    fn get(&self, key: &str) -> Value {
        self.values.get(key).cloned().unwrap_or_else(|| defaults(key))
    }
    pub fn text(&self, key: &str) -> String {
        self.get(key).as_str().unwrap_or_default().into()
    }
    pub fn number(&self, key: &str) -> i64 {
        self.get(key).as_i64().unwrap_or_default()
    }
    pub fn is_on(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or_default()
    }
    pub fn set(&mut self, key: &str, value: impl Into<Value>) -> Result<()> {
        self.values.insert(key.into(), value.into());
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        write_atomically(&self.file, &serde_json::to_vec_pretty(&self.values)?)
    }

    /// The names or texts of the three quick questions. `key` is `questions` or `followQuestions`.
    pub fn questions(&self, key: &str) -> [String; 3] {
        let saved = self.get(key);
        std::array::from_fn(|i| saved.get(i).and_then(Value::as_str).unwrap_or(PROMPTS[i]).into())
    }

    /// What the quick question sends. `follows_up` means that no passage is selected.
    pub fn question(&self, index: usize, follows_up: bool) -> String {
        let key = if follows_up && !self.is_on("sameQuestions") { "followQuestions" } else { "questions" };
        let own = self.questions(key)[index].clone();
        if !own.is_empty() && !PROMPTS.contains(&own.as_str()) {
            return own;
        }
        ["Explain this passage", "Explain this in simple words for a five-year-old", "Go deeper and give a concrete example"][index].into()
    }

    pub fn key(&self) -> Option<String> {
        let stored = || get_generic_password(KEY_SERVICE, KEY_ACCOUNT).ok().and_then(|key| String::from_utf8(key).ok());
        self.session_key.clone().or_else(stored)
    }

    pub fn save_key(&mut self, key: &str, remember: bool) -> Result<()> {
        if remember {
            set_generic_password(KEY_SERVICE, KEY_ACCOUNT, key.as_bytes())?;
            self.session_key = None;
        } else {
            self.remove_key()?;
            self.session_key = Some(key.into());
        }
        Ok(())
    }

    pub fn remove_key(&mut self) -> Result<()> {
        self.session_key = None;
        match delete_generic_password(KEY_SERVICE, KEY_ACCOUNT) {
            Err(error) if error.code() != NOT_FOUND => Err(error.into()),
            _ => Ok(()),
        }
    }
}

/// Picks the colors for the theme setting. Returns whether they changed.
pub fn apply_theme(system: WindowAppearance, cx: &mut App) -> bool {
    let theme = cx.global::<Settings>().text("theme");
    cx.set_window_appearance(match theme.as_str() {
        "Light" => Some(WindowAppearance::Light),
        "Dark" => Some(WindowAppearance::Dark),
        _ => None,
    });
    let dark = match theme.as_str() {
        "Light" => false,
        "Dark" => true,
        _ => matches!(system, WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    let changed = cx.try_global::<Look>().is_none_or(|look| look.theme.dark != dark);
    if changed {
        cx.set_global(Look { theme: Theme::new(dark) });
        cx.refresh_windows();
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_have_defaults_and_survive_a_restart() {
        let folder = std::env::temp_dir().join(crate::document::new_id());
        let mut settings = Settings::load(&folder);
        assert_eq!(settings.text("model"), "deepseek/deepseek-v4-flash");
        assert_eq!(settings.question(0, true), "Explain this passage");
        settings.set("trackpadPanSpeed", 250).unwrap();
        settings.set("sameQuestions", false).unwrap();
        settings.set("followQuestions", json!(["Why?", "ELI5", ""])).unwrap();
        let again = Settings::load(&folder);
        assert_eq!(again.number("trackpadPanSpeed"), 250);
        assert_eq!(again.question(0, true), "Why?");
        assert_eq!(again.question(0, false), "Explain this passage");
        assert_eq!(again.question(2, true), "Go deeper and give a concrete example");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
