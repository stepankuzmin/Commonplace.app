//! Who answers, as the person has chosen it. Keys are only in the Keychain.

use crate::{
    ai::{Provider, agents::Agent, openai::Server},
    store::Store,
};
use security_framework::passwords;

/// The providers by the names they have in the preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    OpenRouter,
    Claude,
    Codex,
    Ollama,
    Custom,
}

pub const CHOICES: [Choice; 5] = [Choice::OpenRouter, Choice::Claude, Choice::Codex, Choice::Ollama, Choice::Custom];

impl Choice {
    pub fn key(self) -> &'static str {
        match self {
            Choice::OpenRouter => "openrouter",
            Choice::Claude => "claude",
            Choice::Codex => "codex",
            Choice::Ollama => "ollama",
            Choice::Custom => "custom",
        }
    }

    fn defaults(self) -> (&'static str, &'static str) {
        match self {
            Choice::OpenRouter => ("https://openrouter.ai/api/v1", "anthropic/claude-sonnet-5"),
            Choice::Ollama => ("http://localhost:11434/v1", "llama3.2"),
            _ => ("", ""),
        }
    }
}

/// Reads one setting of a provider, or what it is without a choice.
fn setting(store: &Store, choice: Choice, name: &str) -> String {
    let saved = store.preferences().get(&format!("{}-{name}", choice.key())).and_then(|value| value.as_str()).map(str::to_string);
    saved.unwrap_or_else(|| {
        let (address, model) = choice.defaults();
        match name {
            "address" => address.to_string(),
            "model" => model.to_string(),
            _ => String::new(),
        }
    })
}

pub fn chosen(store: &Store) -> Option<Choice> {
    let name = store.preferences().get("provider")?.as_str()?.to_string();
    CHOICES.into_iter().find(|choice| choice.key() == name)
}

/// The provider for the next question.
pub fn provider(store: &Store) -> Option<Provider> {
    let choice = chosen(store)?;
    let text = |name: &str| setting(store, choice, name);
    let agent = |agent: Agent| Provider::Agent { agent, model: text("model"), reasoning: text("reasoning"), home: store.folder().join("codex") };
    Some(match choice {
        Choice::Claude => agent(Agent::Claude),
        Choice::Codex => agent(Agent::Codex),
        Choice::OpenRouter | Choice::Ollama | Choice::Custom => {
            Provider::Server(Server { address: text("address"), key: key(store, choice), model: text("model"), reasoning: text("reasoning") })
        }
    })
}

/// The app's own entries in the Keychain. A copy with another data folder has entries of its own.
fn service(store: &Store) -> String {
    if std::env::var_os("RABBITHOLE_APP_DIR").is_none() { "Rabbithole".to_string() } else { format!("Rabbithole {}", store.folder().display()) }
}

pub fn key(store: &Store, choice: Choice) -> Option<String> {
    let bytes = passwords::get_generic_password(&service(store), choice.key()).ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn reading_scale(store: &Store) -> f32 {
    let value = store.preferences().get("rh-reading-scale").and_then(|v| v.as_str()?.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(1.);
    (value.clamp(0.8, 1.4) * 100.).round() / 100.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_scale_is_local_and_clamped() {
        let store = Store::at(std::env::temp_dir().join(crate::hole::ids::uuid()));
        assert_eq!(reading_scale(&store), 1.);
        for (value, expected) in [("0.5", 0.8), ("1.21", 1.21), ("2", 1.4), ("NaN", 1.)] {
            store.set_preference("rh-reading-scale", Some(value)).unwrap();
            assert_eq!(reading_scale(&store), expected);
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
