//! Makes a canvas ready for a snapshot, which loads nothing from the web: the pictures that the person has allowed go into it.

use crate::{
    book::{Canvas, assets, loads::{Loads, digest}, portable::{self, Files}},
    ingest::link,
    text::{embed::{Picture, embed}, figure::Web, markdown::parse_document},
};
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, atomic::{AtomicUsize, Ordering}},
    time::{Duration, Instant},
};
use url::Url;

/// How many pictures are downloaded at once.
const AT_ONCE: usize = 8;
/// How long all pictures together may take. The person waits for the file.
pub(super) const PATIENCE: Duration = Duration::from_secs(60);

/// Downloads a picture from the web.
pub(super) fn fetch(address: &str, deadline: Instant) -> Option<Vec<u8>> {
    let address = if address.starts_with("//") { format!("https:{address}") } else { address.to_string() };
    link::fetch_image_until(deadline, &Url::parse(&address).ok()?).ok()
}

/// The page with a canvas and the pictures that the person has allowed, and how many pictures are not in it.
pub(super) fn page(mut canvas: Canvas, mut files: Files, loads: &Loads, patience: Duration, fetch: impl Fn(&str, Instant) -> Option<Vec<u8>> + Sync) -> Result<(String, usize)> {
    let left_out = bring_pictures(&mut canvas, &mut files, loads, patience, fetch);
    let page = portable::snapshot(&canvas, &files);
    portable::import(&page).context("The app could not open it again")?;
    Ok((page, left_out))
}

/// Puts the pictures that the person has allowed into the canvas. Returns how many are not in it, because they still wait or cannot be
/// downloaded. The page shows only their descriptions.
fn bring_pictures(canvas: &mut Canvas, files: &mut Files, loads: &Loads, patience: Duration, fetch: impl Fn(&str, Instant) -> Option<Vec<u8>> + Sync) -> usize {
    let deadline = Instant::now() + patience;
    let mut wanted = BTreeSet::new();
    // How often each picture stands in a text, which has it as a file, and in a block, which has its data each time.
    let mut uses: HashMap<String, (usize, usize)> = HashMap::new();
    for document in canvas.documents.values() {
        for figure in parse_document(document, loads).figures {
            let addresses = figure.remote().map(|(_, addresses)| addresses).unwrap_or_default();
            for address in &addresses {
                let (in_texts, in_blocks) = uses.entry(address.clone()).or_default();
                *if figure.is_boxed() { in_blocks } else { in_texts } += 1;
            }
            if figure.web == Web::Open {
                wanted.extend(addresses);
            }
        }
    }
    let wanted: Vec<String> = wanted.into_iter().collect();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = vec![];
        while let Some(address) = wanted.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| Instant::now() < deadline) {
            found.extend(fetch(address, deadline).map(|bytes| (address, bytes)));
        }
        found
    };
    let found: Vec<(&String, Vec<u8>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..AT_ONCE.min(wanted.len())).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("a download does not panic")).collect()
    });
    let mut pictures = HashMap::new();
    let mut length = portable::snapshot(canvas, &Files::new()).len();
    for (address, bytes) in found {
        let Some(ending) = assets::ending_of(&bytes) else { continue };
        let name = format!("web-{}.{ending}", &digest(address)[..16]);
        let data = format!("data:{};base64,{}", assets::content_type(&name), BASE64.encode(&bytes));
        let (in_texts, in_blocks) = uses[address];
        let with_data = length + in_blocks * data.len();
        let sizes: Vec<usize> = files.values().map(Vec::len).chain((in_texts > 0).then_some(bytes.len())).collect();
        // The app opens no larger page.
        if portable::check_room(with_data, &sizes).is_err() {
            continue;
        }
        length = with_data;
        if in_texts > 0 {
            files.insert(name.clone(), bytes);
        }
        pictures.insert(address.as_str(), Picture { name, data });
    }
    for document in canvas.documents.values_mut().map(Arc::make_mut) {
        document.markdown = embed(&document.markdown, document.base_url.as_deref(), |address| pictures.get(address));
    }
    let left: BTreeSet<String> = canvas.documents.values().flat_map(|document| parse_document(document, loads).figures).filter_map(|figure| Some(figure.remote()?.1)).flatten().collect();
    left.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::New;

    const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn a_snapshot_has_the_pictures_that_the_person_allowed() {
        let text = "![a cat](https://e.org/cat.png)\n\n![a dog](https://e.org/dog.png)\n\n![gone](https://e.org/gone.png)\n\n```show id=page\n<img src=\"https://e.org/cat.png\">\n```\n";
        let mut canvas = Canvas::new("Title", text, None);
        let (root, mut files, mut loads) = (canvas.root_id.clone(), Files::new(), Loads::default());
        let page = parse_document(canvas.document(&root).unwrap(), &loads).figures[3].remote().unwrap().0;
        loads.load(["https://e.org/cat.png".into(), "https://e.org/gone.png".into(), page]);
        let fetch = |address: &str, _| {
            assert_ne!(address, "https://e.org/dog.png", "nobody has allowed it");
            (address == "https://e.org/cat.png").then(|| BASE64.decode(DOT).unwrap())
        };
        assert_eq!(bring_pictures(&mut canvas, &mut files, &loads, PATIENCE, fetch), 2);
        let (again, again_files) = portable::import(&portable::snapshot(&canvas, &files)).unwrap();
        let name = files.keys().next().unwrap();
        let markdown = &again.document(&root).unwrap().markdown;
        assert_eq!((again_files.keys().collect::<Vec<_>>(), again_files[name].len()), (vec![name], 70));
        assert_eq!(*markdown, format!("![a cat](asset:{name})\n\n![a dog](https://e.org/dog.png)\n\n![gone](https://e.org/gone.png)\n\n```show id=page\n<img src=\"data:image/png;base64,{DOT}\">\n```\n"));
        assert_eq!(parse_document(again.document(&root).unwrap(), &Loads::default()).blocked().count(), 2);
    }

    #[test]
    fn a_page_that_calls_itself_a_picture_stays_out() {
        let mut canvas = Canvas::new("Title", "![x](https://e.org/x.png)", None);
        let (mut files, mut loads) = (Files::new(), Loads::default());
        loads.set_all(true);
        assert_eq!(bring_pictures(&mut canvas, &mut files, &loads, PATIENCE, |_, _| Some(b"<html>Sign in</html>".to_vec())), 1);
        assert!(files.is_empty());
    }

    #[test]
    fn a_picture_that_is_in_the_page_is_not_counted_as_missing() {
        // The person has allowed the image and not the visual, which shows the same picture.
        let mut canvas = Canvas::new("Title", "![](https://e.org/cat.png)\n\n```show id=page\n<img src=\"https://e.org/cat.png\">\n```\n", None);
        let (mut files, mut loads) = (Files::new(), Loads::default());
        loads.load(["https://e.org/cat.png".into()]);
        assert_eq!(bring_pictures(&mut canvas, &mut files, &loads, PATIENCE, |_, _| BASE64.decode(DOT).ok()), 0);
    }

    /// The person has allowed everything in this text.
    fn allowed(text: &str) -> (Canvas, Loads) {
        let mut loads = Loads::default();
        loads.set_all(true);
        (Canvas::new("Title", text, None), loads)
    }

    #[test]
    fn a_snapshot_is_never_too_large_for_the_app_to_open_again() {
        const LARGE: usize = 19 * 1024 * 1024;
        let large = |_: &str, _| Some([b"\x89PNG\r\n\x1a\n".as_slice(), &vec![0; LARGE]].concat());
        // As files, and as data in one visual that shows the same picture again and again.
        let images: String = (0..8).map(|at| format!("![](https://e.org/{at}.png)\n\n")).collect();
        let visual = format!("![](https://e.org/a.png)\n\n```show id=page\n{}\n```\n", "<img src=\"https://e.org/b.png\">".repeat(7));
        for (text, left) in [(images, 3), (visual, 1)] {
            let (canvas, loads) = allowed(&text);
            let (page, left_out) = page(canvas, Files::new(), &loads, PATIENCE, large).unwrap();
            assert_eq!(left_out, left);
            let (_, files) = portable::import(&page).unwrap();
            assert!(files.values().all(|bytes| bytes.len() == LARGE + 8) && !files.is_empty());
        }
    }

    #[test]
    fn a_page_that_the_app_cannot_open_again_is_not_saved() {
        let (mut canvas, loads) = allowed("Text");
        for at in 0..5000 {
            canvas.create(New { id: format!("n{at}"), markdown: "words".into(), is_note: true, ..Default::default() }, "now").unwrap();
        }
        let error = page(canvas, Files::new(), &loads, PATIENCE, |_, _| None).err().unwrap();
        assert!(format!("{error:#}").contains("5,000 documents"), "{error:#}");
    }

    #[test]
    fn pictures_that_miss_the_deadline_are_left_out() {
        let text: String = (0..80).map(|at| format!("![](https://e.org/{at}.png) ")).collect();
        let (mut canvas, loads) = allowed(&text);
        let slow = |_: &str, _| {
            std::thread::sleep(Duration::from_millis(100));
            BASE64.decode(DOT).ok()
        };
        let mut files = Files::new();
        let left_out = bring_pictures(&mut canvas, &mut files, &loads, Duration::from_millis(250), slow);
        assert!(left_out >= 40 && !files.is_empty() && files.len() + left_out == 80, "{left_out}");
    }
}
