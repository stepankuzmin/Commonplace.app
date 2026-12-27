//! Runs bundled JavaScript in JavaScriptCore, without a web view. Text from documents is only ever an argument.

use objc2::{class, msg_send, rc::{Retained, autoreleasepool}, runtime::AnyObject};
use objc2_foundation::{NSArray, NSString};

#[link(name = "JavaScriptCore", kind = "framework")]
unsafe extern "C" {}

pub struct Function(Retained<AnyObject>);

impl Function {
    /// Runs a script and keeps the function it ends with. This takes several milliseconds, so it never happens on the main thread.
    pub fn new(script: &str) -> Function {
        let script = NSString::from_str(script);
        // SAFETY: JSContext runs on this thread only, and the JSValue it returns keeps it alive.
        Function(unsafe {
            let context: Retained<AnyObject> = msg_send![class!(JSContext), new];
            msg_send![&*context, evaluateScript: &*script]
        })
    }

    pub fn call(&self, arguments: &[&str]) -> String {
        autoreleasepool(|_| {
            let arguments: Vec<_> = arguments.iter().map(|text| NSString::from_str(text)).collect();
            let arguments = NSArray::from_retained_slice(&arguments);
            // SAFETY: callWithArguments takes an array and returns a JSValue, which can always become text.
            let text: Retained<NSString> = unsafe {
                let result: Retained<AnyObject> = msg_send![&*self.0, callWithArguments: &*arguments];
                msg_send![&*result, toString]
            };
            text.to_string()
        })
    }
}

/// Whether a script may run here. The main thread draws frames and has no time for one.
pub fn is_allowed() -> bool {
    objc2::MainThreadMarker::new().is_none()
}
