//! Where cards are and where new ones go, as far as that follows from the canvas.

use super::{Canvas, CHILD_SIZE, Document, ROOT_SIZE};

pub const FROM_PARENT: f32 = 70.;
pub const BETWEEN: f32 = 30.;
/// How tall a collapsed card is.
pub const FOLDED: f32 = 36.;
/// A note that is on no card is smaller than an answer.
pub const NOTE_SIZE: (f64, f64) = (300., 180.);

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
    pub fn grown(&self, by: f32) -> Rect {
        Rect { x: self.x - by, y: self.y - by, w: self.w + 2. * by, h: self.h + 2. * by }
    }
    pub fn union(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Rect { x, y, w: self.right().max(other.right()) - x, h: self.bottom().max(other.bottom()) - y }
    }
}

/// Finds a place for a card: beside its parent if it is about a passage, or below it if it follows up on the whole document.
/// `same` are the branches of the parent on that side, and `others` is everything else that may be in the way.
pub fn place_child(parent: Rect, is_followup: bool, same: &[Rect], others: &[Rect], (w, h): (f32, f32)) -> (f32, f32) {
    let (x, mut y) = if is_followup { (parent.x, parent.bottom() + FROM_PARENT) } else { (parent.right() + FROM_PARENT, parent.y) };
    for branch in same {
        y = y.max(branch.bottom() + BETWEEN);
    }
    let mut others = others.to_vec();
    others.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    // Every step moves the card below another branch, so each branch can move it only once.
    while let Some(other) = others.iter().find(|other| is_above_or_below(other, x, w) && other.y < y + h + BETWEEN && other.bottom() + BETWEEN > y) {
        y = other.bottom() + BETWEEN;
    }
    (x, y)
}

pub fn is_above_or_below(other: &Rect, x: f32, w: f32) -> bool {
    other.x < x + w && x < other.right()
}

/// Moves every card below `root` to its place, and returns which cards these are. Other cards stay where they are.
pub fn arrange(root: usize, frames: &mut [Rect], children: &[Vec<usize>], is_followup: &[bool]) -> Vec<usize> {
    /// Places a card with everything below it and returns the space they take. `placed` gets the cards one branch after another.
    fn place(card: usize, x: f32, y: f32, frames: &mut [Rect], children: &[Vec<usize>], is_followup: &[bool], placed: &mut Vec<usize>) -> Rect {
        placed.push(card);
        (frames[card].x, frames[card].y) = (x, y);
        let own = frames[card];
        let (mut all, mut beside) = (own, None::<Rect>);
        let mut next = own.y;
        for &child in children[card].iter().filter(|child| !is_followup[**child]) {
            let branch = place(child, own.right() + FROM_PARENT, next, frames, children, is_followup, placed);
            beside = Some(beside.map_or(branch, |beside| beside.union(&branch)));
            all = all.union(&branch);
            next = branch.bottom() + BETWEEN;
        }
        let mut next = own.bottom() + FROM_PARENT;
        for &child in children[card].iter().filter(|child| is_followup[**child]) {
            let first = placed.len();
            let mut branch = place(child, own.x, next, frames, children, is_followup, placed);
            // A wide branch below would run into the ones beside the card, so it goes under all of them.
            if let Some(beside) = beside.filter(|beside| beside.intersects(&branch)) {
                let down = beside.bottom() + BETWEEN - branch.y;
                placed[first..].iter().for_each(|moved| frames[*moved].y += down);
                branch.y += down;
            }
            all = all.union(&branch);
            next = branch.bottom() + BETWEEN;
        }
        all
    }
    let mut placed = vec![];
    place(root, 0., 0., frames, children, is_followup, &mut placed);
    placed
}

impl Canvas {
    /// Where a card is, as large as the person sees it when the canvas has measured it, and else as large as it can get.
    pub fn frame(&self, document: &Document) -> Rect {
        let (w, h) = document.size.map_or(if document.id == self.root_id { ROOT_SIZE } else { CHILD_SIZE }, |(w, h)| (w as f32, h as f32));
        let h = if document.collapsed { FOLDED } else { self.live.heights.get(&document.id).copied().unwrap_or(h) };
        Rect { x: document.position.0 as f32, y: document.position.1 as f32, w, h }
    }

    /// The cards that take up space on the canvas.
    pub fn placed(&self) -> impl Iterator<Item = &Document> {
        self.documents.values().map(|document| &**document).filter(|document| !document.is_docked())
    }

    /// A card with everything below it, as far as it takes up space.
    fn branch_frame(&self, document: &Document) -> Rect {
        let below = self.children(&document.id).filter(|child| !child.is_docked() && !document.collapsed);
        below.fold(self.frame(document), |all, child| all.union(&self.branch_frame(child)))
    }

    /// A free place for a card that belongs to another one. None if there is no such card.
    pub fn place_below(&self, parent: &str) -> Option<(f64, f64)> {
        let document = self.document(parent)?;
        let (same, others): (Vec<&Document>, Vec<&Document>) = self.children(parent).filter(|child| !child.is_docked()).partition(|child| child.is_followup());
        let frames = |cards: Vec<&Document>| cards.into_iter().map(|card| self.branch_frame(card)).collect::<Vec<_>>();
        let everything = self.placed().filter(|other| other.id != document.id).map(|other| self.frame(other));
        let others: Vec<Rect> = frames(others).into_iter().chain(everything).collect();
        let (x, y) = place_child(self.frame(document), true, &frames(same), &others, CHILD_SIZE);
        Some((x.into(), y.into()))
    }

    /// A free place to the right of all cards.
    pub fn place_beside_all(&self) -> (f64, f64) {
        let frames: Vec<Rect> = self.placed().map(|document| self.frame(document)).collect();
        let right = frames.iter().map(Rect::right).fold(0., f32::max);
        let top = frames.iter().map(|frame| frame.y).reduce(f32::min).unwrap_or_default();
        ((right + FROM_PARENT).into(), top.into())
    }
}
