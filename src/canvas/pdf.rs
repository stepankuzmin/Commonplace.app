//! PDFKit supplies the reader's PDF page rendering, text selection and links.

use super::{Canvas, reader::BAR};
use crate::{
    composer::{Composer, Event},
    hole::{New, anchor, ids},
};
use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, NativeView, ParentElement, StatefulInteractiveElement, Styled,
    Subscription, Window, div, px,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_foundation::{NSData, NSRect};
use objc2_pdf_kit::{PDFDocument, PDFView};
use serde_json::{Value, json};
use std::ptr::NonNull;

pub(super) struct Pdf {
    view: Retained<PDFView>,
    element: NativeView,
    draft: Option<(Entity<Composer>, Subscription)>,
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
            Ok(Self { view, element, draft: None })
        }
    }

    fn selected_text(&self, hash: &str) -> Option<(String, Value)> {
        let mut fragments = std::collections::BTreeMap::<usize, Vec<Value>>::new();
        // Selection geometry from PDFKit is already in PDF page coordinates.
        let text = unsafe {
            let document = self.view.document()?;
            let selection = self.view.currentSelection()?;
            let text = selection.string()?.to_string();
            for line in selection.selectionsByLine().iter().take(5000) {
                for page in line.pages().iter() {
                    let bounds = line.boundsForPage(&page);
                    let (x, y) = (bounds.origin.x, bounds.origin.y);
                    let (w, h) = (bounds.size.width, bounds.size.height);
                    if w > 0. && h > 0. {
                        fragments
                            .entry(document.indexForPage(&page) + 1)
                            .or_default()
                            .push(json!([[x, y + h], [x + w, y + h], [x + w, y], [x, y]]));
                    }
                }
            }
            text.trim().to_owned()
        };
        if text.is_empty() {
            return None;
        }
        let fragments: Vec<_> = fragments.into_iter().map(|(page, quads)| json!({"page":page,"quads":quads})).collect();
        let pdf = anchor::normalize_pdf(&json!({"version":2,"kind":"text","source_sha256":hash,"fragments":fragments}))?;
        Some((text, json!({"pdf":pdf,"offset_start":0,"offset_end":0})))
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
    fn ask_pdf(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.reader.index_of(id) else { return };
        let Some(pdf) = self.reader.panes[index].pdf.as_mut() else { return };
        let hash = self
            .hole
            .as_ref()
            .and_then(|hole| hole.node(id))
            .and_then(|node| node.extension("pdf")["source"]["sha256"].as_str());
        let Some((selection, anchor)) = hash.and_then(|hash| pdf.selected_text(hash)) else {
            // With no selection, use the same composer for a question about the whole PDF.
            self.pdf_draft(id, String::new(), Value::Null, window, cx);
            return;
        };
        self.pdf_draft(id, selection, anchor, window, cx);
    }

    fn pdf_draft(&mut self, id: &str, selection: String, anchor: Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.reader.index_of(id) else { return };
        let Some(pdf) = self.reader.panes[index].pdf.as_mut() else { return };
        let composer = cx.new(|cx| Composer::new(4, window, cx));
        composer.update(cx, |composer, _| composer.selection = !anchor.is_null());
        let id = id.to_owned();
        let events = cx.subscribe_in(&composer, window, move |canvas, _, event, window, cx| {
            if matches!(event, Event::Left) {
                return;
            }
            let Some(parent) = canvas.index_of(&id) else { return };
            if let Some(pdf) = canvas.reader.index_of(&id).and_then(|i| canvas.reader.panes[i].pdf.as_mut()) {
                pdf.draft = None;
                unsafe { pdf.view.clearSelection() };
            }
            window.focus(&canvas.focus, cx);
            let is_followup = anchor.is_null();
            match event {
                Event::Ask(text) => canvas.ask_with_anchor(parent, anchor.clone(), selection.clone(), is_followup, text, None, window, cx),
                Event::Quick(key, text) => canvas.ask_with_anchor(parent, anchor.clone(), selection.clone(), is_followup, text, Some(key), window, cx),
                Event::Reaction(key) => canvas.add_reaction(parent, anchor.clone(), selection.clone(), key, cx),
                Event::Note { text, is_placed } => {
                    let node = ids::uuid();
                    let new = New {
                        id: node.clone(),
                        parent_id: Some(id.clone()),
                        markdown: text.clone(),
                        is_note: true,
                        is_docked: !is_placed && !is_followup,
                        selected_text: selection.clone(),
                        anchor: anchor.clone(),
                        position: canvas.place_child(parent, is_followup),
                        ..Default::default()
                    };
                    if let Some(hole) = &mut canvas.hole
                        && hole.create(new, &ids::now()).is_ok()
                    {
                        canvas.add_card(&node, cx);
                    }
                }
                _ => {}
            }
            cx.notify();
        });
        window.focus(&composer.focus_handle(cx), cx);
        pdf.draft = Some((composer, events));
        cx.notify();
    }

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
        let ask_id = id.clone();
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
            .child(button("Ask or note").on_click(cx.listener(move |canvas, _, window, cx| canvas.ask_pdf(&ask_id, window, cx))))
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
                .children(pdf.draft.as_ref().map(|(composer, _)| composer.clone()))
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
