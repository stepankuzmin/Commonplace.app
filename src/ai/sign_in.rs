//! Signing in to an MCP server in the person's browser, as the MCP specification asks for it: OAuth 2.1 with PKCE. The app registers
//! itself with the server that signs people in, and the browser brings the result to a port on this Mac.

use super::{
    Stop,
    client::Challenge,
    web::{self, Request},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};
use url::Url;

/// How long the person may take in the browser.
const PATIENCE: Duration = Duration::from_secs(600);
/// The most bytes of a description or a token.
const LARGEST: usize = 1024 * 1024;
const PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><title>Commonplace</title><body style=\"font: 17px system-ui; margin: 20vh auto; max-width: 24em\">Go back to Commonplace. You can close this page.";

/// What the person signed in with. It lasts until the server takes it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    pub access: String,
    refresh: Option<String>,
    /// Where a new token comes from.
    token_endpoint: String,
    client: Client,
    resource: String,
}

/// This app, as the server that signs people in knows it.
#[derive(Clone, Debug, PartialEq)]
struct Client {
    id: String,
    secret: Option<String>,
}

/// What the server that signs people in says about itself.
struct Rules {
    authorization_endpoint: Url,
    token_endpoint: String,
    registration_endpoint: String,
    /// How the app proves who it is: not at all, or with a secret.
    proof: &'static str,
    /// Whether the browser always brings the name of the server too.
    names_itself: bool,
}

fn is_on_this_mac(address: &Url) -> bool {
    match address.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Whether nobody on the way can read or change what is sent.
pub fn is_safe(address: &Url) -> bool {
    address.scheme() == "https" || (address.scheme() == "http" && is_on_this_mac(address))
}

/// Reads an address that `server` gave. A server on the web must not lead the app to programs on this Mac.
fn safe(address: &str, server: &Url) -> Result<Url> {
    Url::parse(address).ok().filter(|address| is_safe(address) && (is_on_this_mac(server) || !is_on_this_mac(address))).with_context(|| format!("Couldn't sign in. {address} doesn't use HTTPS."))
}

/// Lets the person sign in. `browse` opens a page in the browser.
pub fn sign_in(address: &str, challenge: &Challenge, stop: &Stop, browse: impl FnOnce(String)) -> Result<Grant> {
    let server = Url::parse(address)?;
    let own = describe_server(&server, challenge)?;
    let resource = own["resource"].as_str().filter(|resource| covers(resource, &server)).context("Couldn't sign in. The server's sign-in details don't match its address.")?;
    let issuer = own["authorization_servers"][0].as_str().context("This server doesn't support browser sign-in.")?;
    let supported = || Some(own["scopes_supported"].as_array()?.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
    let scope = challenge.scope.clone().or_else(supported);
    let rules = Rules::of(issuer, &server)?;
    let door = Door::open()?;
    let client = register(&rules, &door.address, &server)?;
    let (verifier, state) = (secret()?, secret()?);
    let mut page = rules.authorization_endpoint.clone();
    page.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client.id)
        .append_pair("redirect_uri", &door.address)
        .append_pair("state", &state)
        .append_pair("code_challenge", &BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)))
        .append_pair("code_challenge_method", "S256")
        .append_pair("resource", resource)
        .extend_pairs(scope.map(|scope| ("scope", scope)));
    browse(page.into());
    let redirect = door.address.clone();
    let code = door.wait(&state, issuer, rules.names_itself, stop)?;
    let grant = Grant { access: String::new(), refresh: None, token_endpoint: rules.token_endpoint, client, resource: resource.to_string() };
    let fields = [("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &redirect), ("code_verifier", &verifier)];
    grant.ask(&fields)?.context("Sign-in failed. Try again.")
}

impl Grant {
    /// Gets a new token, or none if the person has to sign in again.
    pub fn renew(&self) -> Result<Option<Grant>> {
        let Some(refresh) = &self.refresh else { return Ok(None) };
        self.ask(&[("grant_type", "refresh_token"), ("refresh_token", refresh)])
    }

    fn ask(&self, fields: &[(&str, &str)]) -> Result<Option<Grant>> {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.extend_pairs(fields).append_pair("client_id", &self.client.id).append_pair("resource", &self.resource);
        form.extend_pairs(self.client.secret.iter().map(|secret| ("client_secret", secret)));
        let (status, answer) = fetch(&self.token_endpoint, &Url::parse(&self.resource)?, Some(("application/x-www-form-urlencoded", form.finish())))?;
        if matches!(status, 400 | 401) {
            return Ok(None);
        }
        let access = answer["access_token"].as_str().with_context(|| format!("Sign-in failed (HTTP {status})."))?;
        // A server may let the old one count on.
        let refresh = answer["refresh_token"].as_str().map(str::to_string).or(self.refresh.clone());
        Ok(Some(Grant { access: access.to_string(), refresh, ..self.clone() }))
    }

    /// As text, for the Keychain.
    pub fn write(&self) -> String {
        json!({ "access": self.access, "refresh": self.refresh, "token_endpoint": self.token_endpoint, "client": self.client.id, "secret": self.client.secret, "resource": self.resource }).to_string()
    }

    pub fn read(text: &str) -> Option<Grant> {
        let saved: Value = serde_json::from_str(text).ok()?;
        let field = |name: &str| saved[name].as_str().map(str::to_string);
        let client = Client { id: field("client")?, secret: field("secret") };
        Some(Grant { access: field("access")?, refresh: field("refresh"), token_endpoint: field("token_endpoint")?, client, resource: field("resource")? })
    }
}

/// Gets JSON from an address that `server` gave, or sends something first. What is no JSON counts as nothing.
fn fetch(address: &str, server: &Url, body: Option<(&str, String)>) -> Result<(u16, Value)> {
    safe(address, server)?;
    let mut headers = vec![("Accept", "application/json".to_string())];
    headers.extend(body.as_ref().map(|(kind, _)| ("Content-Type", kind.to_string())));
    let request = Request { address, headers, body: body.map(|(_, body)| body.into_bytes()), follows_redirects: false, patience: web::SOON };
    let response = web::send(request, |_| {})?;
    Ok((response.status, serde_json::from_slice(&response.all(LARGEST)?).unwrap_or_default()))
}

/// Where a server may describe itself: `/.well-known/NAME`, with the path of its address behind it.
fn place(address: &Url, name: &str) -> String {
    format!("{}/.well-known/{name}{}", address.origin().ascii_serialization(), address.path().trim_end_matches('/'))
}

fn first(places: impl IntoIterator<Item = String>, server: &Url) -> Result<Option<Value>> {
    for place in places {
        let (status, description) = fetch(&place, server, None)?;
        if status == 200 && description.is_object() {
            return Ok(Some(description));
        }
    }
    Ok(None)
}

fn describe_server(server: &Url, challenge: &Challenge) -> Result<Value> {
    let root = server.join("/").expect("an address has a root");
    let usual = [place(server, "oauth-protected-resource"), place(&root, "oauth-protected-resource")];
    first(challenge.metadata.clone().into_iter().chain(usual), server)?.context("This server doesn't support browser sign-in.")
}

/// Whether a description of `resource` is about `server`.
fn covers(resource: &str, server: &Url) -> bool {
    let Ok(resource) = Url::parse(resource) else { return false };
    let path = resource.path().trim_end_matches('/');
    resource.origin() == server.origin() && server.path().strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Rules {
    fn of(issuer: &str, server: &Url) -> Result<Rules> {
        let address = safe(issuer, server)?;
        let inside = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
        let rules = first([place(&address, "oauth-authorization-server"), place(&address, "openid-configuration"), inside], server)?.context("This server doesn't support browser sign-in.")?;
        // Otherwise one server could send the person to the sign-in of another.
        ensure!(rules["issuer"].as_str().is_some_and(|name| name.trim_end_matches('/') == issuer.trim_end_matches('/')), "Couldn't sign in. The server's sign-in details don't match its address.");
        let has = |list: &str, name: &str| rules[list].as_array().is_some_and(|names| names.iter().any(|known| known == name));
        ensure!(has("code_challenge_methods_supported", "S256"), "Couldn't sign in. The server doesn't support PKCE.");
        let endpoint = |name: &str| safe(rules[name].as_str().with_context(|| format!("Couldn't sign in. The server has no {name}."))?, server);
        Ok(Rules {
            authorization_endpoint: endpoint("authorization_endpoint")?,
            token_endpoint: endpoint("token_endpoint")?.into(),
            registration_endpoint: rules["registration_endpoint"].as_str().context("Couldn't sign in. The server doesn't let new apps register.")?.to_string(),
            proof: if has("token_endpoint_auth_methods_supported", "none") { "none" } else { "client_secret_post" },
            names_itself: rules["authorization_response_iss_parameter_supported"] == true,
        })
    }
}

fn register(rules: &Rules, redirect: &str, server: &Url) -> Result<Client> {
    let app = json!({
        "client_name": "Commonplace", "application_type": "native", "redirect_uris": [redirect], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
        "token_endpoint_auth_method": rules.proof,
    });
    let (status, client) = fetch(&rules.registration_endpoint, server, Some(("application/json", app.to_string())))?;
    let id = client["client_id"].as_str().with_context(|| format!("The server refused to register Commonplace (HTTP {status})."))?;
    Ok(Client { id: id.to_string(), secret: client["client_secret"].as_str().map(str::to_string) })
}

fn secret() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

/// The port to which the browser brings the result of a sign-in.
struct Door {
    listener: TcpListener,
    address: String,
}

impl Door {
    fn open() -> Result<Door> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let address = format!("http://{}/callback", listener.local_addr()?);
        Ok(Door { listener, address })
    }

    /// Waits for the code. Only a visit with the right state counts, because every page and program on this Mac can knock here.
    fn wait(self, state: &str, issuer: &str, needs_issuer: bool, stop: &Stop) -> Result<String> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            ensure!(!stop.is_stopped(), "Sign-in canceled.");
            ensure!(Instant::now() < deadline, "Sign-in timed out. Try again.");
            let Ok((mut stream, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let fields = visitor(&stream).unwrap_or_default();
            let is_expected = fields.get("state").is_some_and(|brought| brought == state);
            let (status, page) = if is_expected { ("200 OK", PAGE) } else { ("404 Not Found", "") };
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            if !is_expected {
                continue;
            }
            let is_right_server = fields.get("iss").map_or(!needs_issuer, |name| name == issuer);
            ensure!(is_right_server, "Sign-in failed. The response came from another server.");
            match fields.get("code") {
                Some(code) => return Ok(code.clone()),
                None => bail!("Sign-in was denied."),
            }
        }
    }
}

/// What the address that a browser asks for has behind its question mark.
fn visitor(stream: &TcpStream) -> Option<HashMap<String, String>> {
    stream.set_nonblocking(false).ok()?;
    // A browser may open a connection before it needs one.
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut lines = BufReader::new(stream.take(64 * 1024)).lines();
    let request = lines.next()?.ok()?;
    lines.map_while(Result::ok).take_while(|line| !line.is_empty()).for_each(drop);
    let query = request.strip_prefix("GET /callback?")?.split(' ').next()?;
    Some(url::form_urlencoded::parse(query.as_bytes()).into_owned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{client::{Problem, Session}, tests::service::{Shared, service, visit}};

    fn challenge(address: &str) -> Challenge {
        match Session::open(address, None) {
            Err(Problem::SignIn(challenge)) => challenge,
            _ => panic!("it wants no sign-in"),
        }
    }

    fn approve(address: &str) -> (Result<Grant>, String) {
        let mut browser = None;
        let grant = sign_in(address, &challenge(address), &Stop::default(), |page| browser = Some(std::thread::spawn(move || visit(&page))));
        (grant, browser.map(|browser| browser.join().unwrap()).unwrap_or_default())
    }

    fn lying(name: &'static str, value: Value) -> (String, Shared) {
        let (address, state) = service(true);
        state.lock().unwrap().lie = Some((name, value));
        (address, state)
    }

    #[test]
    fn the_person_signs_in_once_and_the_token_is_renewed() {
        let (address, state) = service(true);
        let (grant, page) = approve(&address);
        let grant = grant.unwrap();
        assert!(page.contains("Go back to Commonplace"), "{page}");
        assert!(Session::open(&address, Some(&grant.access)).is_ok());
        let asked = state.lock().unwrap().asked.clone();
        assert_eq!((asked["scope"].as_str(), asked["code_challenge_method"].as_str(), asked["from"].as_str()), ("search", "S256", "metadata"));
        assert!(asked["redirect_uri"].starts_with("http://127.0.0.1:"));

        let kept = Grant::read(&grant.write()).unwrap();
        assert_eq!(kept, grant);
        let renewed = kept.renew().unwrap().unwrap();
        assert!(Session::open(&address, Some(&grant.access)).is_err() && Session::open(&address, Some(&renewed.access)).is_ok());
        state.lock().unwrap().is_revoked = true;
        assert_eq!(renewed.renew().unwrap(), None);
    }

    #[test]
    fn an_untrustworthy_sign_in_never_reaches_the_browser() {
        for (name, value, words) in [
            ("issuer", json!("https://other.example"), "don't match its address"),
            ("authorization_endpoint", json!("file:///Applications/Calculator.app"), "doesn't use HTTPS"),
            ("token_endpoint", json!("http://other.example/token"), "doesn't use HTTPS"),
            ("code_challenge_methods_supported", json!(["plain"]), "PKCE"),
            ("registration_endpoint", Value::Null, "register"),
        ] {
            let (address, _) = lying(name, value);
            let (grant, page) = approve(&address);
            let error = grant.unwrap_err().to_string();
            assert!(error.contains(words) && page.is_empty(), "{name}: {error}");
        }
    }

    #[test]
    fn a_server_on_the_web_never_leads_the_app_to_this_mac() {
        let [web, mac] = ["https://a.example/mcp", "http://127.0.0.1:1/mcp"].map(|address| Url::parse(address).unwrap());
        for (address, from_web, from_mac) in [("https://b.example/token", true, true), ("http://127.0.0.1:631/token", false, true), ("http://localhost:631/token", false, true), ("http://b.example/token", false, false), ("file:///etc/hosts", false, false)] {
            assert_eq!((safe(address, &web).is_ok(), safe(address, &mac).is_ok()), (from_web, from_mac), "{address}");
        }
    }

    #[test]
    fn the_description_has_to_be_of_the_server_that_the_person_added() {
        for (resource, is_its_own) in [("https://a.example", true), ("https://a.example/", true), ("https://a.example/mcp", true), ("https://a.example/m", false), ("https://b.example", false), ("http://a.example", false)] {
            assert_eq!(covers(resource, &Url::parse("https://a.example/mcp").unwrap()), is_its_own, "{resource}");
        }
    }

    #[test]
    fn only_the_browser_that_the_app_sent_out_brings_the_code() {
        let door = Door::open().unwrap();
        let address = door.address.clone();
        let visits = std::thread::spawn(move || [visit(&format!("{address}?code=stolen&state=guess")), visit(&format!("{address}?code=mine&state=right&iss=https%3A%2F%2Fa.example"))]);
        assert_eq!(door.wait("right", "https://a.example", false, &Stop::default()).unwrap(), "mine");
        assert!(!visits.join().unwrap()[0].contains("Go back"));
    }

    #[test]
    fn a_refused_mixed_up_or_stopped_sign_in_ends() {
        let end = |query: &'static str, needs_issuer| {
            let door = Door::open().unwrap();
            let address = door.address.clone();
            let browser = std::thread::spawn(move || visit(&format!("{address}?state=s&{query}")));
            let error = door.wait("s", "https://a.example", needs_issuer, &Stop::default()).unwrap_err().to_string();
            browser.join().unwrap();
            error
        };
        assert_eq!(end("error=access_denied", false), "Sign-in was denied.");
        assert_eq!(end("code=c&iss=https%3A%2F%2Fb.example", false), "Sign-in failed. The response came from another server.");
        assert_eq!(end("code=c", true), "Sign-in failed. The response came from another server.");
        let stop = Stop::default();
        stop.stop();
        assert_eq!(Door::open().unwrap().wait("s", "", false, &stop).unwrap_err().to_string(), "Sign-in canceled.");
    }

    #[test]
    fn the_path_of_an_address_goes_behind_the_usual_place() {
        assert_eq!(place(&Url::parse("https://a.example").unwrap(), "oauth-authorization-server"), "https://a.example/.well-known/oauth-authorization-server");
        assert_eq!(place(&Url::parse("https://a.example/one").unwrap(), "openid-configuration"), "https://a.example/.well-known/openid-configuration/one");
    }
}
