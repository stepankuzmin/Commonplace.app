//! Finds documents by words: which match, in which order, and the part of the text to show.

pub use crate::book::search::words;
use crate::book::{Document, search::{lowercase, score}, shorten};

const MOST_FOUND: usize = 12;

/// Whether every word is in the text, for the names of commands.
pub fn has_all(words: &[String], text: &str) -> bool {
    let text = lowercase(text);
    words.iter().all(|word| text.contains(word))
}

fn origin<'a>(document: &'a Document, name: &str) -> &'a str {
    document.origin[name].as_str().unwrap_or_default()
}

/// The best matches among documents and their texts, which are from old to new. Of equal matches the newest comes first.
pub fn find<'a>(words: &[String], documents: impl DoubleEndedIterator<Item = (&'a Document, &'a str)>) -> Vec<&'a str> {
    let mut found: Vec<(u32, &str)> = documents.rev().filter_map(|(document, text)| Some((score(words, document, text)?, document.id.as_str()))).collect();
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().take(MOST_FOUND).map(|(_, id)| id).collect()
}

/// Splits a text into parts. The parts that match a word are true.
fn mark(words: &[String], text: &str) -> Vec<(String, bool)> {
    let small = lowercase(text);
    let (mut parts, mut at) = (vec![], 0);
    while at < text.len() {
        let next = words.iter().filter_map(|word| small[at..].find(word.as_str()).map(|from| (at + from, word.len()))).min_by_key(|(from, _)| *from);
        let (from, length) = next.unwrap_or((text.len(), 0));
        parts.extend((from > at).then(|| (text[at..from].to_string(), false)));
        parts.extend((length > 0).then(|| (text[from..from + length].to_string(), true)));
        at = from + length;
    }
    parts
}

/// One line that shows why a document matches: the text around the first word that is in it, or what was asked.
pub fn snippet(words: &[String], document: &Document, text: &str) -> Vec<(String, bool)> {
    let small = lowercase(text);
    if let Some(at) = words.iter().find_map(|word| small.find(word.as_str())) {
        let start = text[..at].char_indices().rev().nth(33).map_or(0, |(start, _)| start);
        let part: String = text[start..].chars().take(120).collect();
        return mark(words, &format!("{}{part}", if start > 0 { "…" } else { "" }));
    }
    let (quote, question) = (origin(document, "selected_text"), origin(document, "question"));
    if !quote.is_empty() {
        let mut parts = mark(words, &shorten(quote, 90));
        parts.insert(0, ("“".into(), false));
        parts.push(("”".into(), false));
        return parts;
    }
    if question.is_empty() { vec![(shorten(text, 100), false)] } else { mark(words, &shorten(question, 100)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Ask, Canvas, New};

    fn canvas() -> Canvas {
        let mut canvas = Canvas::new("Waves on water", "", None);
        let root = canvas.root_id.clone();
        let ask = |id: &str, quote: &str, question: &str| Ask { document_id: id.into(), parent_id: Some(root.clone()), selected_text: quote.into(), question: question.into(), ..Default::default() };
        canvas.ask(ask("a", "the crest of water waves", "Why?"), "now").unwrap();
        canvas.create(New { id: "b".into(), parent_id: Some(root.clone()), title: Some("Shallow Water".into()), markdown: "x".into(), ..Default::default() }, "now").unwrap();
        canvas.create(New { id: "c".into(), parent_id: Some(root), title: Some("Wind".into()), markdown: "x".into(), ..Default::default() }, "now").unwrap();
        canvas
    }

    fn titles(query: &str) -> Vec<String> {
        let canvas = canvas();
        let documents: Vec<(&Document, &str)> = canvas.documents.values().map(|document| (&**document, if document.title == "Wind" { "Wind makes water move" } else { "" })).collect();
        find(&words(query), documents.into_iter()).into_iter().map(|id| canvas.documents[id].title.clone()).collect()
    }

    #[test]
    fn titles_come_before_questions_and_questions_before_texts() {
        assert_eq!(titles("WATER"), ["Shallow Water", "Waves on water", "Why?", "Wind"]);
        assert_eq!(titles("water w"), ["Waves on water", "Shallow Water", "Why?", "Wind"], "a title that starts with a word wins");
        assert_eq!(titles("water nothing"), Vec::<String>::new());
        assert_eq!(titles(" "), ["Wind", "Shallow Water", "Why?", "Waves on water"], "without words, the newest comes first");
    }

    #[test]
    fn a_match_deep_in_a_text_is_shown_with_what_stands_around_it() {
        let canvas = canvas();
        let text = format!("{} İstanbul has WATER and water.", "long ".repeat(20).trim_end());
        let parts = snippet(&words("water"), &canvas.documents["b"], &text);
        assert_eq!(parts[0], ("… long long long long İstanbul has ".to_string(), false));
        assert_eq!(parts[1..], [("WATER".to_string(), true), (" and ".into(), false), ("water".into(), true), (".".into(), false)]);
        let quoted: String = snippet(&words("crest"), &canvas.documents["a"], "").into_iter().map(|(part, _)| part).collect();
        assert_eq!(quoted, "“the crest of water waves”");
    }
}
