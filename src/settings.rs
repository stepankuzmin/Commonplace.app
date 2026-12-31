//! Who answers, as the person has chosen it. Keys are only in the Keychain.
pub mod access;
pub mod key;
pub mod questions;
pub mod servers;

use crate::{
    ai::{Failure, Kind, Provider, agents::Agent, openai::Server},
    store::{self, Store},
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

    pub fn name(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::Claude => Agent::Claude.name(),
            Self::Codex => Agent::Codex.name(),
            Self::Ollama => "Ollama",
            Self::Custom => "Custom endpoint",
        }
    }

    pub fn agent(self) -> Option<Agent> {
        match self {
            Self::Claude => Some(Agent::Claude),
            Self::Codex => Some(Agent::Codex),
            _ => None,
        }
    }

    /// Who did something in a canvas, for the person.
    pub fn by(self) -> &'static str {
        match self {
            Self::Claude | Self::Codex => self.name(),
            _ => "The model",
        }
    }

    /// Whether the provider can read web pages by itself.
    pub fn reads_web(self) -> bool {
        self.agent().is_some()
    }

    /// What the person reads below the name.
    pub fn detail(self) -> &'static str {
        match self {
            Self::OpenRouter => "Hundreds of models · your API key",
            Self::Claude => "Your Claude plan",
            Self::Codex => "Your ChatGPT plan",
            Self::Ollama => "Models on this computer",
            Self::Custom => "Any OpenAI-compatible server",
        }
    }

    pub fn has_key(self) -> bool {
        matches!(self, Self::OpenRouter | Self::Custom)
    }

    /// The address, the model that answers and the model that reads pages of a PDF, while the person has chosen none.
    fn defaults(self) -> [&'static str; 3] {
        match self {
            Choice::OpenRouter => [OPENROUTER, "anthropic/claude-sonnet-5", "google/gemini-2.5-flash-lite"],
            Choice::Ollama => ["http://localhost:11434/v1", "llama3.2", "llama3.2"],
            _ => ["", "", ""],
        }
    }
}

const ACTING: &str = "models-with-tools";
const OPENROUTER: &str = "https://openrouter.ai/api/v1";

/// The address of OpenRouter. Only the benchmark build may use a stand-in.
pub fn openrouter() -> String {
    #[cfg(feature = "bench")]
    if let Ok(address) = std::env::var("COMMONPLACE_BENCH_OPENROUTER") {
        return address;
    }
    OPENROUTER.to_string()
}

pub fn check_address(address: &str) -> anyhow::Result<()> {
    let url = url::Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host());
    let url = url.ok_or_else(|| anyhow::anyhow!("Enter a full URL, like https://api.example.com/v1."))?;
    let is_bare = url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none();
    anyhow::ensure!(is_bare, "Enter only the address. Put your key in the API key field.");
    Ok(())
}

/// Reads one setting of a provider, or what it is without a choice.
pub fn setting(store: &Store, choice: Choice, name: &str) -> String {
    if choice == Choice::OpenRouter && name == "address" {
        return openrouter();
    }
    let saved = store.preferences().get(&format!("{}-{name}", choice.key())).and_then(|value| value.as_str()).map(str::to_string);
    let [address, model, reader] = choice.defaults();
    saved.unwrap_or_else(|| match name {
        "address" => address.to_string(),
        "model" => model.to_string(),
        "transcribe-model" => reader.to_string(),
        _ => String::new(),
    })
}

pub fn set(store: &Store, choice: Choice, name: &str, value: &str) -> anyhow::Result<()> {
    store.set_preference(&format!("{}-{name}", choice.key()), Some(value))
}

/// Who answers. It is OpenRouter until the person takes another one.
pub fn chosen(store: &Store) -> Choice {
    let name = store.preferences().get("provider").and_then(|name| name.as_str()).unwrap_or_default().to_string();
    CHOICES.into_iter().find(|choice| choice.key() == name).unwrap_or(Choice::OpenRouter)
}

pub fn choose(store: &Store, choice: Choice) -> anyhow::Result<()> {
    store.set_preference("provider", Some(choice.key()))
}

const SETUP: &str = "setup";

/// Whether the person has finished setting up the provider that answers. It may ask the Keychain, so it is not for the main thread.
/// The models of a server that used a tool when this app asked them to. A server does not have to say which ones can.
pub fn known_to_act(store: &Store, choice: Choice) -> Vec<String> {
    let address = setting(store, choice, "address");
    let known = store.preferences().get(ACTING).and_then(|known| known.as_str()).unwrap_or_default().to_string();
    known.lines().filter_map(|line| line.split_once('\t')).filter(|(server, _)| *server == address).map(|(_, model)| model.to_string()).collect()
}

pub fn note_acting(store: &Store, choice: Choice, model: &str) -> anyhow::Result<()> {
    if known_to_act(store, choice).iter().any(|known| known == model) {
        return Ok(());
    }
    let known = store.preferences().get(ACTING).and_then(|known| known.as_str()).unwrap_or_default().to_string();
    store.set_preference(ACTING, Some(&format!("{known}{}\t{model}\n", setting(store, choice, "address"))))
}

pub fn is_ready(store: &Store) -> bool {
    let choice = chosen(store);
    let has = |name: &str| !setting(store, choice, name).trim().is_empty();
    is_finished(store) && has("model") && (choice.agent().is_some() || has("address")) && (choice != Choice::OpenRouter || key(store, choice).is_some())
}

/// Whether the setup was finished with the provider, the address and the model of now. After a change of one of them it has to be finished again.
pub fn is_finished(store: &Store) -> bool {
    store.preferences().get(SETUP).is_some_and(|finished| *finished == setup(store))
}

fn setup(store: &Store) -> String {
    let choice = chosen(store);
    [choice.key(), setting(store, choice, "address").trim().trim_end_matches('/'), setting(store, choice, "model").trim()].join(" ")
}

pub fn set_ready(store: &Store, is_ready: bool) -> anyhow::Result<()> {
    store.set_preference(SETUP, is_ready.then(|| setup(store)).as_deref())
}

/// Whether the person has chosen the dark or the light theme. Without a choice the app follows the Mac.
pub fn is_dark(store: &Store) -> Option<bool> {
    match store.preferences().get("theme")?.as_str()? {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

/// The provider for the next question.
pub fn provider(store: &Store, choice: Choice) -> Result<Provider, Failure> {
    provider_with(store, choice, "model")
}

/// The provider that turns pages of a PDF into text. It is the same one, often with another model.
pub fn transcriber(store: &Store) -> Result<Provider, Failure> {
    provider_with(store, chosen(store), "transcribe-model")
}

fn provider_with(store: &Store, choice: Choice, model: &str) -> Result<Provider, Failure> {
    let text = |name: &str| setting(store, choice, name);
    let agent = |agent: Agent| Provider::Agent {
        agent,
        model: text(model),
        reasoning: text("reasoning"),
        home: store.folder().join("codex"),
    };
    if let Some(tool) = choice.agent() {
        return Ok(agent(tool));
    }
    let server = Server { address: text("address"), key: key(store, choice), model: text(model), reasoning: text("reasoning") };
    if server.address.trim().is_empty() {
        return Err(Failure::new(Kind::Settings, "Enter the address of your endpoint in the settings."));
    }
    if choice == Choice::OpenRouter && server.key.is_none() {
        return Err(Failure::new(Kind::Key, "Add your API key to keep asking."));
    }
    if server.model.trim().is_empty() {
        return Err(Failure::new(Kind::Settings, "Choose a model in the settings."));
    }
    Ok(Provider::Server(server))
}

/// The app's own entries in the Keychain. A copy with another data folder has entries of its own.
fn service(store: &Store) -> String {
    if store.folder() == store::app_folder() {
        "Commonplace".to_string()
    } else {
        format!("Commonplace {}", store.folder().display())
    }
}

fn account(choice: Choice, address: &str) -> String {
    if choice == Choice::Custom {
        format!("custom:{}", address.trim_end_matches('/'))
    } else {
        choice.key().to_string()
    }
}

pub fn set_key(store: &Store, choice: Choice, address: &str, key: Option<&str>) -> anyhow::Result<()> {
    let (service, account) = (service(store), account(choice, address));
    match key {
        Some(value) => passwords::set_generic_password(&service, &account, value.as_bytes())?,
        None if key_for(store, choice, address).is_none() => {}
        None => passwords::delete_generic_password(&service, &account)?,
    }
    Ok(())
}

pub fn key(store: &Store, choice: Choice) -> Option<String> {
    key_for(store, choice, &setting(store, choice, "address"))
}

pub fn key_for(store: &Store, choice: Choice, address: &str) -> Option<String> {
    if !choice.has_key() {
        return None;
    }
    let bytes = passwords::get_generic_password(&service(store), &account(choice, address)).ok()?;
    String::from_utf8(bytes).ok()
}

pub fn reading_scale(store: &Store) -> f32 {
    let value = store
        .preferences()
        .get("reading-scale")
        .and_then(|v| v.as_str()?.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(1.);
    (value.clamp(0.8, 1.4) * 100.).round() / 100.
}

/// The name of a font that the person has chosen.
pub fn font(store: &Store, setting: &str) -> Option<String> {
    Some(store.preferences().get(setting)?.as_str()?.to_string())
}

pub const ASK_ON_CLOSE: &str = "ask-on-close";
pub const CLOSE_ON_QUIT: &str = "close-on-quit";

pub fn file_setting(store: &Store, name: &str) -> bool {
    store.preferences().get(name).is_some_and(|value| value == "on")
}

/// Seconds until a branch that the person has left collapses itself.
pub const COLLAPSE_DELAYS: [u32; 5] = [30, 60, 120, 300, 600];
pub const COLLAPSE_DELAY: u32 = 120;

/// Whether branches collapse themselves, and after how many seconds.
pub fn auto_collapse(store: &Store) -> (bool, u32) {
    let preferences = store.preferences();
    let text = |name: &str| preferences.get(name).and_then(|value| value.as_str());
    let delay = text("auto-tidy-grace").and_then(|value| value.trim().parse::<f64>().ok()).filter(|value| value.is_finite());
    (text("auto-tidy") == Some("on"), delay.map_or(COLLAPSE_DELAY, |value| value.round().clamp(5., 900.) as u32))
}

pub fn shows_minimap(store: &Store) -> bool {
    store.preferences().get("minimap").is_some_and(|value| value == "on")
}

pub fn toggle_minimap(store: &Store) -> anyhow::Result<()> {
    store.set_preference("minimap", (!shows_minimap(store)).then_some("on"))
}

/// Whether an agent that uses Commonplace may draw pictures.
pub fn draws_images(store: &Store) -> bool {
    store.preferences().get("ai-images").is_some_and(|value| value == "on")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_scale_is_local_and_clamped() {
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        assert_eq!(reading_scale(&store), 1.);
        for (value, expected) in [("0.5", 0.8), ("1.21", 1.21), ("2", 1.4), ("NaN", 1.)] {
            store.set_preference("reading-scale", Some(value)).unwrap();
            assert_eq!(reading_scale(&store), expected);
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn auto_collapse_is_off_and_waits_two_minutes_until_someone_changes_it() {
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        assert_eq!((auto_collapse(&store), draws_images(&store)), ((false, 120), false));
        store.set_preference("auto-tidy", Some("on")).unwrap();
        for (value, seconds) in [("300", 300), ("1", 5), ("9999", 900), ("soon", 120)] {
            store.set_preference("auto-tidy-grace", Some(value)).unwrap();
            assert_eq!(auto_collapse(&store), (true, seconds));
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn every_provider_keeps_its_own_settings() {
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        assert_eq!((chosen(&store), setting(&store, Choice::OpenRouter, "transcribe-model").as_str()), (Choice::OpenRouter, "google/gemini-2.5-flash-lite"));
        store.set_preference("openrouter-address", Some("http://localhost")).unwrap();
        assert_eq!(setting(&store, Choice::OpenRouter, "address"), "https://openrouter.ai/api/v1");
        assert_ne!(account(Choice::Custom, "https://a.example"), account(Choice::Custom, "https://b.example"));
        set(&store, Choice::Codex, "model", "model-a").unwrap();
        set(&store, Choice::Claude, "model", "model-b").unwrap();
        choose(&store, Choice::Codex).unwrap();
        assert!(matches!(provider(&store, chosen(&store)), Ok(Provider::Agent { model, .. }) if model == "model-a"));
        assert!(!is_ready(&store));
        set_ready(&store, true).unwrap();
        assert!(is_ready(&store));
        // Another model or another provider needs a setup of its own.
        set(&store, Choice::Codex, "model", "model-c").unwrap();
        assert!(!is_ready(&store));
        set(&store, Choice::Codex, "model", "model-a").unwrap();
        assert!(is_ready(&store));
        choose(&store, Choice::Custom).unwrap();
        assert!(!is_ready(&store));
        assert_eq!(provider(&store, chosen(&store)).unwrap_err().kind, Kind::Settings);
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn only_the_apps_own_folder_uses_its_keychain_entries() {
        let folder = std::env::temp_dir().join(crate::book::ids::uuid());
        assert_eq!(service(&Store::at(folder.clone())), format!("Commonplace {}", folder.display()));
        assert_eq!(service(&Store::at(store::app_folder())), "Commonplace");
    }

    #[test]
    fn an_address_carries_no_secrets() {
        assert!(check_address("https://api.example.com/v1").is_ok() && check_address("http://192.168.1.5:8080/v1").is_ok());
        for address in ["api.example.com", "ftp://example.com", "https://user:password@localhost", "https://example.org/v1?key=abc"] {
            assert!(check_address(address).is_err(), "{address}");
        }
    }
}
