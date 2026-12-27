import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
const [original, app, work] = process.argv.slice(2);
const { FsStore } = await import(`${original}/src/node/mcp/store/fs-store.js`);
const { buildRabbitholeExport, importRabbitholeFile, importSnapshotFile } = await import(`${original}/src/web/portable.js`);
const { extractNodeAssetRefs } = await import(`${original}/src/core/assets.js`);
const { largeHole } = await import(`${original}/test/support/large-hole.mjs`);

const convert = [`${app}/target/debug/examples/convert`, `${process.env.CARGO_TARGET_DIR}/debug/examples/convert`].find((path) => existsSync(path));
const folder = (name) => (mkdirSync(`${work}/${name}`, { recursive: true }), `${work}/${name}`);
const inOriginal = async (dir, run) => ((process.env.RABBITHOLE_DIR = dir), run(new FsStore()));
// The original sets a new date on each save, and this check is not about dates.
const undated = (file) => ({ ...file, hole: { ...file.hole, updated_at: null } });

const samples = readdirSync(`${app}/tests/fixtures/corpus`).map((name) => [name.replace(".rabbithole", ""), readFileSync(`${app}/tests/fixtures/corpus/${name}`, "utf8")]);
samples.push(["large", JSON.stringify({ format: "rabbithole", format_version: 1, hole: largeHole(), assets: {} })]);

// PDFs: both apps must store the same text, pages and places for the same file. The original reads its character maps from a server.
const packages = createServer((request, response) => response.end(readFileSync(`${original}/node_modules/pdfjs-dist${request.url}`))).listen(0, "127.0.0.1");
await new Promise((resolve) => packages.once("listening", resolve));
globalThis.__RABBITHOLE_WEB_ASSET_BASE__ = `http://127.0.0.1:${packages.address().port}/`;
const { ingestPdfToStoredHole } = await import(`${original}/src/web/ingest/pdf.js`);
const noStore = { createStaging: () => ({ ingest_id: "x" }), putStagedAsset() {}, saveHole() {}, adoptStagedAssets() {} };
const pdfs = [`${app}/tests/fixtures/pdfs`, `${original}/test/fixtures/pdfs`].flatMap((dir) => readdirSync(dir).filter((name) => name.endsWith(".pdf")).map((name) => [name, `${dir}/${name}`]));
const document = ({ title, nodes: [root] }) => ({ title, root: root.title, markdown: root.markdown, extensions: root.extensions, base: root.base_url });
for (const [name, path] of pdfs) {
  const { hole } = await ingestPdfToStoredHole({ source: new File([readFileSync(path)], name), store: noStore });
  execFileSync(convert, [path, folder(name)]);
  const text = readFileSync(`${work}/${name}/file.rabbithole`, "utf8");
  assert.deepEqual(document(JSON.parse(text).hole), document(hole), `${name}: read by both`);
  samples.push([`saved-${name}`, text]);
}
packages.close();

for (const [name, text] of samples) {
  // From the original to this app: through a file, and through the files of its store.
  const theirStore = folder(`${name}/their-store`);
  const theirs = await inOriginal(theirStore, async (store) => {
    const { hole_id } = await importRabbitholeFile(store, text);
    return buildRabbitholeExport(store, hole_id);
  });
  writeFileSync(`${folder(`${name}/from-file`)}/in.rabbithole`, JSON.stringify(theirs));
  execFileSync(convert, [`${work}/${name}/from-file/in.rabbithole`, `${work}/${name}/from-file`]);
  execFileSync(convert, [theirStore, folder(`${name}/from-store`)]);
  for (const from of ["from-file", "from-store"]) {
    const ours = `${work}/${name}/${from}`;
    assert.deepEqual(undated(JSON.parse(readFileSync(`${ours}/file.rabbithole`, "utf8"))), undated(theirs), `${name}: ${from}`);
    // Back from this app to the original: the file, the store and the snapshot.
    const again = await inOriginal(folder(`${name}/${from}/again`), async (store) => {
      const { hole_id } = await importRabbitholeFile(store, readFileSync(`${ours}/file.rabbithole`, "utf8"));
      return buildRabbitholeExport(store, hole_id);
    });
    assert.deepEqual(undated(again), undated(theirs), `${name}: ${from}, file read by the original`);
    const stored = await inOriginal(`${ours}/store`, (store) => buildRabbitholeExport(store, theirs.hole.hole_id));
    assert.deepEqual(undated(stored), undated(theirs), `${name}: ${from}, store read by the original`);
    const shown = await inOriginal(folder(`${name}/${from}/snapshot`), async (store) => {
      const { hole_id } = await importSnapshotFile(store, readFileSync(`${ours}/snapshot.html`, "utf8"));
      return buildRabbitholeExport(store, hole_id);
    });
    const needed = new Set(theirs.hole.nodes.flatMap((node) => [...extractNodeAssetRefs(node)]));
    const shared = {
      ...theirs,
      hole: { ...theirs.hole, nodes: theirs.hole.nodes.map((node) => ({ ...node, extensions: Object.fromEntries(Object.entries(node.extensions).filter(([key]) => ["pdf", "note", "canvas"].includes(key))) })) },
      assets: Object.fromEntries(Object.entries(theirs.assets).filter(([key]) => needed.has(key))),
    };
    assert.deepEqual(undated(shown), undated(shared), `${name}: ${from}, snapshot read by the original`);
  }
}
console.log(`${pdfs.length} PDFs are read in the same way. ${samples.length} documents are the same after each way between this app and the original.`);
process.exit(0); // pdf.js keeps its worker.
