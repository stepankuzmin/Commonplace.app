//! The first line of an answer is `TITLE: …`. This takes it out of the text while the answer arrives.

use crate::book::shorten;

/// The first main heading, which names a document.
pub fn first_heading(markdown: &str) -> Option<String> {
    let heading = markdown.lines().find_map(|line| line.strip_prefix('#').filter(|rest| rest.starts_with(char::is_whitespace)).map(str::trim).filter(|title| !title.is_empty()))?;
    Some(shorten(heading, 80))
}

pub struct TitleReader {
    fallback: String,
    /// Text that may still turn out to be the title.
    waiting: String,
    pub title: Option<String>,
    is_after_title: bool,
}

impl TitleReader {
    pub fn new(fallback: &str) -> Self {
        Self { fallback: fallback.to_string(), waiting: String::new(), title: None, is_after_title: false }
    }

    /// Takes the next piece and returns the part that belongs to the answer.
    pub fn push(&mut self, piece: &str) -> String {
        if self.title.is_some() {
            return self.without_blank_lines(piece);
        }
        self.waiting += piece;
        let line_end = self.waiting.find('\n');
        // A first line this long is not a title.
        if line_end.is_none() && self.waiting.encode_utf16().count() < 240 {
            return String::new();
        }
        let waiting = std::mem::take(&mut self.waiting);
        let (line, rest) = line_end.map_or((waiting.as_str(), ""), |end| (&waiting[..end], &waiting[end + 1..]));
        match line.trim().strip_prefix("TITLE:").map(str::trim).filter(|title| !title.is_empty()) {
            Some(title) => {
                self.title = Some(shorten(title, 72));
                self.is_after_title = true;
                self.without_blank_lines(rest)
            }
            None => {
                self.title = Some(self.fallback.clone());
                waiting
            }
        }
    }

    /// Returns what is left when no more text comes.
    pub fn finish(&mut self) -> String {
        if self.title.is_some() { String::new() } else { self.push("\n") }
    }

    fn without_blank_lines(&mut self, text: &str) -> String {
        if !self.is_after_title {
            return text.to_string();
        }
        let text = text.trim_start_matches('\n');
        self.is_after_title = text.is_empty();
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_found_as_in_the_original() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../../tests/fixtures/prompts.json")).unwrap();
        for case in fixture["titles"].as_array().unwrap() {
            let mut reader = TitleReader::new("Fallback");
            let text: Vec<char> = case["text"].as_str().unwrap().chars().collect();
            let mut out: String = text.chunks(case["size"].as_u64().unwrap() as usize).map(|piece| reader.push(&piece.iter().collect::<String>())).collect();
            out += &reader.finish();
            assert_eq!((reader.title.as_deref(), out.as_str()), (case["title"].as_str(), case["out"].as_str().unwrap()), "{case}");
        }
    }
}
