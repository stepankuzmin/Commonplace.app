//! Styles Markdown while a person writes it. Every sign stays where it is, and only looks quieter than the words.

use super::{markdown::{OPTIONS, next_bare_link}, math};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Part {
    #[default]
    Words,
    /// `#`, `*`, brackets, addresses and everything else that is not read.
    Sign,
    Link,
    /// Code and formulas.
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub part: Part,
    pub is_bold: bool,
    pub is_italic: bool,
    pub is_struck: bool,
}

fn put(all: &mut [Look], range: Range<usize>, change: impl Fn(&mut Look)) {
    all[range].iter_mut().for_each(change);
}

/// The parts of a Markdown text that do not look like plain words, in the order of the text.
pub fn looks(source: &str) -> Vec<(Range<usize>, Look)> {
    // What the parser does not report as text is a sign.
    let mut all = vec![Look { part: Part::Sign, ..Look::default() }; source.len()];
    // Signs inside a formula have no meaning, so the parser sees other letters there.
    let formulas = math::lift(source, OPTIONS).map(|(_, formulas)| formulas).unwrap_or_default();
    let mut plain = source.as_bytes().to_vec();
    for formula in &formulas {
        plain[formula.place.clone()].iter_mut().filter(|byte| **byte != b'\n').for_each(|byte| *byte = b'x');
    }
    let plain = String::from_utf8(plain).expect("whole letters were replaced");
    let (mut links, mut is_code) = (0, false);
    for (event, range) in Parser::new_ext(&plain, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { .. } | Tag::Strong) => put(&mut all, range, |look| look.is_bold = true),
            Event::Start(Tag::Emphasis) => put(&mut all, range, |look| look.is_italic = true),
            // One `~` deletes nothing here, so it is a letter.
            Event::Start(Tag::Strikethrough) if plain[range.clone()].starts_with("~~") => put(&mut all, range, |look| look.is_struck = true),
            Event::Start(Tag::Strikethrough) => [range.start, range.end - 1].into_iter().for_each(|at| put(&mut all, at..at + 1, |look| look.part = Part::Words)),
            Event::Start(Tag::Link { .. }) => links += 1,
            Event::End(TagEnd::Link) => links -= 1,
            Event::Start(Tag::CodeBlock(kind)) => {
                is_code = true;
                // The empty lines between lines of code belong to it, but its fences are signs.
                if matches!(kind, CodeBlockKind::Indented) {
                    put(&mut all, range, |look| look.part = Part::Code);
                }
            }
            Event::End(TagEnd::CodeBlock) => is_code = false,
            Event::Code(_) => {
                let code = &plain[range.clone()];
                let ticks = code.len() - code.trim_start_matches('`').len();
                put(&mut all, range.start + ticks..range.end - ticks, |look| look.part = Part::Code);
            }
            Event::Text(_) => {
                let part = if is_code { Part::Code } else if links > 0 { Part::Link } else { Part::Words };
                put(&mut all, range, |look| look.part = part);
            }
            Event::InlineHtml(html) if ["<sup>", "</sup>", "<sub>", "</sub>"].contains(&html.to_ascii_lowercase().as_str()) => {}
            Event::Html(_) | Event::InlineHtml(_) => put(&mut all, range, |look| look.part = Part::Words),
            _ => {}
        }
    }
    formulas.iter().for_each(|formula| put(&mut all, formula.place.clone(), |look| look.part = Part::Code));
    find_bare_links(source, &mut all);
    // A line through the signs would hide them.
    all.iter_mut().filter(|look| look.part == Part::Sign).for_each(|look| look.is_struck = false);
    let mut found: Vec<(Range<usize>, Look)> = vec![];
    for (at, look) in all.into_iter().enumerate() {
        match found.last_mut() {
            Some((range, last)) if *last == look => range.end = at + 1,
            _ => found.push((at..at + 1, look)),
        }
    }
    found.retain(|(range, look)| *look != Look::default() && !source[range.clone()].trim().is_empty());
    found
}

/// Where a place in the text that a person reads is in its Markdown source. `shown` is the text without signs. The letters around
/// the place decide, because the source of a diagram has words that are not shown.
pub fn place_of(source: &str, shown: &str, at: usize) -> usize {
    /// So many letters on each side tell one place from another.
    const AROUND: usize = 48;
    let mut is_sign = vec![false; source.len()];
    for (range, _) in looks(source).into_iter().filter(|(_, look)| look.part == Part::Sign) {
        is_sign[range].fill(true);
    }
    let letters: Vec<(usize, char)> = source.char_indices().filter(|(at, letter)| !is_sign[*at] && !letter.is_whitespace()).collect();
    let words = |text: &str| text.chars().filter(|letter| !letter.is_whitespace()).collect::<Vec<char>>();
    let (before, after) = (words(&shown[..at]), words(&shown[at..]));
    // Between a word and the space after it, the caret belongs to the word.
    let is_after = shown[at..].chars().next().is_none_or(char::is_whitespace);
    let fit = |place: usize| {
        let same_before = letters[..place].iter().rev().zip(before.iter().rev()).take(AROUND).take_while(|((_, a), b)| a == *b).count();
        let same_after = letters[place..].iter().zip(&after).take(AROUND).take_while(|((_, a), b)| a == *b).count();
        let is_there = if is_after { same_before > 0 } else { same_after > 0 };
        is_there.then_some((same_before + same_after, std::cmp::Reverse(place.abs_diff(before.len()))))
    };
    let best = (0..=letters.len()).filter_map(|place| Some((fit(place)?, place))).max();
    best.map_or(source.len(), |(_, place)| if is_after { letters[place - 1].0 + letters[place - 1].1.len_utf8() } else { letters[place].0 })
}

/// Colors addresses that were written without any signs.
fn find_bare_links(source: &str, all: &mut [Look]) {
    // Only lines with the start of an address are worth a closer look.
    for (at, _) in source.match_indices("http").chain(source.match_indices("www.")) {
        let start = source[..at].rfind('\n').map_or(0, |line_break| line_break + 1);
        let line = source[start..].split('\n').next().unwrap_or_default();
        let Some((found, _)) = next_bare_link(line, at - start) else { continue };
        let place = &mut all[start + found.start..start + found.end];
        if place.iter().all(|look| look.part == Part::Words) {
            place.iter_mut().for_each(|look| look.part = Part::Link);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The styled parts, each with letters for its look: b, i and s, and + for a sign, @ for a link and ` for code.
    fn shown(source: &str) -> Vec<(&str, String)> {
        let name = |look: Look| {
            let part = match look.part { Part::Words => "", Part::Sign => "+", Part::Link => "@", Part::Code => "`" };
            [part, if look.is_bold { "b" } else { "" }, if look.is_italic { "i" } else { "" }, if look.is_struck { "s" } else { "" }].concat()
        };
        looks(source).into_iter().map(|(range, look)| (source[range].trim(), name(look))).collect()
    }

    fn check(source: &str, expected: &[(&str, &str)]) {
        assert_eq!(shown(source), expected.iter().map(|(text, look)| (*text, look.to_string())).collect::<Vec<_>>(), "{source:?}");
    }

    #[test]
    fn signs_are_quiet_and_words_look_as_they_will() {
        check("# Head\ntext", &[("#", "+b"), ("Head", "b")]);
        check("a **b** *c* ~~d~~ ~e~ `f` \\*", &[("**", "+b"), ("b", "b"), ("**", "+b"), ("*", "+i"), ("c", "i"), ("*", "+i"), ("~~", "+"), ("d", "s"), ("~~", "+"), ("`", "+"), ("f", "`"), ("`", "+"), ("\\", "+")]);
        check("> a\n> b\n\n- c\n2. d\n- [x] e\n\n---", &[(">", "+"), (">", "+"), ("-", "+"), ("2.", "+"), ("- [x]", "+"), ("---", "+")]);
        check("[a](https://b.example \"c\") ![d](e.png) https://f.example.", &[("[", "+"), ("a", "@"), ("](https://b.example \"c\")", "+"), ("![", "+"), ("](e.png)", "+"), ("https://f.example", "@")]);
        check("|a|b|\n|-|-|\n|c|d|", &[("|", "+"), ("|", "+"), ("|\n|-|-|\n|", "+"), ("|", "+"), ("|", "+")]);
        check("H<sub>2</sub>O <b>", &[("<sub>", "+"), ("</sub>", "+")]);
    }

    #[test]
    fn code_and_formulas_have_no_signs_inside() {
        check("```js\na **b**\n\nc\n```", &[("```js", "+"), ("a **b**\n\nc", "`"), ("```", "+")]);
        check("```\nnot closed *a*", &[("```", "+"), ("not closed *a*", "`")]);
        check("x $a_1 b_1$ y\n\n$$\n\\sum *x*\n$$", &[("$a_1 b_1$", "`"), ("$$\n\\sum *x*\n$$", "`")]);
        check("costs $5 and $6", &[]);
    }

    #[test]
    fn unfinished_signs_are_words() {
        for source in ["", "**bol", "*a", "`co", "[a](b", "[a]", "![", "$x", "~~a", "\\"] {
            check(source, &[]);
        }
    }

    #[test]
    fn places_count_bytes_and_looks_are_nested() {
        check("👩‍🚀 **漢字** é", &[("**", "+b"), ("漢字", "b"), ("**", "+b")]);
        check("- [x **漢 *y***](u) z", &[("- [", "+"), ("x", "@"), ("**", "+b"), ("漢", "@b"), ("*", "+bi"), ("y", "@bi"), ("*", "+bi"), ("**", "+b"), ("](u)", "+")]);
        check("> # **a**", &[(">", "+"), ("# **", "+b"), ("a", "b"), ("**", "+b")]);
    }

    /// Run it with `--release`: a person types while this runs.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "only a release build is as fast as the app")]
    fn a_long_note_takes_less_than_two_milliseconds() {
        let part = "## A head\n\nSome **bold**, *italic* and `code` words with a [link](https://a.example/x), $x^2$ and https://b.example here.\n\n- one\n- [ ] two\n\n> 漢字 👩‍🚀\n\n";
        let source = part.repeat(20_000 / part.chars().count() + 1);
        let times = (0..20).map(|_| {
            let start = std::time::Instant::now();
            assert!(looks(&source).len() > 1000);
            start.elapsed()
        });
        let best = times.min().unwrap();
        println!("{} letters in {best:?}", source.chars().count());
        assert!(best < std::time::Duration::from_millis(2), "{best:?}");
    }
}

#[test]
fn every_letter_that_is_shown_has_its_place_in_the_source() {
    let source = "# Rivers\n\nA river, and **a river** again, at [the river](https://river.example/a) with `river()`.\n\n```mermaid\ngraph TD\n  river --> sea\n```\n\n- Река и *река*\n- a river\n\n| river | sea |\n| --- | --- |\n| a river | the sea |\n\n> A river ends.\n";
    let shown = super::markdown::parse(source).text;
    let mut last = 0;
    for (at, letter) in shown.char_indices().filter(|(_, letter)| !letter.is_whitespace()) {
        let place = place_of(source, &shown, at);
        assert_eq!(source[place..].chars().next(), Some(letter), "{at} in {shown:?}");
        assert!(place >= last, "{letter} at {at} comes after the letter before it");
        last = place;
    }
    let river = shown.find("river again").unwrap();
    assert_eq!(&source[place_of(source, &shown, river)..][..8], "river** ");
    // At the end of a word the caret stands right after it, inside the marks.
    assert_eq!(&source[place_of(source, &shown, river + 5)..][..8], "** again");
    assert_eq!(place_of(source, &shown, shown.len()), source.trim_end().len());
    assert_eq!(place_of("Words", "", 0), 5, "without anything to go by it is the end");
}
