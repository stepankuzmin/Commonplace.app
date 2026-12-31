//! Finds cards by words, for the person and for agents.

use super::{
    Canvas, Document, read,
    tools::{Refusal, clean_id},
    versions,
};
use serde_json::{Value, json};

/// How much text to show around a word that was found.
const AROUND: usize = 120;

/// Small letters, each as long as the letter it stands for, so that a place in the result is the same place in the text.
pub fn lowercase(text: &str) -> String {
    let small = |letter: char| {
        let mut small = letter.to_lowercase();
        small.next().filter(|first| small.next().is_none() && first.len_utf8() == letter.len_utf8()).unwrap_or(letter)
    };
    text.chars().map(small).collect()
}

pub fn words(query: &str) -> Vec<String> {
    lowercase(query).split_whitespace().map(str::to_string).collect()
}

fn asked(document: &Document) -> String {
    ["selected_text", "question"].map(|name| document.origin[name].as_str().unwrap_or_default()).join(" ")
}

/// How well a document matches. A word in the title counts more than one in the question, and that more than one in the text.
pub fn score(words: &[String], document: &Document, text: &str) -> Option<u32> {
    if words.is_empty() {
        return Some(0);
    }
    let (title, asked, text) = (lowercase(&document.title), lowercase(&asked(document)), lowercase(text));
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

/// Whether two words differ by one letter, or by two if they are long. Short words are too often like another one.
fn is_like(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let most = match a.len().min(b.len()) {
        0..5 => return false,
        5..8 => 1,
        _ => 2,
    };
    if a.len().abs_diff(b.len()) > most {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, letter) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, other) in b.iter().enumerate() {
            let changed = before + usize::from(letter != other);
            before = row[j + 1];
            row[j + 1] = changed.min(before + 1).min(row[j] + 1);
        }
    }
    row[b.len()] <= most
}

/// Whether every word is like a word of the title.
fn has_like_title(words: &[String], document: &Document) -> bool {
    let title = lowercase(&document.title);
    let titles: Vec<&str> = title.split(|letter: char| !letter.is_alphanumeric()).collect();
    !words.is_empty() && words.iter().all(|word| titles.iter().any(|title| title == word || is_like(word, title)))
}

/// The words around the first match, where they are, and the byte at which they start.
fn passage(words: &[String], document: &Document) -> (&'static str, usize, String) {
    let asked = asked(document);
    for (place, text) in [("text", document.markdown.as_str()), ("question", asked.as_str())] {
        let small = lowercase(text);
        if let Some(at) = words.iter().filter_map(|word| small.find(word.as_str())).min() {
            let from = text.floor_char_boundary(at.saturating_sub(AROUND / 3));
            return (place, from, text[from..text.floor_char_boundary(from + AROUND)].to_string());
        }
    }
    ("title", 0, String::new())
}

/// Looks through titles, questions and texts of cards, notes and older versions. The arguments fit the schema of the tool.
pub fn find(canvas: &Canvas, args: &Value) -> Result<Value, Refusal> {
    let words = words(args["query"].as_str().unwrap_or_default());
    let under = match args["under"].as_str().map(clean_id) {
        Some(id) if canvas.document(&id).is_none() => return Err(Refusal::new("missing_source", format!("The canvas has no card {id}."))),
        under => under.map(|id| canvas.branch(&id)),
    };
    let is_under = |id: &String| under.as_ref().is_none_or(|under| under.contains(id));
    let shown: Vec<&Document> = canvas.documents.values().map(|document| &**document).filter(|document| is_under(&document.id)).collect();
    let hidden: Vec<&Document> = versions::hidden_in(canvas.documents.iter().filter(|(id, _)| is_under(id)).map(|(_, document)| document)).into_iter().map(|document| &**document).collect();
    let mut found: Vec<(u32, bool, &Document)> = vec![];
    for (is_shown, documents) in [(true, &shown), (false, &hidden)] {
        found.extend(documents.iter().rev().filter_map(|document| Some((score(&words, document, &document.markdown)?, is_shown, *document))));
    }
    let is_like = found.is_empty();
    if is_like {
        found.extend(shown.iter().filter(|document| has_like_title(&words, document)).map(|document| (0, true, *document)));
    }
    // What is on the canvas comes before older versions that match as well.
    found.sort_by_key(|(score, is_shown, _)| std::cmp::Reverse((*score, *is_shown)));
    let rows = found.into_iter().map(|(_, is_shown, document)| {
        let (place, from, text) = passage(&words, document);
        let mut row = json!({ "id": document.id, "parent": document.parent_id, "title": document.title, "kind": canvas.kind(document), "version": read::version(document), "found_in": place });
        if !text.is_empty() {
            (row["from"], row["passage"]) = (from.into(), text.into());
        }
        if !is_shown {
            row["shown"] = false.into();
        }
        if is_like {
            row["is_like"] = true.into();
        }
        row
    });
    let mut result = read::list(rows.collect(), args)?;
    (result["canvas"], result["revision"]) = (canvas.id.clone().into(), canvas.revision().into());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::New;

    fn canvas() -> Canvas {
        let mut canvas = Canvas::new("Roof", "What to do about the roof.", None);
        let root = canvas.root_id.clone();
        let mut add = |id: &str, parent: &str, title: &str, text: &str| {
            canvas.create(New { id: id.into(), parent_id: Some(parent.into()), title: Some(title.into()), markdown: text.into(), is_note: id == "note", ..Default::default() }, id).unwrap();
        };
        add("a", &root, "Insulation", "Wool costs less than foam.");
        add("note", "a", "Note", "Ask Mira about wool.");
        add("b", &root, "Tiles", &format!("{} Slate lasts longest.", "Clay is common. ".repeat(40)));
        canvas
    }

    fn ids(result: &Value) -> Vec<&str> {
        result["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn texts_and_notes_are_found_with_the_words_around() {
        let canvas = canvas();
        assert_eq!(ids(&find(&canvas, &json!({ "query": "WOOL" })).unwrap()), ["note", "a"]);
        let slate = find(&canvas, &json!({ "query": "slate" })).unwrap();
        let row = &slate["rows"][0];
        let from = row["from"].as_u64().unwrap() as usize;
        assert!(canvas.documents["b"].markdown[from..].starts_with(row["passage"].as_str().unwrap()));
        assert!(row["passage"].as_str().unwrap().contains("Slate lasts") && row["found_in"] == "text");
        assert_eq!(ids(&find(&canvas, &json!({ "query": "wool", "under": "b" })).unwrap()), Vec::<&str>::new());
        assert_eq!(find(&canvas, &json!({ "query": "wool", "under": "z" })).unwrap_err().code, "missing_source");
    }

    #[test]
    fn a_word_that_only_an_older_version_has_is_found_and_marked() {
        let mut canvas = canvas();
        let root = canvas.root_id.clone();
        canvas.ask(super::super::Ask { document_id: "q".into(), parent_id: Some(root), question: "Which?".into(), ..Default::default() }, "9").unwrap();
        canvas.answer("q", None, Some("Choose thatch."), None);
        assert!(canvas.edit_answer("q", "Choose slate.", "10"));
        let result = find(&canvas, &json!({ "query": "thatch" })).unwrap();
        assert_eq!((ids(&result), &result["rows"][0]["shown"]), (vec!["q"], &json!(false)));
        let old = read::read(&canvas, &json!({ "ids": ["q"], "version": result["rows"][0]["version"] })).unwrap();
        assert_eq!(old["rows"][0]["text"], "Choose thatch.");
    }

    #[test]
    fn a_word_with_a_wrong_letter_finds_a_title_only_if_nothing_else_matches() {
        let canvas = canvas();
        let result = find(&canvas, &json!({ "query": "insulaton" })).unwrap();
        assert_eq!((ids(&result), &result["rows"][0]["is_like"]), (vec!["a"], &json!(true)));
        assert_eq!(ids(&find(&canvas, &json!({ "query": "tyle" })).unwrap()), Vec::<&str>::new(), "short words are too often like another one");
        assert!(is_like("slates", "slate") && !is_like("slates", "plate") && is_like("insulating", "insulation") && !is_like("insulated", "isolation"));
    }
}
