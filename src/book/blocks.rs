//! `show`, `mermaid` and `check` blocks. Each has an id that stays the same while the text around it changes.

use super::ids;
use anyhow::{Result, bail};
use serde_json::Value;

pub const KINDS: [&str; 3] = ["show", "mermaid", "check"];

/// The kind of a code block and its id, from the words after the opening fence.
pub fn info(words: &str) -> (String, Option<String>) {
    let mut parts = words.split_whitespace();
    let kind = parts.next().unwrap_or_default().to_lowercase();
    let id = parts.filter_map(|part| part.get(..3).filter(|start| start.eq_ignore_ascii_case("id=")).map(|_| &part[3..])).rfind(|id| is_id(id));
    (kind, id.map(str::to_string))
}

fn is_id(id: &str) -> bool {
    (4..=8).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// Splits the opening or closing line of a code block into its indent, its fence and the rest.
fn fence(line: &str) -> Option<(&str, &str, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = &line[indent..];
    let mark = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let width = rest.len() - rest.trim_start_matches(mark).len();
    (indent <= 3 && width >= 3).then(|| (&line[..indent], &rest[..width], &rest[width..]))
}

/// Gives every block an id. Everything else in the text stays the same, byte for byte.
pub fn with_ids(markdown: &str) -> String {
    with_ids_from(markdown, ids::block)
}

fn with_ids_from(markdown: &str, mut new_id: impl FnMut() -> String) -> String {
    let mut open: Option<&str> = None;
    let mut out = String::with_capacity(markdown.len());
    for whole in markdown.split_inclusive('\n') {
        let line = whole.trim_end_matches('\n').trim_end_matches('\r');
        match (open, fence(line)) {
            (Some(opened), Some((_, close, rest))) if close.starts_with(opened) && rest.trim_matches([' ', '\t']).is_empty() => open = None,
            (None, Some((_, marks, rest))) => {
                open = Some(marks);
                let (kind, id) = info(rest);
                if id.is_none() && KINDS.contains(&kind.as_str()) {
                    out += &format!("{line} id={}{}", new_id(), &whole[line.len()..]);
                    continue;
                }
            }
            _ => {}
        }
        out += whole;
    }
    out
}

/// The blocks of a text: the id of each, and its kind with everything in it.
pub fn sources(markdown: &str) -> Vec<(String, String)> {
    let mut open: Option<&str> = None;
    let mut found: Vec<(String, String)> = vec![];
    let mut is_block = false;
    for line in markdown.lines() {
        match (open, fence(line)) {
            (Some(opened), Some((_, close, rest))) if close.starts_with(opened) && rest.trim().is_empty() => (open, is_block) = (None, false),
            (None, Some((_, marks, rest))) => {
                let (kind, id) = info(rest);
                is_block = id.is_some() && KINDS.contains(&kind.as_str());
                found.extend(id.filter(|_| is_block).map(|id| (id, kind)));
                open = Some(marks);
            }
            (Some(_), _) if is_block => {
                let (_, source) = found.last_mut().expect("the block has begun");
                *source += "\n";
                *source += line;
            }
            _ => {}
        }
    }
    found
}

/// Whether the text has a block of this kind. An example inside another code block does not count.
pub fn contains(markdown: &str, kind: &str) -> bool {
    let mut open: Option<&str> = None;
    for line in markdown.lines() {
        match (open, fence(line)) {
            (Some(opened), Some((_, close, rest))) if close.starts_with(opened) && rest.trim().is_empty() => open = None,
            (None, Some((_, marks, rest))) => {
                if info(rest).0 == kind {
                    return true;
                }
                open = Some(marks);
            }
            _ => {}
        }
    }
    false
}

/// A question with one right option.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub question: String,
    pub options: Vec<String>,
    pub answer: usize,
    pub explanation: Option<String>,
}

impl Check {
    pub fn parse(source: &str) -> Result<Check> {
        let Ok(model) = serde_json::from_str::<Value>(source) else { bail!("Check body must be valid JSON") };
        if !model.is_object() {
            bail!("Check body must be a JSON object");
        }
        let Some(question) = model["question"].as_str().filter(|question| !question.trim().is_empty()) else { bail!("Check question must be a non-empty string") };
        let Some(options) = model["options"].as_array() else { bail!("Check options must be an array of 2-6 strings") };
        if !(2..=6).contains(&options.len()) {
            bail!("Check options must contain 2-6 strings");
        }
        let Some(options) = options.iter().map(|option| option.as_str().map(str::to_string)).collect::<Option<Vec<_>>>() else { bail!("Check options must contain only strings") };
        let Some(answer) = model["answer"].as_i64() else { bail!("Check answer must be an integer option index") };
        let Some(answer) = usize::try_from(answer).ok().filter(|answer| *answer < options.len()) else { bail!("Check answer must index an existing option") };
        let explanation = match model.get("explanation") {
            None => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => bail!("Check explanation must be a string when provided"),
        };
        Ok(Check { question: question.to_string(), options, answer, explanation })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_get_ids_and_everything_else_stays() {
        let id = || "abcde".to_string();
        assert_eq!(with_ids_from("a\r\n```Mermaid\r\ngraph\r\n```\nb", id), "a\r\n```Mermaid id=abcde\r\ngraph\r\n```\nb");
        assert_eq!(with_ids_from("~~~~show id=ab12 x\n~~~\n~~~~\n", id), "~~~~show id=ab12 x\n~~~\n~~~~\n");
        assert_eq!(with_ids_from("```check theme=dark", id), "```check theme=dark id=abcde");
        let nested = "````md\n```show\n```\n````\n```js\n```";
        assert_eq!(with_ids_from(nested, id), nested);
        assert!(!contains(nested, "show") && contains("  ```show\n", "show"));
    }

    #[test]
    fn blocks_are_found_with_their_ids_and_their_source() {
        let text = "a\n```mermaid id=ab12\ngraph\n\nx\n```\n````md\n```show id=cd34\n```\n````\n```show\nno id\n```\n~~~show id=ef56\n<b>\n~~~";
        assert_eq!(sources(text), [("ab12".into(), "mermaid\ngraph\n\nx".into()), ("ef56".into(), "show\n<b>".into())]);
    }

    #[test]
    fn a_check_needs_a_question_options_and_an_answer() {
        let check = Check::parse(r#"{"question":"?","options":["a","b"],"answer":1}"#).unwrap();
        assert_eq!((check.options.len(), check.answer, check.explanation), (2, 1, None));
        for wrong in [r#"{"question":" ","options":["a","b"],"answer":0}"#, r#"{"question":"?","options":["a"],"answer":0}"#, r#"{"question":"?","options":["a","b"],"answer":2}"#, "["] {
            assert!(Check::parse(wrong).is_err(), "{wrong}");
        }
    }
}
