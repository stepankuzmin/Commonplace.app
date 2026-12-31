//! What an agent sees of a canvas: where the cards are, what is in them, and how they are connected. It gets one page at a time.

use super::{
    Canvas, Document,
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
/// The most bytes of what a person said about a card that each of its rows repeats. Longer words go on from page to page like the text.
const ABOUT: usize = PAGE / 4;
/// How many cards are near one.
const NEAR: usize = 8;

/// The names of the values in each row of a map.
const COLUMNS: [&str; 9] = ["id", "parent", "title", "kind", "x", "y", "width", "height", "collapsed"];

pub(super) fn short_digest(parts: impl IntoIterator<Item = impl AsRef<[u8]>>) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        // The length keeps the end of one part from counting as the start of the next.
        digest.update((part.as_ref().len() as u64).to_le_bytes());
        digest.update(part);
    }
    digest.finalize()[..6].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Names the words of a document as they are now. Another text, title or question gets another name.
pub fn version(document: &Document) -> String {
    // The text of an answer that is still being written is no version yet.
    let text = if document.is_pending { "" } else { &document.markdown };
    // Where the selected words are in the text above follows from the words. The app finds that by itself, also a moment later.
    let mut origin = document.origin.clone();
    if let Some(origin) = origin.as_object_mut().filter(|origin| origin.get("anchor").is_some_and(|anchor| anchor["pdf"].is_null() && anchor["block"].is_null())) {
        origin.shift_remove("anchor");
    }
    short_digest([document.title.as_str(), text, &origin.to_string()])
}

/// Names the words of a document together with everything about its place and how it is shown.
pub(super) fn state(document: &Document) -> String {
    short_digest([version(document), arrangement(document), format!("{} {} {}", document.is_pending, document.history.count(), document.extension("learn"))])
}

/// Names where a document is and how it is shown, without its words.
pub(super) fn arrangement(document: &Document) -> String {
    // A file has only whole numbers, and a docked note has no place of its own.
    let rounded = |(a, b): (f64, f64)| (a.round() as i64, b.round() as i64);
    let place = (!document.is_docked()).then(|| (rounded(document.position), document.size.map(rounded)));
    let mut shown = ["pin", "collapse_stack"].map(|name| document.extension("canvas")[name].to_string()).to_vec();
    // Only then, so that the canvases from before keep their names.
    shown.extend(document.has_fixed_height().then(|| "fixed height".to_string()));
    short_digest([format!("{place:?} {} {} {} {:?} {} {shown:?}", document.collapsed, document.is_docked(), document.is_reaction(), document.parent_id, document.font_scale)])
}

fn title(document: &Document) -> &str {
    if document.title.is_empty() { "Untitled" } else { &document.title }
}

impl Canvas {
    /// Names everything that a canvas says and where it is. The same canvas has the same name in every process.
    pub fn revision(&self) -> String {
        let documents = self.documents.values().map(|document| document.id.clone() + &state(document));
        let links = self.references().map(Value::to_string);
        short_digest([self.title.clone()].into_iter().chain(documents).chain(links))
    }

    /// The connections between cards in the canvas that say nothing about parents.
    pub fn references(&self) -> impl Iterator<Item = &Value> {
        let mut seen = HashSet::new();
        self.edges().filter(move |edge| {
            let (from, to) = (edge["fromNode"].as_str().unwrap_or_default(), edge["toNode"].as_str().unwrap_or_default());
            let (Some(_), Some(child)) = (self.document(from), self.document(to)) else { return false };
            // The first connection to a card from its parent is what makes it the parent.
            is_reference(edge) || child.parent_id.as_deref() != Some(from) || !seen.insert(to)
        })
    }

    /// Every document, a branch at a time and older ones first.
    pub fn in_order(&self) -> Vec<&Document> {
        let mut by_age: Vec<&Document> = self.documents.values().map(|document| &**document).collect();
        by_age.sort_by_key(|document| (&document.created_at, &document.id));
        let mut children: HashMap<&str, Vec<&Document>> = HashMap::new();
        for document in &by_age {
            if let Some(parent) = &document.parent_id {
                children.entry(parent).or_default().push(document);
            }
        }
        let (mut found, mut seen) = (vec![], HashSet::new());
        let starts = self.document(&self.root_id).into_iter().chain(by_age.iter().copied().filter(|document| document.parent_id.is_none())).chain(by_age.iter().copied());
        for start in starts {
            let mut next = vec![start];
            while let Some(document) = next.pop() {
                if seen.insert(&document.id) {
                    found.push(document);
                    next.extend(children.get(document.id.as_str()).into_iter().flatten().rev());
                }
            }
        }
        found
    }

    /// The cards closest to one, which comes first. A docked note has no place of its own.
    fn near<'a>(&'a self, card: &'a Document) -> Vec<&'a Document> {
        let own = self.frame(card);
        let gap = |document: &Document| {
            let other = self.frame(document);
            let (across, down) = ((other.x - own.right()).max(own.x - other.right()), (other.y - own.bottom()).max(own.y - other.bottom()));
            across.max(0.).hypot(down.max(0.))
        };
        let mut others: Vec<&Document> = self.placed().filter(|document| document.id != card.id).collect();
        others.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
        others.truncate(NEAR);
        [card].into_iter().chain(others).collect()
    }

    /// What a card is, in one word.
    pub(super) fn kind(&self, document: &Document) -> &'static str {
        match self.json_type(&document.id) {
            _ if document.is_reaction() => "reaction",
            _ if document.is_finding() => "finding",
            _ if document.is_docked() => "margin note",
            _ if document.is_note() => "note",
            _ if !document.extension("pdf").is_null() => "pdf",
            _ if document.is_pending => "waiting question",
            _ if document.is_ask() => "answer",
            "link" => "link",
            "file" => "file",
            "group" => "group",
            _ => "document",
        }
    }
}

/// Where a page starts: which row and which byte of its words, how many removed cards were named, and which connections of the rows
/// from `first` to `end` are still to come, from `link` on. No connections wait while `link` is 0.
#[derive(Clone, Copy, Default)]
struct Start {
    row: usize,
    byte: usize,
    gone: usize,
    first: usize,
    end: usize,
    link: usize,
}

/// A cursor belongs to one state of a canvas and one question about it.
fn write_cursor(revision: &str, query: &str, start: Start) -> String {
    let Start { row, byte, gone, first, end, link } = start;
    format!("{revision}.{query}.{row}.{byte}.{gone}.{first}.{end}.{link}")
}

fn read_cursor(cursor: Option<&str>, revision: &str, query: &str) -> Result<Start, Refusal> {
    let Some(cursor) = cursor else { return Ok(Start::default()) };
    let stale = || Refusal::new("stale_cursor", "The canvas has changed, or this cursor is for other arguments. Read again without a cursor.");
    let mut parts = cursor.trim().split('.');
    if parts.next() != Some(revision) || parts.next() != Some(query) {
        return Err(stale());
    }
    let mut number = || parts.next().and_then(|part| part.parse().ok()).ok_or_else(stale);
    Ok(Start { row: number()?, byte: number()?, gone: number()?, first: number()?, end: number()?, link: number()? })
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
        // The comma between two rows counts too.
        let size = written.to_string().len() + 1;
        // A text that does not fit is cut only at the start of a page. In other places the row waits for the next one.
        if !rows.is_empty() && (size > left || rest.is_some()) {
            return (rows, Some(Start { row, ..Start::default() }));
        }
        rows.push(written);
        if let Some(byte) = rest {
            return (rows, Some(Start { row, byte, ..Start::default() }));
        }
        left = left.saturating_sub(size);
    }
    let next = start.row + rows.len();
    let is_more = next < items.len();
    (rows, is_more.then_some(Start { row: next, ..Start::default() }))
}

/// As much of a list beside the rows as fits in a page, from one entry on, and where the rest starts.
fn chunk(items: &[Value], from: usize) -> (Vec<Value>, Option<usize>) {
    let (chunk, next) = page(items, Start { row: from, ..Start::default() }, usize::MAX, |item, _, _| (item.clone(), None));
    (chunk, next.map(|next| next.row))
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

/// A card with its words, from one byte on. Long words about it count as the start of its text.
fn body(canvas: &Canvas, document: &Document, from: usize, room: usize) -> (Value, Option<usize>) {
    let mut row = json!({ "id": document.id, "parent": document.parent_id, "title": title(document), "kind": canvas.kind(document), "version": version(document) });
    let origin = &document.origin;
    let mut about: Vec<(&str, &str)> = [("on_words", "selected_text"), ("question", "question"), ("instruction", "instruction")]
        .into_iter()
        .filter_map(|(name, key)| Some((name, origin[key].as_str().filter(|text| !text.is_empty())?)))
        .collect();
    if about.iter().map(|(_, text)| text.len()).sum::<usize>() <= ABOUT {
        for (name, text) in about.drain(..) {
            row[name] = text.into();
        }
    }
    if document.is_finding() {
        row["sources"] = canvas.sources(&document.id).into_iter().map(|source| json!({ "id": source.id, "title": source.title, "is_outdated": source.is_outdated })).collect();
    }
    let files: Vec<String> = super::assets::references(document).into_iter().collect();
    if !files.is_empty() {
        row["files"] = files.into();
    }
    if !canvas.documents.get(&document.id).is_some_and(|shown| std::ptr::eq(&**shown, document)) {
        row["shown"] = false.into();
    }
    // Where the words that are next start, counted from the first of the long words about the card.
    let (mut base, mut is_started) = (0, false);
    for (name, text) in about {
        if from < base + text.len() {
            let left = room.saturating_sub(row.to_string().len() + 2 * name.len() + 20);
            if is_started && left < 64 {
                return (row, Some(base));
            }
            if from > base {
                row[format!("{name}_from")] = (from - base).into();
            }
            let (piece, rest) = part(text, from.saturating_sub(base), left.max(256));
            row[name] = piece.into();
            if let Some(rest) = rest {
                return (row, Some(base + rest));
            }
            is_started = true;
        }
        base += text.len();
    }
    // The names of the last field take some room too.
    let left = room.saturating_sub(row.to_string().len() + 12);
    if is_started && left < 64 {
        return (row, Some(base));
    }
    let from = from.saturating_sub(base);
    if from > 0 {
        row["from"] = from.into();
    }
    let (text, rest) = part(&document.markdown, from, left.max(256));
    row["text"] = text.into();
    (row, rest.map(|rest| base + rest))
}

fn limit(args: &Value) -> usize {
    args["limit"].as_u64().map_or(ROWS, |limit| limit as usize)
}

impl Canvas {
    /// Every document with this id: the one in the canvas first, then the ones in older versions.
    fn all_versions(&self, id: &str) -> Vec<&Document> {
        let hidden = versions::hidden_in(self.documents.values()).into_iter().filter(|document| document.id == id);
        self.documents.get(id).into_iter().chain(hidden).map(|document| &**document).collect()
    }
}

/// Reads a part of a canvas. The arguments fit the schema of the tool.
pub fn read(canvas: &Canvas, args: &Value) -> Result<Value, Refusal> {
    let find = |id: &str| canvas.all_versions(&clean_id(id)).into_iter().next().ok_or_else(|| Refusal::new("missing_source", format!("The canvas has no card {id}.")));
    let ids: Vec<&Document> = args["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(find).collect::<Result<_, _>>()?;
    let view = args["view"].as_str().unwrap_or(if ids.is_empty() { "map" } else { "body" });
    let one = || match ids[..] {
        [document] => Ok(document),
        _ => Err(Refusal::new("invalid_action", format!("View {view} takes one id."))),
    };
    let is_map = matches!(view, "map" | "near" | "changes");
    if is_map && args["version"].is_string() {
        return Err(Refusal::new("invalid_action", format!("View {view} takes no version. Read it with view body.")));
    }
    let revision = canvas.revision();
    let query = query_of(args);
    let start = read_cursor(args["cursor"].as_str(), &revision, &query)?;
    let mut gone: Vec<String> = vec![];
    let documents: Vec<&Document> = match view {
        "map" => {
            let [x, y, w, h] = ["x", "y", "width", "height"].map(|name| args["area"][name].as_f64().unwrap_or_default() as f32);
            let touches = |document: &Document| args["area"].is_null() || !document.is_docked() && canvas.frame(document).intersects(&Rect { x, y, w, h });
            let is_named = |document: &Document| ids.is_empty() || ids.iter().any(|wanted| wanted.id == document.id);
            canvas.in_order().into_iter().filter(|document| is_named(document) && touches(document)).collect()
        }
        "near" => canvas.near(one()?),
        "ancestors" => canvas.trail(&one()?.id),
        "branch" => canvas.branch(&one()?.id).iter().filter_map(|id| canvas.document(id)).collect(),
        "versions" => vec![],
        "changes" => {
            let since = args["since"].as_str().ok_or_else(|| Refusal::new("invalid_action", "View changes needs since, the revision that you know."))?;
            let changed = canvas.changed_since(&clean_id(since)).ok_or_else(|| Refusal::new("stale_cursor", "That state is not known any more. Read the map again."))?;
            gone = changed.iter().filter(|id| canvas.document(id).is_none()).cloned().collect();
            canvas.in_order().into_iter().filter(|document| changed.contains(&document.id)).collect()
        }
        _ if ids.is_empty() => return Err(Refusal::new("invalid_action", format!("View {view} needs ids."))),
        _ => ids.clone(),
    };
    // After connections that did not fit, a page has only more of them.
    let count = if start.link > 0 { 0 } else { limit(args) };
    let (rows, next, listed) = if view == "versions" {
        if ids.is_empty() {
            return Err(Refusal::new("invalid_action", "View versions needs ids."));
        }
        let versions: Vec<&Document> = ids.iter().flat_map(|document| canvas.versions(&document.id)).collect();
        let (rows, next) = page(&versions, start, count, |document, from, room| {
            let (mut row, rest) = body(canvas, document, from, room);
            row["created_at"] = document.created_at.clone().into();
            (row, rest)
        });
        (rows, next, versions.iter().map(|document| document.id.as_str()).collect::<Vec<_>>())
    } else if let Some(wanted) = args["version"].as_str() {
        let card = one()?;
        let found = canvas.all_versions(&card.id).into_iter().find(|document| version(document) == clean_id(wanted));
        let found = found.ok_or_else(|| Refusal::new("missing_source", format!("Card {} has no version {wanted}.", card.id)))?;
        let (rows, next) = page(&[found], start, count.min(1), |document, from, room| body(canvas, document, from, room));
        (rows, next, vec![found.id.as_str()])
    } else {
        let (rows, next) = page(&documents, start, count, |document, from, room| {
            if is_map {
                let frame = canvas.frame(document);
                let [x, y, width, height] = [frame.x, frame.y, frame.w, frame.h].map(|number| number.round() as i64);
                return (json!([document.id, document.parent_id, title(document), canvas.kind(document), x, y, width, height, document.collapsed]), None);
            }
            body(canvas, document, from, room)
        });
        (rows, next, documents.iter().map(|document| document.id.as_str()).collect())
    };
    let total = listed.len();
    // Where the next rows start. A page that had only connections stays where it is.
    let mut after = match next {
        _ if start.link > 0 => Start { link: 0, ..start },
        Some(next) => next,
        None => Start { row: total, ..Start::default() },
    };
    let (first, end) = if start.link > 0 { (start.first, start.end) } else { (start.row, start.row + rows.len()) };
    let shown: HashSet<&str> = listed.iter().take(end).skip(first).copied().collect();
    let touches = |edge: &&Value| ["fromNode", "toNode"].iter().any(|end| edge[end].as_str().is_some_and(|id| shown.contains(id)));
    let links: Vec<Value> = canvas.references().filter(touches).map(|edge| json!([edge["id"], edge["fromNode"], edge["toNode"], edge["label"]])).collect();
    let (links, more_links) = chunk(&links, start.link);
    if let Some(link) = more_links {
        (after.first, after.end, after.link) = (first, end, link);
    }
    // Removed cards that fit in one page are on every page. More of them go on from page to page.
    let gone: Vec<Value> = gone.into_iter().map(Value::from).collect();
    let (gone, more_gone) = chunk(&gone, start.gone);
    after.gone = more_gone.unwrap_or(if start.gone > 0 { usize::MAX } else { 0 });
    let mut result = json!({ "canvas": canvas.id, "title": canvas.title, "revision": revision, "total": total });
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
    if after.row < total || after.link > 0 || more_gone.is_some() {
        result["cursor"] = write_cursor(&revision, &query, after).into();
    }
    Ok(result)
}

/// What there is to know about a file of a card without the file itself: what it is, and for a PDF the words of one page. Only a file
/// that the card itself shows counts, so no name in a text leads anywhere else.
pub fn asset(canvas: &Canvas, args: &Value) -> Result<Value, Refusal> {
    let text = |name: &str| args[name].as_str().map(clean_id).unwrap_or_default();
    let (id, name) = (text("id"), text("name"));
    let versions = canvas.all_versions(&id);
    let document = versions.iter().find(|document| super::assets::references(document).contains(&name)).ok_or_else(|| Refusal::new("missing_source", format!("Card {id} has no file {name}.")))?;
    let mut found = json!({ "canvas": canvas.id, "id": document.id, "name": name, "media_type": super::assets::content_type(&name) });
    let pdf = document.extension("pdf");
    if pdf["source"]["asset"] == name.as_str() {
        let number = args["page"].as_u64().unwrap_or(1);
        let pages = pdf["pages"].as_array().map_or(&[][..], Vec::as_slice);
        let page = pages.iter().find(|page| page["n"].as_u64() == Some(number)).ok_or_else(|| Refusal::new("missing_source", format!("The PDF has {} pages, and no page {number}.", pages.len())))?;
        (found["page"], found["pages"], found["draw"]) = (number.into(), pages.len().into(), page.clone());
        // The lines belong to the text that came with the PDF. A model may have written another one since.
        if pdf["converted"] != true && pdf["converting"] != true {
            let units: Vec<u16> = document.markdown.encode_utf16().collect();
            let place = |line: &Value, name: &str| line[name].as_u64().unwrap_or_default() as usize;
            let lines = pdf["lines"].as_array().into_iter().flatten().filter(|line| line["p"].as_u64() == Some(number));
            let lines = lines.filter_map(|line| units.get(place(line, "s")..place(line, "e"))).map(String::from_utf16_lossy);
            found["text"] = lines.collect::<Vec<_>>().join("\n").into();
        }
    }
    Ok(found)
}

/// One page of a list that is not part of a canvas, such as the list of all canvases.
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
