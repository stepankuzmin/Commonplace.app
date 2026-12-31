//! Makes the real save panel, which works on the main thread only. So this test has no test harness. It never shows the panel.

use commonplace::canvas::save::panel;
use objc2::MainThreadMarker;
use objc2_app_kit::NSOpenSavePanelDelegate;

fn main() {
    let (panel, _names) = panel("Rivers.canvas", MainThreadMarker::new().unwrap()).expect("macOS makes a panel");
    // SAFETY: `_names` keeps the delegate alive.
    let delegate = unsafe { panel.delegate() }.expect("the formats have names");
    let formats: Vec<_> = panel
        .allowedContentTypes()
        .iter()
        .map(|format| {
            // SAFETY: The panel itself is what asks.
            let name = unsafe { delegate.panel_displayNameForType(&panel, &format) }.expect("a format has a name");
            (format.preferredFilenameExtension().unwrap().to_string(), name.to_string())
        })
        .collect();
    assert_eq!(formats, [("canvas", "JSON Canvas"), ("html", "HTML Snapshot")].map(|(ending, name)| (ending.to_string(), name.to_string())));
    assert!(panel.showsContentTypes(), "nobody could choose the format");
    assert!(panel.nameFieldStringValue().to_string().starts_with("Rivers"));
    println!("test result: ok. 1 passed; 0 failed");
}
