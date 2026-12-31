//! The small pictures below a question that was asked with pictures.

use super::CanvasView;
use crate::pictures;
use gpui::{AppContext, Context, Corners, Pixels, Point, RenderImage, Window, bounds, point, px, size};
use std::{collections::HashMap, sync::Arc};

pub(super) const SIZE: (f32, f32) = (52., 42.);
/// What a row of them adds to the height, with the space above it.
pub(super) const ROW: f32 = SIZE.1 + 8.;

/// The pictures by the names of their files. None is still being read, or cannot be read.
pub(super) type Attached = HashMap<String, Option<Arc<RenderImage>>>;

impl CanvasView {
    pub(super) fn load_attached(&mut self, cx: &mut Context<Self>) {
        let Some(canvas) = &self.canvas else { return };
        for name in self.cards.iter().flat_map(|card| &card.attached) {
            if self.attached.contains_key(name) {
                continue;
            }
            self.attached.insert(name.clone(), None);
            let Ok(path) = self.store.asset(&canvas.id, name) else { continue };
            let work = cx.background_spawn(async move { pictures::thumbnail(&path, SIZE) });
            let name = name.clone();
            cx.spawn(async move |canvas_view, cx| {
                let picture = work.await.ok();
                let _ = canvas_view.update(cx, |canvas_view, cx| {
                    canvas_view.attached.insert(name, picture);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(super) fn paint_attached(&self, names: &[String], origin: Point<Pixels>, scale: f32, window: &mut Window) {
        for (index, name) in names.iter().enumerate() {
            let place = bounds(origin + point(px(index as f32 * (SIZE.0 + 6.) * scale), px(0.)), size(px(SIZE.0 * scale), px(SIZE.1 * scale)));
            if let Some(Some(picture)) = self.attached.get(name) {
                // A picture that cannot be drawn leaves a gap.
                let _ = window.paint_image(place, place, Corners::all(px(6. * scale)), picture.clone(), 0, false);
            }
        }
    }
}
