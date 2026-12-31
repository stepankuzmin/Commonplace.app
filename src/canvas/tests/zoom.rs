//! The pixels of the canvas view while the zoom changes and after it.

use super::*;
use gpui::{HeadlessAppContext, PinchEvent, WindowHandle, size};
use image::RgbaImage;

/// A window with the real fonts, drawn by the graphics processor into memory.
fn open_drawn() -> (HeadlessAppContext, WindowHandle<CanvasView>) {
    let fonts = Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(fonts, Arc::new(crate::icons::Icons), gpui_platform::current_headless_renderer);
    let store = cx.update(prepare);
    let saver = Saver::new(store.clone(), |_| {});
    let window = cx.open_window(size(px(480.), px(360.)), |_, cx| cx.new(|cx| CanvasView::new(store, saver, cx))).unwrap();
    window.update(&mut cx, |canvas_view, window, cx| {
        let markdown = "# Heading\n\nPlain, **bold** and *slanted* words, `code` and a [link](https://example.com).\n\nСлова на русском языке.\n\n1. One\n2. Two\n\n> A quote";
        let mut canvas = Canvas::new("Title of the card", markdown, None);
        canvas.set_view_state(&json!({ "view": { "x": 40, "y": 40, "scale": 1 }, "mode": "canvas", "node_id": canvas.root_id }));
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    }).unwrap();
    cx.run_until_parked();
    (cx, window)
}

fn draw(cx: &mut HeadlessAppContext, window: WindowHandle<CanvasView>) {
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    }).unwrap();
}

/// Draws the window once and returns its pixels.
fn picture(cx: &mut HeadlessAppContext, window: WindowHandle<CanvasView>) -> RgbaImage {
    draw(cx, window);
    cx.capture_screenshot(window.into()).unwrap()
}

fn pinch(cx: &mut HeadlessAppContext, window: WindowHandle<CanvasView>, delta: f32) {
    let event = PinchEvent { position: point(px(200.), px(150.)), delta, ..Default::default() };
    cx.update_window(window.into(), |_, window, cx| window.dispatch_event(gpui::PlatformInput::Pinch(event), cx)).unwrap();
}

/// The share of pixels that differ, in percent.
fn difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    if a.as_raw() == b.as_raw() {
        return 0.;
    }
    let count = a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count();
    count as f64 * 100. / (a.width() * a.height()) as f64
}

#[test]
fn letters_have_their_final_size_and_place_in_every_frame_of_a_zoom() {
    let (mut cx, window) = open_drawn();
    let (mut opened, at_once) = open_drawn();
    let before = picture(&mut cx, window);
    for delta in [0.01, 0.03, 0.08, -0.02, -0.15, 0.3] {
        pinch(&mut cx, window, delta);
        let moving = picture(&mut cx, window);
        assert!(difference(&before, &moving) > 1., "the pinch by {delta} changed nothing");

        // The same place in a window that was never zoomed.
        let camera = window.read_with(&cx, |canvas_view, _| canvas_view.camera).unwrap();
        at_once.update(&mut opened, |canvas_view, _, _| canvas_view.camera = camera).unwrap();
        let expected = picture(&mut opened, at_once);
        assert_eq!(difference(&moving, &expected), 0., "percent of the pixels are not where they belong during a pinch by {delta}");

        std::thread::sleep(ZOOM_REST + IDLE);
        for _ in 0..20 {
            draw(&mut cx, window);
        }
        assert_eq!(difference(&moving, &picture(&mut cx, window)), 0., "percent of the pixels changed after a pinch by {delta} was over");
    }
}
