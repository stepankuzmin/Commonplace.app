//! The Settings window. Every change applies at once.

use crate::{
    editor::{Editor, EditorEvent},
    markdown::{Face, Look},
    panels::{field, text_button},
    settings::{self, PROMPTS, PROVIDERS, Settings},
    theme::Theme,
};
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Div, Entity, FocusHandle, Global, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Orientation, Render, Role, SharedString, Stateful, TitlebarOptions, Toggled, Window, WindowBounds, WindowOptions, bounds,
    canvas, div, fill, point, prelude::*, px, quad, size,
};
use serde_json::{Value, json};
use std::{cell::Cell, rc::Rc};

struct OpenWindow(AnyWindowHandle);
impl Global for OpenWindow {}

pub fn open(cx: &mut App) {
    if let Some(OpenWindow(window)) = cx.try_global::<OpenWindow>()
        && window.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(520.), px(760.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some("Settings".into()), ..Default::default() }),
        is_resizable: false,
        ..Default::default()
    };
    let opening = cx.open_window(options, |window, cx| cx.new(|cx| Preferences::new(window, cx)));
    cx.spawn(async move |cx| {
        if let Ok(window) = opening.await {
            cx.update(|cx| cx.set_global(OpenWindow(window.into())));
        }
    })
    .detach();
}

struct Preferences {
    prompts: [Vec<Entity<Editor>>; 2],
    model: Entity<Editor>,
    key: Entity<Editor>,
    remembers: bool,
    status: SharedString,
    slider: FocusHandle,
    is_sliding: Rc<Cell<bool>>,
}

const PAN_SPEED: (i64, i64) = (50, 300);

impl Preferences {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let look = Look::plain(Face::Ui, 13.);
        let text_field = |text: &str, hint: &str, window: &mut Window, cx: &mut Context<Self>| {
            let (text, hint, look) = (text.to_string(), hint.to_string(), look.clone());
            cx.new(|cx| {
                let mut editor = Editor::field(look, &hint, window, cx);
                editor.set_text(&text, cx);
                editor
            })
        };
        let prompts = ["questions", "followQuestions"].map(|key| {
            let saved = cx.global::<Settings>().questions(key);
            let fields: Vec<_> = (0..3).map(|i| text_field(&saved[i], PROMPTS[i], window, cx)).collect();
            for editor in &fields {
                cx.subscribe(editor, move |this: &mut Self, _, event, cx| {
                    if let EditorEvent::Changed = event {
                        let list = &this.prompts[usize::from(key == "followQuestions")];
                        let texts: Vec<Value> = list.iter().map(|editor| editor.read(cx).text().into()).collect();
                        this.set(key, json!(texts), cx);
                    }
                })
                .detach();
            }
            fields
        });
        let model = cx.global::<Settings>().text("model");
        let model = text_field(&model, "Model", window, cx);
        cx.subscribe(&model, |this, editor, event, cx| {
            if let EditorEvent::Changed = event {
                let model = editor.read(cx).text().trim().to_string();
                this.set("model", model, cx);
            }
        })
        .detach();
        let key = text_field("", "Enter a new OpenRouter key", window, cx);
        key.update(cx, |key, _| key.secure = true);
        cx.subscribe(&key, |this, _, event, cx| match event {
            EditorEvent::Submit => this.save_key(cx),
            _ => cx.notify(),
        })
        .detach();
        Self {
            prompts,
            model,
            key,
            remembers: cx.global::<Settings>().session_key.is_none(),
            status: "".into(),
            slider: cx.focus_handle().tab_stop(true),
            is_sliding: Rc::default(),
        }
    }

    fn set(&mut self, key: &str, value: impl Into<Value>, cx: &mut Context<Self>) {
        if let Err(error) = cx.global_mut::<Settings>().set(key, value) {
            self.status = format!("Settings could not be saved. {error:#}").into();
        }
        settings::apply_theme(cx.window_appearance(), cx);
        cx.notify();
    }

    fn save_key(&mut self, cx: &mut Context<Self>) {
        let key = self.key.read(cx).text().trim().to_string();
        if key.is_empty() {
            return;
        }
        let remember = self.remembers;
        self.status = match cx.global_mut::<Settings>().save_key(&key, remember) {
            Ok(()) => {
                self.key.update(cx, |field, cx| field.set_text("", cx));
                if remember { "Saved in Keychain." } else { "Saved until quit." }.into()
            }
            Err(_) => "Could not save the key.".into(),
        };
        cx.notify();
    }

    fn remove_key(&mut self, cx: &mut Context<Self>) {
        let removed = cx.global_mut::<Settings>().remove_key();
        self.key.update(cx, |field, cx| field.set_text("", cx));
        self.status = if removed.is_ok() { "Key removed." } else { "Could not remove the key." }.into();
        cx.notify();
    }

    // MARK: Controls

    /// A row of choices of which one is on.
    fn choices(&self, key: &'static str, names: &[&'static str], theme: &Theme, cx: &mut Context<Self>) -> Div {
        let current = cx.global::<Settings>().text(key);
        let choice = |name: &'static str| {
            let is_on = current == name;
            div()
                .id(name)
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
                .px_3()
                .py(px(3.))
                .rounded(px(5.))
                .when(is_on, |choice| choice.bg(theme.paper).shadow_sm())
                .child(name)
                .on_click(cx.listener(move |this, _, _, cx| this.set(key, name, cx)))
        };
        div().flex().p(px(2.)).rounded(px(7.)).bg(theme.rule.opacity(0.6)).children(names.iter().map(|name| choice(name)).collect::<Vec<_>>())
    }

    fn switch(&self, id: &'static str, is_on: bool, theme: &Theme, cx: &mut Context<Self>, act: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Switch)
            .aria_label(id)
            .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
            .w(px(38.))
            .h(px(22.))
            .p(px(2.))
            .rounded_full()
            .bg(if is_on { theme.blue } else { theme.rule })
            .flex()
            .when(is_on, |switch| switch.justify_end())
            .child(div().size(px(18.)).rounded_full().bg(gpui::white()).shadow_sm())
            .on_click(cx.listener(move |this, _, _, cx| act(this, !is_on, cx)))
    }

    fn stepper(&self, key: &'static str, range: (i64, i64), step: i64, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let value = cx.global::<Settings>().number(key);
        let button = |sign: &'static str, change: i64, cx: &mut Context<Self>| {
            let next = (value + change).clamp(range.0, range.1);
            let click = cx.listener(move |this, _, _, cx| this.set(key, next, cx));
            text_button(format!("{key}{sign}"), sign, next != value, theme, Box::new(click))
        };
        div().flex().gap_1().child(button("−", -step, cx)).child(button("+", step, cx))
    }

    fn speed_slider(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let value = cx.global::<Settings>().number("trackpadPanSpeed").clamp(PAN_SPEED.0, PAN_SPEED.1);
        let (low, high) = PAN_SPEED;
        let part = (value - low) as f32 / (high - low) as f32;
        let (rule, blue) = (theme.rule, theme.blue);
        let (entity, is_sliding) = (cx.entity(), self.is_sliding.clone());
        let track = canvas(
            |area, window, _| window.insert_hitbox(area, gpui::HitboxBehavior::Normal),
            move |area, hitbox, window, _| {
                const THUMB: f32 = 18.;
                let length = f32::from(area.size.width) - THUMB;
                let line = |width: f32| bounds(point(area.left() + px(THUMB / 2.), area.center().y - px(2.)), size(px(width), px(4.)));
                window.paint_quad(fill(line(length), rule).corner_radii(px(2.)));
                window.paint_quad(fill(line(length * part), blue).corner_radii(px(2.)));
                let thumb = bounds(point(area.left() + px(length * part), area.center().y - px(THUMB / 2.)), size(px(THUMB), px(THUMB)));
                window.paint_layer(|window| window.paint_quad(quad(thumb, px(THUMB / 2.), gpui::white(), px(1.), rule, gpui::BorderStyle::Solid)));
                let slide = Rc::new(move |x: gpui::Pixels, cx: &mut App| {
                    let part = (f32::from(x - area.left()) - THUMB / 2.) / length;
                    let speed = low + (part.clamp(0., 1.) * (high - low) as f32 / 10.).round() as i64 * 10;
                    if speed != value {
                        entity.update(cx, |this, cx| this.set("trackpadPanSpeed", speed, cx));
                    }
                });
                let (start, sliding) = (slide.clone(), is_sliding.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                        sliding.set(true);
                        start(event.position.x, cx);
                    }
                });
                let sliding = is_sliding.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() && event.dragging() && sliding.get() {
                        slide(event.position.x, cx);
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| is_sliding.set(false));
            },
        );
        div()
            .id("speed")
            .role(Role::Slider)
            .aria_label("Trackpad pan speed")
            .aria_orientation(Orientation::Horizontal)
            .aria_numeric_value(value as f64)
            .aria_min_numeric_value(low as f64)
            .aria_max_numeric_value(high as f64)
            .track_focus(&self.slider)
            .rounded(px(6.))
            .focus_visible(|style| style.bg(rule.opacity(0.5)))
            .w(px(200.))
            .h(px(22.))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let change = match event.keystroke.key.as_str() {
                    "left" | "down" => -10,
                    "right" | "up" => 10,
                    _ => return,
                };
                this.set("trackpadPanSpeed", (value + change).clamp(low, high), cx);
                cx.stop_propagation();
            }))
            .child(track.size_full())
    }
}

fn section(title: &'static str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(9.))
        .bg(theme.canvas)
        .border_1()
        .border_color(theme.rule)
        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
}

fn row(title: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div().min_h(px(26.)).flex().items_center().justify_between().gap_4().child(title.into()).child(control)
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<settings::Look>().theme.clone();
        let theme = &theme;
        let settings = cx.global::<Settings>();
        let (size, speed, minutes) = (settings.number("readingSize"), settings.number("trackpadPanSpeed"), settings.number("foldMinutes"));
        let (tidies, same, provider) = (settings.is_on("autoTidy"), settings.is_on("sameQuestions"), settings.text("provider"));
        let prompt_rows = |list: &[Entity<Editor>]| -> Vec<Div> {
            let row_of = |(i, editor): (usize, &Entity<Editor>)| row(PROMPTS[i], field(theme).bg(theme.paper).w(px(330.)).child(editor.clone()));
            list.iter().enumerate().map(row_of).collect()
        };
        let has_key_text = !self.key.read(cx).text().trim().is_empty();
        let model = section("Model", theme).child(row("Provider", self.choices("provider", &PROVIDERS, theme, cx))).map(|model| {
            if provider != "OpenRouter" {
                let about = format!("Uses your local {provider} sign-in. Answers appear when the request finishes.");
                return model.child(div().text_color(theme.stone).child(about));
            }
            let remove = cx.listener(|this, _, _, cx| this.remove_key(cx));
            let save = cx.listener(|this, _, _, cx| this.save_key(cx));
            model
                .child(row("Model", field(theme).bg(theme.paper).w(px(330.)).child(self.model.clone())))
                .child(row("API key", field(theme).bg(theme.paper).w(px(330.)).child(self.key.clone())))
                .child(row("Remember new key in Keychain", self.switch("Remember new key in Keychain", self.remembers, theme, cx, |this, on, cx| {
                    this.remembers = on;
                    cx.notify();
                })))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(text_button("remove", "Remove key", true, theme, Box::new(remove)).text_color(theme.red))
                        .child(div().flex_1())
                        .child(text_button("save", "Save key", has_key_text, theme, Box::new(save))),
                )
        });
        div()
            .id("preferences")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_3()
            .flex()
            .flex_col()
            .bg(theme.paper)
            .text_color(theme.ink)
            .text_size(px(13.))
            .child(
                section("Appearance", theme)
                    .child(row("Theme", self.choices("theme", &["System", "Light", "Dark"], theme, cx)))
                    .child(row(format!("Reading size     {size}%"), self.stepper("readingSize", (50, 250), 5, theme, cx))),
            )
            .child(
                section("Canvas", theme)
                    .child(row(format!("Trackpad pan speed     {speed}%"), self.speed_slider(theme, cx)))
                    .child(row(
                        "Tidy the canvas automatically",
                        self.switch("Tidy the canvas automatically", tidies, theme, cx, |this, on, cx| this.set("autoTidy", on, cx)),
                    ))
                    .child(row(
                        format!("Fold after {minutes} {}", if minutes == 1 { "minute" } else { "minutes" }),
                        self.stepper("foldMinutes", (1, 60), 1, theme, cx),
                    )),
            )
            .child(
                section("Quick questions", theme)
                    .children(prompt_rows(&self.prompts[0]))
                    .child(row(
                        "Use the same questions for follow-ups",
                        self.switch("Use the same questions for follow-ups", same, theme, cx, |this, on, cx| this.set("sameQuestions", on, cx)),
                    ))
                    .when(!same, |section| section.child(div().child("Follow-up questions")).children(prompt_rows(&self.prompts[1]))),
            )
            .child(model)
            .when(!self.status.is_empty(), |all| all.child(div().text_size(px(11.)).text_color(theme.stone).child(self.status.clone())))
    }
}
