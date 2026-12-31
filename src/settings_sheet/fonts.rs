//! The lists from which a person takes the fonts for reading and writing.

use super::{
    Event, Sheet,
    picker::{below, chip, opener, option, searchable},
};
use crate::{
    canvas::card::{ChosenFont, font_names},
    theme::Theme,
};
use gpui::{AppContext, Context, Div, Entity, Focusable, ParentElement, ScrollStrategy, StatefulInteractiveElement, Styled, Subscription, Task, UniformListScrollHandle, Window, div, prelude::FluentBuilder, px, uniform_list};
use gpui_base::input::{InputEvent, InputState};

pub(super) struct Picker {
    font: &'static ChosenFont,
    query: Entity<InputState>,
    /// The fonts on this Mac, once they are known.
    names: Option<Vec<String>>,
    /// The ones that fit the search.
    found: Vec<String>,
    active: usize,
    list: UniformListScrollHandle,
    _events: Subscription,
    _load: Task<()>,
}

/// The fonts that fit a search, first those that start with it. Without one, the usual font comes first.
fn find(names: &[String], usual: &str, query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let mut found: Vec<String> = names.iter().filter(|name| query.split_whitespace().all(|word| name.to_lowercase().contains(word))).cloned().collect();
    let start = query.trim();
    found.sort_by_key(|name| if start.is_empty() { name != usual } else { !name.to_lowercase().starts_with(start) });
    found
}

impl Picker {
    fn search(&mut self, cx: &gpui::App) {
        self.found = find(self.names.as_deref().unwrap_or_default(), self.font.usual, &self.query.read(cx).value());
        self.active = 0;
        self.list.scroll_to_item(0, ScrollStrategy::Top);
    }

    #[cfg(test)]
    pub fn active(&self) -> usize {
        self.active
    }

    #[cfg(test)]
    pub fn show_for_test(&mut self, names: &[&str]) {
        self.found = names.iter().map(|name| name.to_string()).collect();
    }

    fn step(&mut self, by: isize) {
        if !self.found.is_empty() {
            self.active = (self.active as isize + by).rem_euclid(self.found.len() as isize) as usize;
            self.list.scroll_to_item(self.active, ScrollStrategy::Nearest);
        }
    }
}

impl Sheet {
    pub(super) fn toggle_fonts(&mut self, font: &'static ChosenFont, window: &mut Window, cx: &mut Context<Self>) {
        if self.fonts.as_ref().is_some_and(|picker| picker.font.setting == font.setting) {
            return self.close_fonts(window, cx);
        }
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search the fonts on this Mac…"));
        let events = cx.subscribe_in(&query, window, |sheet, _, event, window, cx| match event {
            InputEvent::Change => {
                if let Some(picker) = &mut sheet.fonts {
                    picker.search(cx);
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => sheet.take_font(sheet.fonts.as_ref().map_or(0, |picker| picker.active), window, cx),
            _ => {}
        });
        window.focus(&query.focus_handle(cx), cx);
        let system = cx.text_system().clone();
        let work = cx.background_spawn(async move { font_names(&system) });
        let load = cx.spawn(async move |sheet, cx| {
            let names = work.await;
            let _ = sheet.update(cx, |sheet, cx| {
                if let Some(picker) = &mut sheet.fonts {
                    picker.names = Some(names);
                    picker.search(cx);
                }
                cx.notify();
            });
        });
        self.fonts = Some(Picker { font, query, names: None, found: vec![], active: 0, list: UniformListScrollHandle::new(), _events: events, _load: load });
        cx.notify();
    }

    fn close_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fonts = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn take_font(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((font, name)) = self.fonts.as_ref().and_then(|picker| Some((picker.font, picker.found.get(at)?.clone()))) else { return };
        self.close_fonts(window, cx);
        self.set(font.setting, (name != font.usual).then_some(&name), cx);
        cx.emit(Event::Fonts);
    }

    fn font_list(&self, picker: &Picker, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let body = div().p(px(4.));
        if picker.found.is_empty() {
            let words = if picker.names.is_none() { "Looking for fonts…" } else { "No matching fonts." };
            return body.child(div().p(px(10.)).text_size(px(12.)).text_color(theme.dim).child(words));
        }
        let rows = cx.processor(|sheet: &mut Self, range: std::ops::Range<usize>, _, cx| {
            let theme = *cx.global::<Theme>();
            let Some(picker) = &sheet.fonts else { return vec![] };
            let row = |(at, name): (usize, &String)| {
                // The name of a font with symbols could not be read in the font itself.
                let sample = div().flex_none().font_family(name.clone()).text_size(px(15.)).text_color(theme.dim).child("Aa");
                option(("font", at), name.clone(), name.clone(), picker.font.name() == *name, at == picker.active, &theme)
                    .on_click(cx.listener(move |sheet, _, window, cx| sheet.take_font(at, window, cx)))
                    .when(name == picker.font.usual, |row| row.child(chip("Default", &theme)))
                    .child(sample)
            };
            picker.found.iter().enumerate().skip(range.start).take(range.len()).map(row).collect()
        });
        body.child(uniform_list("fonts", picker.found.len(), rows).track_scroll(&picker.list).h(px((picker.found.len() as f32 * 30.).min(256.))))
    }

    /// The button that shows a font and opens the list below it.
    pub(super) fn font_button(&self, font: &'static ChosenFont, label: &'static str, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let open = self.fonts.as_ref().filter(|picker| picker.font.setting == font.setting);
        let button = opener(font.setting, format!("{label}: {}", font.name()), font.name(), open.is_some(), true, theme).on_click(cx.listener(move |sheet, _, window, cx| sheet.toggle_fonts(font, window, cx)));
        let list = open.map(|picker| {
            let step = |sheet: &mut Sheet, by| {
                if let Some(picker) = &mut sheet.fonts {
                    picker.step(by);
                }
            };
            searchable(&picker.query, self.font_list(picker, theme, cx), Self::close_fonts, step, theme, cx)
        });
        below(button, list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_font_comes_first_until_someone_searches() {
        let names = ["Avenir", "Charter", "PT Mono", "PT Serif"].map(String::from);
        assert_eq!(find(&names, "Charter", " "), ["Charter", "Avenir", "PT Mono", "PT Serif"]);
        assert_eq!(find(&names, "Charter", "mono pt"), ["PT Mono"]);
        assert!(find(&names, "Charter", "comic").is_empty());
    }

    #[test]
    fn a_font_that_starts_with_the_search_comes_first() {
        let names = ["American Typewriter", "Avenir", "Writer"].map(String::from);
        assert_eq!(find(&names, "Charter", " writer"), ["Writer", "American Typewriter"]);
    }
}
