//! The MCP servers that the person has added, with the tools that each had when the app last spoke to it. What the person signed in
//! with is only in the Keychain.

use super::service;
use crate::{
    ai::{
        Stop,
        client::{Problem, Session},
        sign_in::{Grant, is_safe, sign_in},
    },
    store::{self, Store},
};
use security_framework::passwords;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
};

/// Providers take names of 64 letters, and Claude Code puts `mcp__commonplace__` before each.
const LONGEST_NAME: usize = 46;
/// The descriptions of tools name other tools, so the name of the server gives way to that of the tool.
const LONGEST_SERVER: usize = 16;

/// Only one thread at a time renews or forgets what a person signed in with. A refresh token often counts only once, and a new one must
/// not be saved after the server was removed.
static GRANTS: Mutex<()> = Mutex::new(());

pub struct Server {
    pub address: String,
    /// What the server calls itself.
    pub name: String,
    /// The definitions of its tools.
    pub tools: Vec<Value>,
}

fn file(store: &Store) -> PathBuf {
    store.folder().join("servers.json")
}

pub fn list(store: &Store) -> Vec<Server> {
    let saved: Value = std::fs::read(file(store)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let read = |server: &Value| {
        let text = |name: &str| server[name].as_str().map(str::to_string);
        Some(Server { address: text("address")?, name: text("name")?, tools: server["tools"].as_array()?.clone() })
    };
    saved["servers"].as_array().into_iter().flatten().filter_map(read).collect()
}

fn change(store: &Store, edit: impl FnOnce(&mut Vec<Server>)) -> anyhow::Result<()> {
    // Each change reads the file and writes it again, so two at once would lose one.
    static CHANGING: Mutex<()> = Mutex::new(());
    let _changing = CHANGING.lock();
    let mut servers = list(store);
    edit(&mut servers);
    let servers: Vec<Value> = servers.iter().map(|server| json!({ "address": server.address, "name": server.name, "tools": server.tools })).collect();
    store::write(&file(store), json!({ "version": 1, "servers": servers }).to_string().as_bytes())
}

fn account(address: &str) -> String {
    format!("mcp:{address}")
}

fn grant(store: &Store, address: &str) -> Option<Grant> {
    let bytes = passwords::get_generic_password(&service(store), &account(address)).ok()?;
    Grant::read(&String::from_utf8(bytes).ok()?)
}

fn keep_grant(store: &Store, address: &str, grant: &Grant) -> anyhow::Result<()> {
    Ok(passwords::set_generic_password(&service(store), &account(address), grant.write().as_bytes())?)
}

/// Gets another token than the one that the server refused, or none if the person has to sign in again.
fn renew(store: &Store, address: &str, refused: &str) -> anyhow::Result<Option<Grant>> {
    let _renewing = GRANTS.lock();
    let Some(kept) = grant(store, address) else { return Ok(None) };
    if kept.access != refused {
        return Ok(Some(kept));
    }
    let renewed = kept.renew()?;
    if let Some(renewed) = &renewed {
        keep_grant(store, address, renewed)?;
    }
    Ok(renewed)
}

fn open(store: &Store, address: &str) -> Result<Session, Problem> {
    let Some(kept) = grant(store, address) else { return Session::open(address, None) };
    match Session::open(address, Some(&kept.access)) {
        Err(Problem::SignIn(challenge)) => match renew(store, address, &kept.access) {
            Ok(Some(renewed)) => Session::open(address, Some(&renewed.access)),
            Ok(None) => Err(Problem::SignIn(challenge)),
            Err(error) => Err(Problem::Failed(error.to_string())),
        },
        opened => opened,
    }
}

/// Opens a session with a server that the person has added, and saves which tools it has now.
pub fn connect(store: &Store, address: &str) -> Result<Session, Problem> {
    let mut session = open(store, address)?;
    let tools = session.tools()?;
    let saved = change(store, |servers| {
        // The person may have removed it in the meantime.
        if let Some(server) = servers.iter_mut().find(|server| server.address == address) {
            server.tools = tools;
        }
    });
    saved.map_err(|error| Problem::Failed(error.to_string()))?;
    Ok(session)
}

/// Adds a server, or signs in again to one that is there. `browse` opens a page in the browser if the server wants a sign-in.
pub fn add(store: &Store, address: &str, stop: &Stop, browse: impl FnOnce(String)) -> anyhow::Result<()> {
    let address = address.trim();
    let url = url::Url::parse(address).ok().filter(url::Url::has_host);
    let url = url.ok_or_else(|| anyhow::anyhow!("Enter a full URL, like https://mcp.example.com/mcp."))?;
    anyhow::ensure!(is_safe(&url), "Use https://. Only servers on this Mac can use http://.");
    anyhow::ensure!(url.username().is_empty() && url.password().is_none() && url.query().is_none(), "Remove the password or key from the URL.");
    let words = |problem: Problem| match problem {
        Problem::Failed(words) => anyhow::anyhow!(words),
        Problem::SignIn(_) => anyhow::anyhow!("Sign-in failed. Try again."),
        Problem::SessionOver => anyhow::anyhow!("The server closed the connection. Try again."),
    };
    let (opened, new) = match open(store, address) {
        Err(Problem::SignIn(challenge)) => {
            let new = sign_in(address, &challenge, stop, browse)?;
            (Session::open(address, Some(&new.access)), Some(new))
        }
        opened => (opened, None),
    };
    let mut session = opened.map_err(words)?;
    let tools = session.tools().map_err(words)?;
    anyhow::ensure!(!stop.is_stopped(), "Sign-in canceled.");
    let name = if session.name.is_empty() { url.host_str().unwrap_or(address).to_string() } else { session.name };
    let added = Server { address: address.to_string(), name, tools };
    change(store, |servers| match servers.iter_mut().find(|server| server.address == address) {
        Some(server) => *server = added,
        None => servers.push(added),
    })?;
    // Only a server in the list can be removed, so nothing is kept for another one.
    new.map_or(Ok(()), |new| keep_grant(store, address, &new))
}

/// Forgets a server and what the person signed in with.
pub fn remove(store: &Store, address: &str) -> anyhow::Result<()> {
    change(store, |servers| servers.retain(|server| server.address != address))?;
    let _forgetting = GRANTS.lock();
    if grant(store, address).is_some() {
        passwords::delete_generic_password(&service(store), &account(address))?;
    }
    Ok(())
}

/// The name of a tool for the model: that of its server, and its own. Providers take only letters, digits and `_`.
fn full_name(server: &str, tool: &str) -> String {
    let plain = |name: &str| name.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join("_").to_lowercase();
    let mut server = Some(plain(server)).filter(|name| !name.is_empty()).unwrap_or("server".into());
    while server.len() > LONGEST_SERVER {
        // The last word goes, or the end of the only one.
        server.truncate(server.rfind('_').unwrap_or(LONGEST_SERVER));
    }
    let mut name = format!("{server}_{}", plain(tool));
    name.truncate(LONGEST_NAME);
    name
}

/// The tools of all servers, for one answer.
pub struct Offer {
    store: Store,
    /// The server and the tool behind each name that the model knows.
    tools: HashMap<String, Tool>,
    /// The open sessions, by the addresses of their servers.
    sessions: Mutex<HashMap<String, Session>>,
}

struct Tool {
    address: String,
    server: String,
    name: String,
}

impl Offer {
    /// Adds the tools to the list that the model gets.
    pub fn new(store: &Store, list: &mut Vec<Value>) -> Offer {
        let mut tools = HashMap::new();
        for server in self::list(store) {
            for mut definition in server.tools {
                let Some(name) = definition["name"].as_str().map(str::to_string) else { continue };
                let whole = full_name(&server.name, &name);
                let numbered = (2..).map(|number| {
                    let end = format!("_{number}");
                    format!("{}{end}", &whole[..whole.len().min(LONGEST_NAME - end.len())])
                });
                let free = [whole.clone()].into_iter().chain(numbered).find(|name| !list.iter().any(|tool| tool["name"] == name.as_str())).expect("some number is free");
                definition["name"] = free.as_str().into();
                list.push(definition);
                tools.insert(free, Tool { address: server.address.clone(), server: server.name.clone(), name });
            }
        }
        Offer { store: store.clone(), tools, sessions: Mutex::default() }
    }

    /// Runs a tool of a server, or gives none if no server has it.
    pub fn run(&self, name: &str, args: &Value) -> Option<Value> {
        let tool = self.tools.get(name)?;
        Some(self.call(tool, args).unwrap_or_else(|problem| match problem {
            Problem::SignIn(_) => json!({ "error": "signed_out", "message": format!("The person has to sign in to {} again in Settings > MCP servers.", tool.server) }),
            Problem::SessionOver => json!({ "error": "tool_failed", "message": format!("{} closed the connection.", tool.server) }),
            Problem::Failed(words) => json!({ "error": "tool_failed", "message": words }),
        }))
    }

    fn call(&self, tool: &Tool, args: &Value) -> Result<Value, Problem> {
        let mut sessions = self.sessions.lock().expect("no thread panics with it");
        if let Some(session) = sessions.get_mut(&tool.address) {
            match session.call(&tool.name, args) {
                // The server did nothing yet, so the call may go to a new session.
                Err(Problem::SignIn(_) | Problem::SessionOver) => drop(sessions.remove(&tool.address)),
                said => return said,
            }
        }
        let mut session = connect(&self.store, &tool.address)?;
        let said = session.call(&tool.name, args);
        sessions.insert(tool.address.clone(), session);
        said
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ai::tests::service::{service, visit};

    /// A folder and entries in the Keychain that disappear with this value.
    pub(crate) struct Place(pub Store);

    impl Place {
        pub(crate) fn new() -> Place {
            Place(Store::at(std::env::temp_dir().join(crate::book::ids::uuid())))
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            for server in list(&self.0) {
                let _ = remove(&self.0, &server.address);
            }
            let _ = std::fs::remove_dir_all(self.0.folder());
        }
    }

    pub(crate) fn browse(page: String) {
        std::thread::spawn(move || visit(&page));
    }

    fn nobody(_: String) {
        panic!("nobody has to sign in");
    }

    fn names(list: &[Value]) -> Vec<&str> {
        list.iter().map(|tool| tool["name"].as_str().unwrap()).collect()
    }

    #[test]
    fn an_added_server_gives_its_tools_to_the_next_answer() {
        let place = Place::new();
        let (address, state) = service(false);
        add(&place.0, &format!(" {address} "), &Stop::default(), nobody).unwrap();
        add(&place.0, &address, &Stop::default(), nobody).unwrap();
        assert_eq!(list(&place.0).iter().map(|server| (server.address.as_str(), server.name.as_str(), server.tools.len())).collect::<Vec<_>>(), [(address.as_str(), "Paper Search", 2)]);

        let mut tools = vec![json!({ "name": "paper_search_search" })];
        let offer = Offer::new(&place.0, &mut tools);
        assert_eq!(names(&tools), ["paper_search_search", "paper_search_search_2", "paper_search_break"], "no name is there twice");
        assert_eq!(offer.run("paper_search_search_2", &json!({ "query": "deltas" })), Some(json!({ "text": "Two papers." })));
        assert_eq!(offer.run("read", &json!({})), None);
        assert_eq!(state.lock().unwrap().calls, [("search".to_string(), json!({ "query": "deltas" }))]);
        // The server starts again in the middle of an answer.
        let sessions = state.lock().unwrap().sessions;
        state.lock().unwrap().forgotten = sessions;
        assert_eq!(offer.run("paper_search_break", &json!({})), Some(json!({ "error": "tool_failed", "message": "It broke." })));

        remove(&place.0, &address).unwrap();
        assert!(list(&place.0).is_empty());
        let mut none = vec![];
        Offer::new(&place.0, &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn a_sign_in_lasts_until_the_server_takes_it_back() {
        let place = Place::new();
        let (address, state) = service(true);
        add(&place.0, &address, &Stop::default(), browse).unwrap();
        let saved = std::fs::read_to_string(place.0.folder().join("servers.json")).unwrap();
        assert!(!saved.contains("access-0") && !saved.contains("refresh-0"), "{saved}");

        // The token runs out, and two answers notice it at once.
        state.lock().unwrap().token = Some("another".into());
        let mut tools = vec![];
        let offers = [Offer::new(&place.0, &mut tools), Offer::new(&place.0, &mut vec![])];
        let calls = offers.map(|offer| std::thread::spawn(move || offer.run("paper_search_search", &json!({}))));
        assert_eq!(calls.map(|call| call.join().unwrap()), [Some(json!({ "text": "Two papers." })), Some(json!({ "text": "Two papers." }))]);
        assert_eq!(state.lock().unwrap().renewals, 1);

        state.lock().unwrap().token = Some("another".into());
        state.lock().unwrap().is_revoked = true;
        let said = Offer::new(&place.0, &mut vec![]).run("paper_search_search", &json!({})).unwrap();
        assert_eq!(said, json!({ "error": "signed_out", "message": "The person has to sign in to Paper Search again in Settings > MCP servers." }));
        assert_eq!(connect(&place.0, &address).err(), Some(Problem::SignIn(crate::ai::client::Challenge { metadata: Some(address.replace("/mcp", "/metadata")), scope: Some("search".into()) })));
        state.lock().unwrap().is_revoked = false;
        add(&place.0, &address, &Stop::default(), browse).unwrap();
        assert!(connect(&place.0, &address).is_ok());

        remove(&place.0, &address).unwrap();
        assert!(grant(&place.0, &address).is_none());
    }

    #[test]
    fn a_sign_in_to_a_server_that_was_not_added_is_forgotten() {
        let place = Place::new();
        let (address, state) = service(true);
        state.lock().unwrap().is_broken = true;
        assert!(add(&place.0, &address, &Stop::default(), browse).is_err());
        assert!(state.lock().unwrap().asked.contains_key("code_challenge") && list(&place.0).is_empty());
        assert!(grant(&place.0, &address).is_none(), "nobody could remove it any more");
    }

    #[test]
    fn a_token_that_is_renewed_during_the_removal_is_forgotten_too() {
        let place = Place::new();
        let (address, state) = service(true);
        add(&place.0, &address, &Stop::default(), browse).unwrap();
        state.lock().unwrap().token = Some("another".into());
        state.lock().unwrap().delay = std::time::Duration::from_millis(300);
        let (store, server) = (place.0.clone(), address.clone());
        let look = std::thread::spawn(move || drop(connect(&store, &server)));
        while state.lock().unwrap().renewals == 0 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        remove(&place.0, &address).unwrap();
        look.join().unwrap();
        assert!(grant(&place.0, &address).is_none() && list(&place.0).is_empty());
    }

    #[test]
    fn only_a_safe_address_is_added() {
        let place = Place::new();
        for address in ["mcp.example.com", "http://mcp.example.com/mcp", "https://me:secret@mcp.example.com/mcp", "file:///etc/hosts"] {
            assert!(add(&place.0, address, &Stop::default(), nobody).is_err(), "{address}");
        }
        assert!(list(&place.0).is_empty());
    }

    #[test]
    fn a_name_fits_every_provider() {
        assert_eq!(full_name("Consensus: Papers & more", "get.paper"), "consensus_papers_get_paper");
        assert_eq!(full_name("Consensus Academic Research", "remove_papers_from_collection"), "consensus_remove_papers_from_collection", "the model reads the whole name of the tool");
        assert_eq!(full_name("", "search"), "server_search");
        assert_eq!(full_name("論文", "search"), "server_search");
        assert_eq!(full_name(&"long ".repeat(9), &"name".repeat(20)).len(), LONGEST_NAME);
    }
}
