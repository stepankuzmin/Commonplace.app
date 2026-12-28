//! Plays the app for `scripts/check-mcp-with-original.sh`: what the person does comes in as lines of JSON, and after each one
//! goes out what the screen shows.

#[path = "../tests/support/app.rs"]
mod app;

use commonplace::store::Store;
use std::io::BufRead;

fn main() {
    let app = app::App::start(&Store::standard());
    println!("ready");
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        println!("{}", app.person(serde_json::from_str(&line).unwrap()));
    }
}
