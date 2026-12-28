//! Line icons drawn for this app. Only their shape counts, because GPUI fills them with one color.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

macro_rules! icon {
    ($body:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
    };
}

const ICONS: &[(&str, &str)] = &[
    ("folder", icon!(r#"<path d="M3 18V6.5A1.5 1.5 0 0 1 4.500 5H9l2 2.500h8.500A1.500 1.500 0 0 1 21 9v9a1.500 1.500 0 0 1-1.500 1.500h-15A1.500 1.500 0 0 1 3 18z"/>"#)),
    ("add", icon!(r#"<circle cx="12" cy="12" r="9"/><path d="M12 8v8M8 12h8"/>"#)),
    ("minus", icon!(r#"<path d="M5 12h14"/>"#)),
    ("plus", icon!(r#"<path d="M12 5v14M5 12h14"/>"#)),
    ("fit", icon!(r#"<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>"#)),
    ("sidebar", icon!(r#"<rect x="3" y="5" width="18" height="14" rx="2.500"/><path d="M9 5v14"/>"#)),
    ("book", icon!(r#"<path d="M12 6.500C10 5 7 4.500 3 4.500v13c4 0 7 .5 9 2 2-1.500 5-2 9-2v-13c-4 0-7 .5-9 2zM12 6.500v13"/>"#)),
    ("import", icon!(r#"<path d="M8 9H5v11h14V9h-3M12 3v11M8.500 10.500L12 14l3.500-3.500"/>"#)),
    ("export", icon!(r#"<path d="M8 9H5v11h14V9h-3M12 14V3M8.500 6.500L12 3l3.500 3.500"/>"#)),
    ("settings", icon!(r#"<path d="M4 7h9M19 7h1M4 17h1M11 17h9"/><circle cx="16" cy="7" r="2.500"/><circle cx="8" cy="17" r="2.500"/>"#)),
    ("port", icon!(r#"<circle cx="12" cy="12" r="5" fill="black" stroke="none"/>"#)),
    ("grip", icon!(r#"<path d="M0 24L24 0V10Q24 24 10 24z" fill="black" stroke="none"/>"#)),
    ("expand", icon!(r#"<path d="M14 5h5v5M19 5l-6 6M10 19H5v-5M5 19l6-6"/>"#)),
    ("edit", icon!(r#"<path d="M4.500 19.500l1-4L16 5l3 3L8.500 18.500zM13.500 7.500l3 3"/>"#)),
    ("done", icon!(r#"<path fill="black" stroke="none" fill-rule="evenodd" d="M12 2.500a9.500 9.500 0 1 0 0 19 9.500 9.500 0 0 0 0-19zM17.600 9.400l-6.500 7-4.500-4.200 1.300-1.400 3.100 2.900 5.200-5.600z"/>"#)),
    ("ask", icon!(r#"<path d="M4 5.500h16v11h-9L6.500 20v-3.500H4z"/>"#)),
    ("stop", icon!(r#"<path fill="black" stroke="none" fill-rule="evenodd" d="M12 2.500a9.500 9.500 0 1 0 0 19 9.500 9.500 0 0 0 0-19zM8.500 8.500h7v7h-7z"/>"#)),
    ("retry", icon!(r#"<path d="M19 12a7 7 0 1 1-2.200-5.100M19.500 3.500v4h-4"/>"#)),
    ("send", icon!(r#"<path fill="black" stroke="none" fill-rule="evenodd" d="M12 2.500a9.500 9.500 0 1 0 0 19 9.500 9.500 0 0 0 0-19zM11.100 17V9.900l-2.600 2.600-1.300-1.300L12 6.500l4.800 4.700-1.300 1.300-2.600-2.600V17z"/>"#)),
    ("close", icon!(r#"<path d="M6 6l12 12M18 6L6 18"/>"#)),
    ("good", icon!(r#"<path d="M4 11h3.500v8.500H4zM7.500 11L11 4c1.800 0 2.500 1.200 2.200 2.800L12.700 10H18c1.500 0 2.300 1.200 2 2.500l-1.300 5.300c-.3 1-1 1.700-2.200 1.700h-9"/>"#)),
    ("bad", icon!(r#"<path d="M4 13h3.500V4.500H4zM7.500 13L11 20c1.800 0 2.500-1.200 2.200-2.800L12.700 14H18c1.500 0 2.300-1.200 2-2.500l-1.300-5.300c-.3-1-1-1.700-2.200-1.700h-9"/>"#)),
];

pub fn bytes(name: &str) -> Option<&'static [u8]> {
    ICONS.iter().find(|(n, _)| *n == name).map(|(_, svg)| svg.as_bytes())
}

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(bytes(path).map(Cow::Borrowed))
    }
    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}
