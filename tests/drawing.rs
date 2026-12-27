//! Draws in the real web view, which works on the main thread only. So this test has no test harness.

use anyhow::Result;
use futures::{FutureExt, executor::block_on, future::poll_fn};
use objc2::MainThreadMarker;
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
use rabbithole::drawing::{Drawing, Job, draw, raster, web::{News, Web}};
use serde_json::json;
use std::{cell::RefCell, net::TcpListener, rc::Rc, sync::Arc, task::Poll};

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
    rows.flat_map(|row| row[4..].chunks_exact(4).take(width - 2)).map(|pixel| pixel.try_into().unwrap()).collect()
}

fn main() -> Result<()> {
    let web = Web::new(MainThreadMarker::new().unwrap(), Box::new(|_| {}));
    formulas(&web)?;
    diagrams(&web)?;
    pages(&web)?;
    hostile(&web)?;
    large()?;
    println!("test result: ok. 5 passed; 0 failed");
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
    let draw_diagram = |source: &str, is_dark| wait(draw(web, &Job::Mermaid { source: source.into(), is_dark })).map(|mut drawings| drawings.remove(0));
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
    let page = |source: &str, is_dark| wait(draw(web, &Job::Show { source: source.into(), width: 300., em: 14., is_dark })).map(|mut drawings| drawings.remove(0).unwrap());
    let drawing = page("<style>.a{background:var(--accent);height:50px;animation:in 1s both}@keyframes in{from{opacity:0}}</style><div class=a></div><a href='https://example.com/x'>link</a><div style='width:500px'>wide</div>", false)?;
    let piece = drawing.measure.pieces[0];
    assert!(piece.width == 500. && piece.above > 90. && piece.above < 110., "{piece:?}");
    assert_eq!(pixels(&drawing)[500 * 10 + 10], [0xcc, 0x5b, 0x3b, 255]);
    assert_eq!((drawing.links[0].1.as_str(), drawing.letters.text.as_str()), ("https://example.com/x", "linkwide"));
    assert_eq!(pixels(&page("<div style='height:9px'></div>", true)?)[0], [0x1d, 0x1f, 0x20, 255]);
    Ok(())
}

/// Nothing in a document may run, load anything or leave the page.
fn hostile(web: &Web) -> Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let to = format!("http://{}", server.local_addr()?);
    let source = format!(
        r#"<script>document.title='bad'</script><img src="{to}/a.png" onerror="document.title='bad'"><img src=x onerror="document.title='bad'">
        <style>@import "{to}/a.css";@font-face{{font-family:x;src:url({to}/f)}}div{{background:url({to}/b.png);font-family:x}}</style><div>x</div>
        <iframe srcdoc="<script>parent.document.title='bad'</script>" src="{to}/c"></iframe><object data="{to}/d"></object><video src="{to}/e" autoplay></video>
        <svg><use href="{to}/f#a"/><image href="{to}/g.png"/><script>document.title='bad'</script><foreignObject><body onload="document.title='bad'"></foreignObject></svg>
        <meta http-equiv="refresh" content="0;url={to}/h"><link rel="stylesheet" href="{to}/i"><form action="{to}/j"><input autofocus onfocus="document.title='bad'"></form><base href="{to}">"#
    );
    let mut drawings = wait(draw(web, &Job::Show { source: source.as_str().into(), width: 300., em: 14., is_dark: false }))?;
    assert!(drawings.remove(0).is_some());
    wait(async { futures::future::ready(()).await });
    let state = wait(web.call("(async () => (await new Promise((done) => setTimeout(done, 300)), JSON.stringify([document.title, document.querySelectorAll('script, iframe, form').length])))", &json!({})))?;
    assert_eq!(state, json!(["", 0]));
    assert!(server.accept().is_err(), "the page reached the network");
    Ok(())
}

/// In the large view, selected words and clicked links reach the app, and links open nothing by themselves.
fn large() -> Result<()> {
    let news = Rc::new(RefCell::new(vec![]));
    let heard = news.clone();
    let web = Web::new(MainThreadMarker::new().unwrap(), Box::new(move |part| heard.borrow_mut().push(part)));
    let page = |script: &str| wait(web.call(&format!("(async () => {{ {script}; await new Promise((done) => setTimeout(done, 50)); return '1' }})"), &json!({})));
    let source = "<p>Some words <a href='https://example.com/there'>there</a></p><details><summary>More</summary>Hidden</details>";
    wait(web.call("lightbox", &json!({ "kind": "show", "source": source, "dark": false, "asks": true })))?;
    let root = "const root = document.querySelector('.rh-lightbox-show').shadowRoot; const words = root.querySelector('p').firstChild";
    let press = "const at = { bubbles: true, composed: true, clientX: 300, clientY: 300 }; root.querySelector('p').dispatchEvent(new PointerEvent('pointerdown', at)); root.querySelector('p').dispatchEvent(new PointerEvent('pointerup', at))";
    page(&format!("{root}; getSelection().setBaseAndExtent(words, 5, words, 10); {press}"))?;
    page(&format!("{root}; getSelection().removeAllRanges(); {press}; root.querySelector('a').click(); root.querySelector('summary').click()"))?;
    page("dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))")?;
    let open = wait(web.call("(async () => JSON.stringify(document.querySelector('.rh-lightbox-show').shadowRoot.querySelector('details').open))", &json!({})))?;
    let news = news.borrow();
    let [News::Message(words), News::Link(link), News::Message(end)] = news.as_slice() else { panic!("{} pieces of news", news.len()) };
    assert_eq!((words["text"].as_str(), words["area"].as_array().map(Vec::len)), (Some("words"), Some(4)));
    assert_eq!((link.as_str(), end, open), ("https://example.com/there", &json!({ "close": true }), json!(true)));
    drop(news);
    let web = Web::new(MainThreadMarker::new().unwrap(), Box::new(|_| {}));
    wait(web.call("lightbox", &json!({ "kind": "mermaid", "source": "graph LR\nA-->B", "dark": true, "asks": true })))?;
    let width = wait(web.call("(async () => JSON.stringify(document.querySelector('svg.rh-lightbox-diagram').getBoundingClientRect().width))", &json!({})))?;
    assert!(width.as_f64().unwrap() > 900., "{width}");
    Ok(())
}
