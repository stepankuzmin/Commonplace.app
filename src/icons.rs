//! The original's icons, inside the app. GPUI asks for them by path, such as `zoom-in`.

use anyhow::Result;
use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Icons;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*];
    };
}

icons!(
    "area-select",
    "check",
    "claude",
    "codex",
    "custom",
    "chevron",
    "close",
    "collapse",
    "contract",
    "copy",
    "delete",
    "download",
    "expand",
    "eye",
    "eye-off",
    "file",
    "file-text",
    "fold-branch",
    "fold-children",
    "fold-self",
    "info",
    "link",
    "locate",
    "mark",
    "more",
    "new",
    "ollama",
    "openrouter",
    "paste",
    "pin",
    "pin-active",
    "plus",
    "question",
    "rail",
    "regenerate",
    "rename",
    "restore",
    "search",
    "settings",
    "share",
    "stop",
    "theme",
    "tidy",
    "trail",
    "zoom-in",
    "zoom-out",
);

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}
