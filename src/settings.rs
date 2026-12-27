//! Who answers, as the person has chosen it. Keys are only in the Keychain.
pub mod questions;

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

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::Claude => Agent::Claude.name(),
            Self::Codex => Agent::Codex.name(),
            Self::Ollama => "Ollama",
            Self::Custom => "Custom",
        }
    }

    pub(crate) fn agent(self) -> Option<Agent> {
        match self {
            Self::Claude => Some(Agent::Claude),
            Self::Codex => Some(Agent::Codex),
            _ => None,
        }
    }

    pub(crate) fn validate(self, address: &str) -> anyhow::Result<()> {
        if self.agent().is_some() {
            return Ok(());
        }
        let url = url::Url::parse(address).map_err(|_| anyhow::anyhow!("Enter a full provider URL."))?;
        anyhow::ensure!(
            matches!(url.scheme(), "http" | "https") && url.host().is_some(),
            "Use an HTTP or HTTPS address."
        );
        anyhow::ensure!(
            url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none(),
            "Enter only the base URL. Put credentials in the API key field."
        );
        Ok(())
    }

    pub(crate) fn save(self, store: &Store, address: &str, model: &str, reasoning: &str) -> anyhow::Result<()> {
        self.validate(address)?;
        for (field, value) in [("address", address), ("model", model), ("reasoning", reasoning)] {
            if field == "address" && !matches!(self, Self::Custom | Self::Ollama) {
                continue;
            }
            store.set_preference(&format!("{}-{field}", self.key()), Some(value))?;
        }
        store.set_preference("provider", Some(self.key()))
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
pub(crate) fn setting(store: &Store, choice: Choice, name: &str) -> String {
    if choice == Choice::OpenRouter && name == "address" { return choice.defaults().0.to_string(); }
    let saved = store
        .preferences()
        .get(&format!("{}-{name}", choice.key()))
        .and_then(|value| value.as_str())
        .map(str::to_string);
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
    let agent = |agent: Agent| Provider::Agent {
        agent,
        model: text("model"),
        reasoning: text("reasoning"),
        home: store.folder().join("codex"),
    };
    Some(match choice {
        Choice::Claude => agent(Agent::Claude),
        Choice::Codex => agent(Agent::Codex),
        Choice::OpenRouter | Choice::Ollama | Choice::Custom => Provider::Server(Server {
            address: text("address"),
            key: key(store, choice),
            model: text("model"),
            reasoning: text("reasoning"),
        }),
    })
}

/// The app's own entries in the Keychain. A copy with another data folder has entries of its own.
fn service(store: &Store) -> String {
    if std::env::var_os("RABBITHOLE_APP_DIR").is_none() {
        "Rabbithole".to_string()
    } else {
        format!("Rabbithole {}", store.folder().display())
    }
}

fn account(choice: Choice, address: &str) -> String {
    if choice == Choice::Custom {
        format!("custom:{}", address.trim_end_matches('/'))
    } else {
        choice.key().to_string()
    }
}

pub(crate) fn set_key(store: &Store, choice: Choice, address: &str, key: Option<&str>) -> anyhow::Result<()> {
    choice.validate(address)?;
    let (service, account) = (service(store), account(choice, address));
    match key {
        Some(value) => passwords::set_generic_password(&service, &account, value.as_bytes())?,
        None => passwords::delete_generic_password(&service, &account)?,
    }
    Ok(())
}

pub fn key(store: &Store, choice: Choice) -> Option<String> {
    key_for(store, choice, &setting(store, choice, "address"))
}

pub(crate) fn key_for(store: &Store, choice: Choice, address: &str) -> Option<String> {
    if !matches!(choice, Choice::Custom | Choice::OpenRouter) {
        return None;
    }
    let bytes = passwords::get_generic_password(&service(store), &account(choice, address)).ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn reading_scale(store: &Store) -> f32 {
    let value = store
        .preferences()
        .get("rh-reading-scale")
        .and_then(|v| v.as_str()?.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(1.);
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

    #[test]
    fn provider_profiles_keep_their_own_models() {
        let store = Store::at(std::env::temp_dir().join(crate::hole::ids::uuid()));
        store.set_preference("openrouter-address", Some("http://localhost")).unwrap();
        assert_eq!(setting(&store, Choice::OpenRouter, "address"), "https://openrouter.ai/api/v1");
        assert_ne!(account(Choice::Custom, "https://a.example"), account(Choice::Custom, "https://b.example"));
        Choice::Codex.save(&store, "", "model-a", "low").unwrap();
        Choice::Claude.save(&store, "", "model-b", "").unwrap();
        assert_eq!(chosen(&store), Some(Choice::Claude));
        assert_eq!(setting(&store, Choice::Codex, "model"), "model-a");
        assert_eq!(setting(&store, Choice::Codex, "reasoning"), "low");
        assert!(Choice::Custom.save(&store, "https://user:password@localhost", "chat", "").is_err());
        assert!(Choice::Custom.save(&store, "https://example.org/v1?key=abc", "chat", "").is_err());
        assert_eq!(chosen(&store), Some(Choice::Claude));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
