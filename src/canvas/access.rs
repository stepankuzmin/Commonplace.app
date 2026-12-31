//! Reaches the cards with the keyboard, and tells screen readers what is in the canvas view and in the reader.
//!
//! Cards and texts are painted, so there are no elements that could have the keyboard or a name. This lays clear elements over them: over the
//! card that the keyboard has reached and the one under the pointer, and over everything while a screen reader runs.

use super::{CanvasView, Part, camera::Rect, card::HEAD, edges::Side, fold};
use crate::{controls::tip, text::{figure, markdown::{Block, ParsedText, Kind}}, theme::Theme};
use gpui::{
    AccessibleAction, AnyElement, App, Bounds, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement, KeyboardButton, KeyboardClickEvent, ParentElement, Pixels, Role, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Window, div, size, prelude::FluentBuilder, px,
};

pub(super) struct Keyed {
    card: String,
    focus: FocusHandle,
}

/// The cards in the order of the tree, each with how deep it is. Cards without a parent come last.
fn reading_order(parents: &[Option<usize>], children: &[Vec<usize>]) -> Vec<(usize, usize)> {
    let mut found = vec![];
    for first in (0..parents.len()).filter(|card| parents[*card].is_none()) {
        let mut pending = vec![(first, 0)];
        while let Some((card, depth)) = pending.pop() {
            found.push((card, depth));
            pending.extend(children[card].iter().rev().map(|child| (*child, depth + 1)));
        }
    }
    found
}

/// The nearest place on one side of another. Places that are entirely on that side come first.
fn nearest(from: &Rect, places: &[Rect], side: Side) -> Option<usize> {
    let gap = |a: (f32, f32), b: (f32, f32)| (b.0 - a.1).max(a.0 - b.1).max(0.);
    let measure = |to: &Rect| {
        let (across, down) = (gap((from.x, from.right()), (to.x, to.right())), gap((from.y, from.bottom()), (to.y, to.bottom())));
        let ((x, y), (to_x, to_y)) = (from.center(), to.center());
        // How far the middle is on that side, whether all of it is there, and how far it is away in both directions.
        let (ahead, is_past, along, beside) = match side {
            Side::Left => (x - to_x, to.right() <= from.x, across, down),
            Side::Right => (to_x - x, to.x >= from.right(), across, down),
            Side::Top => (y - to_y, to.bottom() <= from.y, down, across),
            Side::Bottom => (to_y - y, to.y >= from.bottom(), down, across),
        };
        (ahead > 0.).then_some((!is_past, along + 2. * beside))
    };
    let found = places.iter().enumerate().filter_map(|(at, place)| Some((at, measure(place)?)));
    found.min_by(|(_, a), (_, b)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))).map(|(at, _)| at)
}

/// A clear element over something that is painted.
fn over(id: impl Into<gpui::ElementId>, role: Role, area: Bounds<Pixels>) -> Stateful<gpui::Div> {
    div().id(id).role(role).absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height)
}

/// Text that only a screen reader finds here.
fn words(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>, area: Bounds<Pixels>) -> Stateful<gpui::Div> {
    over(id, Role::Label, area).aria_value(text)
}

/// Something painted that can be pressed. The pointer presses the painted thing itself.
fn stop(element: Stateful<gpui::Div>, label: impl Into<SharedString>, theme: &Theme, press: impl Fn(&mut Window, &mut App) + Clone + 'static) -> Stateful<gpui::Div> {
    let (accent, again) = (theme.accent, press.clone());
    element
        .aria_label(label)
        .tab_index(0)
        .focus_visible(move |style| style.border_2().border_color(accent))
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| again(window, cx))
        .on_click(move |event: &ClickEvent, window, cx| if event.is_keyboard() { press(window, cx) })
}

impl CanvasView {
    pub(super) fn is_keyed(&self, card: usize) -> bool {
        self.keyed.as_ref().is_some_and(|keyed| keyed.card == self.cards[card].id)
    }

    /// The cards that the keyboard can reach, one after another.
    fn reachable(&self) -> Vec<(usize, usize)> {
        reading_order(&self.parents, &self.children).into_iter().filter(|(card, _)| self.order.contains(card)).collect()
    }

    /// Gives the keyboard to a card and moves the canvas view only as far as needed to see it.
    pub(super) fn reach(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.keyed = Some(Keyed { card: self.cards[card].id.clone(), focus });
        self.selected_card = Some(self.cards[card].id.clone());
        if self.cards[card].pin.is_none() {
            self.bring_into_view(self.cards[card].frame(), cx);
        }
        self.raise(card);
        self.engage(card, cx);
        cx.notify();
    }

    /// Moves the canvas view only as far as needed to see a place on it. Of one that is larger than the window it shows the start.
    pub(super) fn bring_into_view(&mut self, place: Rect, cx: &mut Context<Self>) {
        const EDGE: f32 = 24.;
        let (area, clear) = (self.place_rect(place), self.clear_area());
        let shift = |from: f32, to: f32, low: f32, high: f32| if from < low { low - from } else if to > high { (high - to).max(low - from) } else { 0. };
        let dx = shift(area.left().into(), area.right().into(), clear.x + EDGE, clear.right() - EDGE);
        let dy = shift(area.top().into(), area.bottom().into(), clear.y + EDGE, clear.bottom() - EDGE);
        if (dx, dy) != (0., 0.) {
            self.glide = None;
            (self.camera.x, self.camera.y) = (self.camera.x + dx, self.camera.y + dy);
            self.save_soon(true, cx);
        }
    }

    /// The card with the blue edge in the canvas view, or the document in front in the reader.
    pub(super) fn selected_card(&self) -> Option<usize> {
        if self.reader.is_shown { self.index_of(&self.current) } else { self.selected_card.as_ref().and_then(|id| self.index_of(id)) }
    }

    /// The card that commands are about which change nothing. Without a selected card it is the one that was open last.
    pub(super) fn card_at_hand(&self) -> Option<usize> {
        self.selected_card().or_else(|| self.index_of(&self.current))
    }

    /// Whether the keyboard is on a card or the canvas view, and not on a button.
    pub(super) fn is_on_card(&self, window: &Window) -> bool {
        self.focus.is_focused(window) || self.keyed.as_ref().is_some_and(|keyed| keyed.focus.is_focused(window))
    }

    /// Does something with the selected card. Without one, it selects the card where the person was last. On a button the key keeps its usual meaning.
    pub(super) fn with_selected(&mut self, act: fn(&mut Self, usize, &mut Window, &mut Context<Self>), window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_on_card(window) {
            return cx.propagate();
        }
        match (self.selected_card(), self.index_of(&self.current)) {
            (Some(card), _) => act(self, card, window, cx),
            (None, Some(card)) => self.reach(card, window, cx),
            (None, None) => {}
        }
    }

    /// Selects the nearest card in a direction.
    pub(super) fn select_toward(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.selected_card() else {
            return if let Some(card) = self.index_of(&self.current) { self.reach(card, window, cx) };
        };
        let others: Vec<usize> = self.reachable().into_iter().map(|(card, _)| card).filter(|card| *card != from).collect();
        let places: Vec<Rect> = others.iter().map(|card| self.cards[*card].frame()).collect();
        if let Some(at) = nearest(&self.cards[from].frame(), &places, side) {
            self.reach(others[at], window, cx);
        }
    }

    /// Deletes a card with everything below it, and selects the card it came from.
    pub(super) fn delete_card(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.cards[card].parent.clone() else { return self.remove_branch(card, window, cx) };
        self.remove_branch(card, window, cx);
        if let Some(parent) = self.index_of(&parent) {
            self.reach(parent, window, cx);
        }
    }

    pub(super) fn read_card_at_hand(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.card_at_hand() {
            self.open_in_reader(&self.cards[card].id.clone(), window, cx);
        }
    }

    /// What had the keyboard is gone, such as a button that was pressed. Without this no key would do anything.
    pub(super) fn keep_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.has_entry() || self.setup.is_open() {
            return self.give_back(None, window, cx);
        }
        match self.keyed.as_ref().and_then(|keyed| self.index_of(&keyed.card)).filter(|_| !self.reader.is_shown) {
            Some(card) => self.reach(card, window, cx),
            None => window.focus(&self.focus, cx),
        }
    }

    pub(super) fn leave_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.keyed, self.selected_card) = (None, None);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Moves the keyboard to the next thing that can be pressed. In the canvas view it goes from card to card, starting where the person was last.
    pub(super) fn step_stop(&mut self, is_back: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let step = |window: &mut Window, cx: &mut Context<Self>| if is_back { window.focus_prev(cx) } else { window.focus_next(cx) };
        if self.reader.is_shown {
            return step(window, cx);
        }
        let inside = self.keyed.as_ref().filter(|keyed| keyed.focus.contains_focused(window, cx)).map(|keyed| (keyed.focus.clone(), keyed.card.clone()));
        let Some((focus, id)) = inside else {
            match self.index_of(&self.current).filter(|_| self.focus.is_focused(window) && !is_back) {
                Some(card) => self.reach(card, window, cx),
                None => step(window, cx),
            }
            return;
        };
        let was_first = focus.is_focused(window);
        step(window, cx);
        if focus.contains_focused(window, cx) && !(is_back && was_first) {
            return;
        }
        let cards = self.reachable();
        let at = cards.iter().position(|(card, _)| self.cards[*card].id == id);
        let next = at.and_then(|at| at.checked_add_signed(if is_back { -1 } else { 1 })).and_then(|at| cards.get(at));
        match next {
            Some((card, _)) => self.reach(*card, window, cx),
            None => self.keyed = None,
        }
    }

    pub(super) fn press_button(&mut self, card: usize, part: Part, is_keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        match part {
            Part::Menu => self.toggle_card_menu(card, window, cx),
            Part::Open => self.open_in_reader(&id, window, cx),
            Part::Collapse => self.collapse(card, fold::Scope::Card, cx),
            Part::Unpin => self.set_pinned(card, false, window, cx),
            Part::Locate => self.show_origin(card, is_keyboard, cx),
            Part::Stop => self.stop(&id, cx),
            Part::Retry => self.retry(&id, window, cx),
            Part::Versions => self.toggle_versions(card, window, cx),
            _ => {}
        }
    }

    /// The clear elements over cards: those in the canvas view, and those of pinned windows.
    pub(super) fn stops(&self, window: &Window, cx: &mut Context<Self>) -> (Option<AnyElement>, Option<AnyElement>) {
        if self.reader.is_shown {
            return (None, None);
        }
        let reads = window.is_a11y_active();
        let cards = if reads {
            self.reachable()
        } else {
            let hovered = self.hovered.filter(|card| matches!(self.drag, super::Drag::None) && !self.is_keyed(*card) && self.camera_of(*card).scale >= super::BUTTONS);
            let keyed = self.keyed.as_ref().and_then(|keyed| self.index_of(&keyed.card));
            hovered.into_iter().chain(keyed).filter(|card| !self.cards[*card].is_docked).map(|card| (card, 0)).collect()
        };
        let (mut on_canvas_view, mut pinned) = (vec![], vec![]);
        for (card, depth) in cards {
            let element = self.card_stop(card, depth, reads, cx);
            if self.cards[card].pin.is_some() { &mut pinned } else { &mut on_canvas_view }.push(element);
        }
        let layer = |id: &'static str, label: &'static str, cards: Vec<AnyElement>, cx: &mut Context<Self>| (!cards.is_empty()).then(|| self.with_keys(div().id(id).role(Role::Group).aria_label(label), "Stop", cx).children(cards).into_any_element());
        (layer("cards", "Cards", on_canvas_view, cx), layer("pinned", "Pinned windows", pinned, cx))
    }

    fn card_stop(&self, index: usize, depth: usize, reads: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.global::<Theme>();
        let (card, camera) = (self.cards[index].live(), self.camera_of(index));
        let title = self.title_of(&card.id);
        let area = camera.place_rect(card.frame());
        // Everything inside is placed from the corner of the card.
        let inside = |rect: Rect| Bounds { origin: camera.place(rect.x, rect.y) - area.origin, size: camera.place_rect(rect).size };
        let canvas_view = cx.entity();
        let press = |part: Part| {
            let canvas_view = canvas_view.clone();
            move |window: &mut Window, cx: &mut App| canvas_view.update(cx, |canvas_view, cx| canvas_view.press_button(index, part, true, window, cx))
        };
        let mut element = over(("card", index), Role::Article, area).aria_label(title.clone()).when(card.is_collapsed, |card| card.aria_description("Collapsed"));
        if let Some(keyed) = self.keyed.as_ref().filter(|keyed| keyed.card == card.id) {
            let open = press(Part::Open);
            element = element.track_focus(&keyed.focus).tab_index(0).rounded(px(10. * camera.scale)).focus_visible(move |style| style.border_2().border_color(theme.accent));
            element = element.on_click(move |event: &ClickEvent, window, cx| if matches!(event, ClickEvent::Keyboard(KeyboardClickEvent { button: KeyboardButton::Enter, .. })) { open(window, cx) });
        }
        if reads {
            let (reached, opened) = (canvas_view.clone(), press(Part::Open));
            element = element
                .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| reached.update(cx, |canvas_view, cx| canvas_view.reach(index, window, cx)))
                .on_a11y_action(AccessibleAction::Click, move |_, window, cx| opened(window, cx))
                .child(over("title", Role::Heading, inside(Rect { h: HEAD, ..card.frame() })).aria_label(title).aria_level(depth + 1));
        }
        let over_buttons = card.buttons().last().map_or(0., |(.., from_right)| from_right);
        let head = |left: f32, right: f32| inside(Rect { x: card.x + left, y: card.y, w: (card.w - left - right).max(0.), h: HEAD });
        if !reads {
            // The title may be cut, so its tip has all of it.
            let (title, left) = (self.title_of(&card.id), card.title_left());
            let width = card.title.lines.first().map_or(0., |line| line.width);
            let words = Bounds { size: size(px(width * camera.scale), head(left, over_buttons).size.height), ..head(left, over_buttons) };
            element = element.child(over("name", Role::Label, words).tooltip(tip(title)));
            // Only the free part of the top has this tip. Under the title and the buttons it would show before their own.
            if self.is_active(index) {
                element = element.child(over("head", Role::Label, head(left + width, over_buttons)).tooltip(tip("Drag to move card · Shift-drag to move branch")));
            }
            if !card.is_collapsed && card.writing.is_none() {
                let frame = card.frame();
                let corner = inside(Rect { x: frame.right() - 16., y: frame.bottom() - 16., w: 16., h: 16. });
                element = element.child(over("corner", Role::Label, corner).tooltip(tip("Drag to resize · double-click to reset")));
            }
        }
        if let Some((_, label)) = &card.title_mark {
            let mark = inside(Rect { x: card.x + card.title_left() - 21., y: card.y + (HEAD - 14.) / 2., w: 14., h: 14. });
            element = element.child(over("mark", Role::Label, mark).aria_label(label.clone()).tooltip(tip(label.clone())));
        }
        // Buttons read from left to right.
        let mut buttons: Vec<_> = card.buttons().collect();
        buttons.reverse();
        let is_tab_stop = !reads || self.is_keyed(index);
        let row = card.y + (HEAD - 24.) / 2.;
        let unpin = card.is_window.then_some((Part::Unpin, "pin-active", card.w - 11.));
        for (part, icon, from_right) in unpin.into_iter().chain(buttons) {
            let (label, hint) = match part {
                Part::Collapse if card.is_collapsed => ("Expand card", "Expand card · Right-click toggles branch"),
                Part::Collapse => ("Collapse card", "Collapse card · Right-click toggles branch"),
                Part::Open => ("Expand document", "Expand document"),
                Part::Stop => ("Stop", "Stop writing"),
                Part::Locate => ("Focus original on canvas view", "Focus original on canvas view"),
                Part::Unpin => ("Unpin window", "Unpin window"),
                _ => ("Card menu", "Card menu"),
            };
            let place = inside(Rect { x: card.x + card.w - from_right, y: row, w: 24., h: 24. });
            let wash = theme.text.opacity(0.08);
            // The icon changes when the card collapses, and the keyboard must stay on the button.
            let id = if part == Part::Collapse { "fold" } else { icon };
            let button = stop(over(id, Role::Button, place), label, &theme, press(part)).tab_stop(is_tab_stop).rounded(px(6. * camera.scale)).cursor_pointer();
            element = element.child(button.hover(move |style| style.bg(wash)).tooltip(tip(hint)));
        }
        if let Some(stack) = card.stack() {
            let label = format!("{} versions", card.versions);
            element = element.child(stop(over("versions", Role::Button, inside(stack)), label.clone(), &theme, press(Part::Versions)).tab_stop(is_tab_stop).cursor_pointer().tooltip(tip(label)));
        }
        if card.is_collapsed {
            return element.into_any_element();
        }
        let body = inside(card.body());
        if reads {
            if let Some(question) = &card.question {
                element = element.child(words("question", question.parsed.text.clone(), body));
            }
            element = element.child(words("text", self.text_to_read(index), body));
        }
        if reads || self.is_keyed(index) {
            element = element.children(self.passages(index, &theme, area.origin, is_tab_stop, cx)).children(self.margin_stops(index, &theme, area.origin, is_tab_stop, cx));
            if let Some(button) = card.tail_button() {
                element = element.child(stop(over("tail", Role::Button, inside(button)), card.tail.action(), &theme, press(Part::Retry)).tab_stop(is_tab_stop));
            }
        }
        element.into_any_element()
    }

    /// All words of a document for a screen reader. Those of a PDF are not on its card.
    fn text_to_read(&self, card: usize) -> String {
        let card = &self.cards[card];
        match self.canvas.as_ref().and_then(|canvas| canvas.document(&card.id)).filter(|_| card.is_pdf) {
            Some(document) => document.markdown.clone(),
            None => super::selected_text(&card.parsed, &(0..card.parsed.text.len())),
        }
    }

    /// The passages of a text that have an answer or a note, as far as they can be seen.
    fn passages(&self, card: usize, theme: &Theme, corner: gpui::Point<Pixels>, is_tab_stop: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = self.text_view(card);
        let passages = self.marks_of(card).into_iter().filter_map(|(_, child)| {
            let place = view.passage(&self.cards[child].anchor.as_ref()?.range)?.intersect(&view.clip);
            if place.size.height <= px(0.) {
                return None;
            }
            let title = self.title_of(&self.cards[child].id);
            let label = if self.cards[child].is_note { "Note on this passage".to_string() } else { format!("Answer: {title}") };
            let canvas_view = cx.entity();
            let go = move |window: &mut Window, cx: &mut App| canvas_view.update(cx, |canvas_view, cx| canvas_view.lead_to(child, true, window, cx));
            let place = Bounds { origin: place.origin - corner, ..place };
            Some(stop(over(("passage", child), Role::Link, place), label, theme, go).tab_stop(is_tab_stop).into_any_element())
        });
        let mut stops: Vec<AnyElement> = passages.collect();
        let canvas_view = cx.entity();
        let first = self.content.first_option.as_ref().filter(|(id, ..)| *id == self.cards[card].id).map(|(_, block, focus)| (("option", block * 10), focus.clone()));
        let mut add = |id: (&'static str, usize), label: String, place: Bounds<Pixels>, press: fn(&mut Self, usize, (usize, usize), &mut Window, &mut Context<Self>), what: (usize, usize)| {
            let place = place.intersect(&view.clip);
            if place.size.height > px(0.) && place.size.width > px(0.) {
                let canvas_view = canvas_view.clone();
                let act = move |window: &mut Window, cx: &mut App| canvas_view.update(cx, |canvas_view, cx| press(canvas_view, card, what, window, cx));
                let place = Bounds { origin: place.origin - corner, ..place };
                let button = stop(over(id, Role::Button, place), label, theme, act).tab_stop(is_tab_stop);
                stops.push(match &first {
                    Some((first, focus)) if *first == id => button.track_focus(focus).into_any_element(),
                    _ => button.into_any_element(),
                });
            }
        };
        for (allow, label, place) in self.allow_buttons(card) {
            let press = |canvas_view: &mut Self, card, (allow, _), _: &mut Window, cx: &mut Context<Self>| {
                if let Some((allow, ..)) = canvas_view.allow_buttons(card).into_iter().find(|(own, ..)| *own as usize == allow) {
                    canvas_view.allow(card, allow, cx);
                }
            };
            add(("allow", allow as usize), label, place, press, (allow as usize, 0));
        }
        // Images, diagrams, code and quizzes, in the order of the text.
        for (index, placed) in view.layout.figures.iter().enumerate().filter(|(_, placed)| !placed.is_unknown) {
            let label = match &view.layout.parsed.figures[placed.figure].kind {
                figure::Kind::Image { alt, .. } => format!("Image: {alt}"),
                figure::Kind::Mermaid => "Open diagram fullscreen".to_string(),
                figure::Kind::Show => "Open visual fullscreen".to_string(),
                figure::Kind::Math { .. } => continue,
            };
            add(("figure", index), label, view.place(placed.x, placed.y, placed.w, placed.h), |canvas_view, card, (index, _), window, cx| canvas_view.open_placed(card, index, window, cx), (index, 0));
        }
        for (index, (child, place, words)) in (0..view.layout.figures.len()).filter_map(|index| Some((index, self.chip(card, index)?))) {
            add(("chip", index), words, place, |canvas_view, _, (child, _), window, cx| canvas_view.lead_to(child, true, window, cx), (child, 0));
        }
        for (index, wide) in view.layout.wides.iter().enumerate().filter(|(_, wide)| wide.code.is_some()) {
            add(("code", index), "Copy code".to_string(), view.place(wide.x, wide.y, wide.width, wide.height), |canvas_view, card, (index, _), _, cx| canvas_view.copy_code(card, index, cx), (index, 0));
        }
        for (block, option, label, place) in self.options(card) {
            // The number after the last option starts the quiz again.
            let press = |canvas_view: &mut Self, card, (block, option), _: &mut Window, cx: &mut Context<Self>| canvas_view.choose_option(card, block, (option < 9).then_some(option), cx);
            add(("option", block * 10 + option.unwrap_or(9)), label, place, press, (block, option.unwrap_or(9)));
        }
        stops
    }

    /// The dots in the margin that can be seen: each opens its note or its branch.
    fn margin_stops(&self, card: usize, theme: &Theme, corner: gpui::Point<Pixels>, is_tab_stop: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        const SIDE: f32 = 24.;
        let clip = if self.cards[card].is_pdf { None } else { Some(self.text_view(card).clip) };
        let dots = self.dots_of(card).into_iter().filter(|dot| clip.is_none_or(|clip| clip.contains(&dot.center)));
        let stops = dots.map(|dot| {
            let (canvas_view, child, side) = (cx.entity(), dot.child, px(SIDE * dot.scale));
            let place = Bounds { origin: dot.center - corner - gpui::point(side / 2., side / 2.), size: size(side, side) };
            let go = move |window: &mut Window, cx: &mut App| {
                canvas_view.update(cx, |canvas_view, cx| match canvas_view.cards[child].is_docked {
                    true => canvas_view.open_note(child, true, false, window, cx),
                    false => canvas_view.lead_to(child, true, window, cx),
                })
            };
            stop(over(("dot", child), Role::Button, place), self.dot_label(child), theme, go).tab_stop(is_tab_stop).rounded_full().into_any_element()
        });
        stops.collect()
    }

    fn dot_label(&self, child: usize) -> String {
        let card = &self.cards[child];
        let Some(document) = self.canvas.as_ref().and_then(|canvas| canvas.document(&card.id)) else { return String::new() };
        if card.is_docked && !card.is_about_a_part() {
            return "Note on this card".into();
        }
        if card.is_docked {
            let words: Vec<&str> = document.markdown.split_whitespace().take(8).collect();
            return format!("Note: {}", if words.is_empty() { "empty".into() } else { words.join(" ") });
        }
        let asked = document.origin["question"].as_str().filter(|question| !question.is_empty()).map_or_else(|| self.title_of(&card.id), str::to_string);
        format!("{}: {asked}{}", if card.is_note { "Note" } else { "Answer" }, if card.is_pending { " (writing)" } else { "" })
    }

    /// Goes to the answer or the note that a passage has.
    pub(super) fn lead_to(&mut self, child: usize, is_instant: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards[child].is_docked {
            match self.is_reaction(child) {
                true => self.point_at_reaction(Some(child), cx),
                false => self.open_note(child, false, false, window, cx),
            }
        } else if self.reader.is_shown {
            let id = self.cards[child].id.clone();
            self.open_in_reader(&id, window, cx);
        } else {
            self.dive_to(child, is_instant, cx);
        }
    }

    /// What can be pressed in a pane of the reader: the question, the passages that lead on and the button below the text.
    /// A screen reader also finds each paragraph.
    pub(super) fn pane_stops(&self, index: usize, reads: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = *cx.global::<Theme>();
        let pane = &self.reader.panes[index];
        let Some(card) = self.index_of(&pane.id) else { return vec![] };
        let corner = self.pane_area(&self.reader.stage.frames()[index]).origin;
        // The pages of a PDF have their own places and marks. A screen reader gets their text.
        if self.cards[card].is_pdf {
            let area = Bounds { origin: gpui::point(px(0.), px(0.)), size: self.pane_area(&self.reader.stage.frames()[index]).size };
            let text = reads.then(|| words("text", self.text_to_read(card), area).into_any_element());
            return text.into_iter().chain(self.margin_stops(card, &theme, corner, true, cx)).collect();
        }
        let view = self.pane_view(index);
        let place = |area: Bounds<Pixels>| Bounds { origin: area.origin - corner, ..area };
        let parsed = &view.layout.parsed;
        let canvas_view = cx.entity();
        let mut stops = vec![];
        if let (Some(strip), Some((area, more))) = (&pane.strip, super::reader::strip_place(pane, &view)) {
            let (own, source) = (canvas_view.clone(), pane.id.clone());
            let go = move |window: &mut Window, cx: &mut App| own.update(cx, |canvas_view, cx| canvas_view.jump_to_source(&source, true, window, cx));
            stops.push(stop(over("source", Role::Link, place(area)), "See this in its original context", &theme, go).tooltip(tip("See this in its original context")).aria_description(strip.parsed.text.clone()).into_any_element());
            if pane.is_cut() {
                let own = canvas_view.clone();
                let toggle = move |_: &mut Window, cx: &mut App| {
                    own.update(cx, |canvas_view, cx| {
                        canvas_view.reader.panes[index].is_strip_open ^= true;
                        cx.notify();
                    })
                };
                stops.push(stop(over("more", Role::Button, place(more)), if pane.is_strip_open { "Less" } else { "More" }, &theme, toggle).aria_expanded(pane.is_strip_open).into_any_element());
            }
        }
        for (at, block) in parsed.blocks.iter().enumerate().filter(|_| reads) {
            let Some(area) = view.passage(&block.range) else { continue };
            let text = match &block.kind {
                Kind::Check { check, state, .. } if state["revealed"] == true => format!("{}\n{}", check.question, check.explanation.as_deref().unwrap_or_default()),
                Kind::Check { check, .. } => check.question.clone(),
                Kind::Broken { source, reason } => format!("{reason}\n{source}"),
                // Diagrams, pages and images have names of their own.
                Kind::Figure if block.range.is_empty() => continue,
                _ => parsed.words(&block.range),
            };
            stops.push(match heading_level(parsed, block) {
                Some(level) => over(("block", at), Role::Heading, place(area)).aria_label(text).aria_level(level).into_any_element(),
                _ => words(("block", at), text, place(area)).into_any_element(),
            });
        }
        stops.extend(self.passages(card, &theme, corner, true, cx));
        stops.extend(self.margin_stops(card, &theme, corner, true, cx));
        if let Some(button) = self.tail_button(index) {
            let press = move |window: &mut Window, cx: &mut App| canvas_view.update(cx, |canvas_view, cx| canvas_view.press_button(card, Part::Retry, true, window, cx));
            stops.push(stop(over("tail", Role::Button, place(button)), self.cards[card].tail.action(), &theme, press).into_any_element());
        }
        stops
    }
}

/// The first letter of a block tells whether it is a heading.
fn heading_level(parsed: &ParsedText, block: &Block) -> Option<usize> {
    let (_, style) = parsed.runs.iter().find(|(range, _)| range.contains(&block.range.start))?;
    match style.size {
        _ if !matches!(block.kind, Kind::Text) => None,
        _ if block.is_upper => Some(4),
        size if size > 1.4 => Some(1),
        size if size > 1.2 => Some(2),
        size if size > 1.04 => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_selects_the_nearest_card_on_its_side() {
        let place = |x: f32, y: f32, h: f32| Rect { x, y, w: 400., h };
        // A tall document with two answers beside it and a note below.
        let (starting, first, second, below) = (place(0., 0., 900.), place(500., 0., 300.), place(500., 400., 300.), place(0., 1000., 200.));
        let from = |from: &Rect, side| nearest(from, &[starting, first, second, below], side);
        assert_eq!([from(&starting, Side::Right), from(&starting, Side::Bottom), from(&starting, Side::Left)], [Some(1), Some(3), None]);
        assert_eq!([from(&first, Side::Bottom), from(&second, Side::Top), from(&second, Side::Left), from(&second, Side::Right)], [Some(2), Some(1), Some(0), None]);
        assert_eq!(from(&below, Side::Top), Some(0));
    }

    #[test]
    fn the_keyboard_goes_through_the_tree_branch_by_branch() {
        let parents = [None, Some(0), Some(0), Some(1), None];
        let children = [vec![1, 2], vec![3], vec![], vec![], vec![]];
        assert_eq!(reading_order(&parents, &children), [(0, 0), (1, 1), (3, 2), (2, 1), (4, 0)]);
    }
}
