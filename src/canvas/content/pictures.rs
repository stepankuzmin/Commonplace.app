//! Makes the pictures of figures on other threads and keeps them. A frame only paints what is ready.

use super::{super::{CanvasView, ZOOM_REST}, images::{self, Image}};
use crate::{
    drawing::{self, Drawing, Job, edge, raster, web::Web},
    text::{
        figure::{self, Figure, Key, Kind, Measure, Piece, Size, Sizes},
        layout::{Placed, TextLayout},
    },
    theme::Theme,
};
use anyhow::Result;
use futures::{FutureExt, future::Either};
use gpui::{AppContext, Bounds, Context, Pixels, RenderImage, Rgba, Subscription, Task, Window, bounds, point, px, size};
use objc2::MainThreadMarker;
use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The color of a formula, or whether the theme is dark.
type Look = u32;
type Name = (Key, Look);

#[derive(Clone)]
enum Source {
    Page(Arc<Drawing>),
    Image(Image),
}

/// The pixels of one piece of a figure.
struct Picture {
    /// None until it is drawn for the first time.
    image: Option<Arc<RenderImage>>,
    /// How many of its pixels a point of the source takes.
    scale: f32,
    /// The size that is being drawn now.
    next: Option<f32>,
    painted: Cell<Instant>,
}

/// A drawing that waits for the web view.
struct Want {
    name: Name,
    figure: Figure,
}

pub struct Pictures {
    pub sizes: Sizes,
    /// What pictures are made from. None while it is on its way, and when it failed.
    sources: HashMap<Name, Option<Source>>,
    pictures: HashMap<(Name, usize), Picture>,
    wanted: Vec<Want>,
    is_drawing: bool,
    loading: usize,
    web: Option<Rc<Web>>,
    /// The web view for blocks that may load pictures from the web. It exists only after the person allowed some.
    open_web: Option<Rc<Web>>,
    /// What was asked from the loader and the web view, for tests.
    #[cfg(test)]
    pub asked: Vec<(String, bool)>,
    /// Pictures that the graphics processor no longer needs.
    old: Vec<Arc<RenderImage>>,
    started: Instant,
    /// Wakes the canvas view for the next picture of an image that moves.
    tick: Option<Task<()>>,
    uncovered: Option<Subscription>,
}

/// The web view goes away when nothing was drawn for this long, because it takes more memory than the app.
const REST: Duration = Duration::from_secs(60);
/// The longest one drawing may take.
const PATIENCE: Duration = Duration::from_secs(15);
const MOST_FORMULAS: usize = 60;
const MOST_LOADING: usize = 4;
/// Pictures that are not on the screen go away when all of them take more than this.
const MOST_BYTES: usize = 384 * 1024 * 1024;

impl Default for Pictures {
    fn default() -> Self {
        Self {
            sizes: Sizes::default(),
            sources: HashMap::new(),
            pictures: HashMap::new(),
            wanted: vec![],
            is_drawing: false,
            loading: 0,
            web: None,
            open_web: None,
            #[cfg(test)]
            asked: vec![],
            old: vec![],
            started: Instant::now(),
            tick: None,
            uncovered: None,
        }
    }
}

fn number(color: Rgba) -> u32 {
    let part = |part: f32| (part * 255.).round() as u32;
    part(color.r) << 16 | part(color.g) << 8 | part(color.b)
}

fn look(figure: &Figure, theme: &Theme) -> Look {
    match figure.kind {
        Kind::Image { .. } => 0,
        Kind::Math { .. } => number(theme.ink(figure.ink).into()),
        Kind::Show | Kind::Mermaid => theme.is_dark.into(),
    }
}

fn frame_at(image: &RenderImage, time: Duration) -> (usize, Option<Duration>) {
    let count = image.frame_count();
    if count < 2 {
        return (0, None);
    }
    // Browsers do not show frames faster than this either.
    let stay = |index| Duration::from(image.delay(index)).max(Duration::from_millis(20));
    let whole: Duration = (0..count).map(stay).sum();
    let mut at = Duration::from_nanos((time.as_nanos() % whole.as_nanos()) as u64);
    for index in 0..count {
        if at < stay(index) {
            return (index, Some(stay(index) - at));
        }
        at -= stay(index);
    }
    (0, Some(stay(0)))
}

/// A figure on the screen: its name and how many pixels a point of its source needs.
struct Shown {
    name: Name,
    figure: Figure,
    placed: Placed,
    scale: f32,
    is_visible: bool,
}

impl Pictures {
    /// Forgets the document, but not the web view.
    pub fn clear(&mut self) {
        let images = self.pictures.drain().filter_map(|(_, picture)| picture.image);
        self.old.extend(images);
        *self = Self {
            old: std::mem::take(&mut self.old),
            // A web view in the middle of a drawing is of no use to the next document.
            web: self.web.take().filter(|_| !self.is_drawing),
            open_web: self.open_web.take().filter(|_| !self.is_drawing),
            ..Default::default()
        };
    }

    pub fn drawing(&self, figure: &Figure, key: Key, theme: &Theme) -> Option<Arc<Drawing>> {
        match self.sources.get(&(key, look(figure, theme)))? {
            Some(Source::Page(drawing)) => Some(drawing.clone()),
            _ => None,
        }
    }

    pub fn image(&self, figure: &Figure, key: Key) -> Option<&Image> {
        match self.sources.get(&(key, 0)).filter(|_| matches!(figure.kind, Kind::Image { .. }))? {
            Some(Source::Image(image)) => Some(image),
            _ => None,
        }
    }

    /// How much of the source the picture of a piece shows: its width, its height and the margin around the piece.
    fn extent(&self, name: &Name, piece: usize) -> Option<(f32, f32, f32)> {
        Some(match self.sources.get(name)?.as_ref()? {
            Source::Page(drawing) => {
                let [_, _, w, h] = *drawing.areas.get(piece)?;
                (w, h, drawing.margin)
            }
            Source::Image(image) => (image.size().0, image.size().1, 0.),
        })
    }

    /// Paints a piece where the layout put it. Returns whether there was a picture.
    pub fn paint(&self, placed: &Placed, figure: &Figure, at: Bounds<Pixels>, scale: f32, theme: &Theme, window: &mut Window) -> bool {
        let name = (placed.key, look(figure, theme));
        let (Some(picture), Some((w, h, margin))) = (self.pictures.get(&(name, placed.piece)), self.extent(&name, placed.piece)) else { return false };
        let Some(image) = &picture.image else { return false };
        picture.painted.set(Instant::now());
        // Formulas are drawn with letters of 16 points and a margin measured in their size.
        let unit = if margin > 0. { at.size.width / px(w - 2. * 16. * margin).max(px(0.1)) } else { at.size.width / px(w) };
        let edge = px(16. * margin * unit);
        let device = window.scale_factor();
        let snap = |value: Pixels| px((f32::from(value) * device).round() / device);
        // At rest every pixel of the picture is a pixel of the screen.
        let is_sharp = (picture.scale - unit * device).abs() < 0.01 * picture.scale;
        let pixels = edge::size_without(image);
        let extent = if picture.scale == 0. {
            // The page was drawn again and may be taller now. The old picture keeps its shape until the new one is there.
            size(px(w * unit), px(w * unit * pixels.1 / pixels.0))
        } else if is_sharp { size(px(pixels.0 / device), px(pixels.1 / device)) } else { size(px(w * unit), px(h * unit)) };
        let origin = at.origin - point(edge, edge);
        let origin = if is_sharp { point(snap(origin.x), snap(origin.y)) } else { origin };
        let area = bounds(origin, extent);
        let radius = if matches!(figure.kind, Kind::Image { .. }) { px(6. * scale) } else { px(0.) };
        edge::paint(image, self.frame(image).0, area, radius, window);
        true
    }

    /// The picture of a moving image to show now, and how long it stays.
    pub fn frame(&self, image: &RenderImage) -> (usize, Option<Duration>) {
        frame_at(image, self.started.elapsed())
    }

    /// An SVG as large as the lightbox shows it.
    pub fn large(&mut self, key: Key, tree: &Arc<resvg::usvg::Tree>, scale: f32, cx: &mut Context<CanvasView>) -> Option<Arc<RenderImage>> {
        const LARGE: usize = 1;
        let small = self.pictures.get(&((key, 0), 0)).and_then(|picture| picture.image.clone());
        let picture = self.pictures.entry(((key, 0), LARGE)).or_insert(Picture { image: None, scale: 0., next: None, painted: Cell::new(Instant::now()) });
        picture.painted.set(Instant::now());
        if picture.next.is_none() && (picture.scale - scale).abs() > 0.01 * scale {
            picture.next = Some(scale);
            let tree = tree.clone();
            let work = cx.background_spawn(async move { images::draw(&tree, scale).ok() });
            cx.spawn(async move |canvas_view, cx| {
                let image = work.await;
                let _ = canvas_view.update(cx, |canvas_view, cx| {
                    let pictures = &mut canvas_view.content.pictures;
                    if let Some(picture) = pictures.pictures.get_mut(&((key, 0), LARGE)) {
                        (picture.next, picture.scale) = (None, scale);
                        let last = std::mem::replace(&mut picture.image, image);
                        pictures.old.extend(last);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        picture.image.clone().or(small)
    }

    /// The next drawings for the web view: many formulas of one color, or one of anything else.
    fn next_job(&mut self) -> Option<(Vec<Want>, Job)> {
        let first = self.wanted.first()?;
        let color = first.name.1;
        let (figure, key) = (first.figure.clone(), first.name.0);
        let wants = if matches!(figure.kind, Kind::Math { .. }) {
            let (same, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.wanted).into_iter().partition(|want| matches!(want.figure.kind, Kind::Math { .. }) && want.name.1 == color);
            let mut same = same;
            self.wanted = same.split_off(same.len().min(MOST_FORMULAS));
            self.wanted.extend(rest);
            same
        } else {
            vec![self.wanted.remove(0)]
        };
        let source = figure.source.clone();
        let job = match figure.kind {
            Kind::Show => Job::Show { source, width: key.width(), em: key.em(), is_dark: color == 1, is_open: figure.web == figure::Web::Open },
            Kind::Mermaid => Job::Mermaid { source, is_dark: color == 1, is_open: figure.web == figure::Web::Open },
            _ => Job::Math { formulas: wants.iter().map(|want| (want.figure.source.clone(), matches!(want.figure.kind, Kind::Math { is_display: true }))).collect(), ink: color },
        };
        Some((wants, job))
    }

    fn slot(&mut self, is_open: bool) -> &mut Option<Rc<Web>> {
        if is_open { &mut self.open_web } else { &mut self.web }
    }

    fn web(&mut self, is_open: bool) -> Option<Rc<Web>> {
        if self.slot(is_open).is_none() {
            *self.slot(is_open) = Some(Rc::new(Web::new(MainThreadMarker::new()?, is_open, Box::new(|_| {}))));
        }
        self.slot(is_open).clone()
    }

    /// Lets go of pictures that nobody has seen for a while when there are too many.
    fn tidy(&mut self) {
        let bytes = |image: &RenderImage| image.size(0).width.0 as usize * image.size(0).height.0 as usize * 4;
        let mut all: usize = self.pictures.values().filter_map(|picture| picture.image.as_deref()).map(bytes).sum();
        if all < MOST_BYTES {
            return;
        }
        let mut names: Vec<_> = self.pictures.iter().filter(|(_, picture)| picture.painted.get().elapsed() > Duration::from_secs(5)).map(|(name, picture)| (picture.painted.get(), *name)).collect();
        names.sort_by_key(|(painted, _)| *painted);
        for (_, name) in names {
            if all < MOST_BYTES / 2 {
                break;
            }
            let Some(image) = self.pictures.remove(&name).and_then(|picture| picture.image) else { continue };
            all -= bytes(&image);
            self.old.push(image);
        }
    }
}

impl CanvasView {
    /// The cards whose text a person can see now.
    fn shown_cards(&self) -> Vec<usize> {
        let visible = self.visible();
        let is_shown = |index: usize| {
            let card = &self.cards[index];
            match self.reader.is_shown {
                true => self.reader.index_of(&card.id).is_some(),
                false => card.pin.is_some() || (!card.is_docked && !card.is_collapsed && card.frame().intersects(&visible)),
            }
        };
        (0..self.cards.len()).filter(|index| !self.cards[*index].layout.figures.is_empty() && is_shown(*index)).collect()
    }

    /// Asks for everything that is on the screen and not drawn yet.
    pub(in crate::canvas) fn prepare_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for image in std::mem::take(&mut self.content.pictures.old) {
            let _ = window.drop_image(image);
        }
        let theme = *cx.global::<Theme>();
        let device = window.scale_factor();
        let mut shown = vec![];
        let mut add = |layout: &TextLayout, scale: f32, top: f32, bottom: f32| {
            for placed in &layout.figures {
                let figure = &layout.parsed.figures[placed.figure];
                let is_visible = placed.y < bottom && placed.y + placed.h > top;
                shown.push(Shown { name: (placed.key, look(figure, &theme)), figure: figure.clone(), placed: *placed, scale: scale * device, is_visible });
            }
        };
        for index in self.shown_cards() {
            let view = self.text_view(index);
            let clip = view.clip.intersect(&self.area);
            let reach = |y: Pixels| f32::from(y - view.origin.y) / view.scale;
            // A bit more than the screen, so that pictures are ready when they scroll into it.
            add(view.layout, view.scale, reach(clip.top()) - 600., reach(clip.bottom()) + 600.);
        }
        if let Some(note) = self.open_note_text() {
            add(&note, 1., 0., f32::MAX);
        }
        let is_resting = self.zoomed_at.is_none_or(|at| at.elapsed() > ZOOM_REST);
        let mut wait: Option<Duration> = None;
        for shown in shown {
            if !self.content.pictures.sources.contains_key(&shown.name) {
                self.fetch(&shown, cx);
            } else if shown.is_visible {
                self.sharpen(&shown, is_resting, &theme, cx);
                if let Some(picture) = self.content.pictures.pictures.get(&(shown.name, shown.placed.piece)).and_then(|picture| picture.image.as_ref())
                    && let (_, Some(stay)) = self.content.pictures.frame(picture)
                {
                    wait = Some(wait.map_or(stay, |wait| wait.min(stay)));
                }
            }
        }
        self.content.pictures.tidy();
        // Behind other windows nothing moves until the window can be seen again.
        let is_covered = !window.is_visible();
        self.content.pictures.uncovered = (is_covered && wait.is_some()).then(|| cx.observe_window_visibility(window, |_, _, _, cx| cx.notify()));
        self.content.pictures.tick = wait.filter(|_| !is_covered).map(|wait| {
            cx.spawn(async move |canvas_view, cx| {
                cx.background_executor().timer(wait).await;
                let _ = canvas_view.update(cx, |_, cx| cx.notify());
            })
        });
    }

    /// Starts to load an image, or puts a drawing into the queue of the web view.
    fn fetch(&mut self, shown: &Shown, cx: &mut Context<Self>) {
        let Some(canvas) = &self.canvas else { return };
        let pictures = &mut self.content.pictures;
        // The layout has no place for an image that waits for a click. This makes sure that none is ever asked for.
        if shown.figure.web == figure::Web::Blocked && matches!(shown.figure.kind, Kind::Image { .. }) {
            return;
        }
        // The size of a card that is being changed is not worth drawing for.
        if matches!(self.drag, super::super::Drag::Corner { .. }) && shown.figure.kind == Kind::Show {
            return;
        }
        #[cfg(test)]
        pictures.asked.push((shown.figure.remote().unwrap_or_default().0, shown.figure.web == figure::Web::Open));
        let name = shown.name;
        let Kind::Image { address, .. } = &shown.figure.kind else {
            pictures.sources.insert(name, None);
            pictures.wanted.push(Want { name, figure: shown.figure.clone() });
            return self.draw_wanted(cx);
        };
        if pictures.loading >= MOST_LOADING {
            return;
        }
        pictures.loading += 1;
        pictures.sources.insert(name, None);
        let (store, id, address) = (self.store.clone(), canvas.id.clone(), address.clone());
        let own_id = id.clone();
        let work = cx.background_spawn(async move { images::load(&store, &id, &address).ok() });
        cx.spawn(async move |canvas_view, cx| {
            let image = work.await;
            let _ = canvas_view.update(cx, |canvas_view, cx| {
                if canvas_view.canvas.as_ref().is_some_and(|canvas| canvas.id == own_id) {
                    canvas_view.content.pictures.loading = canvas_view.content.pictures.loading.saturating_sub(1);
                    let measure = image.as_ref().map(|image| Measure { pieces: vec![Piece { width: image.size().0, above: image.size().1, below: 0. }], has_tag: false });
                    canvas_view.arrived(vec![(name, image.map(Source::Image), measure)], cx);
                }
            });
        })
        .detach();
    }

    /// Keeps new sources and lays out the texts that waited for their sizes.
    fn arrived(&mut self, sources: Vec<(Name, Option<Source>, Option<Measure>)>, cx: &mut Context<Self>) {
        let mut changed = vec![];
        for (name, source, measure) in sources {
            changed.extend(self.content.pictures.sizes.set(name.0, measure).then_some(name.0));
            // A page that is drawn again replaces its pictures. The old ones stay until then.
            self.content.pictures.pictures.iter_mut().filter(|((own, _), _)| *own == name).for_each(|(_, picture)| (picture.scale, picture.next) = (0., None));
            self.content.pictures.sources.insert(name, source);
        }
        if !changed.is_empty() {
            let shows_one = |layout: &TextLayout| layout.figures.iter().any(|placed| changed.contains(&placed.key));
            let waiting: Vec<String> = self.cards.iter().filter(|card| shows_one(&card.live().layout) || shows_one(&card.layout)).map(|card| card.id.clone()).collect();
            let waiting = waiting.into_iter().chain(self.reader.panes.iter().filter(|pane| shows_one(&pane.layout)).map(|pane| pane.id.clone()));
            for id in waiting.collect::<std::collections::BTreeSet<_>>() {
                self.lay_out_soon(&id, cx);
            }
            self.fit_open_note(cx);
        }
        cx.notify();
    }

    /// Brings a drawing that a test made, or none for one that failed.
    #[cfg(test)]
    pub(super) fn bring_drawing(&mut self, card: usize, figure: usize, key: Key, drawing: Option<Drawing>, cx: &mut Context<Self>) {
        let name = (key, look(&self.cards[card].parsed.figures[figure], cx.global::<Theme>()));
        let measure = drawing.as_ref().map(|drawing| drawing.measure.clone());
        self.arrived(vec![(name, drawing.map(|drawing| Source::Page(Arc::new(drawing))), measure)], cx);
    }

    /// Whether a text was laid out before the size of one of its figures was known.
    pub(in crate::canvas) fn waits_for_sizes(&self, layout: &TextLayout) -> bool {
        layout.figures.iter().any(|placed| placed.is_unknown && !matches!(self.content.pictures.sizes.get(&placed.key), Size::Unknown))
    }

    /// Gives the web view one drawing after the other.
    fn draw_wanted(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.content.pictures.is_drawing, true) {
            return;
        }
        let Some(canvas) = self.canvas.as_ref().map(|canvas| canvas.id.clone()) else { return };
        cx.spawn(async move |canvas_view, cx| {
            // The first web view takes a moment of the main thread, so it waits until the person rests.
            for _ in 0..10 {
                let is_busy = canvas_view.update(cx, |canvas_view, _| canvas_view.content.pictures.web.is_none() && canvas_view.active_at.elapsed() < Duration::from_millis(150));
                if !is_busy.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            loop {
                let next = canvas_view.update(cx, |canvas_view, _| {
                    if canvas_view.canvas.as_ref().is_none_or(|now| now.id != canvas) {
                        return None;
                    }
                    let pictures = &mut canvas_view.content.pictures;
                    let job = pictures.next_job();
                    pictures.is_drawing = job.is_some();
                    job.and_then(|(wants, job)| Some((pictures.web(job.is_open())?, wants, job)))
                });
                let Ok(Some((web, wants, job))) = next else { break };
                let timer = cx.background_executor().timer(PATIENCE).fuse();
                let drawings = match futures::future::select(Box::pin(drawing::draw(&web, &job)), timer).await {
                    Either::Left((drawings, _)) => drawings,
                    Either::Right(_) => Err(anyhow::anyhow!("The drawing took too long.")),
                };
                let is_alive = canvas_view.update(cx, |canvas_view, cx| {
                    if canvas_view.canvas.as_ref().is_some_and(|now| now.id == canvas) {
                        canvas_view.drawn(wants, drawings, job.is_open(), cx);
                    }
                });
                if is_alive.is_err() {
                    return;
                }
            }
            let mark = canvas_view.update(cx, |canvas_view, _| canvas_view.content.pictures.web.as_ref().map(Rc::as_ptr));
            cx.background_executor().timer(REST).await;
            let _ = canvas_view.update(cx, |canvas_view, _| {
                let pictures = &mut canvas_view.content.pictures;
                if !pictures.is_drawing && mark.is_ok_and(|mark| pictures.web.as_ref().map(Rc::as_ptr) == mark) {
                    (pictures.web, pictures.open_web) = (None, None);
                }
            });
        })
        .detach();
    }

    /// Draws a page again when its pictures from the web are there.
    fn draw_again(&mut self, want: Want, cx: &mut Context<Self>) {
        let (Some(web), Some(canvas)) = (self.content.pictures.open_web.clone(), self.canvas.as_ref().map(|canvas| canvas.id.clone())) else { return };
        cx.spawn(async move |canvas_view, cx| {
            let is_loaded = drawing::loaded(&web).await.is_ok();
            let _ = canvas_view.update(cx, |canvas_view, cx| {
                if is_loaded && canvas_view.canvas.as_ref().is_some_and(|now| now.id == canvas) {
                    canvas_view.content.pictures.wanted.push(want);
                    canvas_view.draw_wanted(cx);
                }
            });
        })
        .detach();
    }

    fn drawn(&mut self, wants: Vec<Want>, drawings: Result<Vec<Option<Drawing>>>, is_open: bool, cx: &mut Context<Self>) {
        let mut drawings = drawings.unwrap_or_else(|_| {
            // A web view that hangs or has died makes room for a new one.
            *self.content.pictures.slot(is_open) = None;
            vec![]
        });
        drawings.resize_with(wants.len(), || None);
        if let ([want], [Some(Drawing { is_loading: true, .. })]) = (&*wants, &*drawings) {
            self.draw_again(Want { name: want.name, figure: want.figure.clone() }, cx);
        }
        let sources = wants.into_iter().zip(drawings).map(|(want, drawing)| {
            let measure = drawing.as_ref().map(|drawing| drawing.measure.clone());
            (want.name, drawing.map(|drawing| Source::Page(Arc::new(drawing))), measure)
        });
        self.arrived(sources.collect(), cx);
    }

    /// Draws a picture again when it is shown at another size than it was made for.
    fn sharpen(&mut self, shown: &Shown, is_resting: bool, theme: &Theme, cx: &mut Context<Self>) {
        let pictures = &mut self.content.pictures;
        let id = (shown.name, shown.placed.piece);
        let (Some((w, _, margin)), Some(Some(source))) = (pictures.extent(&shown.name, id.1), pictures.sources.get(&shown.name)) else { return };
        let mut scale = shown.placed.w * shown.scale / (w - 32. * margin).max(0.1);
        if let Source::Image(Image::Pixels(image, size)) = source {
            // An image has no more pixels than it came with. Half as many are enough when it is shown much smaller.
            let most = edge::size_without(image).0 / size.0;
            scale = if image.frame_count() > 1 { most } else { (scale / most).log2().ceil().clamp(-6., 0.).exp2() * most };
        }
        let known = pictures.pictures.get(&id);
        let is_right = |known: f32| (known - scale).abs() <= 0.01 * scale;
        if known.is_some_and(|picture| is_right(picture.scale) || picture.next.is_some_and(is_right) || (!is_resting && picture.image.is_some())) {
            return;
        }
        if let Source::Image(Image::Pixels(image, size)) = source
            && scale == edge::size_without(image).0 / size.0
        {
            let picture = Picture { image: Some(image.clone()), scale, next: None, painted: Cell::new(Instant::now()) };
            let last = pictures.pictures.insert(id, picture).and_then(|last| last.image);
            pictures.old.extend(last);
            return cx.notify();
        }
        pictures.pictures.entry(id).or_insert(Picture { image: None, scale: 0., next: None, painted: Cell::new(Instant::now()) }).next = Some(scale);
        let source = source.clone();
        let empty: Rgba = match shown.figure.kind {
            Kind::Math { .. } => theme.ink(shown.figure.ink).into(),
            _ => theme.card.into(),
        };
        let is_opaque = shown.figure.is_boxed();
        let work = cx.background_spawn(async move {
            match source {
                Source::Page(drawing) => raster::draw(&drawing.pdf, drawing.areas[id.1], scale, empty, is_opaque).ok(),
                Source::Image(Image::Vector(tree)) => images::draw(&tree, scale).ok(),
                Source::Image(Image::Pixels(image, size)) => images::shrink(&image, scale * size.0 / edge::size_without(&image).0),
            }
        });
        cx.spawn(async move |canvas_view, cx| {
            let image = work.await;
            let _ = canvas_view.update(cx, |canvas_view, cx| {
                let pictures = &mut canvas_view.content.pictures;
                let Some(picture) = pictures.pictures.get_mut(&id).filter(|picture| picture.next == Some(scale)) else { return };
                // A picture that cannot be drawn at this size is not tried again at the same size.
                (picture.next, picture.scale) = (None, scale);
                if let Some(image) = image {
                    let last = picture.image.replace(image);
                    pictures.old.extend(last);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moving_image_shows_each_picture_for_its_time() {
        let frame = |time| image::Frame::from_parts(image::RgbaImage::new(1, 1), 0, 0, image::Delay::from_numer_denom_ms(time, 1));
        let image = RenderImage::new(vec![frame(100), frame(0), frame(50)]);
        let at = |time| frame_at(&image, Duration::from_millis(time));
        assert_eq!([at(0), at(100), at(125), at(175)], [(0, Some(100)), (1, Some(20)), (2, Some(45)), (0, Some(95))].map(|(index, stay): (usize, Option<u64>)| (index, stay.map(Duration::from_millis))));
        assert_eq!(frame_at(&RenderImage::new(vec![frame(100)]), Duration::ZERO), (0, None));
    }
}
