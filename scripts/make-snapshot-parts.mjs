// Builds the parts of a snapshot page from a built checkout of the original Rabbithole:
//   node scripts/make-snapshot-parts.mjs PATH-TO-RABBITHOLE
import { readFileSync, writeFileSync } from "node:fs";
const original = process.argv[2];
const { buildSnapshotHtml } = await import(`${original}/src/core/snapshot-html.js`);
const { getDompurifyScript, getFrozenClientLiteral, getInlinePdfJsScript, getInlinePdfWorkerScript, getMermaidScript, getUiAssets } =
  await import(`${original}/src/node/shared/dist-assets.js`);
const { stylesheetText } = await getUiAssets();
const empty = { hole: { nodes: [] }, assets: {} };
const all = { hole: { nodes: [{ markdown: "```mermaid\n```", extensions: { pdf: { version: 2 } } }] }, assets: {} };
const build = (snapshotProjection) =>
  buildSnapshotHtml({
    title: "RABBITHOLE-TITLE", stylesheetText, dompurifySource: getDompurifyScript(), frozenClientSource: JSON.parse(getFrozenClientLiteral()),
    mermaidSource: getMermaidScript(), pdfJsSource: getInlinePdfJsScript(), pdfWorkerSource: getInlinePdfWorkerScript(), snapshotProjection,
  });
const once = (page, text, place) => {
  const parts = page.split(text);
  if (parts.length !== 2) throw new Error(`Expected one ${place}, found ${parts.length - 1}`);
  return parts.join(`<!--rabbithole:${place}-->`);
};
const script = /<script type="application\/vnd\.rabbithole\+json" id="rabbithole-portable">[\s\S]*?<\/script>/;
const page = build(empty), full = build(all);
const payload = script.exec(page)[0];
// Keep the JSON Canvas entry point when refreshing the bundled viewer.
const start = '  const canvas = JSON.parse(';
const viewer = readFileSync("assets/snapshot/page.html", "utf8");
const entry = viewer.slice(viewer.indexOf(start), viewer.lastIndexOf("})();"));
writeFileSync("assets/snapshot/page.html", once(once(page, payload, "payload"), "RABBITHOLE-TITLE", "title").replace("<!--rabbithole:payload-->", "<!--rabbithole:mermaid--><!--rabbithole:pdf--><!--rabbithole:payload-->").replace(/  var payload = document.getElementById[^]*?(?=\}\)\(\);)/, entry));
const carrier = (id) => new RegExp(`<script type="application/vnd\\.rabbithole\\+[a-z-]+" id="${id}">[\\s\\S]*?</script>`).exec(full)[0] + "\n";
writeFileSync("assets/snapshot/mermaid.html", carrier("rabbithole-mermaid-runtime"));
writeFileSync("assets/snapshot/pdf.html", carrier("rabbithole-pdfjs-runtime") + carrier("rabbithole-pdf-worker-runtime"));
