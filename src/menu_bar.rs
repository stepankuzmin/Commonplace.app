//! The menu bar of the Mac.

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;

/// Shows the usual window with the name, the version and the license.
pub fn about() {
    let Some(main) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(main).orderFrontStandardAboutPanel(None);
}
