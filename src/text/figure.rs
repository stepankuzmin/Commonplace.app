//! What a text shows that is not written: images, formulas, diagrams and small pages of HTML.
//! It says how large they are. `drawing` draws them.

use super::{markdown::Ink, remote};
use crate::book::loads::digest;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::{Arc, RwLock},
};

/// Where an image comes from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Origin {
    Text,
    Pasted,
    /// The saved picture of the place in a PDF that the document is about. It stands above the text.
    Area,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Image { address: String, alt: String, origin: Origin },
    Math { is_display: bool },
    /// HTML, CSS and SVG.
    Show,
    Mermaid,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Figure {
    /// The characters it stands for in the text. An image, a diagram and a page have none.
    pub range: Range<usize>,
    pub kind: Kind,
    /// The TeX, the HTML or the text of the diagram.
    pub source: Arc<str>,
    /// The id of its block, which questions about it refer to.
    pub id: Option<String>,
    /// The size of the letters around it, relative to the size of the document's text.
    pub size: f32,
    pub ink: Ink,
    pub web: Web,
}

/// Whether a figure shows pictures from the web.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Web {
    None,
    /// They wait for a click.
    Blocked,
    Open,
}

/// Names a drawing: the same source at the same width and text size looks the same.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    source: u64,
    /// The bits of the width and the text size, for pages that lines wrap in.
    width: u32,
    em: u32,
    /// Whether it shows its pictures from the web.
    is_open: bool,
}

impl Figure {
    pub fn key(&self, width: f32, em: f32) -> Key {
        let mut hasher = DefaultHasher::new();
        match &self.kind {
            Kind::Image { address, .. } => (0, address).hash(&mut hasher),
            Kind::Math { is_display } => (1, is_display, &self.source).hash(&mut hasher),
            Kind::Show => (2, &self.source).hash(&mut hasher),
            Kind::Mermaid => (3, &self.source).hash(&mut hasher),
        }
        let (width, em) = if self.kind == Kind::Show { (width.to_bits(), em.to_bits()) } else { (0, 0) };
        Key { source: hasher.finish(), width, em, is_open: self.web == Web::Open }
    }

    /// What it shows from the web: the name under which the person allows it, and the addresses. The name is the address of an image, or the digest of a block.
    pub fn remote(&self) -> Option<(String, Vec<String>)> {
        let (name, addresses) = match &self.kind {
            Kind::Image { address, .. } => return remote::is_web(address).then(|| (address.clone(), vec![address.clone()])),
            Kind::Show => (&self.source, remote::in_page(&self.source)),
            Kind::Mermaid => (&self.source, remote::in_diagram(&self.source)),
            Kind::Math { .. } => return None,
        };
        (!addresses.is_empty()).then(|| (digest(name), addresses))
    }

    /// Whether it takes a line of its own, in a box.
    pub fn is_boxed(&self) -> bool {
        matches!(self.kind, Kind::Show | Kind::Mermaid)
    }
}

impl Key {
    pub fn width(&self) -> f32 {
        f32::from_bits(self.width)
    }

    pub fn em(&self) -> f32 {
        f32::from_bits(self.em)
    }
}

/// A part of a drawing that a line never breaks. Formulas are measured in the size of the letters around them, everything else in points.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Piece {
    pub width: f32,
    /// How far it reaches above and below the line that letters stand on.
    pub above: f32,
    pub below: f32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Measure {
    pub pieces: Vec<Piece>,
    /// The last piece is the number of the formula, at the right edge.
    pub has_tag: bool,
}

/// Every size that is known so far. Drawings that failed have none. All threads share it.
#[derive(Clone, Default)]
pub struct Sizes(Arc<RwLock<HashMap<Key, Option<Measure>>>>);

pub enum Size {
    Unknown,
    Failed,
    Known(Measure),
}

impl Sizes {
    pub fn get(&self, key: &Key) -> Size {
        match self.0.read().expect("sizes are never left half changed").get(key) {
            None => Size::Unknown,
            Some(None) => Size::Failed,
            Some(Some(measure)) => Size::Known(measure.clone()),
        }
    }

    /// The height that the same page had at another width.
    pub fn last(&self, key: &Key) -> Option<f32> {
        let sizes = self.0.read().expect("sizes are never left half changed");
        sizes.iter().filter(|(other, _)| other.source == key.source).find_map(|(_, measure)| Some(measure.as_ref()?.pieces.first()?.above))
    }

    /// Remembers a size. Returns whether it is news.
    pub fn set(&self, key: Key, measure: Option<Measure>) -> bool {
        self.0.write().expect("sizes are never left half changed").insert(key, measure.clone()) != Some(measure)
    }
}
