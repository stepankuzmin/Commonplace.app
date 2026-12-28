//! Imports a file or a PDF and writes it out again in every form: as a `.rabbithole` file, a snapshot and a store.
//!   cargo run --example convert -- FILE FOLDER
//! scripts/check-with-original.sh uses it to compare this app with the original.

use commonplace::{hole::portable, ingest, store::Store};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let mut arguments = std::env::args().skip(1).map(PathBuf::from);
    let (Some(file), Some(folder)) = (arguments.next(), arguments.next()) else { anyhow::bail!("Usage: convert FILE FOLDER") };
    // A folder is a store with one Rabbithole in it.
    let (hole, files) = if file.extension().is_some_and(|extension| extension == "pdf") {
        let store = Store::at(folder.join("import"));
        let hole = ingest::open(&store, &file, &|_| {})?;
        let files = store.files(&hole.id)?;
        (hole, files)
    } else if file.is_dir() {
        let store = Store::at(file);
        let id = store.list().first().map(|summary| summary.id.clone()).ok_or_else(|| anyhow::anyhow!("The store is empty"))?;
        (store.load(&id)?.expect("the list only has saved Rabbitholes"), store.files(&id)?)
    } else {
        portable::import(&std::fs::read_to_string(file)?)?
    };
    let store = Store::at(folder.join("store"));
    store.save(&hole, &hole.updated_at)?;
    files.iter().try_for_each(|(name, bytes)| store.put_asset(&hole.id, name, bytes))?;
    std::fs::write(folder.join("file.rabbithole"), portable::export(&hole, &files))?;
    std::fs::write(folder.join("snapshot.html"), portable::snapshot(&hole, &files))?;
    Ok(())
}
