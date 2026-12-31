//! What the model is told, and how context is packed when it is too long.

use crate::book::{Canvas, QUICK_QUESTIONS, Document, shorten};
use serde_json::{Value, json};

const ANSWER: &str = include_str!("../../assets/prompts/answer.txt");
const EXPLAIN: &str = include_str!("../../assets/prompts/explain.txt");
/// How to write the text of a PDF from pictures of its pages.
pub const TRANSCRIBE: &str = include_str!("../../assets/prompts/transcribe.txt");

const TOOLS: &str = include_str!("../../assets/prompts/tools.txt");
/// Where a question about a document is.
const BELOW: &str = r#"- The question is document {card}, below document {parent}, in the canvas {canvas} at revision {revision}. Pass these ids as they are.
- The person asks from card {parent}. "This branch" is card {parent} with everything below it, and {above}. Document {card} is only the place for your answer and no part of the branch.
- The parent document and its ancestors are in the question already. Use read and search only for something that is not there, such as another branch, an older version or a file."#;
/// Where a question in empty space is.
const ALONE: &str = "- The question is document {card} in the canvas {canvas} at revision {revision}. Pass these ids as they are.
- It is in empty space and about no document. Use read and search only if the question needs something from the canvas.";

/// About 12,000 tokens.
const BUDGET: usize = 48_000;

/// Everything that is known about a question.
#[derive(Clone, Debug, Default)]
pub struct Question {
    pub root_title: String,
    /// The document that the question is about. A question in empty space has none.
    pub parent_id: Option<String>,
    pub parent_title: String,
    pub parent_markdown: String,
    /// Id, title and text, from the start of the tree.
    pub ancestors: Vec<(String, String, String)>,
    pub notes: Vec<Note>,
    pub selected_text: String,
    pub question: String,
    pub quick_question: Option<String>,
    pub instruction: Option<String>,
    /// The visual the selection is in.
    pub block: Option<String>,
    pub images: Vec<Image>,
    /// The title if the model gives none.
    pub fallback_title: String,
    /// Where the question is, for a model with tools: the canvas, its revision and the card.
    pub place: Option<[String; 3]>,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub on_document: Option<String>,
    pub on_text: Option<String>,
    pub text: String,
    pub is_by_agent: bool,
}

#[derive(Clone, Debug)]
pub struct Image {
    /// `data:image/png;base64,…`
    pub address: String,
    /// The page of the PDF it was cut from. A pasted image has none.
    pub page: Option<u64>,
}

fn note(document: &Document) -> Note {
    let text = |name: &str| document.origin[name].as_str().filter(|text| !text.is_empty()).map(str::to_string);
    Note {
        on_document: document.parent_id.clone(),
        on_text: text("selected_text"),
        text: if document.is_reaction() { text("instruction").unwrap_or_else(|| document.markdown.clone()).trim().to_string() } else { document.markdown.clone() },
        is_by_agent: document.origin["author"] == "agent",
    }
}

impl Question {
    /// Collects the context of a card that waits for its answer.
    pub fn new(canvas: &Canvas, document: &Document) -> Question {
        let text = |name: &str| document.origin[name].as_str().unwrap_or_default().to_string();
        let trail = document.parent_id.as_deref().map(|parent| canvas.trail(parent)).unwrap_or_default();
        let parent = trail.last().copied();
        let is_in_trail = |id: &str| trail.iter().any(|document| document.id == id);
        // Only notes on the way to the question. Others may be private and have nothing to do with it.
        let mut notes: Vec<&Document> = canvas.documents.values().map(|document| &**document).filter(|document| document.is_note() && !is_in_trail(&document.id) && document.parent_id.as_deref().is_some_and(is_in_trail)).collect();
        notes.sort_by_key(|document| document.created_at.clone().unwrap_or_default());
        let question = text("question");
        let fallback = match document.origin["lens"].as_str() {
            Some(quick_question) => quick_question.to_string(),
            None => shorten(if question.is_empty() { &document.title } else { &question }, 72),
        };
        Question {
            root_title: trail.first().map(|root| root.title.clone()).unwrap_or_default(),
            parent_id: document.parent_id.clone(),
            parent_title: parent.map_or("Untitled", |parent| &parent.title).to_string(),
            parent_markdown: parent.map_or("", |parent| &parent.markdown).to_string(),
            ancestors: trail.iter().rev().skip(1).rev().map(|document| (document.id.clone(), document.title.clone(), document.markdown.clone())).collect(),
            notes: notes.into_iter().map(note).collect(),
            selected_text: if document.parent_id.is_none() { String::new() } else { text("selected_text") },
            question,
            quick_question: document.origin["lens"].as_str().map(str::to_string),
            instruction: document.origin["instruction"].as_str().map(str::to_string),
            block: document.origin["anchor"]["block"]["block_id"].as_str().map(str::to_string),
            images: vec![],
            fallback_title: if fallback.is_empty() { "Untitled".into() } else { fallback },
            place: None,
        }
    }

    pub fn messages(&self) -> Value {
        let text = self.pack();
        let content = match self.images.as_slice() {
            [] => Value::from(text),
            images => {
                let introduction = match (images[0].page, images.len()) {
                    (Some(page), _) => format!("Selected area image: attached (page {page}). Trust the image over extracted text for math, tables, and figures.\n"),
                    (None, 1) => "Pasted image: attached. Use it as part of the human's question.\n".to_string(),
                    (None, _) => "Pasted images: attached. Use them as part of the human's question.\n".to_string(),
                };
                let mut parts = vec![json!({ "type": "text", "text": introduction + &text })];
                parts.extend(images.iter().map(|image| json!({ "type": "image_url", "image_url": { "url": image.address } })));
                parts.into()
            }
        };
        // The ancestors end with the card above the one that the question is about.
        let above = self.ancestors.last().map_or("there is no card above it".to_string(), |(id, ..)| format!("\"the card above\" is card {id}"));
        let place = match &self.parent_id {
            Some(parent) => BELOW.replace("{parent}", parent).replace("{above}", &above),
            None => ALONE.to_string(),
        };
        let tools = self.place.as_ref().map(|[canvas, revision, card]| TOOLS.replace("{place}", &place).replace("{canvas}", canvas).replace("{revision}", revision).replace("{card}", card));
        json!([{ "role": "system", "content": format!("{ANSWER}{}", tools.unwrap_or_default()) }, { "role": "user", "content": content }])
    }

    /// Fits everything into the budget. The parent document is the last thing to be cut.
    fn pack(&self) -> String {
        const PARENT: &str = "Parent document markdown:\n";
        const ANCESTORS: &str = "\n\nAncestor chain (root to parent, title + excerpt):\n";
        const INSTRUCTION: &str = "\nAnswer the human's question. Start with TITLE: on the first line, then markdown.";
        if self.parent_id.is_none() {
            let instruction = clean(self.instruction.as_deref().unwrap_or_default());
            let preset = if instruction.is_empty() { String::new() } else { format!("Preset instruction:\n{instruction}\n\n") };
            return format!("{preset}Human question:\n{}\n{INSTRUCTION}", cut(&clean(&self.question), BUDGET));
        }
        let or = |text: String, other: &str| if text.is_empty() { other.to_string() } else { text };
        let selected = clean(&self.selected_text);
        let quick_question = self.quick_question.as_deref().map(clean).filter(|quick_question| !quick_question.is_empty()).map(|quick_question| format!("{quick_question} ({})", label(&quick_question)));
        let place = match self.block.as_deref().map(clean).filter(|block| !block.is_empty()) {
            Some(block) => format!("Rendered visual block {block}; its fenced source is in the parent markdown."),
            None => "(document prose)".to_string(),
        };
        let nothing_asked = if selected.is_empty() { "(the parent document as a whole)" } else { "(the selected content)" };
        let header = [
            format!("Root title: {}", or(clean(&self.root_title), "Untitled")),
            format!("Parent title: {}", or(clean(&self.parent_title), "Untitled")),
            format!("Quick question: {}", quick_question.unwrap_or("none".into())),
            "Preset instruction:".into(),
            or(clean(self.instruction.as_deref().unwrap_or_default()), "(none)"),
            String::new(),
            "Human selection:".into(),
            or(selected, "(none; this is a follow-up about the parent document as a whole)"),
            "Selection location:".into(),
            place,
            String::new(),
            "Human question:".into(),
            or(clean(&self.question), nothing_asked),
            String::new(),
        ]
        .join("\n");
        let notes = self.note_lines();
        let ancestors = self.ancestor_lines();
        let section = |lines: &str| if lines.is_empty() { String::new() } else { format!("\nNotes:\n{lines}\n\n") };
        let fixed = units(&header) + units(PARENT) + units(ANCESTORS) + units(INSTRUCTION);

        let parent = cut(&clean(&self.parent_markdown), BUDGET.saturating_sub(fixed + units(&ancestors) + 200).max(1000));
        let whole = |notes: &str, parent: &str, ancestors: &str| [&header, notes, PARENT, parent, ANCESTORS, ancestors, INSTRUCTION].concat();
        let mut note_section = section(&notes);
        let mut packed = whole(&note_section, &parent, &ancestors);
        if units(&packed) > BUDGET {
            let left = BUDGET.saturating_sub(fixed + units(&parent) + units(&ancestors));
            let around = units("\nNotes:\n") + units("\n\n");
            // Without any room the heading goes too.
            note_section = if left > around { format!("\nNotes:\n{}\n\n", cut(&notes, left - around)) } else { String::new() };
            packed = whole(&note_section, &parent, &ancestors);
        }
        if units(&packed) > BUDGET {
            let left = BUDGET.saturating_sub(fixed + units(&note_section) + units(&parent));
            packed = whole(&note_section, &parent, &cut(&ancestors, left));
        }
        if units(&packed) > BUDGET {
            let left = BUDGET.saturating_sub(fixed + units(&note_section)).max(800);
            packed = whole(&note_section, &cut(&parent, left), "");
        }
        packed
    }

    fn note_lines(&self) -> String {
        let line = |note: &Note| {
            let on_text = shorten(&one_line(note.on_text.as_deref().unwrap_or_default()), 200);
            let on_title = note.on_document.as_ref().map(|id| {
                let ancestor = self.ancestors.iter().find(|(ancestor, ..)| ancestor == id);
                clean(if Some(id) == self.parent_id.as_ref() { &self.parent_title } else { ancestor.map_or("", |(_, title, _)| title) })
            });
            let prefix = match on_title.filter(|title| !title.is_empty()) {
                _ if !on_text.is_empty() => format!("Anchored to \"{on_text}\": "),
                Some(title) => format!("On \"{title}\": "),
                None => String::new(),
            };
            format!("- {}: {prefix}{}", if note.is_by_agent { "Agent" } else { "Human" }, shorten(&one_line(&note.text), 200))
        };
        self.notes.iter().map(line).collect::<Vec<_>>().join("\n")
    }

    fn ancestor_lines(&self) -> String {
        if self.ancestors.is_empty() {
            return "(none)".into();
        }
        let line = |(at, (_, title, markdown)): (usize, &(String, String, String))| {
            let title = if title.is_empty() { format!("Ancestor {}", at + 1) } else { clean(title) };
            let excerpt = shorten(&one_line(markdown), 200);
            format!("{}. {title}{}", at + 1, if excerpt.is_empty() { String::new() } else { format!(" - {excerpt}") })
        };
        self.ancestors.iter().enumerate().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// Asks for a starting document that answers a question.
pub fn explain(question: &str) -> Value {
    let question = clean(question);
    let question = if question.is_empty() { "(empty)" } else { &question };
    json!([{ "role": "system", "content": EXPLAIN }, { "role": "user", "content": format!("Question:\n{question}\n\nWrite the starting document on the canvas.") }])
}

/// Asks for the text of PDF pages. Each page is its number and its picture. `tail` is the text that is already there.
pub fn transcribe(pages: &[(u64, String)], tail: &str) -> Value {
    let start = tail.char_indices().rev().nth(499).map_or(0, |(at, _)| at);
    let before = match &tail[start..] {
        "" => "Begin the document.".to_string(),
        tail => format!("The already committed document ends with:\n<tail>\n{tail}\n</tail>\nContinue without repeating it."),
    };
    let mut content = vec![json!({ "type": "text", "text": format!("{TRANSCRIBE}\n\n{before}") })];
    for (number, picture) in pages {
        content.push(json!({ "type": "text", "text": format!("Source page {number}") }));
        content.push(json!({ "type": "image_url", "image_url": { "url": picture } }));
    }
    json!([{ "role": "user", "content": content }])
}

fn label(quick_question: &str) -> &str {
    QUICK_QUESTIONS.iter().find(|(key, ..)| *key == quick_question).map_or(if quick_question == "custom" { "Custom question" } else { quick_question }, |(_, label, _)| label)
}

fn clean(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").trim().to_string()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lengths count as in JavaScript, in UTF-16 units.
fn units(text: &str) -> usize {
    if text.is_ascii() { text.len() } else { text.encode_utf16().count() }
}

fn cut(text: &str, budget: usize) -> String {
    if units(text) <= budget {
        return text.to_string();
    }
    if budget <= 1 { String::new() } else { shorten(text, budget - 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(&include_str!("../../tests/fixtures/prompts.json").replace("<LONG>", &"word ".repeat(12000))).unwrap()
    }

    #[test]
    fn the_model_is_told_how_an_answer_begins() {
        let messages = Question::default().messages();
        assert!(messages[0]["content"].as_str().unwrap().contains("TITLE: <short document title>"));
        let question = Question { parent_id: Some("p".into()), place: Some(["b", "r", "c"].map(str::to_string)), ..Default::default() };
        let told = question.messages()[0]["content"].as_str().unwrap().to_string();
        assert!(told.contains("document c, below document p, in the canvas b at revision r"));
        assert!(told.contains("there is no card above") && !told.contains("{above}"));
        // Below a card with one above it, both have names, so that "this branch" and "the card above" are no guess.
        let question = Question { ancestors: vec![("top".into(), "Plan".into(), String::new()), ("near".into(), "East".into(), String::new())], ..question };
        let told = question.messages()[0]["content"].as_str().unwrap().to_string();
        assert!(told.contains("\"This branch\" is card p with everything below it") && told.contains("\"the card above\" is card near"));
    }

    #[test]
    fn context_is_packed_as_expected() {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let optional = |value: &Value| value.as_str().map(str::to_string);
        for (at, case) in fixture()["contexts"].as_array().unwrap().iter().enumerate() {
            let context = &case["context"];
            let question = Question {
                root_title: text(&context["root_title"]),
                parent_id: Some(text(&context["parent_id"])),
                parent_title: text(&context["parent_title"]),
                parent_markdown: text(&context["parent_markdown"]),
                ancestors: context["ancestors"].as_array().unwrap().iter().map(|a| (text(&a["id"]), text(&a["title"]), text(&a["markdown"]))).collect(),
                notes: (context["notes"].as_array().unwrap().iter())
                    .map(|n| Note { on_document: optional(&n["on_node_id"]), on_text: optional(&n["on_selected_text"]), text: text(&n["content"]), is_by_agent: n["author"] == "agent" })
                    .collect(),
                selected_text: text(&context["selected_text"]),
                question: text(&context["question"]),
                quick_question: optional(&context["lens"]),
                instruction: optional(&context["instruction"]),
                block: optional(&context["anchor"]["block"]["block_id"]),
                ..Default::default()
            };
            let (ours, expected) = (question.pack(), text(&case["packed"]));
            let same = ours.bytes().zip(expected.bytes()).take_while(|(a, b)| a == b).count();
            let near = |text: &str| text.char_indices().filter(|(i, _)| i + 60 > same && *i < same + 60).map(|(_, c)| c).collect::<String>();
            assert!(ours == expected, "context {at} differs at {same} of {} and {}\n  ours     {:?}\n  expected {:?}", ours.len(), expected.len(), near(&ours), near(&expected));
        }
    }

    #[test]
    fn the_request_for_a_whole_document_is_the_same() {
        assert_eq!(explain(" What? ")[1]["content"], fixture()["explain"]);
    }

    #[test]
    fn a_question_brings_its_ancestors_and_the_notes_around_them() {
        use crate::book::{Ask, New};
        let mut canvas = Canvas::new("Root", "root text", None);
        let root = canvas.root_id.clone();
        let ask = |id: &str, parent: &str| Ask { document_id: id.into(), parent_id: Some(parent.into()), question: id.into(), is_followup: true, ..Default::default() };
        canvas.ask(ask("a", &root), "1").unwrap();
        canvas.answer("a", Some("A"), Some("a text"), None);
        canvas.ask(ask("other", &root), "2").unwrap();
        canvas.ask(ask("b", "a"), "3").unwrap();
        let note = |id: &str, parent: Option<&str>| New { id: id.into(), parent_id: parent.map(str::to_string), markdown: id.into(), is_note: true, ..Default::default() };
        for (id, parent) in [("on a", Some("a")), ("on other", Some("other")), ("free", None)] {
            canvas.create(note(id, parent), "4").unwrap();
        }
        let question = Question::new(&canvas, canvas.document("b").unwrap());
        assert_eq!((question.parent_title.as_str(), question.parent_markdown.as_str(), question.fallback_title.as_str()), ("A", "a text", "b"));
        assert_eq!(question.ancestors.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), ["Root"]);
        assert_eq!(question.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["on a"], "a note that stands alone is not about this question");
        // A reaction that comes from a snapshot has only its sign.
        for (instruction, text) in [(Some("Shorter."), "Shorter."), (None, "👍")] {
            let mut canvas = canvas.clone();
            canvas.create(New { id: "up".into(), parent_id: Some("a".into()), markdown: "👍".into(), instruction: instruction.map(str::to_string), is_note: true, is_docked: true, ..Default::default() }, "5").unwrap();
            canvas.set_extension("up", "note", json!({ "docked": true, "reaction": true }));
            assert_eq!(Question::new(&canvas, canvas.document("b").unwrap()).notes.last().unwrap().text, text);
        }
    }

    #[test]
    fn a_question_in_empty_space_sends_nothing_of_the_canvas() {
        use crate::book::{Ask, New};
        let mut canvas = Canvas::new("Contract", "The salary is SECRET.", None);
        canvas.create(New { id: "note".into(), markdown: "SECRET reminder".into(), is_note: true, ..Default::default() }, "1").unwrap();
        canvas.ask(Ask { document_id: "q".into(), question: "What is a fjord?".into(), ..Default::default() }, "2").unwrap();
        let mut question = Question::new(&canvas, canvas.document("q").unwrap());
        question.place = Some(["b", "r", "q"].map(str::to_string));
        let messages = question.messages();
        let (told, asked) = (messages[0]["content"].as_str().unwrap(), messages[1]["content"].as_str().unwrap());
        assert!(asked.contains("Human question:\nWhat is a fjord?") && asked.contains("TITLE:"), "{asked}");
        assert!(!messages.to_string().contains("SECRET") && !messages.to_string().contains("Contract"), "{messages}");
        assert!(told.contains("document q in the canvas b at revision r") && told.contains("about no document"), "{told}");
        assert!(["{place}", "{card}", "{canvas}", "{parent}"].iter().all(|name| !told.contains(name)), "{told}");
    }

    #[test]
    fn a_question_in_another_branch_does_not_name_the_first_document() {
        use crate::book::{Ask, New};
        let mut canvas = Canvas::new("Contract", "root text", None);
        canvas.create(New { id: "plan".into(), title: Some("Plan".into()), markdown: "plan text".into(), ..Default::default() }, "1").unwrap();
        canvas.ask(Ask { document_id: "q".into(), parent_id: Some("plan".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "2").unwrap();
        let asked = Question::new(&canvas, canvas.document("q").unwrap()).messages().to_string();
        assert!(asked.contains("Root title: Plan") && !asked.contains("Contract"), "{asked}");
    }
}
