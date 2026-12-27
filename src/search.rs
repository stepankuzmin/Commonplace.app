//! Finds documents by words: which match, in which order, and the part of the text to show. The original's rules, from its src/ui/palette.js.

use crate::hole::{Node, shorten};

const MOST_FOUND: usize = 12;

/// Small letters, each as long as the letter it stands for, so that a place in the result is the same place in the text.
fn lowercase(text: &str) -> String {
    let small = |letter: char| {
        let mut small = letter.to_lowercase();
        small.next().filter(|first| small.next().is_none() && first.len_utf8() == letter.len_utf8()).unwrap_or(letter)
    };
    text.chars().map(small).collect()
}

pub fn words(query: &str) -> Vec<String> {
    lowercase(query).split_whitespace().map(str::to_string).collect()
}

/// Whether every word is in the text, for the names of commands.
pub fn has_all(words: &[String], text: &str) -> bool {
    let text = lowercase(text);
    words.iter().all(|word| text.contains(word))
}

fn origin<'a>(node: &'a Node, name: &str) -> &'a str {
    node.origin[name].as_str().unwrap_or_default()
}

/// How well a document matches. A word in the title counts more than one in the question, and that more than one in the text.
fn score(words: &[String], node: &Node, text: &str) -> Option<u32> {
    if words.is_empty() {
        return Some(0);
    }
    let title = lowercase(&node.title);
    let asked = lowercase(&format!("{} {}", origin(node, "selected_text"), origin(node, "question")));
    let text = lowercase(text);
    words.iter().try_fold(0, |sum, word| {
        let points = match title.find(word) {
            Some(0) => 40,
            Some(_) => 30,
            None if asked.contains(word) => 15,
            None if text.contains(word) => 5,
            None => return None,
        };
        Some(sum + points)
    })
}

/// The best matches among documents and their texts, which are from old to new. Of equal matches the newest comes first.
pub fn find<'a>(words: &[String], documents: impl DoubleEndedIterator<Item = (&'a Node, &'a str)>) -> Vec<&'a str> {
    let mut found: Vec<(u32, &str)> = documents.rev().filter_map(|(node, text)| Some((score(words, node, text)?, node.id.as_str()))).collect();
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
pub fn snippet(words: &[String], node: &Node, text: &str) -> Vec<(String, bool)> {
    let small = lowercase(text);
    if let Some(at) = words.iter().find_map(|word| small.find(word.as_str())) {
        let start = text[..at].char_indices().rev().nth(33).map_or(0, |(start, _)| start);
        let part: String = text[start..].chars().take(120).collect();
        return mark(words, &format!("{}{part}", if start > 0 { "…" } else { "" }));
    }
    let (quote, question) = (origin(node, "selected_text"), origin(node, "question"));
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
    use crate::hole::{Ask, Hole, New};

    fn hole() -> Hole {
        let mut hole = Hole::new("Waves on water", "", None);
        let root = hole.root_id.clone();
        let ask = |id: &str, quote: &str, question: &str| Ask { node_id: id.into(), parent_id: Some(root.clone()), selected_text: quote.into(), question: question.into(), ..Default::default() };
        hole.ask(ask("a", "the crest of water waves", "Why?"), "now").unwrap();
        hole.create(New { id: "b".into(), parent_id: Some(root.clone()), title: Some("Shallow Water".into()), markdown: "x".into(), ..Default::default() }, "now").unwrap();
        hole.create(New { id: "c".into(), parent_id: Some(root), title: Some("Wind".into()), markdown: "x".into(), ..Default::default() }, "now").unwrap();
        hole
    }

    fn titles(query: &str) -> Vec<String> {
        let hole = hole();
        let documents: Vec<(&Node, &str)> = hole.nodes.values().map(|node| (&**node, if node.title == "Wind" { "Wind makes water move" } else { "" })).collect();
        find(&words(query), documents.into_iter()).into_iter().map(|id| hole.nodes[id].title.clone()).collect()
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
        let hole = hole();
        let text = format!("{} İstanbul has WATER and water.", "long ".repeat(20).trim_end());
        let parts = snippet(&words("water"), &hole.nodes["b"], &text);
        assert_eq!(parts[0], ("… long long long long İstanbul has ".to_string(), false));
        assert_eq!(parts[1..], [("WATER".to_string(), true), (" and ".into(), false), ("water".into(), true), (".".into(), false)]);
        let quoted: String = snippet(&words("crest"), &hole.nodes["a"], "").into_iter().map(|(part, _)| part).collect();
        assert_eq!(quoted, "“the crest of water waves”");
    }
}
