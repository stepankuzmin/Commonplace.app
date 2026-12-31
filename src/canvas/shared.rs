//! Makes a canvas ready for a snapshot, which loads nothing from the web: the pictures that the person has allowed go into it.

use crate::{
    book::{Canvas, assets, loads::{Loads, digest}, portable::{Files, MOST_ASSETS}},
    ingest::link,
    text::{embed::{Picture, embed}, figure::Web, markdown::parse_document},
};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, atomic::{AtomicUsize, Ordering}},
};
use url::Url;

/// How many pictures are downloaded at once.
const AT_ONCE: usize = 8;

/// Downloads a picture from the web.
pub(super) fn fetch(address: &str) -> Option<Vec<u8>> {
    let address = if address.starts_with("//") { format!("https:{address}") } else { address.to_string() };
    link::fetch_image(&Url::parse(&address).ok()?).ok()
}

/// Puts the pictures that the person has allowed into the canvas. Returns how many are not in it, because they still wait or cannot be
/// downloaded. The page shows only their descriptions.
pub(super) fn bring_pictures(canvas: &mut Canvas, files: &mut Files, loads: &Loads, fetch: impl Fn(&str) -> Option<Vec<u8>> + Sync) -> usize {
    let (mut wanted, mut left) = (BTreeSet::new(), BTreeSet::new());
    for document in canvas.documents.values() {
        for figure in parse_document(document, loads).figures {
            let addresses = figure.remote().map(|(_, addresses)| addresses).unwrap_or_default();
            if figure.web == Web::Open { &mut wanted } else { &mut left }.extend(addresses);
        }
    }
    let wanted: Vec<String> = wanted.into_iter().collect();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = vec![];
        while let Some(address) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
            found.extend(fetch(address).map(|bytes| (address, bytes)));
        }
        found
    };
    let found: Vec<(&String, Vec<u8>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..AT_ONCE.min(wanted.len())).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("a download does not panic")).collect()
    });
    let mut pictures = HashMap::new();
    for (address, bytes) in found {
        let Some(ending) = assets::ending_of(&bytes).filter(|_| files.len() < MOST_ASSETS) else { continue };
        let name = format!("web-{}.{ending}", &digest(address)[..16]);
        let data = format!("data:{};base64,{}", assets::content_type(&name), BASE64.encode(&bytes));
        files.insert(name.clone(), bytes);
        pictures.insert(address.as_str(), Picture { name, data });
    }
    for document in canvas.documents.values_mut().map(Arc::make_mut) {
        document.markdown = embed(&document.markdown, document.base_url.as_deref(), |address| pictures.get(address));
    }
    left.extend(wanted.iter().filter(|address| !pictures.contains_key(address.as_str())).cloned());
    left.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::portable;

    const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn a_snapshot_has_the_pictures_that_the_person_allowed() {
        let text = "![a cat](https://e.org/cat.png)\n\n![a dog](https://e.org/dog.png)\n\n![gone](https://e.org/gone.png)\n\n```show id=page\n<img src=\"https://e.org/cat.png\">\n```\n";
        let mut canvas = Canvas::new("Title", text, None);
        let (root, mut files, mut loads) = (canvas.root_id.clone(), Files::new(), Loads::default());
        let page = parse_document(canvas.document(&root).unwrap(), &loads).figures[3].remote().unwrap().0;
        loads.load(["https://e.org/cat.png".into(), "https://e.org/gone.png".into(), page]);
        let fetch = |address: &str| {
            assert_ne!(address, "https://e.org/dog.png", "nobody has allowed it");
            (address == "https://e.org/cat.png").then(|| BASE64.decode(DOT).unwrap())
        };
        assert_eq!(bring_pictures(&mut canvas, &mut files, &loads, fetch), 2);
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
        assert_eq!(bring_pictures(&mut canvas, &mut files, &loads, |_| Some(b"<html>Sign in</html>".to_vec())), 1);
        assert!(files.is_empty());
    }
}
