//! Draws in the real web view, which works on the main thread only. So this test has no test harness.

use anyhow::Result;
use block2::RcBlock;
use futures::{FutureExt, channel::oneshot, executor::block_on, future::poll_fn};
use objc2::{MainThreadMarker, MainThreadOnly, runtime::AnyObject};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSError, NSRunLoop, NSString};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
use commonplace::book::{Ask, Canvas, New, portable};
use commonplace::text::remote;
use commonplace::drawing::{Drawing, Job, draw, raster, web::{News, Web}};
use serde_json::json;
use std::{cell::{Cell, RefCell}, net::TcpListener, rc::Rc, sync::Arc, task::Poll};

/// Runs the main thread until a drawing is done.
fn wait<T>(work: impl Future<Output = T>) -> T {
    let mut work = Box::pin(work.fuse());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        if let Poll::Ready(done) = block_on(poll_fn(|cx| Poll::Ready(work.poll_unpin(cx)))) {
            return done;
        }
        assert!(std::time::Instant::now() < end, "the web view does not answer");
        unsafe { NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &NSDate::dateWithTimeIntervalSinceNow(0.01)) };
    }
}

/// Draws one thing and turns it into blue, green, red and opacity.
fn pixels(drawing: &Drawing) -> Vec<[u8; 4]> {
    let image = raster::draw(&drawing.pdf, drawing.areas[0], 1., gpui::rgb(0xffffff), true).unwrap();
    let width = image.size(0).width.0 as usize;
    // Without the edge around it.
    let rows = image.as_bytes(0).unwrap().chunks_exact(width * 4).skip(1);
    rows.flat_map(|row| row[4..].as_chunks::<4>().0.iter().take(width - 2)).copied().collect()
}

fn main() -> Result<()> {
    let web = Web::new(MainThreadMarker::new().unwrap(), false, Box::new(|_| {}));
    formulas(&web)?;
    diagrams(&web)?;
    pages(&web)?;
    waiting(&web)?;
    let open = Web::new(MainThreadMarker::new().unwrap(), true, Box::new(|_| {}));
    hostile(&open)?;
    pictures(&open)?;
    large()?;
    snapshot()?;
    println!("test result: ok. 8 passed; 0 failed");
    Ok(())
}

/// A page to share draws its cards without what was left out of it. It runs its own scripts, so it gets a view as a browser has it.
fn snapshot() -> Result<()> {
    let mut canvas = Canvas::new("A river", "The text of the river.", None);
    let root = canvas.root_id.clone();
    let ask = Ask { document_id: "ask".into(), parent_id: Some(root.clone()), quick_question: Some("eli5".into()), instruction: Some("I am dyslexic.".into()), is_followup: true, ..Default::default() };
    canvas.ask(ask, "1")?;
    canvas.answer("ask", None, Some("Water runs down."), None);
    canvas.create(New { id: "up".into(), parent_id: Some(root.clone()), markdown: "👍".into(), instruction: Some("I am in a hurry.".into()), is_note: true, is_docked: true, ..Default::default() }, "2")?;
    canvas.set_extension("up", "note", json!({ "docked": true, "reaction": true }));
    canvas.set_extension(&root, "pdf", json!({ "version": 2, "converting": false, "converted": true, "original_markdown": "Old text" }));
    let main = MainThreadMarker::new().unwrap();
    let frame = CGRect { origin: CGPoint { x: 0., y: 0. }, size: CGSize { width: 1200., height: 900. } };
    // SAFETY: Everything here belongs to the main thread.
    let view = unsafe {
        let settings = WKWebViewConfiguration::new(main);
        settings.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(main));
        let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(main), frame, &settings);
        view.loadHTMLString_baseURL(&NSString::from_str(&portable::snapshot(&canvas, &Default::default())), None);
        view
    };
    let shown = || {
        let (sender, text) = oneshot::channel();
        let sender = Cell::new(Some(sender));
        let done = RcBlock::new(move |value: *mut AnyObject, _: *mut NSError| {
            // SAFETY: The value is null or lives until the end of this call.
            let text = unsafe { value.as_ref() }.and_then(|value| value.downcast_ref::<NSString>()).map(NSString::to_string);
            let _ = sender.take().expect("it answers once").send(text.unwrap_or_default());
        });
        // SAFETY: The block takes what the web view gives it.
        unsafe { view.evaluateJavaScript_completionHandler(&NSString::from_str("document.body.innerText"), Some(&done)) };
        wait(text)
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut text = shown()?;
    while !["The text of the river.", "Water runs down."].iter().all(|part| text.contains(part)) {
        assert!(std::time::Instant::now() < end, "the page shows {text:?}");
        text = shown()?;
    }
    Ok(())
}

fn formulas(web: &Web) -> Result<()> {
    let formulas = [("x", false), ("\\dfrac{a}{b}", false), ("a = b + c", false), ("x \\tag{1}", true)].map(|(tex, is_display)| (Arc::from(tex), is_display)).to_vec();
    let drawings = wait(draw(web, &Job::Math { formulas, ink: 0xff0000 }))?;
    let sizes: Vec<_> = drawings.iter().map(|drawing| drawing.as_ref().unwrap().measure.clone()).collect();
    let (x, fraction) = (sizes[0].pieces[0], sizes[1].pieces[0]);
    assert!(x.width > 0.3 && x.width < 1. && fraction.above > x.above && fraction.below > x.below, "{x:?} {fraction:?}");
    // A line may end after "=" and after "+".
    assert_eq!((sizes[2].pieces.len(), sizes[3].pieces.len(), sizes[3].has_tag), (3, 2, true));
    assert!(pixels(drawings[0].as_ref().unwrap()).iter().any(|[b, g, r, _]| *r > 200 && *b < 80 && *g < 80), "the letter is not red");
    Ok(())
}

fn diagrams(web: &Web) -> Result<()> {
    let draw_diagram = |source: &str, is_dark| wait(draw(web, &Job::Mermaid { source: source.into(), is_dark, is_open: false })).map(|mut drawings| drawings.remove(0));
    let drawing = draw_diagram("flowchart LR\n  Question[\"`A **good** question`\"] --> Explore", false)?.unwrap();
    assert!(drawing.measure.pieces[0].width > drawing.measure.pieces[0].above, "{:?}", drawing.measure);
    assert!(drawing.letters.text.contains("Explore"), "{:?}", drawing.letters.text);
    let index = drawing.letters.text.find("Explore").unwrap();
    assert!(drawing.letters.boxes.iter().any(|(range, area)| range.start == index && area[2] > 3.));
    assert!(draw_diagram("this is no diagram", false)?.is_none());
    assert!(draw_diagram("graph LR\nA-->B", true)?.is_some());
    Ok(())
}

fn pages(web: &Web) -> Result<()> {
    let page = |source: &str, is_dark| wait(draw(web, &Job::Show { source: source.into(), width: 300., em: 14., is_dark, is_open: false })).map(|mut drawings| drawings.remove(0).unwrap());
    let drawing = page("<style>.a{background:var(--accent);height:50px;animation:in 1s both}@keyframes in{from{opacity:0}}</style><div class=a></div><a href='https://example.com/x'>link</a><div style='width:500px'>wide</div>", false)?;
    let piece = drawing.measure.pieces[0];
    assert!(piece.width == 500. && piece.above > 90. && piece.above < 110., "{piece:?}");
    assert_eq!(pixels(&drawing)[500 * 10 + 10], [0xcc, 0x5b, 0x3b, 255]);
    assert_eq!((drawing.links[0].1.as_str(), drawing.letters.text.as_str()), ("https://example.com/x", "linkwide"));
    let height = |source: &str| Ok::<_, anyhow::Error>(page(source, false)?.measure.pieces[0].above);
    assert_eq!(height("<p style='margin:20px 0;height:30px'>x</p>")?, 70., "the space above and below is part of the page");
    assert_eq!(pixels(&page("<div style='height:9px'></div>", true)?)[0], [0x1d, 0x1f, 0x20, 255]);
    Ok(())
}

/// Nothing in a document may run or leave the page, and pictures over https are all it may load.
fn hostile(web: &Web) -> Result<()> {
    let state = "(async () => (await new Promise((done) => setTimeout(done, 300)), JSON.stringify([document.title, document.querySelectorAll('script, iframe, form').length])))";
    for scheme in ["http", "https"] {
        let (server, source) = refused(scheme)?;
        assert!(wait(draw(web, &Job::Show { source: source.as_str().into(), width: 300., em: 14., is_dark: false, is_open: true }))?.remove(0).is_some());
        assert_eq!(wait(web.call(state, &json!({})))?, json!(["", 0]));
        assert!(server.accept().is_err(), "the page reached the network over {scheme}");
        // The large view shows the same page in a view of its own.
        let large = Web::new(MainThreadMarker::new().unwrap(), true, Box::new(|_| {}));
        wait(large.call("lightbox", &json!({ "kind": "show", "source": source, "dark": false, "asks": true, "open": true })))?;
        assert_eq!(wait(large.call(state, &json!({})))?, json!(["", 0]));
        assert!(server.accept().is_err(), "the large view reached the network over {scheme}");
    }
    Ok(())
}

/// A page that tries everything that is not allowed over one kind of address, and the server it tries to reach.
fn refused(scheme: &str) -> Result<(TcpListener, String)> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let to = format!("{scheme}://{}", server.local_addr()?);
    let pictures = format!(r#"<img src="{to}/a.png" onerror="document.title='bad'"><svg><image href="{to}/g.png"/></svg><style>div{{background:url({to}/b.png)}}</style>"#);
    let source = format!(
        r#"<script>document.title='bad'</script><script src="{to}/s.js"></script><img src=x onerror="document.title='bad'">
        <style>@import "{to}/a.css";@import url({to}/b.css);@font-face{{font-family:x;src:url({to}/f)}}div{{font-family:x}}</style><div>x</div>
        <iframe srcdoc="<script>parent.document.title='bad'</script>" src="{to}/c"></iframe><object data="{to}/d"></object><embed src="{to}/d2"><video src="{to}/e" autoplay></video><audio src="{to}/e2" autoplay></audio>
        <svg><use href="{to}/f#a"/><script>document.title='bad'</script><foreignObject><body onload="document.title='bad'"></foreignObject></svg>
        <meta http-equiv="refresh" content="0;url={to}/h"><link rel="stylesheet" href="{to}/i"><form action="{to}/j"><input autofocus onfocus="document.title='bad'"></form><base href="{to}">"#
    );
    Ok((server, if scheme == "http" { pictures + &source } else { source }))
}

/// Everywhere a page can have a picture. TO is an address and HOST the site in it.
const PICTURES: [&str; 6] = [
    r#"<img alt="a cat" src="TO/a.png">"#,
    r#"<img alt="a cat" srcset="TO/a.png 1x">"#,
    r#"<svg><image href="TO/a.png"/></svg>"#,
    "<style>p{background:url('TO/a.png')}</style><p>x</p>",
    r#"<p style="background:url(TO/a.png)">x</p>"#,
    r#"<img alt="a cat" src="//HOST/a.png">"#,
];
const PICTURE_IN_DIAGRAM: &str = "flowchart TD\nA@{ img: \"TO/a.png\", label: \"cat\", w: 60, h: 60 }";

/// Before the click no picture is asked for, whatever the page or the diagram tries. The names of the pictures stand in their places.
fn waiting(web: &Web) -> Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let host = server.local_addr()?.to_string();
    let fill = |source: &str| source.replace("TO", &format!("https://{host}")).replace("HOST", &host);
    for source in PICTURES.map(fill) {
        assert!(!remote::in_page(&source).is_empty(), "{source}");
        // A mistake in the app must not matter either, so this view gets the job for the other one too.
        for is_open in [false, true] {
            let drawing = wait(draw(web, &Job::Show { source: source.as_str().into(), width: 300., em: 14., is_dark: false, is_open }))?.remove(0).unwrap();
            assert!(is_open || !source.contains("cat") || drawing.letters.text.contains("a cat"), "{source}");
        }
        let large = Web::new(MainThreadMarker::new().unwrap(), false, Box::new(|_| {}));
        wait(large.call("lightbox", &json!({ "kind": "show", "source": source, "dark": false, "asks": true, "open": false })))?;
    }
    let source = fill(PICTURE_IN_DIAGRAM);
    assert!(!remote::in_diagram(&source).is_empty());
    let drawing = wait(draw(web, &Job::Mermaid { source: source.as_str().into(), is_dark: false, is_open: false }))?.remove(0);
    assert!(drawing.is_some_and(|drawing| drawing.letters.text.contains("cat")));
    wait(web.call("(async () => (await new Promise((done) => setTimeout(done, 500)), 'null'))", &json!({})))?;
    assert!(server.accept().is_err(), "a picture was asked for before the click");
    Ok(())
}

/// Pictures over https load wherever a page can have one, and a slow one does not hold up the page.
fn pictures(web: &Web) -> Result<()> {
    let begun = std::time::Instant::now();
    for source in PICTURES {
        // This server takes the call and never says a word, so the picture stays on its way.
        let server = TcpListener::bind("127.0.0.1:0")?;
        server.set_nonblocking(true)?;
        let host = server.local_addr()?.to_string();
        let source = source.replace("TO", &format!("https://{host}")).replace("HOST", &host);
        let drawing = wait(draw(web, &Job::Show { source: source.as_str().into(), width: 300., em: 14., is_dark: false, is_open: true }))?.remove(0);
        assert!(drawing.is_some_and(|drawing| drawing.is_loading), "{source}");
        assert!(server.accept().is_ok(), "{source}");
    }
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let source = PICTURE_IN_DIAGRAM.replace("TO", &format!("https://{}", server.local_addr()?));
    // The server never answers, so this diagram cannot be drawn. It asks for its picture all the same.
    let _ = wait(futures::future::select(Box::pin(draw(web, &Job::Mermaid { source: source.into(), is_dark: false, is_open: true })), Box::pin(async {
        while server.accept().is_err() {
            futures::pending!();
        }
    })));
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let large = Web::new(MainThreadMarker::new().unwrap(), true, Box::new(|_| {}));
    let source = format!(r#"<img src="https://{}/a.png">"#, server.local_addr()?);
    wait(large.call("lightbox", &json!({ "kind": "show", "source": source, "dark": false, "asks": true, "open": true })))?;
    wait(large.call("(async () => (await new Promise((done) => setTimeout(done, 300)), 'null'))", &json!({})))?;
    assert!(server.accept().is_ok(), "the large view shows pictures too");
    assert!(begun.elapsed().as_secs() < 10, "the pictures held up the pages");
    // All of them have failed now, so nothing is waited for any more.
    wait(web.call("(async () => (pictures.forEach((picture) => picture.image.onerror()), 'null'))", &json!({})))?;
    wait(commonplace::drawing::loaded(web))
}

/// In the large view, selected words and clicked links reach the app, and links open nothing by themselves.
fn large() -> Result<()> {
    let news = Rc::new(RefCell::new(vec![]));
    let heard = news.clone();
    let web = Web::new(MainThreadMarker::new().unwrap(), false, Box::new(move |part| heard.borrow_mut().push(part)));
    let page = |script: &str| wait(web.call(&format!("(async () => {{ {script}; await new Promise((done) => setTimeout(done, 50)); return '1' }})"), &json!({})));
    let source = "<p>Some words <a href='https://example.com/there'>there</a></p><details><summary>More</summary>Hidden</details>";
    wait(web.call("lightbox", &json!({ "kind": "show", "source": source, "dark": false, "asks": true })))?;
    let root = "const root = document.querySelector('.cp-lightbox-show').shadowRoot; const words = root.querySelector('p').firstChild";
    let press = "const at = { bubbles: true, composed: true, clientX: 300, clientY: 300 }; root.querySelector('p').dispatchEvent(new PointerEvent('pointerdown', at)); root.querySelector('p').dispatchEvent(new PointerEvent('pointerup', at))";
    page(&format!("{root}; getSelection().setBaseAndExtent(words, 5, words, 10); {press}"))?;
    page(&format!("{root}; getSelection().removeAllRanges(); {press}; root.querySelector('a').click(); root.querySelector('summary').click()"))?;
    page("dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))")?;
    let open = wait(web.call("(async () => JSON.stringify(document.querySelector('.cp-lightbox-show').shadowRoot.querySelector('details').open))", &json!({})))?;
    let news = news.borrow();
    let [News::Message(words), News::Link(link), News::Message(end)] = news.as_slice() else { panic!("{} pieces of news", news.len()) };
    assert_eq!((words["text"].as_str(), words["area"].as_array().map(Vec::len)), (Some("words"), Some(4)));
    assert_eq!((link.as_str(), end, open), ("https://example.com/there", &json!({ "close": true }), json!(true)));
    drop(news);
    let web = Web::new(MainThreadMarker::new().unwrap(), false, Box::new(|_| {}));
    wait(web.call("lightbox", &json!({ "kind": "mermaid", "source": "graph LR\nA-->B", "dark": true, "asks": true })))?;
    let width = wait(web.call("(async () => JSON.stringify(document.querySelector('svg.cp-lightbox-diagram').getBoundingClientRect().width))", &json!({})))?;
    assert!(width.as_f64().unwrap() > 900., "{width}");
    Ok(())
}
