//! What an agent sees of a book: where the cards are, what is in them, and how they are connected. It gets one page at a time.

use super::{
    Book, Node,
    json_canvas::is_reference,
    layout::Rect,
    tools::{Refusal, clean_id},
    versions,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// How many rows a page has if nobody asks for another number.
const ROWS: usize = 24;
/// The most bytes of rows in a page. One row is always there, and its text is cut to fit.
const PAGE: usize = 8 * 1024;
/// How many cards are near one.
const NEAR: usize = 8;

/// The names of the values in each row of a map.
const COLUMNS: [&str; 9] = ["id", "parent", "title", "kind", "x", "y", "width", "height", "folded"];

pub(super) fn short_digest(parts: impl IntoIterator<Item = impl AsRef<[u8]>>) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        // The length keeps the end of one part from counting as the start of the next.
        digest.update((part.as_ref().len() as u64).to_le_bytes());
        digest.update(part);
    }
    digest.finalize()[..6].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Names the words of a node as they are now. Another text, title or question gets another name.
pub fn version(node: &Node) -> String {
    // The text of an answer that is still being written is no version yet.
    let text = if node.is_pending { "" } else { &node.markdown };
    // Where the selected words are in the text above follows from the words. The app finds that by itself, also a moment later.
    let mut origin = node.origin.clone();
    if let Some(origin) = origin.as_object_mut().filter(|origin| origin.get("anchor").is_some_and(|anchor| anchor["pdf"].is_null() && anchor["block"].is_null())) {
        origin.shift_remove("anchor");
    }
    short_digest([node.title.as_str(), text, &origin.to_string()])
}

/// Names the words of a node together with everything about its place and how it is shown.
pub(super) fn state(node: &Node) -> String {
    short_digest([version(node), arrangement(node), format!("{} {} {}", node.is_pending, node.history.count(), node.extension("learn"))])
}

/// Names where a node is and how it is shown, without its words.
pub(super) fn arrangement(node: &Node) -> String {
    // A file has only whole numbers, and a docked note has no place of its own.
    let rounded = |(a, b): (f64, f64)| (a.round() as i64, b.round() as i64);
    let place = (!node.is_docked()).then(|| (rounded(node.position), node.size.map(rounded)));
    let shown = ["pin", "collapse_stack"].map(|name| node.extension("canvas")[name].to_string());
    short_digest([format!("{place:?} {} {} {} {:?} {} {shown:?}", node.collapsed, node.is_docked(), node.is_reaction(), node.parent_id, node.font_scale)])
}

fn title(node: &Node) -> &str {
    if node.title.is_empty() { "Untitled" } else { &node.title }
}

impl Book {
    /// Names everything that a book says and where it is. The same book has the same name in every process.
    pub fn revision(&self) -> String {
        let nodes = self.nodes.values().map(|node| node.id.clone() + &state(node));
        let links = self.references().map(Value::to_string);
        short_digest([self.title.clone()].into_iter().chain(nodes).chain(links))
    }

    /// The connections between cards on the canvas that say nothing about parents.
    pub fn references(&self) -> impl Iterator<Item = &Value> {
        let mut seen = HashSet::new();
        self.edges().filter(move |edge| {
            let (from, to) = (edge["fromNode"].as_str().unwrap_or_default(), edge["toNode"].as_str().unwrap_or_default());
            let (Some(_), Some(child)) = (self.node(from), self.node(to)) else { return false };
            // The first connection to a card from its parent is what makes it the parent.
            is_reference(edge) || child.parent_id.as_deref() != Some(from) || !seen.insert(to)
        })
    }

    /// Every node, a branch at a time and older ones first.
    pub fn in_order(&self) -> Vec<&Node> {
        let mut by_age: Vec<&Node> = self.nodes.values().map(|node| &**node).collect();
        by_age.sort_by_key(|node| (&node.created_at, &node.id));
        let mut children: HashMap<&str, Vec<&Node>> = HashMap::new();
        for node in &by_age {
            if let Some(parent) = &node.parent_id {
                children.entry(parent).or_default().push(node);
            }
        }
        let (mut found, mut seen) = (vec![], HashSet::new());
        let starts = self.node(&self.root_id).into_iter().chain(by_age.iter().copied().filter(|node| node.parent_id.is_none())).chain(by_age.iter().copied());
        for start in starts {
            let mut next = vec![start];
            while let Some(node) = next.pop() {
                if seen.insert(&node.id) {
                    found.push(node);
                    next.extend(children.get(node.id.as_str()).into_iter().flatten().rev());
                }
            }
        }
        found
    }

    /// The cards closest to one, which comes first. A docked note has no place of its own.
    fn near<'a>(&'a self, card: &'a Node) -> Vec<&'a Node> {
        let own = self.frame(card);
        let gap = |node: &Node| {
            let other = self.frame(node);
            let (across, down) = ((other.x - own.right()).max(own.x - other.right()), (other.y - own.bottom()).max(own.y - other.bottom()));
            across.max(0.).hypot(down.max(0.))
        };
        let mut others: Vec<&Node> = self.placed().filter(|node| node.id != card.id).collect();
        others.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
        others.truncate(NEAR);
        [card].into_iter().chain(others).collect()
    }

    /// What a card is, in one word.
    pub(super) fn kind(&self, node: &Node) -> &'static str {
        match self.json_type(&node.id) {
            _ if node.is_reaction() => "reaction",
            _ if node.is_finding() => "finding",
            _ if node.is_docked() => "margin note",
            _ if node.is_note() => "note",
            _ if !node.extension("pdf").is_null() => "pdf",
            _ if node.is_pending => "waiting question",
            _ if node.is_ask() => "answer",
            "link" => "link",
            "file" => "file",
            "group" => "group",
            _ => "document",
        }
    }
}

/// Where a page starts: which row, and which byte of its text.
#[derive(Clone, Copy, Default)]
struct Start {
    row: usize,
    byte: usize,
}

/// A cursor belongs to one state of a book and one question about it.
fn write_cursor(revision: &str, query: &str, start: Start) -> String {
    format!("{revision}.{query}.{}.{}", start.row, start.byte)
}

fn read_cursor(cursor: Option<&str>, revision: &str, query: &str) -> Result<Start, Refusal> {
    let Some(cursor) = cursor else { return Ok(Start::default()) };
    let stale = || Refusal::new("stale_cursor", "The book has changed, or this cursor is for other arguments. Read again without a cursor.");
    let mut parts = cursor.trim().split('.');
    if parts.next() != Some(revision) || parts.next() != Some(query) {
        return Err(stale());
    }
    let mut number = || parts.next().and_then(|part| part.parse().ok()).ok_or_else(stale);
    Ok(Start { row: number()?, byte: number()? })
}

/// Names the arguments that must stay the same from page to page.
fn query_of(args: &Value) -> String {
    let mut args = args.as_object().cloned().unwrap_or_default();
    args.retain(|name, _| name != "cursor" && name != "limit");
    args.sort_keys();
    short_digest([Value::from(args).to_string()])
}

/// The rows of one page and where the next page starts. `write` makes a row of at most this many bytes, from this byte of its text
/// on. It returns the row and the byte at which the rest of its text starts.
fn page<T>(items: &[T], start: Start, limit: usize, write: impl Fn(&T, usize, usize) -> (Value, Option<usize>)) -> (Vec<Value>, Option<Start>) {
    let (mut rows, mut left, mut byte) = (vec![], PAGE, start.byte);
    for (row, item) in items.iter().enumerate().skip(start.row).take(limit) {
        let (written, rest) = write(item, std::mem::take(&mut byte), left);
        let size = written.to_string().len();
        // A text that does not fit is cut only at the start of a page. In other places the row waits for the next one.
        if !rows.is_empty() && (size > left || rest.is_some()) {
            return (rows, Some(Start { row, byte: 0 }));
        }
        rows.push(written);
        if let Some(byte) = rest {
            return (rows, Some(Start { row, byte }));
        }
        left = left.saturating_sub(size);
    }
    let next = start.row + rows.len();
    let is_more = next < items.len();
    (rows, is_more.then_some(Start { row: next, byte: 0 }))
}

/// As much of a text as fits in this many bytes of JSON, from one byte on, and where the rest starts.
fn part(text: &str, from: usize, room: usize) -> (&str, Option<usize>) {
    let from = text.floor_char_boundary(from);
    let mut size = 0;
    let end = text[from..].char_indices().find(|(_, letter)| {
        size += match letter {
            '"' | '\\' | '\n' | '\r' | '\t' => 2,
            letter if (*letter as u32) < 0x20 => 6,
            letter => letter.len_utf8(),
        };
        size > room
    });
    match end {
        Some((at, _)) => (&text[from..from + at], Some(from + at)),
        None => (&text[from..], None),
    }
}

/// A card with its words.
fn body(book: &Book, node: &Node, from: usize, room: usize) -> (Value, Option<usize>) {
    let mut row = json!({ "id": node.id, "parent": node.parent_id, "title": title(node), "kind": book.kind(node), "version": version(node) });
    let origin = &node.origin;
    for (name, value) in [("on_words", &origin["selected_text"]), ("question", &origin["question"]), ("instruction", &origin["instruction"])] {
        if value.as_str().is_some_and(|text| !text.is_empty()) {
            row[name] = value.clone();
        }
    }
    if node.is_finding() {
        row["sources"] = book.sources(&node.id).into_iter().map(|source| json!({ "id": source.id, "title": source.title, "is_outdated": source.is_outdated })).collect();
    }
    let files: Vec<String> = super::assets::references(node).into_iter().collect();
    if !files.is_empty() {
        row["files"] = files.into();
    }
    if !book.nodes.get(&node.id).is_some_and(|shown| std::ptr::eq(&**shown, node)) {
        row["shown"] = false.into();
    }
    if from > 0 {
        row["from"] = from.into();
    }
    // The names of the last field take some room too.
    let (text, rest) = part(&node.markdown, from, room.saturating_sub(row.to_string().len() + 12).max(256));
    row["text"] = text.into();
    (row, rest)
}

fn limit(args: &Value) -> usize {
    args["limit"].as_u64().map_or(ROWS, |limit| limit as usize)
}

impl Book {
    /// Every node with this id: the one on the canvas first, then the ones in older versions.
    fn all_versions(&self, id: &str) -> Vec<&Node> {
        let hidden = versions::hidden_in(self.nodes.values()).into_iter().filter(|node| node.id == id);
        self.nodes.get(id).into_iter().chain(hidden).map(|node| &**node).collect()
    }
}

/// Reads a part of a book. The arguments fit the schema of the tool.
pub fn read(book: &Book, args: &Value) -> Result<Value, Refusal> {
    let find = |id: &str| book.all_versions(&clean_id(id)).into_iter().next().ok_or_else(|| Refusal::new("missing_source", format!("The book has no card {id}.")));
    let ids: Vec<&Node> = args["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(find).collect::<Result<_, _>>()?;
    let view = args["view"].as_str().unwrap_or(if ids.is_empty() { "map" } else { "body" });
    let one = || match ids[..] {
        [node] => Ok(node),
        _ => Err(Refusal::new("invalid_action", format!("View {view} takes one id."))),
    };
    let revision = book.revision();
    let query = query_of(args);
    let start = read_cursor(args["cursor"].as_str(), &revision, &query)?;
    let mut gone: Vec<String> = vec![];
    let nodes: Vec<&Node> = match view {
        "map" => {
            let [x, y, w, h] = ["x", "y", "width", "height"].map(|name| args["area"][name].as_f64().unwrap_or_default() as f32);
            let touches = |node: &Node| args["area"].is_null() || !node.is_docked() && book.frame(node).intersects(&Rect { x, y, w, h });
            let is_named = |node: &Node| ids.is_empty() || ids.iter().any(|wanted| wanted.id == node.id);
            book.in_order().into_iter().filter(|node| is_named(node) && touches(node)).collect()
        }
        "near" => book.near(one()?),
        "ancestors" => book.lineage(&one()?.id),
        "branch" => book.subtree(&one()?.id).iter().filter_map(|id| book.node(id)).collect(),
        "versions" => vec![],
        "changes" => {
            let since = args["since"].as_str().ok_or_else(|| Refusal::new("invalid_action", "View changes needs since, the revision that you know."))?;
            let changed = book.changed_since(&clean_id(since)).ok_or_else(|| Refusal::new("stale_cursor", "That state is not known any more. Read the map again."))?;
            gone = changed.iter().filter(|id| book.node(id).is_none()).cloned().collect();
            book.in_order().into_iter().filter(|node| changed.contains(&node.id)).collect()
        }
        _ if ids.is_empty() => return Err(Refusal::new("invalid_action", format!("View {view} needs ids."))),
        _ => ids.clone(),
    };
    let is_map = matches!(view, "map" | "near" | "changes");
    let (rows, next, total) = if view == "versions" {
        if ids.is_empty() {
            return Err(Refusal::new("invalid_action", "View versions needs ids."));
        }
        let versions: Vec<&Node> = ids.iter().flat_map(|node| book.versions(&node.id)).collect();
        let (rows, next) = page(&versions, start, limit(args), |node, from, room| {
            let (mut row, rest) = body(book, node, from, room);
            row["created_at"] = node.created_at.clone().into();
            (row, rest)
        });
        (rows, next, versions.len())
    } else if let Some(wanted) = args["version"].as_str() {
        let card = one()?;
        let found = book.all_versions(&card.id).into_iter().find(|node| version(node) == clean_id(wanted));
        let found = found.ok_or_else(|| Refusal::new("missing_source", format!("Card {} has no version {wanted}.", card.id)))?;
        let (rows, next) = page(&[found], start, 1, |node, from, room| body(book, node, from, room));
        (rows, next, 1)
    } else {
        let (rows, next) = page(&nodes, start, limit(args), |node, from, room| {
            if is_map {
                let frame = book.frame(node);
                let [x, y, width, height] = [frame.x, frame.y, frame.w, frame.h].map(|number| number.round() as i64);
                return (json!([node.id, node.parent_id, title(node), book.kind(node), x, y, width, height, node.collapsed]), None);
            }
            body(book, node, from, room)
        });
        (rows, next, nodes.len())
    };
    let shown: HashSet<&str> = rows.iter().filter_map(|row| if is_map { row[0].as_str() } else { row["id"].as_str() }).collect();
    let touches = |edge: &&Value| ["fromNode", "toNode"].iter().any(|end| edge[end].as_str().is_some_and(|id| shown.contains(id)));
    let links: Vec<Value> = book.references().filter(touches).map(|edge| json!([edge["id"], edge["fromNode"], edge["toNode"], edge["label"]])).collect();
    let mut result = json!({ "book": book.id, "title": book.title, "revision": revision, "total": total });
    if is_map {
        result["columns"] = json!(COLUMNS);
    }
    result["rows"] = rows.into();
    if !gone.is_empty() {
        result["gone"] = gone.into();
    }
    if !links.is_empty() {
        result["links"] = links.into();
    }
    if let Some(next) = next {
        result["cursor"] = write_cursor(&revision, &query, next).into();
    }
    Ok(result)
}

/// What there is to know about a file of a card without the file itself: what it is, and for a PDF the words of one page. Only a file
/// that the card itself shows counts, so no name in a text leads anywhere else.
pub fn asset(book: &Book, args: &Value) -> Result<Value, Refusal> {
    let text = |name: &str| args[name].as_str().map(clean_id).unwrap_or_default();
    let (id, name) = (text("id"), text("name"));
    let versions = book.all_versions(&id);
    let node = versions.iter().find(|node| super::assets::references(node).contains(&name)).ok_or_else(|| Refusal::new("missing_source", format!("Card {id} has no file {name}.")))?;
    let mut found = json!({ "book": book.id, "id": node.id, "name": name, "media_type": super::assets::content_type(&name) });
    let pdf = node.extension("pdf");
    if pdf["source"]["asset"] == name.as_str() {
        let number = args["page"].as_u64().unwrap_or(1);
        let pages = pdf["pages"].as_array().map_or(&[][..], Vec::as_slice);
        let page = pages.iter().find(|page| page["n"].as_u64() == Some(number)).ok_or_else(|| Refusal::new("missing_source", format!("The PDF has {} pages, and no page {number}.", pages.len())))?;
        (found["page"], found["pages"], found["draw"]) = (number.into(), pages.len().into(), page.clone());
        // The lines belong to the text that came with the PDF. A model may have written another one since.
        if pdf["converted"] != true && pdf["converting"] != true {
            let units: Vec<u16> = node.markdown.encode_utf16().collect();
            let place = |line: &Value, name: &str| line[name].as_u64().unwrap_or_default() as usize;
            let lines = pdf["lines"].as_array().into_iter().flatten().filter(|line| line["p"].as_u64() == Some(number));
            let lines = lines.filter_map(|line| units.get(place(line, "s")..place(line, "e"))).map(String::from_utf16_lossy);
            found["text"] = lines.collect::<Vec<_>>().join("\n").into();
        }
    }
    Ok(found)
}

/// One page of a list that is not part of a book, such as the list of all books.
pub fn list(rows: Vec<Value>, args: &Value) -> Result<Value, Refusal> {
    let (revision, query) = (short_digest(rows.iter().map(Value::to_string)), query_of(args));
    let start = read_cursor(args["cursor"].as_str(), &revision, &query)?;
    let (shown, next) = page(&rows, start, limit(args), |row, _, _| (row.clone(), None));
    let mut result = json!({ "total": rows.len(), "rows": shown });
    if let Some(next) = next {
        result["cursor"] = write_cursor(&revision, &query, next).into();
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
