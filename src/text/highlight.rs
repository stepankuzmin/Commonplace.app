//! Run the original highlight.js grammars in JavaScriptCore, without a web view.
//! Only the bundled script is evaluated. Code from the document is a string argument.
use super::markdown::{Document, Ink, Style, Weight};
use objc2::{class, msg_send, rc::{Retained, autoreleasepool}, runtime::AnyObject};
use objc2_foundation::{NSArray, NSString};
use std::ops::Range;

#[link(name = "JavaScriptCore", kind = "framework")]
unsafe extern "C" {}

thread_local! {
    static TOKENS: Retained<AnyObject> = unsafe {
        // JSValue retains its JSContext. Each Markdown worker uses its own VM.
        let context: Retained<AnyObject> = msg_send![class!(JSContext), new];
        let source = NSString::from_str(concat!(include_str!("../../assets/highlight.js"), "\n;tokens"));
        msg_send![&*context, evaluateScript: &*source]
    };
}

fn tokens(language: &str, source: &str) -> Option<Vec<(String, String)>> {
    autoreleasepool(|_| TOKENS.with(|function| {
        let args = NSArray::from_retained_slice(&[NSString::from_str(language), NSString::from_str(source)]);
        // SAFETY: JSValue.callWithArguments takes an NSArray and returns a JSValue.
        let result: Retained<AnyObject> = unsafe { msg_send![&**function, callWithArguments: &*args] };
        let json: Retained<NSString> = unsafe { msg_send![&*result, toString] };
        serde_json::from_str(&json.to_string()).ok()
    }))
}

pub(super) fn highlight(document: &mut Document, language: &str, range: Range<usize>) {
    if language.is_empty() || range.is_empty() || objc2::MainThreadMarker::new().is_some() {
        return;
    }
    let source = &document.text[range.clone()];
    let Some(spans) = tokens(language, source) else { return };
    // A malformed token stream must never change which characters an anchor addresses.
    if !spans.iter().flat_map(|(_, text)| text.bytes()).eq(source.bytes()) {
        return;
    }
    let Some((last, style)) = document.runs.last_mut() else { return };
    let base = *style;
    last.end = range.start;
    if last.start == last.end {
        document.runs.pop();
    }
    let mut at = range.start;
    for (scope, text) in spans {
        if text.is_empty() { continue; }
        let end = at + text.len();
        let style = look(&scope, base);
        match document.runs.last_mut() {
            Some((run, old)) if *old == style => run.end = end,
            _ => document.runs.push((at..end, style)),
        }
        at = end;
    }
}

fn look(scope: &str, mut style: Style) -> Style {
    if matches!(scope, "section" | "strong") { style.weight = Weight::Bold; }
    style.italic = scope == "emphasis";
    style.ink = match scope {
        "doctag" | "keyword" | "template-tag" | "template-variable" | "type" | "variable.language" => Ink::Syntax(0xd73a49, 0xff7b72),
        name if name.starts_with("title") => Ink::Syntax(0x6f42c1, 0xd2a8ff),
        "attr" | "attribute" | "literal" | "meta" | "number" | "operator" | "variable" | "selector-attr" | "selector-class" | "selector-id" => Ink::Syntax(0x005cc5, 0x79c0ff),
        "regexp" | "string" => Ink::Syntax(0x032f62, 0xa5d6ff),
        "built_in" | "symbol" => Ink::Syntax(0xe36209, 0xffa657),
        "comment" | "code" | "formula" => Ink::Syntax(0x6a737d, 0x8b949e),
        "name" | "quote" | "selector-tag" | "selector-pseudo" => Ink::Syntax(0x22863a, 0x7ee787),
        "section" => Ink::Syntax(0x005cc5, 0x1f6feb),
        "bullet" => Ink::Syntax(0x735c0f, 0xf2cc60),
        "addition" => Ink::Syntax(0x22863a, 0xaff5b4),
        "deletion" => Ink::Syntax(0xb31d28, 0xffdcd7),
        _ => Ink::Syntax(0x24292e, 0xc9d1d9),
    };
    style
}
