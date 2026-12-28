//! Draws formulas, diagrams and pages of HTML in one hidden web view and keeps the drawings as PDF.
//! The web view starts when the first drawing is needed. The canvas only ever shows pictures.

pub mod edge;
pub mod raster;
pub mod web;

use crate::text::figure::{Measure, Piece};
use anyhow::{Context, Result, ensure};
use raster::Area;
use serde_json::{Value, json};
use std::{ops::Range, sync::Arc};
use web::Web;

pub enum Job {
    /// The TeX of each formula and whether it stands on its own line, all in one color.
    Math { formulas: Vec<(Arc<str>, bool)>, ink: u32 },
    /// `is_open` says that pictures from the web may load. It needs a web view that can.
    Show { source: Arc<str>, width: f32, em: f32, is_dark: bool, is_open: bool },
    Mermaid { source: Arc<str>, is_dark: bool, is_open: bool },
}

pub struct Drawing {
    pub pdf: Arc<Vec<u8>>,
    pub measure: Measure,
    /// The part of the page that shows each piece.
    pub areas: Vec<Area>,
    /// How far each picture reaches past its piece on every side, because letters lean out of their boxes.
    pub margin: f32,
    pub letters: Letters,
    pub links: Vec<(Area, String)>,
    /// Whether pictures from the web are still missing.
    pub is_loading: bool,
}

/// The text in a drawing and where each letter stands.
#[derive(Default)]
pub struct Letters {
    pub text: String,
    /// Where each visible letter is in the text, and its place in the drawing.
    pub boxes: Vec<(Range<usize>, Area)>,
}

/// How far the picture of a formula reaches past it, in the size of its letters. `page.js` leaves this much room.
const MARGIN: f32 = 0.5;

impl Job {
    pub fn is_open(&self) -> bool {
        matches!(self, Job::Show { is_open: true, .. } | Job::Mermaid { is_open: true, .. })
    }

    fn to_json(&self) -> Value {
        match self {
            Job::Math { formulas, ink } => {
                let formulas: Vec<Value> = formulas.iter().map(|(tex, is_display)| json!({ "tex": &**tex, "display": is_display })).collect();
                json!({ "kind": "math", "formulas": formulas, "ink": format!("#{ink:06x}") })
            }
            Job::Show { source, width, em, is_dark, is_open } => json!({ "kind": "show", "source": &**source, "width": width, "em": em, "dark": is_dark, "open": is_open }),
            Job::Mermaid { source, is_dark, is_open } => json!({ "kind": "mermaid", "source": &**source, "dark": is_dark, "open": is_open }),
        }
    }
}

/// Draws a job. Math gives a drawing for each formula, everything else one. A drawing that failed is none.
/// An error means that the web view itself is broken.
pub async fn draw(web: &Web, job: &Job) -> Result<Vec<Option<Drawing>>> {
    let answer = web.call("drawing", &job.to_json()).await?;
    if answer["failed"] == true {
        return Ok(vec![None]);
    }
    let [_, _, w, h] = area(&answer["page"]).context("The drawing has no size.")?;
    ensure!(w > 0. && h > 0., "The drawing is empty.");
    let pdf = Arc::new(web.print(w.into(), h.into()).await?);
    let margin = if matches!(job, Job::Math { .. }) { MARGIN } else { 0. };
    let figures = answer["figures"].as_array().context("There are no drawings.")?;
    let drawings = figures.iter().map(|figure| {
        let pieces = figure["pieces"].as_array().filter(|pieces| !pieces.is_empty())?;
        let size = |piece: &Value| {
            let [width, above, below] = numbers(&piece["size"])?;
            Some(Piece { width, above, below })
        };
        Some(Drawing {
            pdf: pdf.clone(),
            measure: Measure { pieces: pieces.iter().map(size).collect::<Option<_>>()?, has_tag: figure["tag"] == true },
            areas: pieces.iter().map(|piece| area(&piece["area"])).collect::<Option<_>>()?,
            margin,
            letters: letters(&answer["letters"]),
            is_loading: answer["loading"] == true,
            links: answer["links"].as_array().into_iter().flatten().filter_map(|link| Some((area(&link["area"])?, link["address"].as_str()?.to_string()))).collect(),
        })
    });
    Ok(drawings.collect())
}

/// Waits until the pictures from the web are there, or a while has passed.
pub async fn loaded(web: &Web) -> Result<()> {
    web.call("loaded", &json!({})).await.map(drop)
}

fn numbers<const N: usize>(list: &Value) -> Option<[f32; N]> {
    let numbers: Vec<f32> = list.as_array()?.iter().map(|n| n.as_f64().map(|n| n as f32)).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

fn area(list: &Value) -> Option<Area> {
    numbers(list)
}

/// JavaScript counts letters in UTF-16 units, and here they are counted in bytes.
fn letters(found: &Value) -> Letters {
    let text = found["text"].as_str().unwrap_or_default().to_string();
    let mut places = text.char_indices();
    let (mut units, mut boxes) = (0, vec![]);
    for letter in found["boxes"].as_array().into_iter().flatten() {
        let Some([index, x, y, w, h]) = numbers::<5>(letter) else { continue };
        for (at, c) in places.by_ref() {
            units += c.len_utf16();
            if units > index as usize {
                boxes.push((at..at + c.len_utf8(), [x, y, w, h]));
                break;
            }
        }
    }
    Letters { text, boxes }
}

impl Letters {
    /// The letter closest to a point of the drawing. A line counts more than a column.
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let distance = |[left, top, w, h]: Area| {
            let past = |from: f32, to: f32, at: f32| (from - at).max(at - to).max(0.);
            past(top, top + h, y) * 4. + past(left, left + w, x)
        };
        (0..self.boxes.len()).min_by(|a, b| distance(self.boxes[*a].1).total_cmp(&distance(self.boxes[*b].1)))
    }

    /// The text between two letters, and the lines it covers.
    pub fn between(&self, a: usize, b: usize) -> (String, Vec<Area>) {
        let letters = &self.boxes[a.min(b)..=a.max(b)];
        let text = self.text[letters[0].0.start..letters[letters.len() - 1].0.end].trim().to_string();
        let mut lines: Vec<Area> = vec![];
        for (_, [x, y, w, h]) in letters {
            match lines.last_mut() {
                // The next letter of the same line, after a space at most.
                Some(line) if (line[1] - y).abs() < 1. && (line[3] - h).abs() < 1. && *x >= line[0] && x - (line[0] + line[2]) < *h => line[2] = (x + w - line[0]).max(line[2]),
                _ => lines.push([*x, *y, *w, *h]),
            }
        }
        (text, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_letters_become_text_and_lines() {
        let found = json!({ "text": "é a\nbc", "boxes": [[0, 0, 0, 10, 20], [2, 15, 0, 10, 20], [4, 0, 20, 10, 20], [5, 10, 20, 10, 20]] });
        let letters = letters(&found);
        let (from, to) = (letters.at(3., 5.).unwrap(), letters.at(12., 90.).unwrap());
        assert_eq!(letters.between(to, from), ("é a\nbc".to_string(), vec![[0., 0., 25., 20.], [0., 20., 20., 20.]]));
    }
}
