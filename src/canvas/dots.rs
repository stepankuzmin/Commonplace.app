//! The dots in the margin of a document: one for each note that stays with its text, and in the reader one for each branch.

use super::{BUTTONS, CanvasView, view::TextView};
use crate::theme::Theme;
use gpui::{
    AnyElement, App, BorderStyle, Bounds, Context, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Styled, Window, bounds, div, point, px, quad, size,
};
use std::ops::Range;

const RADIUS: f32 = 3.5;
/// A dot for the whole document is a larger ring, and it comes first.
const WHOLE_RADIUS: f32 = 4.5;
const WHOLE_TOP: f32 = 2.;
/// Dots are at least this far from each other.
const GAP: f32 = 14.;
/// A dot can be pressed this far from its middle.
const REACH: f32 = 12.;

pub(super) struct Dot {
    pub child: usize,
    pub center: Point<Pixels>,
    pub scale: f32,
}

/// What the pointer is on: a dot, or the text that the dot is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pointed {
    pub child: usize,
    pub is_dot: bool,
}

/// The tops of the dots from the middles of their lines. A dot without a line belongs to the whole document.
fn column(middles: impl IntoIterator<Item = Option<f32>>) -> Vec<f32> {
    let mut last = f32::NEG_INFINITY;
    let tops = middles.into_iter().map(|middle| {
        last = middle.map_or(WHOLE_TOP, |middle| middle - RADIUS).max(last + GAP);
        last
    });
    tops.collect()
}

impl CanvasView {
    /// The dots of a document where the person sees it now.
    pub(super) fn dots_of(&self, card: usize) -> Vec<Dot> {
        let pane = self.reader.index_of(&self.cards[card].id).filter(|_| self.reader.is_shown);
        if pane.is_none() && (self.cards[card].is_collapsed || self.camera_of(card).scale < BUTTONS) {
            return vec![];
        }
        if self.cards[card].is_pdf {
            return self.dots_on_pdf(card);
        }
        let is_in_margin = |child: &usize| match self.cards[*child].is_docked {
            // A reaction shows on its passage. Only one that has lost its passage needs a dot.
            true => !self.is_reaction(*child) || !self.cards[card].is_pending && !self.cards[*child].is_about_a_part(),
            // In the canvas view a branch has a card of its own.
            false => pane.is_some(),
        };
        let mut children: Vec<usize> = self.children[card].iter().copied().filter(is_in_margin).collect();
        if children.is_empty() {
            return vec![];
        }
        children.sort_by_key(|child| (self.cards[*child].anchor.as_ref().map(|anchor| anchor.range.start), *child));
        let view = self.text_view(card);
        let scale = view.scale;
        // The top of the column and the middle of a small dot, in the window.
        let (top, x) = match pane {
            Some(pane) => {
                let right = view.origin.x + px(self.reader.panes[pane].layout_width());
                (self.column_top(pane), if right + px(26.) > view.clip.right() { right - px(4. + RADIUS) } else { right + px(12. + RADIUS) })
            }
            None => (view.clip.top() - px(self.cards[card].live().scroll * scale), view.clip.right() - px((4. + RADIUS) * scale)),
        };
        let from_top = f32::from(view.origin.y - top) / scale;
        let middle = |child: &usize| self.cards[*child].anchor.as_ref().and_then(|anchor| view.layout.line_of(anchor.range.start)).map(|line| from_top + line.y + line.height / 2.);
        let tops = column(children.iter().map(middle));
        let place = |(child, y): (usize, f32)| Dot { child, center: point(x, top + px((y + self.radius(child)) * scale)), scale };
        children.into_iter().zip(tops).map(place).collect()
    }

    /// The dots beside the pages of a PDF stand inside its edge, and those of pages out of sight are not there.
    fn dots_on_pdf(&self, card: usize) -> Vec<Dot> {
        let is_reading = self.reader.is_shown;
        let Some((host, scale)) = self.pdf_host(card) else { return vec![] };
        let is_in_margin = |child: &usize| if self.cards[*child].is_docked { !self.is_reaction(*child) } else { is_reading };
        let mut children: Vec<usize> = self.children[card].iter().copied().filter(|child| self.cards[*child].marks.is_none()).collect();
        children.extend(self.pdf_marks(card));
        children.retain(is_in_margin);
        let tops = column(children.iter().map(|child| self.pdf_mark_place(*child).map(|place| f32::from(place.center().y - host.top()) / scale)));
        let place = |(child, y): (usize, f32)| Dot { child, center: point(host.right() - px((4. + RADIUS) * scale), host.top() + px((y + self.radius(child)) * scale)), scale };
        children.into_iter().zip(tops).map(place).filter(|dot| host.contains(&dot.center)).collect()
    }

    fn radius(&self, child: usize) -> f32 {
        if self.cards[child].is_about_a_part() { RADIUS } else { WHOLE_RADIUS }
    }

    pub(super) fn is_reaction(&self, card: usize) -> bool {
        self.canvas.as_ref().and_then(|canvas| canvas.document(&self.cards[card].id)).is_some_and(|document| document.is_reaction())
    }

    pub(super) fn dot_at(&self, card: usize, at: Point<Pixels>) -> Option<usize> {
        let far = |dot: &Dot| f32::from((at.x - dot.center.x).abs().max((at.y - dot.center.y).abs())) / dot.scale;
        self.dots_of(card).into_iter().filter(|dot| far(dot) < REACH).min_by(|a, b| far(a).total_cmp(&far(b))).map(|dot| dot.child)
    }

    /// The branch, note or reaction that is about the passage at a point of the window. The shortest passage wins.
    pub(super) fn passage_at(&self, card: usize, at: Point<Pixels>) -> Option<usize> {
        if self.cards[card].is_pdf {
            return self.pdf_mark_at(card, at);
        }
        self.passages_at(card, at).next()
    }

    /// All passages at a point of the window, from the shortest to the longest.
    fn passages_at(&self, card: usize, at: Point<Pixels>) -> impl Iterator<Item = usize> + use<> {
        let view = self.text_view(card);
        let range = |child: &usize| self.cards[*child].anchor.as_ref().map(|anchor| anchor.range.clone());
        let mut found: Vec<usize> = self.children[card].iter().copied().filter(|child| range(child).is_some_and(|range| view.is_on(&range, at))).collect();
        found.sort_by_key(|child| range(child).map(|range| range.len()));
        found.into_iter()
    }

    /// Lights up the dot, the passage and the curve that belong to what is under the pointer.
    pub(super) fn point_at(&mut self, card: Option<usize>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let pointed = card.and_then(|card| {
            let dot = self.dot_at(card, at).map(|child| Pointed { child, is_dot: true });
            dot.or_else(|| Some(Pointed { child: self.passage_at(card, at)?, is_dot: false }))
        });
        let around = match (card, pointed) {
            (Some(card), Some(Pointed { is_dot: false, .. })) if !self.cards[card].is_pdf => self.passages_at(card, at).skip(1).collect(),
            _ => vec![],
        };
        if self.pointed != pointed || self.around != around {
            (self.pointed, self.around) = (pointed, around);
            self.point_at_reaction(pointed.map(|pointed| pointed.child).filter(|child| self.is_reaction(*child)), cx);
            cx.notify();
        }
    }

    /// Whether the text a card is about stands out, because the pointer is on one of the two.
    pub(super) fn is_pointed(&self, child: usize) -> bool {
        self.pointed.is_some_and(|pointed| pointed.child == child)
    }

    pub(super) fn paint_margin(&self, card: usize, paper: Hsla, theme: &Theme, window: &mut Window, cx: &App) {
        for Dot { child, center, scale } in self.dots_of(card) {
            let shown = &self.cards[child];
            let ink = if shown.is_note { theme.note_ink } else { theme.accent };
            let is_open = !shown.is_docked && self.reader.index_of(&shown.id).is_some();
            if let Some((since, moves)) = shown.tail.caret() {
                let turn = if cx.reduce_motion() || !moves { 0. } else { since.elapsed().as_secs_f32() / 0.8 };
                paint_waiting(center, turn, ink, window);
                continue;
            }
            let growth = if !self.is_pointed(child) { 1. } else if shown.is_docked { 1.12 } else { 1.3 };
            let radius = self.radius(child) * growth * scale;
            let mut circle = |radius: f32, color: Hsla, line: f32, line_color: Hsla| {
                let area = bounds(center - point(px(radius), px(radius)), size(px(radius * 2.), px(radius * 2.)));
                window.paint_quad(quad(area, px(radius), color, px(line), line_color, BorderStyle::Solid));
            };
            if is_open {
                circle(radius + 3.5 * scale, theme.accent.opacity(0.55), 0., ink);
            }
            circle(radius + 2. * scale, paper, 0., ink);
            if shown.is_about_a_part() { circle(radius, ink, 0., ink) } else { circle(radius, paper, 2. * scale, ink) }
        }
    }

    /// The question of the branch whose dot is under the pointer, beside the dot.
    pub(super) fn dot_tip(&self, card: usize, area: Bounds<Pixels>, cx: &Context<Self>) -> Option<AnyElement> {
        let child = self.pointed.filter(|pointed| pointed.is_dot && !self.cards[pointed.child].is_docked)?.child;
        let dot = self.dots_of(card).into_iter().find(|dot| dot.child == child)?;
        let document = self.canvas.as_ref()?.document(&self.cards[child].id)?;
        let theme = *cx.global::<Theme>();
        let words = document.origin["question"].as_str().filter(|question| !question.is_empty()).unwrap_or(if document.title.is_empty() { "Untitled" } else { &document.title });
        let tip = crate::controls::popover(&theme).max_w(px(240.)).px(px(10.)).py(px(6.)).rounded(px(8.)).text_size(px(12.)).line_height(px(17.)).text_color(theme.heading).child(words.to_string());
        let right = area.right() - dot.center.x + px(RADIUS + 12.);
        let row = div().absolute().right(right).top(dot.center.y - area.top() - px(200.)).h(px(400.)).flex().items_center().child(tip);
        Some(row.id("dot-tip").into_any_element())
    }

    /// Where a dot is, or the first line of the passage when there is no dot.
    pub(super) fn place_of_note(&self, child: usize, is_dot: bool) -> Option<Bounds<Pixels>> {
        let card = self.parents[child]?;
        let is_pdf = self.cards[card].is_pdf;
        let clip = if is_pdf { self.pdf_host(card)?.0 } else { self.text_view(card).clip };
        let dot = self.dots_of(card).into_iter().find(|dot| dot.child == child).map(|dot| {
            let reach = px(RADIUS * dot.scale);
            bounds(dot.center - point(reach, reach), size(reach * 2., reach * 2.))
        });
        let passage = || if is_pdf { self.pdf_mark_place(child) } else { self.first_line_of(child) };
        let place = if is_dot { dot.or_else(passage) } else { passage().or(dot) };
        place.filter(|place| place.top() >= clip.top() && place.bottom() <= clip.bottom())
    }

    fn first_line_of(&self, child: usize) -> Option<Bounds<Pixels>> {
        let anchor = self.cards[child].anchor.as_ref()?;
        self.text_view(self.parents[child]?).first_line(&anchor.range)
    }
}

/// A ring that turns while the answer is written.
fn paint_waiting(center: Point<Pixels>, turn: f32, color: Hsla, window: &mut Window) {
    const STEPS: usize = 20;
    for step in 0..STEPS {
        let share = step as f32 / STEPS as f32;
        let angle = (turn + share) * std::f32::consts::TAU;
        let at = center + point(px(4. * angle.sin()), px(-4. * angle.cos()));
        let color = color.opacity(0.14 + 0.86 * ((share - 0.18) / 0.82).max(0.));
        window.paint_quad(quad(bounds(at - point(px(1.), px(1.)), size(px(2.), px(2.))), px(1.), color, px(0.), color, BorderStyle::Solid));
    }
}

impl TextView<'_> {
    /// The first line of a passage, in the window.
    pub fn first_line(&self, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        let line = self.layout.line_of(range.start)?;
        let end = range.end.min(line.range.end).max(range.start);
        self.passage(&(range.start..end))
    }
}

#[test]
fn dots_stand_on_their_lines_and_make_room_for_each_other() {
    assert_eq!(column([None, None, Some(20.), Some(21.), Some(100.)]), [2., 16., 30., 44., 96.5]);
    assert_eq!(column([Some(10.), Some(40.)]), [6.5, 36.5]);
}
