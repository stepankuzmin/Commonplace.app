use gpui::{Hsla, hsla, rgb};

#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    pub blue: Hsla,
    pub canvas: Hsla,
    pub ink: Hsla,
    pub stone: Hsla,
    pub paper: Hsla,
    pub rule: Hsla,
    pub selection: Hsla,
    /// The ring around the selected card.
    pub focus: Hsla,
    pub red: Hsla,
    pub shadow: Hsla,
}

impl Theme {
    pub fn new(dark: bool) -> Self {
        let gray = |white| hsla(0., 0., white, 1.);
        if dark {
            Self {
                dark,
                blue: rgb(0x8cabff).into(),
                canvas: gray(0.10),
                ink: gray(0.93),
                stone: gray(0.73),
                paper: gray(0.15),
                rule: gray(0.27),
                selection: rgb(0x3f638b).into(),
                focus: rgb(0x1a88ff).into(),
                red: rgb(0xff453a).into(),
                shadow: hsla(0., 0., 0., 0.35),
            }
        } else {
            Self {
                dark,
                blue: rgb(0x3d54ba).into(),
                canvas: rgb(0xf6f4ef).into(),
                ink: gray(0.15),
                stone: rgb(0x7d786e).into(),
                paper: rgb(0xfefdfa).into(),
                rule: rgb(0xe0dbd1).into(),
                selection: rgb(0xb3d7ff).into(),
                focus: rgb(0x4a90e2).into(),
                red: rgb(0xd70015).into(),
                shadow: hsla(30. / 360., 0.5, 0.25, 0.13),
            }
        }
    }
}
