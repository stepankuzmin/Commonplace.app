//! Colors code with the grammars of highlight.js, as the original does.

use super::{
    markdown::{Document, Ink, Style, Weight},
    script::{self, Function},
};
use std::ops::Range;

thread_local! {
    static TOKENS: Function = Function::new(concat!(include_str!("../../assets/highlight.js"), "\n;tokens"));
}

/// The code in pieces, each with the scopes it is in, from the outermost to the innermost.
fn tokens(language: &str, source: &str) -> Option<Vec<(String, String)>> {
    serde_json::from_str(&TOKENS.with(|tokens| tokens.call(&[language, source]))).ok()
}

pub(super) fn highlight(document: &mut Document, language: &str, range: Range<usize>) {
    if language.is_empty() || range.is_empty() || !script::is_allowed() {
        return;
    }
    let source = &document.text[range.clone()];
    let Some(spans) = tokens(language, source) else { return };
    // A malformed token stream must never change which characters an anchor addresses.
    if !spans.iter().flat_map(|(_, text)| text.bytes()).eq(source.bytes()) {
        return;
    }
    // Pieces with the same scopes stand in the same element of the original's page.
    let pieces: Vec<&[(String, String)]> = spans.chunk_by(|a, b| a.0 == b.0).collect();
    let mut at = range.start;
    for (index, piece) in pieces.iter().enumerate() {
        let start = at;
        at += piece.iter().map(|(_, text)| text.len()).sum::<usize>();
        let is_blank = piece.iter().all(|(_, text)| text.bytes().all(|b| b == b'\n'));
        if is_blank && (pieces.len() > 1 || index > 0) {
            document.uncounted.extend(start..at);
        }
    }
    let Some((last, style)) = document.runs.last_mut() else { return };
    let base = *style;
    last.end = range.start;
    if last.start == last.end {
        document.runs.pop();
    }
    let mut at = range.start;
    for (scopes, text) in spans {
        if text.is_empty() { continue; }
        let end = at + text.len();
        let style = scopes.split(' ').fold(base, look);
        match document.runs.last_mut() {
            Some((run, old)) if *old == style => run.end = end,
            _ => document.runs.push((at..end, style)),
        }
        at = end;
    }
}

/// The look of code in a scope. A scope without a look of its own keeps the look of the code around it.
fn look(outer: Style, scope: &str) -> Style {
    let (light, dark) = match scope {
        "doctag" | "keyword" | "template-tag" | "template-variable" | "type" | "variable.language" => (0xd73a49, 0xff7b72),
        name if name == "title" || name.starts_with("title.") => (0x6f42c1, 0xd2a8ff),
        "attr" | "attribute" | "literal" | "meta" | "number" | "operator" | "variable" | "selector-attr" | "selector-class" | "selector-id" => (0x005cc5, 0x79c0ff),
        name if name.starts_with("variable.") => (0x005cc5, 0x79c0ff),
        "regexp" | "string" => (0x032f62, 0xa5d6ff),
        "built_in" | "symbol" => (0xe36209, 0xffa657),
        "comment" | "code" | "formula" => (0x6a737d, 0x8b949e),
        "name" | "quote" | "selector-tag" | "selector-pseudo" => (0x22863a, 0x7ee787),
        "subst" | "emphasis" | "strong" => PLAIN,
        "section" => (0x005cc5, 0x1f6feb),
        "bullet" => (0x735c0f, 0xf2cc60),
        "addition" => ADDITION,
        "deletion" => DELETION,
        "" => PLAIN,
        _ => return outer,
    };
    Style {
        ink: Ink::Syntax(light, dark),
        weight: if matches!(scope, "section" | "strong") { Weight::Bold } else { outer.weight },
        italic: outer.italic || scope == "emphasis",
        ..outer
    }
}

const PLAIN: (u32, u32) = (0x24292e, 0xc9d1d9);
const ADDITION: (u32, u32) = (0x22863a, 0xaff5b4);
const DELETION: (u32, u32) = (0xb31d28, 0xffdcd7);

/// The light and the dark color behind added and removed lines.
pub fn wash(ink: Ink) -> Option<(u32, u32)> {
    match ink {
        Ink::Syntax(light, dark) if (light, dark) == ADDITION => Some((0xf0fff4, 0x033a16)),
        Ink::Syntax(light, dark) if (light, dark) == DELETION => Some((0xffeef0, 0x67060c)),
        _ => None,
    }
}
