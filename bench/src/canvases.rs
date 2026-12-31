//! The same test canvases every time: a grid of answers, each branched from a passage in the card on its left.

use anyhow::Result;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const STEP: (f64, f64) = (474., 472.);
pub const CARD: (f64, f64) = (410., 440.);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    Small,
    Large,
}

impl Size {
    pub const ALL: [Size; 2] = [Size::Small, Size::Large];

    pub fn name(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Large => "large",
        }
    }
    pub fn grid(self) -> (usize, usize) {
        match self {
            Size::Small => (3, 3),
            Size::Large => (25, 21),
        }
    }
    pub fn cards(self) -> usize {
        self.grid().0 * self.grid().1
    }
    /// The middle card.
    pub fn middle(self) -> (usize, usize) {
        (self.grid().0 / 2, self.grid().1 / 2)
    }
}

/// A folder like the app's own, in which one canvas was open last. `provider` is the address that answers questions.
pub fn store(size: Size, camera: Option<(f64, f64, f64)>, provider: &str, folder: &Path) -> Result<PathBuf> {
    let store = folder.join(format!("store-{}", size.name()));
    let _ = std::fs::remove_dir_all(&store);
    ["books/homes", "books/views"].iter().try_for_each(|part| std::fs::create_dir_all(store.join(part)))?;
    let canvas = canvas(size, camera);
    let id = canvas["commonplace"]["id"].as_str().expect("the canvas has an id");
    // A closed canvas is only a file of the person. The app knows where it is, how it was, and where the person was in it.
    let file = store.canonicalize()?.join("own.canvas");
    std::fs::write(&file, canvas.to_string())?;
    let known = file.metadata()?;
    let stamp = format!("{}-{}", known.modified()?.duration_since(std::time::UNIX_EPOCH)?.as_nanos(), known.len());
    std::fs::write(store.join(format!("books/homes/{id}.json")), json!({ "path": file, "stamp": stamp, "is_behind": false, "opened_at": 1 }).to_string())?;
    std::fs::write(store.join(format!("books/views/{id}.json")), json!({ "book_id": id, "view_state": canvas["commonplace"]["view_state"] }).to_string())?;
    std::fs::write(store.join("preferences.json"), json!({ "version": 1, "values": { "last-book": id, "provider": "custom", "custom-address": provider, "custom-model": "bench" } }).to_string())?;
    Ok(store)
}

/// Writes a file to open in the app.
pub fn file(size: Size, folder: &Path) -> Result<PathBuf> {
    let file = folder.join(format!("{}.canvas", size.name()));
    std::fs::write(&file, canvas(size, None).to_string())?;
    Ok(file)
}

/// `camera` is where the canvas opens: x, y and scale. Without it, the app shows all cards.
fn canvas(size: Size, camera: Option<(f64, f64, f64)>) -> Value {
    let (columns, rows) = size.grid();
    let mut documents = vec![];
    let mut edges = vec![];
    for column in 0..columns {
        for row in 0..rows {
            let (parent, origin) = match (column, row) {
                (0, 0) => (Value::Null, Value::Null),
                (0, row) => (json!(id(0, row - 1)), json!({"selected_text": "", "question": "And then?", "lens": null, "anchor": null, "branch_type": "followup"})),
                (column, row) => {
                    let parent = id(column - 1, row);
                    let (quote, start) = (passage(&parent), passage_start(&parent));
                    let anchor = json!({"offset_start": start, "offset_end": start + quote.len()});
                    (json!(parent), json!({"selected_text": quote, "question": "Why?", "lens": null, "anchor": anchor, "branch_type": "selection"}))
                }
            };
            let document = id(column, row);
            if !parent.is_null() {
                edges.push(json!({"id":format!("edge-{document}"), "fromNode":parent, "toNode":document}));
            }
            documents.push(json!({
                "id": document, "type":"text", "text":answer(&document),
                "x": (column as f64 * STEP.0) as i64, "y": (row as f64 * STEP.1) as i64,
                "width": CARD.0 as i64, "height": CARD.1 as i64,
                "commonplace":{"title":format!("Answer {document}"), "origin":origin}
            }));
        }
    }
    let view = camera.map(|(x, y, scale)| json!({"mode": "canvas", "node_id": id(0, 0), "view": {"x": x, "y": y, "scale": scale}}));
    json!({"nodes":documents, "edges":edges, "commonplace":{"id": format!("bench-{}", size.name()), "title": "Benchmark", "root": id(0, 0),
        "created_at": "2026-01-01T00:00:00.000Z", "updated_at": "2026-01-01T00:00:00.000Z", "view_state": view}})
}

fn id(column: usize, row: usize) -> String {
    format!("{column}-{row}")
}

fn passage(id: &str) -> String {
    format!("the detail about {id} that is worth a question")
}

const PARAGRAPH: &str = "Maps help people **see how ideas connect** before they read every word. Each part stands alone, but the *links* carry the meaning, \
    and a reader can follow them in any order without losing the thread.\n\n";

fn passage_start(id: &str) -> usize {
    let before = format!("Answer {id}{}Here is ", PARAGRAPH.trim_end());
    before.replace('*', "").len()
}

/// About 2.4 KB of Markdown, a typical long answer.
pub fn answer(id: &str) -> String {
    let parts: String = (1..=4)
        .map(|n| format!("## Part {n}\n\n{PARAGRAPH}{PARAGRAPH}- First point with `code`\n- Second point with a [link](https://example.com)\n- Third point\n\n"))
        .collect();
    let end = "```rust\nlet map = Map::new(12);\nmap.draw();\n```\n\n| Part | Size |\n| --- | --- |\n| Card | 410 |\n| Gap | 64 |\n";
    format!("# Answer {id}\n\n{PARAGRAPH}Here is {}.\n\n{parts}{end}", passage(id))
}
