//! Runs pdf.js in JavaScriptCore, without a web view, to read the text of a PDF. The original reads it in the same way.
//! `scripts/make-pdf-text.mjs` makes the script. It runs no code from the PDF.

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use objc2::{Encoding, RefEncode, class, ffi::NSUInteger, msg_send, rc::{Retained, autoreleasepool}, runtime::AnyObject};
use objc2_foundation::{NSArray, NSNumber, NSString};
use serde_json::{Map, Value};
use std::{ffi::c_void, path::PathBuf, ptr::null_mut, sync::mpsc::{Sender, channel}, time::{Duration, Instant}};
use url::Url;

#[link(name = "JavaScriptCore", kind = "framework")]
unsafe extern "C" {
    fn JSContextGetGroup(context: *mut RawContext) -> *mut c_void;
    fn JSObjectMakeArrayBufferWithBytesNoCopy(context: *mut RawContext, bytes: *mut c_void, length: usize, free: extern "C" fn(*mut c_void, *mut c_void), owner: *mut c_void, exception: *mut c_void) -> *mut RawValue;
}

#[repr(C)]
struct RawContext(c_void);
#[repr(C)]
struct RawValue(c_void);

// SAFETY: these are the names that Objective-C gives to the two types.
unsafe impl RefEncode for RawContext {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("OpaqueJSContext", &[]));
}
unsafe impl RefEncode for RawValue {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("OpaqueJSValue", &[]));
}

/// The character maps of Asian fonts and two symbol fonts, which few PDFs need.
const MAPS: &str = include_str!("../../assets/pdf/maps.json");

/// One open PDF. It stays on the thread that made it.
pub struct Script {
    context: Retained<AnyObject>,
    patience: Duration,
}

/// The longest wait for one page. Large pages of real documents take a few seconds.
const PATIENCE: Duration = Duration::from_secs(60);

extern "C" fn free(_: *mut c_void, bytes: *mut c_void) {
    // SAFETY: `bytes` came from `Box::into_raw` in `buffer`, and JavaScriptCore calls this once.
    drop(unsafe { Box::from_raw(bytes.cast::<Vec<u8>>()) });
}

impl Script {
    /// Opens a PDF. The label names it in messages.
    pub fn open(bytes: Vec<u8>, label: &str) -> Result<(Script, u64)> {
        Script::open_within(PATIENCE, bytes, label)
    }

    pub(super) fn open_within(patience: Duration, bytes: Vec<u8>, label: &str) -> Result<(Script, u64)> {
        // SAFETY: each message goes to the class that has it, with the types that it takes.
        let script = unsafe {
            let context: Retained<AnyObject> = msg_send![class!(JSContext), new];
            let source = NSString::from_str(include_str!("../../assets/pdf/text.js"));
            let _: Option<Retained<AnyObject>> = msg_send![&*context, evaluateScript: &*source];
            Script { context, patience }
        };
        script.limit_time();
        let arguments = [script.buffer(bytes)?, text(label)];
        let pages = script.run("open", &arguments)?.as_u64().context("The PDF has no pages.")?;
        Ok((script, pages))
    }

    /// Makes JavaScriptCore stop a script that never comes back. Its public headers do not have this function, so it may be missing.
    fn limit_time(&self) {
        type Limit = unsafe extern "C" fn(group: *mut c_void, seconds: f64, asked: *const c_void, owner: *mut c_void);
        // SAFETY: the function has had this form since it exists, and without the third argument it always stops the script.
        unsafe {
            let limit = std::mem::transmute::<*mut c_void, Option<Limit>>(libc::dlsym(libc::RTLD_DEFAULT, c"JSContextGroupSetExecutionTimeLimit".as_ptr()));
            if let Some(limit) = limit {
                let context: *mut RawContext = msg_send![&*self.context, JSGlobalContextRef];
                limit(JSContextGetGroup(context), self.patience.as_secs_f64(), std::ptr::null(), null_mut());
            }
        }
    }

    /// Hands the bytes over without a copy.
    fn buffer(&self, bytes: Vec<u8>) -> Result<Retained<AnyObject>> {
        let mut bytes = Box::new(bytes);
        let (start, length) = (bytes.as_mut_ptr(), bytes.len());
        // SAFETY: the box keeps the bytes in place until JavaScriptCore calls `free`.
        unsafe {
            let context: *mut RawContext = msg_send![&*self.context, JSGlobalContextRef];
            let value = JSObjectMakeArrayBufferWithBytesNoCopy(context, start.cast(), length, free, Box::into_raw(bytes).cast(), null_mut());
            ensure!(!value.is_null(), "The PDF does not fit into memory.");
            let value: Option<Retained<AnyObject>> = msg_send![class!(JSValue), valueWithJSValueRef: value, inContext: &*self.context];
            value.context("The PDF does not fit into memory.")
        }
    }

    fn call(&self, name: &str, arguments: &[Retained<AnyObject>]) -> Result<Retained<AnyObject>> {
        // SAFETY: as in `open`.
        unsafe {
            let global: Retained<AnyObject> = msg_send![&*self.context, globalObject];
            let arguments = NSArray::from_retained_slice(arguments);
            let value: Option<Retained<AnyObject>> = msg_send![&*global, invokeMethod: &*NSString::from_str(name), withArguments: &*arguments];
            value.ok_or_else(|| anyhow!("The PDF could not be read."))
        }
    }

    fn call_for_text(&self, name: &str) -> Result<String> {
        let value = self.call(name, &[])?;
        // SAFETY: every JSValue has `toString`.
        let text: Retained<NSString> = unsafe { msg_send![&*value, toString] };
        Ok(text.to_string())
    }

    /// Calls a function of the script and works until its answer is there, but not for ever.
    pub fn run(&self, name: &str, arguments: &[Retained<AnyObject>]) -> Result<Value> {
        let start = Instant::now();
        let answer = self.work(name, arguments, start);
        ensure!(answer.is_ok() || start.elapsed() < self.patience, "One page takes too long to read.");
        answer
    }

    fn work(&self, name: &str, arguments: &[Retained<AnyObject>], start: Instant) -> Result<Value> {
        autoreleasepool(|_| {
            self.call(name, arguments)?;
            loop {
                ensure!(start.elapsed() < self.patience, "It takes too long.");
                let state = self.call_for_text("state")?;
                if state == "done" {
                    break;
                }
                match state.strip_prefix("needs ") {
                    Some(file) => {
                        let maps: Map<String, Value> = serde_json::from_str(MAPS)?;
                        let bytes = BASE64.decode(maps.get(file).and_then(Value::as_str).unwrap_or_default())?;
                        self.call("give", &[self.buffer(bytes)?])?;
                    }
                    None if self.call_for_text("runJobs")? == "0" && self.call_for_text("state")? == "busy" => bail!("The PDF could not be read."),
                    None => {}
                }
            }
            let mut outcome: Value = serde_json::from_str(&self.call_for_text("result")?)?;
            match outcome["error"].as_str() {
                Some(error) => bail!("{error}"),
                None => Ok(outcome["result"].take()),
            }
        })
    }
}

/// Where a link on a page leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Web(String),
    /// A page by its number, and the height on it.
    Page { number: u64, top: Option<f64> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// Left, bottom, right and top in points of the page.
    pub area: [f64; 4],
    pub to: Target,
}

impl Link {
    fn read(link: &Value) -> Option<Link> {
        let area: Vec<f64> = link["rect"].as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
        let address = link["address"].as_str().filter(|address| Url::parse(address).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "mailto")));
        let to = match (address, link["page"].as_u64()) {
            (Some(address), _) => Target::Web(address.to_string()),
            (None, Some(number)) => Target::Page { number, top: link["top"].as_f64() },
            _ => return None,
        };
        Some(Link { area: area.try_into().ok()?, to })
    }
}

/// Starts a thread that reads the text and the links of the pages whose numbers it gets. It ends with the sender.
pub fn read_pages(path: PathBuf, done: impl Fn(usize, Value, Vec<Link>) + Send + 'static) -> Sender<usize> {
    let (sender, numbers) = channel();
    std::thread::Builder::new().name("pdf text".into()).spawn(move || {
        let Ok((script, _)) = std::fs::read(path).map_err(anyhow::Error::from).and_then(|bytes| Script::open(bytes, "")) else { return };
        for page in numbers {
            let read = |name: &str| script.run(name, &[number(page)]).unwrap_or_default();
            let links = read("pageLinks").as_array().into_iter().flatten().filter_map(Link::read).collect();
            done(page, read("pageTexts"), links);
        }
    }).expect("a thread can start");
    sender
}

pub fn text(value: &str) -> Retained<AnyObject> {
    NSString::from_str(value).into_super().into_super()
}

pub fn number(value: usize) -> Retained<AnyObject> {
    NSNumber::new_usize(value as NSUInteger).into_super().into_super().into_super()
}
