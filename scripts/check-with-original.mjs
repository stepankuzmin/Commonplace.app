import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
const [original, app, work] = process.argv.slice(2);
const { extractNodeAssetRefs } = await import(`${original}/src/core/assets.js`);
const { largeHole } = await import(`${original}/test/support/large-hole.mjs`);

const convert = [`${app}/target/debug/examples/convert`, `${process.env.CARGO_TARGET_DIR}/debug/examples/convert`].find((path) => existsSync(path));
const folder = (name) => (mkdirSync(`${work}/${name}`, { recursive: true }), `${work}/${name}`);
const samples = readdirSync(`${app}/tests/fixtures/corpus`).map((name) => [name.replace(".canvas", ""), readFileSync(`${app}/tests/fixtures/corpus/${name}`, "utf8")]);
const { nodes } = largeHole();
samples.push(["large", JSON.stringify({
  nodes: nodes.map(({ id, position, markdown }) => ({ id, type: "text", x: Math.round(position.x), y: Math.round(position.y), width: 420, height: 460, text: markdown })),
  edges: nodes.filter(node => node.parent_id).map(node => ({ id: node.id, fromNode: node.parent_id, toNode: node.id })),
})]);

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
  const text = readFileSync(`${work}/${name}/file.canvas`, "utf8");
  const canvas = JSON.parse(text);
  const [root] = canvas.nodes;
  assert.deepEqual(document({ title: canvas.commonplace.title, nodes: [{ ...root.commonplace, markdown: root.text }] }), document(hole), `${name}: read by both`);
  samples.push([`saved-${name}`, text]);
}
packages.close();

for (const [name, text] of samples) {
  const folderName = folder(name);
  const input = `${folderName}/input.canvas`;
  writeFileSync(input, text);
  execFileSync(convert, [input, folderName]);
  const read = dir => JSON.parse(readFileSync(`${dir}/file.canvas`, "utf8"));
  const file = read(folderName);
  if (name !== "large") assert.deepEqual(file, JSON.parse(text), name);
  const plain = ({ nodes, edges }) => ({ nodes: nodes.map(({ commonplace, ...node }) => node), edges });
  assert.deepEqual(plain(file), plain(JSON.parse(text)), name);
  for (const source of ["file.canvas", "store", "snapshot.html"]) {
    const copy = folder(`${name}/from-${source}`);
    execFileSync(convert, [`${folderName}/${source}`, copy]);
    const expected = structuredClone(file);
    if (source === "snapshot.html") {
      const needed = new Set();
      for (const node of expected.nodes) {
        const meta = node.commonplace;
        for (const asset of extractNodeAssetRefs({ ...meta, markdown: node.text })) needed.add(asset);
        meta.extensions = Object.fromEntries(Object.entries(meta.extensions).filter(([key]) => ["pdf", "note", "canvas"].includes(key)));
      }
      const meta = expected.commonplace;
      meta.assets = Object.fromEntries(Object.entries(meta.assets).filter(([key]) => needed.has(key)));
    }
    assert.deepEqual(read(copy), expected, `${name}: ${source}`);
  }
}
console.log(`${pdfs.length} PDFs match the original. ${samples.length} canvases survived export, storage and snapshots.`);
process.exit(0); // pdf.js keeps its worker.
