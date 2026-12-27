//! The reader's trail: the documents from the start of the tree to the open answer, beside each other.
//!
//! Everything follows from three numbers: `p`, the first open pane, the width of the tabs of folded panes, and the width
//! every pane gains so that the trail fills the window. The geometry is the original's, from src/ui/trail/layout.js.

use std::time::{Duration, Instant};

/// Two panes are shown only if each leaves this much for its text.
const MIN_COLUMN: f32 = 480.;
pub const SPINE: f32 = 40.;
/// A narrower tab has no room for its title.
const TITLED_SPINE: f32 = 22.;
const PADDING: f32 = 40.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub width: f32,
    most_open: usize,
    pub pane: f32,
    /// The least width that text is given.
    pub column: f32,
}

impl Metrics {
    pub fn new(width: f32) -> Metrics {
        let is_wide = (width - 2. * SPINE) / 2. >= MIN_COLUMN + 2. * PADDING;
        let most_open = if is_wide { 2 } else { 1 };
        let pane = ((width - 2. * SPINE) / most_open as f32).max(0.);
        Metrics { width, most_open, pane, column: pane - 2. * PADDING }
    }

    /// How many panes are open, how wide a tab is, and how much each pane gains.
    pub fn shape(&self, count: usize, is_alone: bool) -> (usize, f32, f32) {
        let open = (if is_alone { 1 } else { self.most_open }).min(count).max(1);
        let folded = count.saturating_sub(open) as f32;
        let room = self.width - open as f32 * self.pane;
        let spine = if folded > 0. { SPINE.min(room / folded) } else { SPINE };
        (open, spine, ((room - spine * folded) / open as f32).max(0.))
    }
}

pub fn has_title(spine: f32) -> bool {
    spine >= TITLED_SPINE
}

/// The place of one pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub width: f32,
    /// Panes with a larger number cover the others.
    pub z: usize,
    /// The width that no other pane covers.
    pub exposed: f32,
    pub tab: f32,
}

impl Frame {
    /// 0 when the pane is open, 1 when only its tab shows.
    pub fn fold(&self) -> f32 {
        1. - ((self.exposed - self.tab) / (self.tab * 2.)).clamp(0., 1.)
    }

    pub fn is_open(&self) -> bool {
        self.exposed >= self.width - 1.
    }
}

pub fn frames(p: f32, tabs: &[f32], spine: f32, extra: f32, metrics: &Metrics) -> Vec<Frame> {
    let (count, width, right) = (tabs.len(), metrics.pane + extra, metrics.width);
    let mut left_stop = 0.;
    let mut right_stop = right - tabs.iter().sum::<f32>();
    let mut frames: Vec<Frame> = Vec::with_capacity(count);
    for (i, tab) in tabs.iter().enumerate() {
        let natural = spine * p + (i as f32 - p) * width;
        let is_parked_right = natural > right_stop;
        let x = if is_parked_right { right_stop } else { natural.max(left_stop) };
        left_stop += tab;
        right_stop += tab;
        // On the left a later pane covers an earlier one. On the right the nearer pane covers the deeper one.
        frames.push(Frame { x, width, z: if is_parked_right { count - i } else { count + i }, exposed: 0., tab: *tab });
    }
    for i in 0..count {
        let own = frames[i];
        let mut free = vec![(own.x.max(0.), (own.x + width).min(right))];
        for other in frames.iter().filter(|other| other.z > own.z) {
            let (from, to) = (other.x, other.x + width);
            free = free.into_iter().flat_map(|(a, b)| [(a, b.min(from)), (a.max(to), b)]).filter(|(a, b)| a < b).collect();
        }
        frames[i].exposed = free.iter().map(|(a, b)| b - a).sum();
    }
    frames
}

/// Widths of the tabs when some lean open towards the pointer. The other tabs of the edge, `0..stacked`, give up the room.
pub fn lean(spine: f32, weights: &[f32], stacked: usize) -> Vec<f32> {
    let mut tabs = vec![spine; weights.len()];
    let count = stacked as f32;
    let room = count * spine;
    let gain = if room > SPINE + 0.5 { ((count * SPINE - room) / (room - SPINE)).max(0.) } else { 0. };
    if gain > 0. {
        let total: f32 = weights[..stacked].iter().map(|weight| 1. + weight * gain).sum();
        for i in 0..stacked {
            tabs[i] = room * (1. + weights[i] * gain) / total;
        }
    }
    tabs
}

/// The place closest to `from` that shows a pane.
pub fn reveal(index: usize, from: f32, count: usize, open: usize) -> f32 {
    let (index, open) = (index as f32, open as f32);
    let p = if index < from { index } else { from.max(index - open + 1.) };
    p.round().clamp(0., (count as f32 - open).max(0.))
}

/// Past its ends the trail gives way less and less.
fn rubber_band(p: f32, most: f32) -> f32 {
    const LIMIT: f32 = 0.18;
    let give = |past: f32| LIMIT * (1. - 1. / (1. + past * 0.55 / LIMIT));
    if p < 0. { -give(-p) } else if p > most { most + give(p - most) } else { p }
}

#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    x: f32,
    v: f32,
    target: f32,
}

impl Spring {
    /// Moves without overshooting. Returns whether it is still on its way.
    fn step(&mut self, seconds: f32) -> bool {
        /// About a third of a second to rest.
        const STIFFNESS: f32 = 17.;
        const REST: f32 = 0.0005;
        let delta = self.x - self.target;
        let decay = (-STIFFNESS * seconds).exp();
        let push = self.v + STIFFNESS * delta;
        let next = (delta + push * seconds) * decay;
        self.v = (self.v - STIFFNESS * push * seconds) * decay;
        self.x = self.target + next;
        let is_moving = (self.x - self.target).abs() > REST || self.v.abs() > REST;
        if !is_moving {
            (self.x, self.v) = (self.target, 0.);
        }
        is_moving
    }

    fn arrive(&mut self) {
        (self.x, self.v) = (self.target, 0.);
    }
}

/// Two fingers on the trackpad. The first clear movement decides whether they move the trail or scroll a text.
struct Swipe {
    last: Instant,
    sum: (f32, f32),
    is_sideways: Option<bool>,
    samples: Vec<(Instant, f32)>,
}

/// A swipe is over after this pause.
const SWIPE_PAUSE: Duration = Duration::from_millis(140);

pub struct Stage {
    pub metrics: Metrics,
    count: usize,
    pub is_alone: bool,
    p: Spring,
    spine: Spring,
    extra: Spring,
    /// How far each tab leans open.
    leans: Vec<Spring>,
    pointed: Option<usize>,
    /// The tab that the keyboard has reached.
    keyed: Option<usize>,
    swipe: Option<Swipe>,
    is_dragged: bool,
    stepped_at: Option<Instant>,
    pub reduces_motion: bool,
}

impl Stage {
    pub fn new(width: f32) -> Stage {
        let metrics = Metrics::new(width);
        let mut stage = Stage {
            metrics,
            count: 0,
            is_alone: false,
            p: Spring::default(),
            spine: Spring::default(),
            extra: Spring::default(),
            leans: vec![],
            pointed: None,
            keyed: None,
            swipe: None,
            is_dragged: false,
            stepped_at: None,
            reduces_motion: false,
        };
        stage.aim(0.);
        stage.arrive();
        stage
    }

    pub fn open_count(&self) -> usize {
        self.metrics.shape(self.count, self.is_alone).0
    }

    /// Where the trail rests, or will rest.
    pub fn position(&self) -> f32 {
        self.p.target
    }

    /// The width of a pane at rest.
    pub fn pane_width(&self) -> f32 {
        self.metrics.pane + self.extra.target
    }

    fn most(&self) -> f32 {
        self.count.saturating_sub(self.open_count()) as f32
    }

    fn aim(&mut self, p: f32) {
        let (_, spine, extra) = self.metrics.shape(self.count, self.is_alone);
        (self.spine.target, self.extra.target) = (spine, extra);
        self.p.target = p.clamp(0., self.most());
    }

    fn arrive(&mut self) {
        [&mut self.p, &mut self.spine, &mut self.extra].into_iter().for_each(Spring::arrive);
    }

    pub fn set_count(&mut self, count: usize) {
        self.count = count;
        self.leans.resize(count, Spring::default());
        self.pointed = self.pointed.filter(|pointed| *pointed < count);
    }

    pub fn move_to(&mut self, p: f32, is_instant: bool) {
        self.aim(p);
        if is_instant || self.reduces_motion {
            self.arrive();
        }
    }

    pub fn reveal(&mut self, index: usize) {
        self.move_to(reveal(index, self.p.target, self.count, self.open_count()), false);
    }

    /// Shows one document without the others, or the trail again.
    pub fn set_alone(&mut self, is_alone: bool, index: usize) {
        self.is_alone = is_alone;
        self.reveal(index);
    }

    /// The window has another width. The current document stays in view.
    pub fn resize(&mut self, width: f32, current: usize) {
        if self.metrics.width != width {
            self.metrics = Metrics::new(width);
            self.move_to(reveal(current, self.p.target, self.count, self.open_count()), true);
        }
    }

    /// The tab under the pointer, which leans open if it is too narrow for its title.
    pub fn point_at(&mut self, tab: Option<usize>) -> bool {
        std::mem::replace(&mut self.pointed, tab) != tab
    }

    pub fn reach(&mut self, tab: Option<usize>) {
        self.keyed = tab;
    }

    pub fn is_moving(&self) -> bool {
        self.is_dragged || self.stepped_at.is_some()
    }

    /// Moves everything by the time since the last frame. Returns whether another frame is needed.
    pub fn step(&mut self, now: Instant) -> bool {
        if self.is_dragged && self.swipe.as_ref().is_none_or(|swipe| now - swipe.last >= SWIPE_PAUSE) {
            self.release();
        }
        let seconds = self.stepped_at.map_or(1. / 60., |at| (now - at).as_secs_f32()).clamp(0.001, 0.05);
        let can_lean = !self.is_dragged && (self.p.x - self.p.target).abs() < 0.01;
        let stacked = self.p.target.round() as usize;
        let mut is_moving = self.is_dragged;
        for (index, lean) in self.leans.iter_mut().enumerate() {
            lean.target = if can_lean && self.pointed.or(self.keyed) == Some(index) && index < stacked { 1. } else { 0. };
            if self.reduces_motion {
                lean.arrive();
            }
            is_moving |= lean.step(seconds);
        }
        if !self.is_dragged {
            is_moving |= self.p.step(seconds);
        }
        is_moving |= self.spine.step(seconds) | self.extra.step(seconds);
        self.stepped_at = is_moving.then_some(now);
        is_moving
    }

    pub fn frames(&self) -> Vec<Frame> {
        let p = if self.is_dragged { rubber_band(self.p.x, self.most()) } else { self.p.x };
        let spine = self.spine.x.max(0.);
        let weights: Vec<f32> = self.leans.iter().map(|lean| lean.x).collect();
        let tabs = lean(spine, &weights, (self.p.target.round() as usize).min(self.count));
        frames(p, &tabs, spine, self.extra.x, &self.metrics)
    }

    /// Two fingers moved. Returns whether they move the trail, so that nothing else scrolls.
    pub fn swiped(&mut self, dx: f32, dy: f32, now: Instant, has_wide_text: bool) -> bool {
        const DECIDED: f32 = 6.;
        let swipe = match &mut self.swipe {
            Some(swipe) if now - swipe.last <= SWIPE_PAUSE => swipe,
            swipe => swipe.insert(Swipe { last: now, sum: (0., 0.), is_sideways: None, samples: vec![] }),
        };
        swipe.last = now;
        if swipe.is_sideways.is_none() {
            swipe.sum = (swipe.sum.0 + dx.abs(), swipe.sum.1 + dy.abs());
            if swipe.sum.0 < DECIDED && swipe.sum.1 < DECIDED {
                return dx.abs() > dy.abs();
            }
            // A code block or a table under the pointer scrolls first.
            swipe.is_sideways = Some(swipe.sum.0 > swipe.sum.1 && !has_wide_text);
        }
        if swipe.is_sideways != Some(true) {
            return false;
        }
        if self.count < 2 {
            return true;
        }
        swipe.samples.push((now, dx));
        swipe.samples.retain(|(at, _)| now - *at <= Duration::from_millis(100));
        self.is_dragged = true;
        self.p.v = 0.;
        self.p.x = (self.p.x + dx / (self.metrics.pane + self.extra.x).max(1.)).clamp(-0.5, self.most() + 0.5);
        true
    }

    /// The fingers have left. Where the trail was heading decides where it stops.
    fn release(&mut self) {
        self.is_dragged = false;
        let samples = self.swipe.as_ref().map_or(&[][..], |swipe| &swipe.samples);
        let velocity = match samples {
            [first, .., last] => {
                let seconds = (last.0 - first.0).as_secs_f32().max(0.016);
                (samples.iter().map(|sample| sample.1).sum::<f32>() / (self.metrics.pane + self.extra.x).max(1.) / seconds).clamp(-6., 6.)
            }
            _ => 0.,
        };
        self.p.x = rubber_band(self.p.x, self.most());
        self.p.target = (self.p.x + velocity * 0.18).round().clamp(0., self.most());
        self.p.v = velocity;
        if self.reduces_motion {
            self.p.arrive();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(frames: &[Frame]) -> Vec<(i32, usize, i32)> {
        frames.iter().map(|frame| (frame.x.round() as i32, frame.z, frame.exposed.round() as i32)).collect()
    }

    // The expected numbers come from running the original's layout.js.
    #[test]
    fn panes_are_where_the_original_puts_them() {
        let metrics = Metrics::new(1280.);
        assert_eq!((metrics.pane, metrics.column), (600., 520.));
        assert_eq!(metrics.shape(1, false), (1, 40., 680.));
        assert_eq!(metrics.shape(3, false), (2, 40., 20.));
        assert_eq!(metrics.shape(3, true), (1, 40., 600.));
        assert_eq!(round(&frames(1., &[40.; 3], 40., 20., &metrics)), [(0, 3, 40), (40, 4, 620), (660, 5, 620)]);
        assert_eq!(round(&frames(0.5, &[40.; 3], 40., 20., &metrics)), [(0, 3, 330), (330, 4, 620), (950, 5, 330)]);
        assert_eq!(Metrics::new(1000.).shape(2, false), (1, 40., 40.));
    }

    #[test]
    fn a_long_trail_takes_no_longer_than_a_frame_allows() {
        let started = Instant::now();
        let metrics = Metrics::new(1280.);
        let (_, spine, extra) = metrics.shape(24, false);
        let frames = frames(22., &[spine; 24], spine, extra, &metrics);
        assert!(started.elapsed() < Duration::from_millis(2), "{:?}", started.elapsed());
        assert!((frames.iter().map(|frame| frame.exposed).sum::<f32>() - 1280.).abs() < 0.1);
    }

    #[test]
    fn a_leaning_tab_is_as_wide_as_a_full_one_and_the_edge_keeps_its_width() {
        let tabs = lean(16., &[0., 1., 0., 0., 0.], 5);
        assert!((tabs[1] - SPINE).abs() < 0.01);
        assert!((tabs.iter().sum::<f32>() - 80.).abs() < 0.01);
    }

    #[test]
    fn a_pane_is_revealed_with_the_least_movement() {
        assert_eq!([reveal(0, 1., 4, 2), reveal(1, 1., 4, 2), reveal(3, 1., 4, 2)], [0., 1., 2.]);
    }

    #[test]
    fn a_flick_moves_on_to_the_next_pane_and_comes_to_rest() {
        let mut stage = Stage::new(1280.);
        stage.set_count(4);
        stage.move_to(0., true);
        let mut now = Instant::now();
        for _ in 0..8 {
            now += Duration::from_millis(8);
            assert!(stage.swiped(20., 0., now, false));
        }
        for _ in 0..90 {
            now += Duration::from_millis(16);
            stage.step(now);
        }
        assert_eq!((stage.position(), stage.p.x, stage.is_moving()), (1., 1., false));
    }

    #[test]
    fn a_swipe_that_starts_downwards_never_moves_the_trail() {
        let mut stage = Stage::new(1280.);
        stage.set_count(4);
        let now = Instant::now();
        assert!(!stage.swiped(1., 9., now, false));
        assert!(!stage.swiped(30., 0., now + Duration::from_millis(8), false));
    }
}
