//! The colors of the app, and the weight of its labels.

use crate::text::markdown::Ink;
use gpui::{FontWeight, Global, Hsla, Rgba, WindowAppearance, rgb, rgba};

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub is_dark: bool,
    /// Below 1 while what is painted appears or goes away.
    opacity: f32,
    pub background: Hsla,
    pub grid: Hsla,
    pub text: Hsla,
    pub heading: Hsla,
    pub dim: Hsla,
    pub faint: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub card: Hsla,
    pub card_head: Hsla,
    pub note: Hsla,
    pub note_head: Hsla,
    pub note_border: Hsla,
    pub bar: Hsla,
    pub code: Hsla,
    pub accent: Hsla,
    pub edge: Hsla,
    pub edge_anchor: Hsla,
    pub edge_active: Hsla,
    pub edge_dot_active: Hsla,
    pub highlight: Hsla,
    pub highlight_strong: Hsla,
    pub mark_line: Hsla,
    pub note_highlight: Hsla,
    pub note_line: Hsla,
    pub note_ink: Hsla,
    pub shadow: Hsla,
    /// The edge of a field that has the keyboard.
    pub focus: Hsla,
    /// The folded panes of the reader, and the one under the pointer.
    pub tab: Hsla,
    pub tab_active: Hsla,
    /// Lines that stand for text that is still to come.
    pub skeleton: Hsla,
    pub warn: Hsla,
    pub success: Hsla,
    /// Text on the accent color.
    pub on_accent: Hsla,
    /// Lies over the window behind a dialog.
    pub scrim: Hsla,
}

impl Global for Theme {}

/// Between regular and semibold. The font of macOS shows `FontWeight::MEDIUM`, which is 500, as regular.
pub const MEDIUM: FontWeight = FontWeight(510.);

#[test]
fn medium_words_are_neither_regular_nor_semibold() {
    let system = gpui::WindowTextSystem::new(std::sync::Arc::new(gpui::TextSystem::new(std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new()))));
    let width = |weight: FontWeight| {
        let run = gpui::TextRun { len: 12, font: gpui::Font { weight, ..gpui::font(".SystemUIFont") }, color: Hsla::default(), background_color: None, underline: None, strikethrough: None };
        f32::from(system.shape_line("Reading size".into(), gpui::px(13.), &[run], None).width)
    };
    let [regular, medium, semibold] = [FontWeight::NORMAL, MEDIUM, FontWeight::SEMIBOLD].map(width);
    assert!(regular < medium && medium < semibold, "{regular} {medium} {semibold}");
}

/// CSS `color-mix(in srgb, a share, b)`.
fn mix(a: Rgba, share: f32, b: Rgba) -> Rgba {
    let blend = |a: f32, b: f32| a * share + b * (1. - share);
    Rgba { r: blend(a.r, b.r), g: blend(a.g, b.g), b: blend(a.b, b.b), a: blend(a.a, b.a) }
}

/// A color between two others.
pub fn between(from: Hsla, to: Hsla, share: f32) -> Hsla {
    if share <= 0. { from } else { mix(to.to_rgb(), share.min(1.), from.to_rgb()).into() }
}

impl Theme {
    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }

    pub fn ink(&self, ink: Ink) -> Hsla {
        match ink {
            Ink::Text => self.text,
            Ink::Heading => self.heading,
            Ink::Dim => self.dim,
            Ink::Faint => self.faint,
            Ink::Link => self.accent,
            Ink::Warning => self.warn,
            Ink::Syntax(light, dark) => Hsla::from(rgb(if self.is_dark { dark } else { light })).opacity(self.opacity),
        }
    }

    /// The same colors for something that can only be seen in part.
    pub fn faded(mut self, opacity: f32) -> Theme {
        self.opacity *= opacity;
        let colors = [
            &mut self.background, &mut self.grid, &mut self.text, &mut self.heading, &mut self.dim, &mut self.faint, &mut self.border, &mut self.border_strong, &mut self.card, &mut
            self.card_head, &mut self.note, &mut self.note_head, &mut self.note_border, &mut self.bar, &mut self.code, &mut self.accent, &mut self.edge, &mut self.edge_anchor, &mut
            self.edge_active, &mut self.highlight, &mut self.highlight_strong, &mut self.mark_line, &mut self.note_highlight, &mut self.note_line, &mut self.shadow, &mut self.focus,
            &mut self.tab, &mut self.tab_active, &mut self.skeleton,
        ];
        colors.into_iter().for_each(|color| *color = color.opacity(opacity));
        self
    }

    pub fn dark() -> Self {
        Self::new(true, [0x1a1918, 0x262422, 0xcfccc4, 0xefece5, 0x94908a, 0x6d6963, 0x2e2c29, 0x4c4945, 0x201f1d, 0x262523, 0x1e1d1b, 0x151412, 0x8faaf0, 0x3d3b37], 0.16, 0.30, rgba(0x00000073))
    }

    pub fn light() -> Self {
        Self::new(false, [0xf5f3ee, 0xe5e2da, 0x3b3833, 0x191713, 0x6e6960, 0xa9a498, 0xe4e1d8, 0xb9b4a8, 0xfdfcfa, 0xf7f5f0, 0xfaf9f5, 0xf1eee7, 0x3b5bcc, 0xcdc9be], 0.10, 0.22, rgba(0x1c191214))
    }

    fn new(is_dark: bool, colors: [u32; 14], highlight: f32, highlight_strong: f32, shadow: Rgba) -> Self {
        let [background, grid, text, heading, dim, faint, border, border_strong, card, card_head, bar, code, accent, edge] = colors.map(rgb);
        let note_ink = mix(text, 0.7, background);
        Self {
            is_dark,
            opacity: 1.,
            background: background.into(),
            grid: grid.into(),
            text: text.into(),
            heading: heading.into(),
            dim: dim.into(),
            faint: faint.into(),
            border: border.into(),
            border_strong: border_strong.into(),
            card: card.into(),
            card_head: card_head.into(),
            note: mix(note_ink, 0.06, card).into(),
            note_head: mix(note_ink, 0.14, card_head).into(),
            note_border: mix(note_ink, 0.32, border).into(),
            bar: bar.into(),
            code: code.into(),
            accent: accent.into(),
            edge: edge.into(),
            edge_anchor: mix(accent, 0.65, edge).into(),
            edge_active: mix(accent, 0.45, edge).into(),
            edge_dot_active: mix(accent, 0.6, edge).into(),
            highlight: Hsla::from(accent).opacity(highlight),
            highlight_strong: Hsla::from(accent).opacity(highlight_strong),
            mark_line: Hsla::from(accent).opacity(0.6),
            note_highlight: Hsla::from(text).opacity(0.08),
            note_line: Hsla::from(note_ink).opacity(0.65),
            note_ink: note_ink.into(),
            shadow: shadow.into(),
            tab: mix(bar, 0.72, background).into(),
            tab_active: mix(text, 0.06, bar).into(),
            focus: mix(accent, 0.35, border).into(),
            skeleton: if is_dark { rgba(0xffffff0f) } else { rgba(0x3b372d14) }.into(),
            warn: rgb(if is_dark { 0xd9a866 } else { 0x96600d }).into(),
            success: rgb(if is_dark { 0x5fbd8d } else { 0x207852 }).into(),
            on_accent: rgb(if is_dark { 0x12141c } else { 0xffffff }).into(),
            scrim: Hsla::from(background).opacity(0.62),
        }
    }
}

#[test]
fn small_words_can_be_read_in_both_themes() {
    // How WCAG 2 measures contrast. It asks for 4.5 for words of this size.
    let light = |color: Hsla| {
        let Rgba { r, g, b, .. } = color.to_rgb();
        let [r, g, b] = [r, g, b].map(|part| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    for theme in [Theme::light(), Theme::dark()] {
        let inks = [("text", theme.text), ("dim", theme.dim), ("accent", theme.accent), ("warn", theme.warn), ("success", theme.success)];
        for ((ink, color), behind) in inks.into_iter().flat_map(|ink| [theme.background, theme.card, theme.bar, theme.code].map(|behind| (ink, behind))) {
            let (a, b) = (light(color), light(behind));
            let contrast = a.max(b) / a.min(b);
            assert!(contrast >= 4.5, "{ink} on {behind:?} has only {contrast:.2}, dark: {}", theme.is_dark);
        }
    }
}
