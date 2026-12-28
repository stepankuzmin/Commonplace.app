//! A web view for formulas, diagrams and pages of HTML. Scripts from documents never run in it, and pictures over https are all it loads, as in the original (policy/csp.js).

use anyhow::{Context, Result, anyhow, bail};
use block2::{DynBlock, RcBlock};
use futures::channel::oneshot;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use gpui::Window;
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSData, NSDictionary, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_web_kit::{
    WKContentWorld, WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType, WKPDFConfiguration, WKScriptMessage, WKScriptMessageHandler,
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::Value;
use std::cell::{Cell, RefCell};

/// What a page tells the app.
pub enum News {
    /// Someone clicked a link.
    Link(String),
    /// A message from our own script.
    Message(Value),
}

type Listener = Box<dyn Fn(News)>;

pub struct Guard {
    loaded: RefCell<Option<oneshot::Sender<()>>>,
    is_loaded: Cell<bool>,
    listener: Listener,
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and this one is used on the main thread only.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Guard]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKNavigationDelegate for Delegate {
        /// The page that the app loads is the only one that opens here.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(&self, _: &WKWebView, action: &WKNavigationAction, decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let is_first = !self.ivars().is_loaded.replace(true);
            decide.call((if is_first { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
            // SAFETY: These are plain properties of a live action.
            let address = unsafe {
                let is_click = action.navigationType() == WKNavigationType::LinkActivated;
                is_click.then(|| action.request().URL()).flatten().and_then(|url| url.absoluteString())
            };
            if let Some(address) = address {
                (self.ivars().listener)(News::Link(address.to_string()));
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn loaded(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            if let Some(loaded) = self.ivars().loaded.take() {
                let _ = loaded.send(());
            }
        }
    }

    unsafe impl WKScriptMessageHandler for Delegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn received(&self, _: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: The body is any object. Only text is read.
            let body = unsafe { message.body() };
            if let Some(news) = body.downcast_ref::<NSString>().and_then(|text| serde_json::from_str(&text.to_string()).ok()) {
                (self.ivars().listener)(News::Message(news));
            }
        }
    }
);

pub struct Web {
    pub view: Retained<WKWebView>,
    /// Our scripts run here. The page and anything in it cannot reach them.
    world: Retained<WKContentWorld>,
    delegate: Retained<Delegate>,
    loaded: RefCell<Option<oneshot::Receiver<()>>>,
    has_mermaid: Cell<bool>,
}

fn text(of: &str) -> Retained<NSString> {
    NSString::from_str(of)
}

/// The page with its styles, and the scripts for it.
fn page(loads_pictures: bool) -> String {
    include_str!("../../assets/drawing/page.html")
        .replace("img-src data:", if loads_pictures { "img-src data: https:" } else { "img-src data:" })
        .replace("<!--tokens-->", include_str!("../../assets/drawing/tokens.css"))
        .replace("<!--katex-->", include_str!("../../assets/drawing/katex.css"))
}

/// The bundle that snapshots carry too, without the element around it.
fn mermaid() -> &'static str {
    let element = include_str!("../../assets/snapshot/mermaid.html");
    let start = element.find('>').map_or(0, |at| at + 1);
    &element[start..element.rfind("</script>").unwrap_or(element.len())]
}

impl Web {
    /// Only a web view with `loads_pictures` may load pictures from the web. Everything else has no way out at all.
    pub fn new(main: MainThreadMarker, loads_pictures: bool, listener: Listener) -> Web {
        let (sender, loaded) = oneshot::channel();
        let delegate = Delegate::alloc(main).set_ivars(Guard { loaded: RefCell::new(Some(sender)), is_loaded: Cell::new(false), listener });
        // SAFETY: Everything here belongs to the main thread, and the objects live as long as the view.
        unsafe {
            let delegate: Retained<Delegate> = msg_send![super(delegate), init];
            let world = WKContentWorld::worldWithName(&text("commonplace"), main);
            let settings = WKWebViewConfiguration::new(main);
            settings.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(main));
            settings.defaultWebpagePreferences().setAllowsContentJavaScript(false);
            settings.userContentController().addScriptMessageHandler_contentWorld_name(ProtocolObject::from_ref(&*delegate), &world, &text("app"));
            let frame = CGRect { origin: CGPoint { x: 0., y: 0. }, size: CGSize { width: 1200., height: 900. } };
            let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(main), frame, &settings);
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.loadHTMLString_baseURL(&text(&page(loads_pictures)), None);
            Web { view, world, delegate, loaded: RefCell::new(Some(loaded)), has_mermaid: Cell::new(false) }
        }
    }

    /// Waits for the page and gives it our scripts.
    async fn load(&self, needs_mermaid: bool) -> Result<()> {
        let loaded = self.loaded.take();
        if let Some(loaded) = loaded {
            loaded.await.context("The web view did not load its page.")?;
            let css = |name: &str, text: &str| format!("const {name} = {};\n", Value::from(text));
            let ours = [
                include_str!("../../assets/drawing/katex.min.js").to_string(),
                include_str!("../../assets/drawing/purify.min.js").to_string(),
                css("VISUAL_CSS", include_str!("../../assets/drawing/visual-base.css")) + include_str!("../../assets/drawing/page.js"),
                css("LIGHTBOX_CSS", include_str!("../../assets/drawing/lightbox.css")) + include_str!("../../assets/drawing/lightbox.js"),
            ];
            for script in ours {
                self.run(&script).await?;
            }
        }
        if needs_mermaid && !self.has_mermaid.replace(true) {
            self.run(mermaid()).await?;
        }
        Ok(())
    }

    /// Runs one of our scripts.
    async fn run(&self, script: &str) -> Result<()> {
        let (sender, done) = oneshot::channel();
        let sender = Cell::new(Some(sender));
        let handler = RcBlock::new(move |_: *mut AnyObject, error: *mut NSError| {
            if let Some(sender) = sender.take() {
                // Many scripts end with something that cannot leave the page. That is no failure.
                let _ = sender.send(failure(error).filter(|(code, _)| *code != 5));
            }
        });
        // SAFETY: The view and the block stay alive until WebKit has called the block.
        unsafe { self.view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&text(script), None, &self.world, Some(&handler)) };
        match done.await? {
            Some((_, reason)) => bail!("{reason}"),
            None => Ok(()),
        }
    }

    /// Calls one of our functions with JSON and returns the JSON it answers with.
    pub async fn call(&self, function: &str, argument: &Value) -> Result<Value> {
        self.load(argument["kind"] == "mermaid").await?;
        let (sender, done) = oneshot::channel();
        let sender = Cell::new(Some(sender));
        let handler = RcBlock::new(move |answer: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit passes a live object or null.
            let answer = unsafe { answer.as_ref() }.and_then(|answer| answer.downcast_ref::<NSString>()).map(|answer| answer.to_string());
            if let Some(sender) = sender.take() {
                let _ = sender.send(answer.ok_or_else(|| failure(error).map_or("The page did not answer.".to_string(), |(_, reason)| reason)));
            }
        });
        let argument = text(&argument.to_string());
        let arguments = NSDictionary::<NSString, AnyObject>::from_slices(&[&*text("job")], &[&*argument as &AnyObject]);
        let body = text(&format!("return await {function}(JSON.parse(job));"));
        // SAFETY: As above.
        unsafe { self.view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(&body, Some(&arguments), None, &self.world, Some(&handler)) };
        let answer = done.await?.map_err(|reason| anyhow!(reason))?;
        Ok(serde_json::from_str(&answer)?)
    }

    /// Puts the view over everything in a window, or takes it away. Until it is shown it only loads.
    pub fn cover(&self, window: &Window, is_shown: bool) {
        let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) else { return };
        // SAFETY: The handle holds the live view of this window, and this runs on the main thread.
        let behind: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        if is_shown {
            self.view.setFrame(behind.bounds());
            self.view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
            // The benchmark shows its window behind others, where WebKit would not draw at all.
            #[cfg(feature = "bench")]
            let _: () = unsafe { msg_send![&*self.view, _setWindowOcclusionDetectionEnabled: false] };
            behind.addSubview(&self.view);
        } else {
            self.view.removeFromSuperview();
        }
        if let Some(window) = behind.window() {
            window.makeFirstResponder(Some(if is_shown { &self.view } else { behind }));
        }
    }

    /// The drawing on the page as a PDF, so that it is sharp at every size.
    pub async fn print(&self, w: f64, h: f64) -> Result<Vec<u8>> {
        let (sender, done) = oneshot::channel();
        let sender = Cell::new(Some(sender));
        let handler = RcBlock::new(move |data: *mut NSData, error: *mut NSError| {
            // SAFETY: WebKit passes live data or null.
            let data = unsafe { data.as_ref() }.map(NSData::to_vec);
            if let Some(sender) = sender.take() {
                let _ = sender.send(data.ok_or_else(|| failure(error).map_or("Nothing was drawn.".to_string(), |(_, reason)| reason)));
            }
        });
        // SAFETY: As above.
        unsafe {
            let settings = WKPDFConfiguration::new(self.delegate.mtm());
            settings.setRect(CGRect { origin: CGPoint { x: 0., y: 0. }, size: CGSize { width: w, height: h } });
            settings.setAllowTransparentBackground(true);
            self.view.createPDFWithConfiguration_completionHandler(Some(&settings), &handler);
        }
        done.await?.map_err(|reason| anyhow!(reason))
    }
}

fn failure(error: *mut NSError) -> Option<(isize, String)> {
    // SAFETY: WebKit passes a live error or null.
    unsafe { error.as_ref() }.map(|error| (error.code(), format!("{} {}", error.localizedDescription(), error.userInfo().description())))
}
