//! PDFKit supplies the reader's PDF page rendering, text selection and links.

use super::{Canvas, reader::BAR};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, NativeView, ParentElement, StatefulInteractiveElement, Styled, Window, div, px};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_foundation::{NSData, NSRect};
use objc2_pdf_kit::{PDFDocument, PDFView};
use serde_json::{Value, json};
use std::ptr::NonNull;

pub(super) struct Pdf {
    view: Retained<PDFView>,
    element: NativeView,
}

impl Pdf {
    fn open(path: &std::path::Path, place: &Value, window: &mut Window, cx: &mut Context<Canvas>) -> anyhow::Result<Self> {
        use anyhow::Context as _;
        use objc2::AnyThread;
        let main = MainThreadMarker::new().context("PDF views require the main thread.")?;
        let data = NSData::from_vec(std::fs::read(path)?);
        // PDFKit owns these objects, and all calls to the view stay on the main thread.
        unsafe {
            let document = PDFDocument::initWithData(PDFDocument::alloc(), &data).context("PDFKit could not open this document.")?;
            let view = PDFView::initWithFrame(PDFView::alloc(main), NSRect::default());
            view.setDocument(Some(&document));
            view.setAutoScales(true);
            if let Some(page) = place["page"]
                .as_u64()
                .and_then(|n| n.checked_sub(1))
                .filter(|&n| n < document.pageCount() as u64)
            {
                if let Some(zoom) = place["zoom"].as_f64().filter(|zoom| *zoom != 1.) {
                    view.setAutoScales(false);
                    view.setScaleFactor(zoom.clamp(0.5, 8.) * view.scaleFactorForSizeToFit().max(0.01));
                }
                if let Some(page) = document.pageAtIndex(page as usize) {
                    view.goToPage(&page);
                }
            }
            let pointer = NonNull::from(&*view).cast();
            let element = NativeView::new(pointer, window, cx)?;
            element.reserve_action::<super::Back>();
            Ok(Self { view, element })
        }
    }

    pub(super) fn place(&self) -> Option<Value> {
        // A live PDFView returns its current document and page from this thread.
        unsafe {
            let pdf = self.view.document()?;
            let page = self.view.currentPage()?;
            let zoom = if self.view.autoScales() {
                1.
            } else {
                self.view.scaleFactor() / self.view.scaleFactorForSizeToFit().max(0.01)
            };
            Some(json!({"page": pdf.indexForPage(&page) + 1, "offset": 0, "left": 0, "zoom":zoom}))
        }
    }
}

impl Canvas {
    pub(super) fn pdf_pane(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = &mut self.reader.panes[index];
        let node = self.hole.as_ref()?.node(&pane.id)?;
        let name = node.extension("pdf")["source"]["asset"].as_str()?;
        if pane.pdf.is_none() {
            let path = self.store.asset(&self.hole.as_ref()?.id, name).ok()?;
            let place = self.reader.pdf_places.get(&pane.id).unwrap_or(&Value::Null);
            pane.pdf = Some(Pdf::open(&path, place, window, cx).ok()?);
        }
        let pdf = pane.pdf.as_ref()?;
        let (previous, next) = (pdf.view.clone(), pdf.view.clone());
        let (zoom_out, zoom_in, fit) = (pdf.view.clone(), pdf.view.clone(), pdf.view.clone());
        let theme = *cx.global::<crate::theme::Theme>();
        let button = |label: &'static str| {
            div()
                .id(label)
                .role(gpui::Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .px(px(8.))
                .py(px(4.))
                .hover(move |d| d.bg(theme.highlight))
                .child(label)
        };
        let id = pane.id.clone();
        let tools = div()
            .flex()
            .gap(px(4.))
            .px(px(8.))
            .bg(theme.bar)
            .text_color(theme.heading)
            .child(button("Previous page").on_click(cx.listener(move |canvas, _, _, cx| {
                unsafe { previous.goToPreviousPage(None) };
                canvas.save_soon(true, cx);
            })))
            .child(button("Next page").on_click(cx.listener(move |canvas, _, _, cx| {
                unsafe { next.goToNextPage(None) };
                canvas.save_soon(true, cx);
            })))
            .child(button("Zoom out").on_click(cx.listener(move |canvas, _, _, cx| {
                unsafe { zoom_out.zoomOut(None) };
                canvas.save_soon(true, cx);
            })))
            .child(button("Zoom in").on_click(cx.listener(move |canvas, _, _, cx| {
                unsafe { zoom_in.zoomIn(None) };
                canvas.save_soon(true, cx);
            })))
            .child(button("Fit page").on_click(cx.listener(move |canvas, _, _, cx| {
                unsafe { fit.setAutoScales(true) };
                canvas.save_soon(true, cx);
            })))
            .child(button("Read text").on_click(cx.listener(move |canvas, _, window, cx| {
                if let Some(index) = canvas.reader.index_of(&id) {
                    canvas.reader.panes[index].pdf_as_text = true;
                    window.focus(&canvas.focus, cx);
                    cx.notify();
                }
            })));
        Some(
            div()
                .absolute()
                .top(px(BAR))
                .bottom_0()
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .child(tools)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .key_context("Reader")
                        .on_action(cx.listener(|canvas, _: &super::Back, window, cx| canvas.close_reader(window, cx)))
                        .child(pdf.element.clone()),
                )
                .into_any_element(),
        )
    }
}
