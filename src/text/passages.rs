//! Finds the passages again that questions and notes are about, after the text around them has changed.

use super::markdown::{ParsedText, parse_document};
use crate::book::{Document, blocks};
use serde_json::{Value, json};
use std::ops::Range;

/// The only place of a passage in a text.
fn only(text: &str, passage: &str) -> Option<Range<usize>> {
    let start = text.find(passage).filter(|_| !passage.is_empty())?;
    let next = start + passage.chars().next().map_or(1, char::len_utf8);
    (!text[next..].contains(passage)).then_some(start..start + passage.len())
}

/// Where a passage of the old text is in the new one. A new answer must have it exactly once. After a change by hand it is also
/// clear which one is meant when everything before it or everything after it is the same.
fn follow(old: &str, passage: Range<usize>, new: &str, is_by_hand: bool) -> Option<Range<usize>> {
    let (above, below) = (&old[..passage.end], &old[passage.start..]);
    if old == new || is_by_hand && new.starts_with(above) {
        return Some(passage);
    }
    if is_by_hand && new.ends_with(below) {
        let start = new.len() - below.len();
        return Some(start..start + passage.len());
    }
    only(new, &old[passage])
}

/// Finds a block with the same source. A new answer gives its blocks new ids.
fn follow_block(anchor: &Value, old: &str, new: &str) -> Option<Value> {
    let id = anchor["block_id"].as_str()?;
    let (_, source) = blocks::sources(old).into_iter().find(|(known, _)| known == id)?;
    let same: Vec<String> = blocks::sources(new).into_iter().filter(|(_, other)| *other == source).map(|(id, _)| id).collect();
    let id = match same.as_slice() {
        [only] => only,
        same => same.iter().find(|same| *same == id)?,
    };
    Some(json!({ "block": { "block_id": id, "selected_text": anchor["selected_text"] } }))
}

/// Finds where passages of `before` are in `now`. Each passage is what a document says about its place: its `origin`.
/// It reads both texts, and formulas have their words only on another thread than the main one.
pub fn find_again(before: Option<&Document>, now: &Document, origins: &[&Value]) -> Vec<Option<Value>> {
    // Pictures change no places in a text.
    let parse = |document: &Document| parse_document(document, &Default::default());
    let (old, new) = (before.map(parse), parse(now));
    let write = |range: Range<usize>| json!({ "offset_start": new.place_in_file(range.start), "offset_end": new.place_in_file(range.end) });
    let place = |old: &ParsedText, anchor: &Value| {
        let offset = |name: &str| anchor[name].as_f64().map(|offset| offset as usize);
        let range = old.passage_from_file(offset("offset_start")?..offset("offset_end")?);
        let words = old.text[range.clone()].trim();
        let start = range.start + old.text[range.clone()].find(words)?;
        (!words.is_empty()).then_some(start..start + words.len())
    };
    let find = |origin: &&Value| {
        let anchor = &origin["anchor"];
        if anchor["block"].is_object() {
            return follow_block(&anchor["block"], &before?.markdown, &now.markdown);
        }
        let known = old.as_ref().and_then(|old| Some((old, place(old, anchor)?)));
        let found = match known {
            Some((old, passage)) => follow(&old.text, passage, &new.text, now.is_edited()),
            None => only(&new.text, origin["selected_text"].as_str()?.trim()),
        };
        found.map(write)
    };
    origins.iter().map(find).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Canvas;

    fn document(markdown: &str, is_by_hand: bool) -> Document {
        let mut canvas = Canvas::new("t", markdown, None);
        let root = canvas.root_id.clone();
        canvas.set_extension(&root, "answer", json!({ "edited": is_by_hand }));
        canvas.documents[0].as_ref().clone()
    }

    /// What `passage` of the old text is in the new one.
    fn found(old: &str, passage: &str, new: &str, is_by_hand: bool) -> Option<String> {
        let (old, new) = (document(old, false), document(new, is_by_hand));
        let parsed = parse_document(&old, &Default::default());
        let start = parsed.text.rfind(passage).unwrap();
        let origin = json!({ "selected_text": passage, "anchor": { "offset_start": parsed.place_in_file(start), "offset_end": parsed.place_in_file(start + passage.len()) } });
        let anchor = find_again(Some(&old), &new, &[&origin]).remove(0)?;
        let parsed = parse_document(&new, &Default::default());
        let range = parsed.passage_from_file(anchor["offset_start"].as_u64()? as usize..anchor["offset_end"].as_u64()? as usize);
        Some(format!("{}|{}", &parsed.text[..range.start], &parsed.text[range]))
    }

    #[test]
    fn a_new_answer_must_have_the_passage_exactly_once() {
        let old = "Rabbits 👩 dig **deep holes** here.";
        assert_eq!(found(old, "deep holes", "They dig 漢 *deep* holes too.", false).as_deref(), Some("They dig 漢 |deep holes"));
        assert_eq!(found(old, "deep holes", "They sleep.", false), None);
        assert_eq!(found(old, "Rabbits", "Rabbits dig. Rabbits run.", false), None);
        assert_eq!(found("aba", "aba", "ababa", false), None, "the two places overlap");
        assert_eq!(found("a b a", "a", "a b a", false).as_deref(), Some("a b |a"), "nothing has changed");
    }

    #[test]
    fn a_change_by_hand_elsewhere_moves_the_passage() {
        assert_eq!(found("one two one", "one", "one 2 one", true).as_deref(), Some("one 2 |one"));
        assert_eq!(found("two one", "two", "two two", true).as_deref(), Some("|two"));
        assert_eq!(found("one two", "two", "one 2", true), None);
    }

    #[test]
    fn a_passage_without_a_place_is_looked_for_by_its_words() {
        let origin = |words: &str| json!({ "selected_text": words, "anchor": null });
        let found = find_again(None, &document("one two two", false), &[&origin("one"), &origin("two"), &json!({})]);
        assert_eq!(found, [Some(json!({ "offset_start": 0, "offset_end": 3 })), None, None]);
    }

    #[test]
    fn a_diagram_is_the_same_when_its_source_is() {
        let origin = json!({ "anchor": { "block": { "block_id": "ab12", "selected_text": "x" } } });
        let find = |new: &str| find_again(Some(&document("```mermaid id=ab12\ngraph\n```", false)), &document(new, false), &[&origin]).remove(0).map(|anchor| anchor["block"]["block_id"].clone());
        assert_eq!(find("Words.\n```mermaid id=cd34\ngraph\n```"), Some(json!("cd34")));
        assert_eq!(find("```mermaid id=ab12\ngraph\n```\n```mermaid id=cd34\ngraph\n```"), Some(json!("ab12")));
        assert_eq!((find("```mermaid id=ab12\nother\n```"), find("```mermaid id=ef56\ngraph\n```\n```mermaid id=cd34\ngraph\n```")), (None, None));
    }
}
