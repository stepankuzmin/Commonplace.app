//! Everything around the canvas: tools, the question box, the sidebar, reading mode and messages.

use crate::{
    actions::*,
    board::{Board, scroll_bar},
    card::Button,
    mindmap::{Drag, MindMap, Popup, Reading, TOOLTIP_AFTER},
    settings::{self, Settings},
    text::{PaintStyle, TextLayout},
    theme::Theme,
};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, ContentMask, Context, CursorStyle, Div, Entity, Hsla, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, Role, ScrollEvent, SharedString, Stateful, Window, canvas, div, point, prelude::*,
    px, svg, uniform_list,
};
use std::sync::Arc;

const PAGE_INSET: (f32, f32) = (14., 12.);

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        tip(self.0.clone(), &cx.global::<settings::Look>().theme)
    }
}

fn tip(text: SharedString, theme: &Theme) -> Div {
    let style = |d: Div| d.px_2().py(px(3.)).bg(theme.paper).border_1().border_color(theme.rule).rounded(px(5.)).shadow_md();
    style(div()).text_size(px(11.)).text_color(theme.ink).child(text)
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A button that shows only an icon.
pub fn icon_button(name: &'static str, icon: &'static str, about: &'static str, tint: Hsla, theme: &Theme, click: Click) -> Stateful<Div> {
    let hover = theme.stone.opacity(0.12);
    div()
        .id(name)
        .role(Role::Button)
        .aria_label(about)
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .hover(move |style| style.bg(hover))
        .active(|style| style.opacity(0.4))
        .tooltip(move |_, cx| cx.new(|_| Tip(about.into())).into())
        .on_click(click)
        .child(svg().path(icon).size(px(if icon == "send" { 24. } else { 18. })).text_color(tint))
}

/// A button with a text on it.
pub fn text_button(name: impl Into<SharedString>, text: impl Into<SharedString>, enabled: bool, theme: &Theme, click: Click) -> Stateful<Div> {
    let (name, text) = (name.into(), text.into());
    let hover = theme.stone.opacity(0.12);
    div()
        .id(name)
        .role(Role::Button)
        .aria_label(text.clone())
        .h(px(26.))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .border_color(theme.rule)
        .text_size(px(12.))
        .text_color(theme.ink)
        .child(text)
        .map(|button| match enabled {
            true => button.hover(move |style| style.bg(hover)).active(|style| style.opacity(0.5)).on_click(click),
            false => button.opacity(0.4),
        })
}

fn panel(theme: &Theme) -> Div {
    div().absolute().occlude().bg(theme.paper).border_1().border_color(theme.rule)
}

impl MindMap {
    /// Makes a click handler out of a method.
    fn on(&self, cx: &mut Context<Self>, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> Click {
        Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| act(this, window, cx)))
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            return; // A text field has the keyboard.
        }
        let m = event.keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return;
        }
        let key = event.keystroke.key.as_str();
        if self.owner.is_some()
            && !m.shift
            && let Some(index) = ["1", "2", "3"].iter().position(|n| *n == key)
        {
            cx.stop_propagation();
            return self.ask_preset(index, window, cx);
        }
        let mut handled = true;
        if self.reading.is_some() {
            let page = self.reading.as_ref().map_or(0., |reading| f32::from(reading.area.size.height)) - 30.;
            match key {
                "escape" => self.leave_reading(window, cx),
                "up" => self.scroll_page(-40., cx),
                "down" => self.scroll_page(40., cx),
                "pageup" => self.scroll_page(-page, cx),
                "pagedown" | "space" => self.scroll_page(if m.shift { -page } else { page }, cx),
                "home" => self.scroll_page(f32::MIN / 4., cx),
                "end" => self.scroll_page(f32::MAX / 4., cx),
                _ => handled = false,
            }
        } else {
            match key {
                "left" | "right" if m.shift && self.extend_selection(key == "right") => cx.notify(),
                "left" => self.go(-1., 0., window, cx),
                "right" => self.go(1., 0., window, cx),
                "up" => self.go(0., -1., window, cx),
                "down" => self.go(0., 1., window, cx),
                "tab" => self.cycle(if m.shift { -1 } else { 1 }, window, cx),
                "enter" => self.edit_focused(window, cx),
                "escape" if self.popup.is_some() => self.close_popup(window, cx),
                "escape" if self.owner.is_some() => self.cancel_composer(window, cx),
                "escape" => {
                    self.pending = None;
                    if let Some(i) = self.focused.as_ref().and_then(|id| self.position(id)) {
                        self.cards[i].selection = 0..0;
                    }
                    self.focus_card(None, false, window, cx);
                }
                "space" | "pagedown" | "pageup" => {
                    if let Some(card) = self.focused_card() {
                        let (id, page) = (card.id.clone(), card.text_place().h - 30.);
                        self.scroll_card(&id, if key == "pageup" || m.shift { -page } else { page }, cx);
                    }
                }
                "backspace" | "delete" => self.delete(window, cx),
                _ => handled = false,
            }
        }
        if handled {
            cx.stop_propagation();
        }
    }

    /// Moves the end of the selected text by one letter. Returns whether there was any.
    fn extend_selection(&mut self, forward: bool) -> bool {
        use unicode_segmentation::UnicodeSegmentation;
        let Some(i) = self.focused.as_ref().and_then(|id| self.position(id)) else { return false };
        let card = &mut self.cards[i];
        if card.selection.is_empty() {
            return false;
        }
        let rich = card.rich();
        let end = card.selection.end;
        card.selection.end = if forward {
            end + rich.text[end..].graphemes(true).next().map_or(0, str::len)
        } else {
            end - rich.text[..end].graphemes(true).next_back().map_or(0, str::len)
        };
        true
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.focused.as_ref().and_then(|id| self.position(id)).filter(|&i| self.cards[i].is_text()) else { return };
        let end = self.cards[i].rich().text.len();
        self.cards[i].selection = 0..end;
        cx.notify();
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.focused.as_ref().and_then(|id| self.position(id)) else { return };
        let selection = self.cards[i].selection.clone();
        if let Some(text) = self.cards[i].rich().text.get(selection).filter(|text| !text.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        }
    }

    // MARK: Reading mode

    fn scroll_page(&mut self, distance: f32, cx: &mut Context<Self>) {
        if let Some(reading) = &mut self.reading {
            reading.scroll = (reading.scroll + distance).clamp(0., reading.overflow());
            cx.notify();
        }
    }

    /// The text of the card in reading mode, laid out for the page.
    fn lay_out_page(&mut self, area: Bounds<Pixels>, window: &Window, cx: &App) -> Option<Arc<TextLayout>> {
        let reading_size = cx.global::<Settings>().number("readingSize") as f32 / 100.;
        let id = self.reading.as_ref()?.card.clone();
        let i = self.position(&id)?;
        let (rich, zoom) = (self.cards[i].rich(), self.cards[i].text_zoom(reading_size));
        let reading = self.reading.as_mut()?;
        reading.area = area;
        let width = f32::from(area.size.width) - 2. * PAGE_INSET.0;
        if reading.layout.as_ref().is_none_or(|(layout, w, z)| !Arc::ptr_eq(&layout.rich, &rich) || (*w, *z) != (width, zoom)) {
            let layout = TextLayout::new(rich, width, zoom, window.text_system());
            reading.layout = Some((Arc::new(layout), width, zoom));
        }
        reading.scroll = reading.scroll.clamp(0., reading.overflow());
        reading.layout.as_ref().map(|(layout, _, _)| layout.clone())
    }

    fn page_text(&self, theme: Theme, entity: Entity<Self>) -> impl IntoElement {
        let paint_entity = entity.clone();
        canvas(
            move |area, window, cx| {
                let hitbox = window.insert_hitbox(area, gpui::HitboxBehavior::Normal);
                (hitbox, entity.update(cx, |this, cx| this.lay_out_page(area, window, cx)))
            },
            move |area, (hitbox, layout), window, cx| {
                let entity = paint_entity;
                let Some(layout) = layout else { return };
                let this = entity.read(cx);
                let Some(reading) = &this.reading else { return };
                let selection = this.card(&reading.card).map_or(0..0, |card| card.selection.clone());
                let (scroll, overflow) = (reading.scroll, reading.overflow());
                window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                    window.paint_layer(|window| {
                        let origin = area.origin + point(px(PAGE_INSET.0), px(PAGE_INSET.1 - scroll));
                        layout.paint(origin, area, PaintStyle { zoom: 1., raster_zoom: 1., theme: &theme, selection, passages: &[] }, window);
                        if overflow > 0. {
                            window.paint_quad(scroll_bar(area, scroll, overflow, area.size.height.into(), 1., theme.stone.opacity(0.35)));
                        }
                    });
                });
                let link = reading.link_at(window.mouse_position());
                window.set_cursor_style(if link.is_some() { CursorStyle::PointingHand } else { CursorStyle::IBeam }, &hitbox);

                let (map, over) = (entity.clone(), hitbox.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble() && event.button == MouseButton::Left && over.is_hovered(window) {
                        window.prevent_default();
                        map.update(cx, |map, cx| {
                            window.focus(&map.focus, cx);
                            let Some((id, index, text)) = map.page_position(event.position) else { return };
                            let anchor = crate::editor::unit_at(&text.rich.text, index, event.click_count);
                            map.drag = Drag::Select { card: id, anchor, clicks: event.click_count };
                            map.select_to(index);
                            cx.notify();
                        });
                    }
                });
                let map = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() && event.dragging() && matches!(map.read(cx).drag, Drag::Divider) {
                        map.update(cx, |map, cx| {
                            map.branch_width = Some((window.viewport_size().width - event.position.x).into());
                            cx.notify();
                        });
                    }
                    if phase.bubble() && event.dragging() && matches!(map.read(cx).drag, Drag::Select { .. }) {
                        map.update(cx, |map, cx| {
                            let beyond = f32::from((event.position.y - area.top()).min(px(0.)) + (event.position.y - area.bottom()).max(px(0.)));
                            map.scroll_page(beyond * 0.2, cx);
                            if let Some((_, index, _)) = map.page_position(event.position) {
                                map.select_to(index);
                            }
                            cx.notify();
                        });
                    }
                });
                let map = entity.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.bubble() && event.button == MouseButton::Left {
                        map.update(cx, |map, cx| map.mouse_up(event, window, cx));
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase.bubble() && hitbox.should_handle_scroll(window) && !event.modifiers.platform {
                        let delta = event.delta.pixel_delta(px(10.));
                        entity.update(cx, |map, cx| map.scroll_page(-f32::from(delta.y), cx));
                    }
                });
            },
        )
        .size_full()
    }

    fn page_position(&self, position: Point<Pixels>) -> Option<(SharedString, usize, Arc<TextLayout>)> {
        let reading = self.reading.as_ref()?;
        let (layout, _, _) = reading.layout.as_ref()?;
        let (x, y) = reading.text_point(position);
        Some((reading.card.clone(), layout.index_at(x, y), layout.clone()))
    }

    fn page(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let side = self.sidebar_width(window);
        let trail = self.focused.as_ref().map(|id| self.trail(id)).unwrap_or_default();
        let last = trail.len().saturating_sub(1);
        let mut crumbs = div().id("crumbs").flex_1().min_w_0().flex().items_center().overflow_x_scroll().gap_1();
        for (n, &i) in trail.iter().enumerate() {
            let id = self.cards[i].id.clone();
            let crumb = div()
                .id(("crumb", i))
                .role(Role::Link)
                .aria_label(self.cards[i].name.clone())
                .flex_none()
                .max_w(px(180.))
                .truncate()
                .text_color(if n == last { theme.blue } else { theme.ink })
                .child(self.cards[i].name.clone())
                .on_click(cx.listener(move |this, _, window, cx| this.navigate(Some(id.clone()), window, cx)));
            crumbs = crumbs.child(crumb).when(n < last, |crumbs| crumbs.child(div().flex_none().text_color(theme.stone).child("/")));
        }
        let card = self.focused_card();
        let ask = card.filter(|card| card.is_text()).map(|card| if card.is_generating() { "Stop" } else { "Ask" });
        let on_ask = self.on(cx, |this, window, cx| this.ask(window, cx));
        // Where the document came from: the passage and the question.
        let current = self.focused.as_ref().and_then(|id| self.position(id));
        let link = self.links.iter().position(|link| Some(link.1) == current);
        let quote = link.and_then(|link| crate::document::string(&self.edges[link], "mindMapSelection")).map(|quote| format!("“{}”", quote.replace('\n', " ")));
        let question = card.and_then(|card| crate::document::string(&card.data, "mindMapQuestion")).map(str::to_string);
        let origin = [quote, question].into_iter().flatten().collect::<Vec<_>>().join(" — ");
        let back = self.on(cx, |this, window, cx| this.toggle_reading(window, cx));
        div()
            .absolute()
            .inset_0()
            .right(px(side))
            .pb(px(if self.owner.is_some() { self.composer_height(window, cx) + 20. } else { 0. }))
            .occlude()
            .bg(theme.paper)
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .h(px(56.))
                    .flex_none()
                    .px_3()
                    .gap_3()
                    .flex()
                    .items_center()
                    .child(text_button("back", "Back to Canvas", true, theme, back).flex_none())
                    .child(crumbs)
                    .children(ask.map(|name| text_button("ask", name, true, theme, on_ask).flex_none())),
            )
            .when(!origin.is_empty(), |page| {
                let line = div().h(px(32.)).flex_none().w_full().max_w(px(740.)).px(px(18.)).truncate();
                page.child(line.text_color(theme.stone).child(origin))
            })
            .child(div().flex_1().min_h_0().w_full().max_w(px(740.)).child(self.page_text(theme.clone(), cx.entity())))
    }

    /// The list of all cards, or of the branches of the card in reading mode.
    fn side(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let reading = self.reading.is_some();
        let rows = self.listed();
        let focused = self.focused.as_ref().and_then(|id| self.position(id));
        let entity = cx.entity();
        let (ink, blue, hover) = (theme.ink, theme.blue, theme.stone.opacity(0.12));
        let list = uniform_list("cards", rows.len(), move |range, _, cx| {
            let this = entity.read(cx);
            let row = |&i: &usize| {
                let card = this.cards.get(i)?;
                let (id, entity) = (card.id.clone(), entity.clone());
                let row = div()
                    .id(("row", i))
                    .role(Role::ListItem)
                    .aria_label(card.name.clone())
                    .h(px(34.))
                    .w_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .hover(move |style| style.bg(hover))
                    .text_color(if Some(i) == focused { blue } else { ink })
                    .child(div().w_full().truncate().child(card.name.clone()))
                    .on_click(move |_, window, cx| entity.update(cx, |this, cx| this.navigate(Some(id.clone()), window, cx)));
                Some(row)
            };
            rows.get(range).unwrap_or_default().iter().filter_map(row).collect()
        })
        .track_scroll(&self.list)
        .flex_1();
        panel(theme)
            .top(px(if reading { 0. } else { 70. }))
            .bottom_0()
            .w(px(self.sidebar_width(window)))
            .map(|side| if reading { side.right_0() } else { side.left_0() })
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(if reading { "Branches" } else { "Documents" }),
            )
            .child(list)
            .when(reading, |side| {
                side.child(
                    div()
                        .id("divider")
                        .absolute()
                        .left(px(-5.))
                        .top_0()
                        .bottom_0()
                        .w(px(10.))
                        .occlude()
                        .cursor(CursorStyle::ResizeLeftRight)
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.drag = Drag::Divider)),
                )
            })
    }

    // MARK: Panels

    fn toolbar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let (stone, blue) = (theme.stone, theme.blue);
        let percent = self.on(cx, |this, window, cx| this.zoom_center(1. / this.view.scale, window, cx));
        panel(theme)
            .top_4()
            .left_4()
            .h(px(42.))
            .px(px(5.))
            .gap_1()
            .flex()
            .items_center()
            .rounded(px(11.))
            .shadow_sm()
            .child(icon_button("open", "folder", "Open canvas", stone, theme, self.on(cx, Self::pick)))
            .child(icon_button("add", "add", "Add Markdown card", blue, theme, self.on(cx, |this, window, cx| drop(this.add_card(window, cx)))))
            .child(icon_button("out", "minus", "Zoom out", stone, theme, self.on(cx, |this, window, cx| this.zoom_center(1. / 1.2, window, cx))))
            .child(
                div()
                    .id("percent")
                    .role(Role::Button)
                    .aria_label("Actual size")
                    .w(px(48.))
                    .flex()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .tooltip(|_, cx| cx.new(|_| Tip("Actual size".into())).into())
                    .on_click(percent)
                    .child(format!("{}%", (self.view.scale * 100.).round())),
            )
            .child(icon_button("in", "plus", "Zoom in", stone, theme, self.on(cx, |this, window, cx| this.zoom_center(1.2, window, cx))))
            .child(icon_button("fit", "fit", "Fit canvas", stone, theme, self.on(cx, Self::fit)))
    }

    fn tools(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let stone = theme.stone;
        let toggle = |popup: Popup| {
            move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.popup = if this.popup == Some(popup) { None } else { Some(popup) };
                cx.notify();
            }
        };
        panel(theme)
            .top_4()
            .right_4()
            .h(px(42.))
            .px(px(5.))
            .gap_1()
            .flex()
            .items_center()
            .rounded(px(11.))
            .shadow_sm()
            .child(icon_button("documents", "sidebar", "Documents", stone, theme, self.on(cx, Self::toggle_sidebar)))
            .child(icon_button("reading", "book", "Reading mode", stone, theme, self.on(cx, Self::toggle_reading)))
            .child(icon_button("import", "import", "Import", stone, theme, self.on(cx, toggle(Popup::Import))))
            .child(icon_button("export", "export", "Export", stone, theme, self.on(cx, toggle(Popup::Export))))
            .child(icon_button("settings", "settings", "Settings", stone, theme, Box::new(|_, _, cx| crate::settings_window::open(cx))))
    }

    fn popup_menu(&self, popup: Popup, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let menu = panel(theme)
            .top(px(64.))
            .right_4()
            .rounded(px(8.))
            .shadow_lg()
            .p_1()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_popup(window, cx)));
        let hover = theme.stone.opacity(0.15);
        let item = |text: &'static str, click: Click| {
            div()
                .id(text)
                .role(Role::MenuItem)
                .aria_label(text)
                .px_3()
                .py(px(5.))
                .rounded(px(5.))
                .hover(move |style| style.bg(hover))
                .child(text)
                .on_click(click)
        };
        match popup {
            Popup::Import => menu
                .child(item("PDF…", self.on(cx, |this, window, cx| this.import_file(&["pdf"], window, cx))))
                .child(item("Markdown…", self.on(cx, |this, window, cx| this.import_file(MARKDOWN, window, cx))))
                .child(item("Clipboard", self.on(cx, Self::import_clipboard)))
                .child(item("Webpage URL…", self.on(cx, Self::ask_for_address))),
            Popup::Export => menu
                .child(item("Copy Document as Markdown", self.on(cx, |this, window, cx| this.copy_cards(false, window, cx))))
                .child(item("Copy Trail as Markdown", self.on(cx, |this, window, cx| this.copy_cards(true, window, cx))))
                .child(item("HTML Snapshot…", self.on(cx, Self::export_html))),
            Popup::Address => menu
                .p_3()
                .gap_2()
                .flex()
                .items_center()
                .child(field(theme).w(px(275.)).child(self.address.clone()))
                .child(text_button("load", "Import", true, theme, self.on(cx, Self::import_webpage))),
        }
        .into_any_element()
    }

    fn ask_for_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_reading(window, cx);
        self.popup = Some(Popup::Address);
        window.focus(&gpui::Focusable::focus_handle(self.address.read(cx), cx), cx);
        cx.notify();
    }

    fn composer_box(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let width = self.composer_width(window);
        let beside = if self.reading.is_some() { self.sidebar_width(window) } else { 0. };
        let text_height = self.composer_text_height(window, cx);
        let Some(card) = self.owner.as_ref().and_then(|id| self.card(id)) else { return div() };
        let quote = card.quote.replace('\n', " ");
        let context: SharedString = if quote.is_empty() { card.name.clone() } else { format!("“{quote}”").into() };
        let rating = crate::document::integer(card.data.get("mindMapRating"));
        let is_empty = self.composer.read(cx).text().trim().is_empty();
        let is_ready = !card.is_generating();
        let can_send = is_ready && (!is_empty || !quote.is_empty());
        let provider = cx.global::<Settings>().text("provider");
        let vote = |name, icon, value: i64, cx: &mut Context<Self>| {
            let tint = if rating == Some(value) { theme.blue } else { theme.stone };
            icon_button(name, icon, "Rate this card locally", tint, theme, self.on(cx, move |this, window, cx| this.rate(value, window, cx)))
        };
        let presets = ["1   Explain", "2   ELI5", "3   Go deeper"].into_iter().enumerate().map(|(i, title)| {
            let question: SharedString = cx.global::<Settings>().question(i, quote.is_empty()).into();
            text_button(title, title, is_ready, theme, self.on(cx, move |this, window, cx| this.ask_preset(i, window, cx)))
                .tooltip(move |_, cx| cx.new(|_| Tip(question.clone())).into())
        });
        let presets: Vec<_> = presets.collect();
        panel(theme)
            .left(px((f32::from(window.viewport_size().width) - beside - width) / 2.))
            .bottom_3()
            .w(px(width))
            .h(px(text_height + 99.))
            .rounded(px(14.))
            .shadow_md()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .pl(px(18.))
                    .pr_1()
                    .flex()
                    .items_center()
                    .child(div().flex_1().min_w_0().truncate().font_weight(gpui::FontWeight::SEMIBOLD).child(context))
                    .when(self.reading.is_none(), |top| {
                        top.child(icon_button("close", "close", "Close (Escape)", theme.stone, theme, self.on(cx, Self::cancel_composer)))
                    }),
            )
            .child(
                div()
                    .h(px(text_height))
                    .flex_none()
                    .flex()
                    .items_end()
                    .pl(px(18.))
                    .pr(px(8.))
                    .gap_2()
                    .child(div().flex_1().h_full().child(self.composer.clone()))
                    .child(
                        icon_button("send", "send", "Send question (Return)", theme.blue, theme, self.on(cx, |this, window, cx| this.submit(None, window, cx)))
                            .when(!can_send, |button| button.opacity(0.4)),
                    ),
            )
            .child(
                div()
                    .h(px(23.))
                    .flex_none()
                    .px(px(18.))
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .text_color(theme.stone)
                    .child(format!("{provider} receives the card and question. Notes stay local.")),
            )
            .child(
                div()
                    .flex_1()
                    .pb(px(6.))
                    .px_3()
                    .gap_2()
                    .flex()
                    .items_center()
                    .children(presets)
                    .child(text_button("note", "Save note", !is_empty, theme, self.on(cx, Self::save_note)))
                    .when(width >= 500., |row| row.child(div().flex_1()).child(vote("good", "good", 1, cx)).child(vote("bad", "bad", -1, cx))),
            )
    }

    fn welcome_box(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let size = window.viewport_size();
        let settings = cx.global::<Settings>();
        let provider = settings.text("provider");
        let note = if provider == "OpenRouter" { format!("{} via OpenRouter", settings.text("model")) } else { provider };
        panel(theme)
            .left(px((f32::from(size.width) - 460.) / 2.))
            .top(px((f32::from(size.height) - 196.) / 2.))
            .w(px(460.))
            .p(px(22.))
            .rounded(px(15.))
            .shadow_md()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_size(px(22.)).font_weight(gpui::FontWeight::SEMIBOLD).child("What would you like to explore?"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(field(theme).flex_1().h(px(34.)).py(px(6.)).child(self.welcome.clone()))
                    .child(icon_button("begin", "send", "Ask a question", theme.blue, theme, self.on(cx, Self::begin))),
            )
            .child(div().text_size(px(12.)).text_color(theme.stone).child(note))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(text_button("first", "New Markdown card", true, theme, self.on(cx, |this, window, cx| drop(this.add_card(window, cx)))))
                    .child(text_button("existing", "Open canvas…", true, theme, self.on(cx, Self::pick))),
            )
    }

    fn card_tooltip(&self, theme: &Theme) -> Option<Div> {
        let (id, button, since) = self.hover.as_ref()?;
        let card = self.card(id).filter(|_| since.elapsed() >= TOOLTIP_AFTER && matches!(self.drag, Drag::None) && self.reading.is_none())?;
        let text = match button {
            Button::Port => "Connect two cards",
            Button::Expand => "Open document",
            Button::Collapse if card.is_collapsed() => "Expand card · Right-click toggles branch",
            Button::Collapse => "Collapse card · Right-click toggles branch",
            Button::Edit if card.editor.is_some() => "Read formatted Markdown",
            Button::Edit => "Edit Markdown",
            Button::Ask if card.is_generating() => "Stop generating",
            Button::Ask => "Ask about this card",
            Button::Retry => "Try again",
        };
        Some(div().absolute().left(self.pointer.x + px(10.)).top(self.pointer.y + px(18.)).child(tip(text.into(), theme)))
    }

    /// What a screen reader finds on the canvas, which is one picture to GPUI.
    fn spoken_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let area = Bounds { origin: Point::default(), size: self.area.size };
        let visible = self.cards.iter().enumerate().filter(|(_, card)| !card.hidden && self.window_bounds(&card.frame).intersects(&area));
        let element = |(i, card): (usize, &crate::card::Card)| {
            let (place, id) = (self.window_bounds(&card.frame), card.id.clone());
            div()
                .id(("card", i))
                .role(Role::Button)
                .aria_label(card.name.clone())
                .aria_value(card.raw().to_string())
                .aria_selected(self.focused.as_ref() == Some(&card.id))
                .absolute()
                .left(place.origin.x)
                .top(place.origin.y)
                .w(place.size.width)
                .h(place.size.height)
                .on_click(cx.listener(move |this, _, window, cx| this.navigate(Some(id.clone()), window, cx)))
                .into_any_element()
        };
        visible.map(element).collect()
    }
}

pub const MARKDOWN: &[&str] = &["md", "markdown", "mdown"];

/// The frame around a text field.
pub fn field(theme: &Theme) -> Div {
    div().h(px(26.)).px_2().py(px(3.)).flex().items_center().rounded(px(6.)).border_1().border_color(theme.rule).bg(theme.canvas)
}

impl Reading {
    pub fn overflow(&self) -> f32 {
        let height = self.layout.as_ref().map_or(0., |(layout, _, _)| layout.height + 2. * PAGE_INSET.1);
        (height - f32::from(self.area.size.height)).max(0.)
    }
    fn text_point(&self, position: Point<Pixels>) -> (f32, f32) {
        let at = position - self.area.origin;
        (f32::from(at.x) - PAGE_INSET.0, f32::from(at.y) - PAGE_INSET.1 + self.scroll)
    }
    pub fn link_at(&self, position: Point<Pixels>) -> Option<String> {
        let (layout, _, _) = self.layout.as_ref()?;
        let (x, y) = self.text_point(position);
        layout.link_at(x, y).map(str::to_string)
    }
}

impl Render for MindMap {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<settings::Look>().theme.clone();
        let theme = &theme;
        let (width, height) = self.board_size(window, cx);
        let is_reading = self.reading.is_some();
        let spoken = if window.is_a11y_active() && !is_reading { self.spoken_cards(cx) } else { vec![] };
        let status = self.status.clone().map(|status| {
            panel(theme)
                .left_5()
                .right_5()
                .bottom_3()
                .p_3()
                .rounded(px(8.))
                .text_color(theme.red)
                .flex()
                .justify_center()
                .id("status")
                .role(Role::Alert)
                .aria_label(status.clone())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.status = None;
                    cx.notify();
                }))
                .child(status)
        });
        div()
            .id("mindmap")
            .size_full()
            .relative()
            .bg(theme.canvas)
            .text_color(theme.ink)
            .text_size(px(13.))
            .line_height(relative_line())
            .key_context("MindMap")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &NewCanvas, window, cx| this.new_canvas(window, cx)))
            .on_action(cx.listener(|this, _: &OpenCanvas, window, cx| this.pick(window, cx)))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| this.save_as(window, cx)))
            .on_action(cx.listener(|this, _: &ImportPdf, window, cx| this.import_file(&["pdf"], window, cx)))
            .on_action(cx.listener(|this, _: &ImportMarkdown, window, cx| this.import_file(MARKDOWN, window, cx)))
            .on_action(cx.listener(|this, _: &ImportClipboard, window, cx| this.import_clipboard(window, cx)))
            .on_action(cx.listener(|this, _: &ImportWebpage, window, cx| this.ask_for_address(window, cx)))
            .on_action(cx.listener(|this, _: &CopyDocument, window, cx| this.copy_cards(false, window, cx)))
            .on_action(cx.listener(|this, _: &CopyTrail, window, cx| this.copy_cards(true, window, cx)))
            .on_action(cx.listener(|this, _: &ExportHtml, window, cx| this.export_html(window, cx)))
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.travel(false, window, cx)))
            .on_action(cx.listener(|this, _: &Redo, window, cx| this.travel(true, window, cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_selection(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &Delete, window, cx| this.delete(window, cx)))
            .on_action(cx.listener(|this, _: &NewCard, window, cx| drop(this.add_card(window, cx))))
            .on_action(cx.listener(|this, _: &Ask, window, cx| this.ask(window, cx)))
            .on_action(cx.listener(|this, _: &TryAgain, window, cx| {
                if let Some(id) = this.focused.clone() {
                    this.retry(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ParentCard, window, cx| this.go_to_parent(window, cx)))
            .on_action(cx.listener(|this, _: &ChildCard, window, cx| this.go_to_child(window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| this.zoom_center(1.2, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| this.zoom_center(1. / 1.2, window, cx)))
            .on_action(cx.listener(|this, _: &ActualSize, window, cx| this.zoom_center(1. / this.view.scale, window, cx)))
            .on_action(cx.listener(|this, _: &FitCanvas, window, cx| this.fit(window, cx)))
            .on_action(cx.listener(|this, _: &LargerText, window, cx| this.resize_text(Some(10), window, cx)))
            .on_action(cx.listener(|this, _: &SmallerText, window, cx| this.resize_text(Some(-10), window, cx)))
            .on_action(cx.listener(|this, _: &ResetText, window, cx| this.resize_text(None, window, cx)))
            .on_action(cx.listener(|this, _: &ShowAllBranches, window, cx| this.show_all(window, cx)))
            .on_action(cx.listener(|this, _: &InsertFile, window, cx| this.insert_card("file", window, cx)))
            .on_action(cx.listener(|this, _: &InsertLink, window, cx| this.insert_card("link", window, cx)))
            .on_action(cx.listener(|this, _: &InsertGroup, window, cx| this.insert_card("group", window, cx)))
            .on_action(cx.listener(|this, _: &ToggleReading, window, cx| this.toggle_reading(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                if this.flush(window, cx) {
                    window.remove_window();
                }
            }))
            .children(spoken)
            .child(
                div().absolute().top_0().left_0().w(px(width)).h(px(height)).map(|board| {
                    if is_reading {
                        board.child(self.page(theme, window, cx)).child(self.side(theme, window, cx))
                    } else {
                        let board = board.child(Board(cx.entity()));
                        if self.sidebar { board.child(self.side(theme, window, cx)) } else { board }
                    }
                }),
            )
            .when(!is_reading, |root| root.child(self.toolbar(theme, cx)).child(self.tools(theme, cx)))
            .when(self.owner.is_some(), |root| root.child(self.composer_box(theme, window, cx)))
            .when(self.cards.is_empty(), |root| root.child(self.welcome_box(theme, window, cx)))
            .children(self.popup.map(|popup| self.popup_menu(popup, theme, cx)))
            .children(status)
            .children(self.card_tooltip(theme))
    }
}

fn relative_line() -> gpui::DefiniteLength {
    gpui::relative(1.35)
}

impl MindMap {
    fn insert_card(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_reading(window, cx);
        let (x, y) = self.to_canvas(self.area.center());
        self.add(x, y, kind, window, cx);
    }
}
