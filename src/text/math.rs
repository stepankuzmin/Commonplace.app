//! Finds formulas in Markdown by the rules of the original, and asks KaTeX for their text.
//!
//! The Markdown parser does not know these rules, so each formula is replaced by a mark before it reads the text.

use super::script::{self, Function};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{LazyLock, Mutex},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    pub tex: String,
    /// It stands on its own line.
    pub is_display: bool,
    /// Its end has not arrived yet.
    pub is_pending: bool,
    /// Where it stands in the Markdown, with its signs.
    pub place: Range<usize>,
}

/// Brackets that count as punctuation, as the `$` they replace does.
const MARK: (char, char) = ('⦃', '⦄');

/// The Markdown with a mark for each formula, or none when it has no formulas.
pub fn lift(source: &str, options: Options) -> Option<(String, Vec<Formula>)> {
    if !["$", "\\(", "\\["].iter().any(|start| source.contains(start)) {
        return None;
    }
    let places = Places::new(source, options);
    let (mut out, mut formulas) = (String::with_capacity(source.len()), vec![]);
    let (mut at, mut skips) = (0, places.skips.iter().peekable());
    let mut is_line_start = true;
    while at < source.len() {
        while skips.next_if(|skip| skip.end <= at).is_some() {}
        if let Some(skip) = skips.peek().filter(|skip| skip.contains(&at)) {
            out += &source[at..skip.end];
            at = skip.end;
            is_line_start = source[..at].ends_with('\n');
            continue;
        }
        // Most lines have no such formula, and to look for the marks before it takes time.
        let may_display = |line: &str| line.contains("$$") || line.contains("\\[");
        if std::mem::take(&mut is_line_start)
            && may_display(source[at..].split('\n').next().unwrap_or_default())
            && let Some(start) = places.content_start(source, at).filter(|start| !skips.peek().is_some_and(|skip| skip.start < *start))
            && let Some((tex, end)) = display(source, start, places.end_of_box(start).unwrap_or(source.len()))
        {
            out += source[at..start].trim_end_matches(' ');
            if !source[at..start].trim_end_matches(' ').is_empty() {
                out.push(' '); // A quote or a list needs a space after its mark.
            }
            let is_pending = tex.is_none();
            put(&mut out, &mut formulas, Formula { tex: places.plain(tex.unwrap_or_default(), start), is_display: true, is_pending, place: start..end });
            at = end;
            continue;
        }
        let rest = &source[at..];
        let c = rest.chars().next().expect("there is more text");
        let formula = match c {
            '$' => dollar_end(rest).map(|end| (1..end, end + 1)),
            '\\' if rest.starts_with("\\(") => find_unescaped(rest, 2, "\\)", true).map(|end| (2..end, end + 2)),
            _ => None,
        };
        let cell = formula.as_ref().and_then(|_| places.cells.iter().find(|cell| cell.contains(&at)));
        if let Some((tex, length)) = formula.filter(|(_, length)| cell.is_none_or(|cell| at + length <= cell.end)) {
            let tex = if cell.is_some() { rest[tex].replace("\\|", "|") } else { rest[tex].to_string() };
            put(&mut out, &mut formulas, Formula { tex, is_display: false, is_pending: false, place: at..at + length });
            at += length;
            continue;
        }
        let length = match c {
            '\\' => 1 + rest[1..].chars().next().filter(|c| *c != '\n').map_or(0, char::len_utf8),
            '`' => rest.len() - rest.trim_start_matches('`').len(),
            '$' => 1,
            _ => rest.find(['$', '\\', '`', '\n']).unwrap_or(rest.len()).max(c.len_utf8()),
        };
        // Code and addresses further on in the line are skipped too.
        let length = skips.peek().map_or(length, |skip| length.min((skip.start - at).max(1)));
        out += &rest[..length];
        at += length;
        is_line_start = rest[..length].ends_with('\n');
    }
    Some((out, formulas)).filter(|(_, formulas)| !formulas.is_empty())
}

fn put(out: &mut String, formulas: &mut Vec<Formula>, formula: Formula) {
    out.push(MARK.0);
    *out += &formulas.len().to_string();
    out.push(MARK.1);
    formulas.push(formula);
}

/// The first mark in a text: where it is and the number of its formula.
pub fn next_mark(text: &str, count: usize) -> Option<(Range<usize>, usize)> {
    text.match_indices(MARK.0).find_map(|(start, open)| {
        let (number, _) = text[start + open.len()..].split_once(MARK.1)?;
        let formula = number.parse().ok().filter(|formula| *formula < count)?;
        Some((start..start + open.len() + number.len() + MARK.1.len_utf8(), formula))
    })
}

/// A formula of its own at `start`, and where it ends. Without an end it has no text, and it takes everything up to `limit`.
#[allow(clippy::type_complexity)]
fn display(source: &str, start: usize, limit: usize) -> Option<(Option<&str>, usize)> {
    let text = &source[start..limit.max(start)];
    let body = |open: &str| open.len() + text[open.len()..].len() - text[open.len()..].trim_start_matches([' ', '\t']).len();
    let (from, close) = if text.starts_with("$$") && !text.starts_with("$$$") {
        (body("$$"), find_display_dollars(text, body("$$")))
    } else if text.starts_with("\\[") {
        (body("\\["), find_unescaped(text, body("\\["), "\\]", false))
    } else {
        return None;
    };
    Some(match close {
        Some(close) => (Some(&text[from..close]), start + close + 2),
        None => (None, start + text.trim_end_matches('\n').len()),
    })
}

fn find_display_dollars(text: &str, from: usize) -> Option<usize> {
    let mut is_escaped = false;
    text[from..].char_indices().map(|(at, c)| (from + at, c)).find_map(|(at, c)| {
        let was_escaped = is_escaped;
        is_escaped = c == '\\' && !was_escaped;
        (!was_escaped && text[at..].starts_with("$$")).then_some(at)
    })
}

/// Where a closing mark without a backslash before it is.
fn find_unescaped(text: &str, from: usize, mark: &str, in_line: bool) -> Option<usize> {
    let end = if in_line { text.find('\n').unwrap_or(text.len()) } else { text.len() };
    let is_plain = |at: &usize| (at - text[..*at].trim_end_matches('\\').len()) % 2 == 0;
    text.get(from..end)?.match_indices(mark).map(|(at, _)| from + at).find(is_plain)
}

/// Where the `$` that closes the one at the start is.
fn dollar_end(text: &str) -> Option<usize> {
    let is_space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    if text[1..].starts_with('$') || is_space(text[1..].chars().next()) {
        return None;
    }
    let (mut before, mut is_escaped) = (None, false);
    for (at, c) in text.char_indices().skip(1) {
        let after = text[at + c.len_utf8()..].chars().next();
        match c {
            '\n' => return None,
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '$' => return (after != Some('$') && !is_space(before) && !after.is_some_and(|c| c.is_ascii_digit())).then_some(at),
            _ => {}
        }
        before = Some(c);
    }
    None
}

/// What the Markdown parser finds in the text as it is.
struct Places {
    /// Code, HTML, images and addresses, where no formula can start.
    skips: Vec<Range<usize>>,
    cells: Vec<Range<usize>>,
    /// Quotes and list items, and whether each is a quote.
    boxes: Vec<(Range<usize>, bool)>,
}

impl Places {
    fn new(source: &str, options: Options) -> Places {
        let mut places = Places { skips: vec![], cells: vec![], boxes: vec![] };
        let mut inner_end = 0;
        for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
            match event {
                Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Image { .. }) | Event::Code(_) | Event::InlineHtml(_) => places.skips.push(range.clone()),
                Event::Start(Tag::Link { link_type: LinkType::Autolink | LinkType::Email, .. }) => places.skips.push(range.clone()),
                Event::Start(Tag::BlockQuote(_)) => places.boxes.push((range.clone(), true)),
                Event::Start(Tag::Item) => places.boxes.push((range.clone(), false)),
                Event::Start(Tag::TableCell) => places.cells.push(range.clone()),
                Event::End(TagEnd::Link) if inner_end < range.end => places.skips.push(inner_end..range.end),
                _ => {}
            }
            // The address of a link comes after everything inside the link.
            inner_end = match event {
                Event::Start(_) => range.start,
                _ => range.end,
            };
        }
        places.skips.sort_by_key(|skip| (skip.start, std::cmp::Reverse(skip.end)));
        let mut end = 0;
        places.skips.retain(|skip| {
            let is_new = skip.end > end;
            end = end.max(skip.end);
            is_new
        });
        places
    }

    /// Where the innermost quote or list item around a place ends.
    fn end_of_box(&self, at: usize) -> Option<usize> {
        self.boxes.iter().filter(|(area, _)| area.contains(&at)).map(|(area, _)| area.end).min()
    }

    /// Where the text of a line starts, after the marks of quotes and lists. Text that is indented like code has none.
    fn content_start(&self, source: &str, line: usize) -> Option<usize> {
        let mut at = line;
        loop {
            let rest = &source[at..];
            let spaces = rest.len() - rest.trim_start_matches(' ').len();
            let start = at + spaces;
            let is_in = |quote: bool| self.boxes.iter().any(|(area, is_quote)| *is_quote == quote && area.contains(&start));
            let marker = rest[spaces..].split([' ', '\t', '\n']).next().unwrap_or_default();
            if is_in(true) && marker.starts_with('>') {
                at = start + 1;
            } else if self.boxes.iter().any(|(area, is_quote)| !is_quote && area.start == start) && !marker.is_empty() {
                at = start + marker.len();
            } else {
                return (spaces <= 3 || is_in(false)).then_some(start);
            }
        }
    }

    /// A formula over several lines of a quote, without the marks of the quote.
    fn plain(&self, tex: &str, at: usize) -> String {
        let is_quoted = self.boxes.iter().any(|(area, is_quote)| *is_quote && area.contains(&at));
        if !is_quoted {
            return tex.to_string();
        }
        tex.split('\n').map(|line| line.trim_start_matches([' ', '>'])).collect::<Vec<_>>().join("\n")
    }
}

thread_local! {
    static TYPESET: Function = Function::new(concat!(include_str!("../../assets/drawing/katex.min.js"), "\n;", include_str!("../../assets/drawing/katex_text.js")));
}

/// The characters that a formula adds to the text of the original page, by its TeX. None when KaTeX cannot read it.
static TEXTS: LazyLock<Mutex<HashMap<(String, bool), Option<String>>>> = LazyLock::new(Default::default);

pub fn text(formula: &Formula) -> Option<String> {
    let key = (formula.tex.clone(), formula.is_display);
    if let Some(known) = TEXTS.lock().expect("the texts are never left half changed").get(&key) {
        return known.clone();
    }
    if !script::is_allowed() {
        return Some(formula.tex.clone());
    }
    let text = TYPESET.with(|typeset| typeset.call(&[&formula.tex, if formula.is_display { "display" } else { "" }]));
    let text = text.strip_prefix('=').map(str::to_string);
    TEXTS.lock().expect("the texts are never left half changed").insert(key, text.clone());
    text
}
