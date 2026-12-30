// Reads the text of a PDF with pdf.js and the web viewer's own code, so that both read the same text.
// The app calls `start`, then `runJobs` until `state()` is "done". When it is "needs NAME", the app calls `give`.
import "./host.js";
import "pdfjs-dist/build/pdf.worker.mjs";
import "pdfjs-dist/build/pdf.mjs";
import { buildPdfDocument, describePdfOpenError, extractPdfPageLines, normalizePdfTitle, pdfPageMetadata, resolvePagesToProcess } from "viewer/src/core/pdf-shared.js";
import { exactTextItemMetrics } from "viewer-metrics";

let pdfjs = null;
let opened = null;
let outcome = null;
let needed = null;

const fetchFile = (name) => new Promise((resolve) => (needed = { name, resolve }));
class CMaps {
  async fetch({ name }) {
    return { cMapData: await fetchFile(`${name}.bcmap`), compressionType: 1 };
  }
}
class Fonts {
  async fetch({ filename }) {
    return fetchFile(filename);
  }
}

const run = (work) => {
  outcome = null;
  work().then((result) => (outcome = { result }), (error) => (outcome = { error: String(error?.message ?? error) }));
};

globalThis.state = () => (outcome ? "done" : needed ? `needs ${needed.name}` : "busy");
globalThis.give = (buffer) => {
  const { resolve } = needed;
  needed = null;
  resolve(new Uint8Array(buffer));
};
globalThis.result = () => JSON.stringify(outcome);

globalThis.open = (buffer, label) =>
  run(async () => {
    pdfjs = await globalThis.pdfjsLibPromise;
    const task = pdfjs.getDocument({
      data: new Uint8Array(buffer),
      CMapReaderFactory: CMaps,
      StandardFontDataFactory: Fonts,
      canvasFactory: {},
      filterFactory: { destroy() {} },
      isEvalSupported: false,
      isOffscreenCanvasSupported: false,
      enableXfa: false,
      // Pictures have no text, and decoding them takes long.
      maxImageSize: 0,
      verbosity: 0,
    });
    try {
      opened = await task.promise;
    } catch (error) {
      throw new Error(describePdfOpenError(error, { label, encryptedHint: "Provide a decrypted copy, or paste the text instead.", engine: "pdf.js" }));
    }
    return opened.numPages;
  });

let imported = null;
/** Starts an import and says how many pages it reads. */
globalThis.startImport = () =>
  run(async () => {
    const notes = [];
    const metadata = await opened.getMetadata().catch((error) => {
      notes.push(`PDF metadata could not be read: ${error instanceof Error ? error.message : String(error)}`);
      return null;
    });
    imported = { notes, title: normalizePdfTitle(metadata), pages: resolvePagesToProcess(opened.numPages, null, notes), pageMetadata: [], pageLines: [] };
    return imported.pages.length;
  });
globalThis.importPage = (index) =>
  run(async () => {
    const number = imported.pages[index];
    let page = null;
    try {
      page = await opened.getPage(number);
      const metadata = pdfPageMetadata(page, number);
      const lines = await extractPdfPageLines(page);
      imported.pageMetadata.push(metadata);
      imported.pageLines.push({ page: number, lines });
    } catch (error) {
      imported.notes.push(`Page ${number} could not be fully processed: ${error instanceof Error ? error.message : String(error)}`);
    } finally {
      page?.cleanup();
    }
  });
globalThis.finishImport = (givenTitle, fileTitle, source) =>
  run(async () => {
    const { pages, ...rest } = imported;
    const title = givenTitle || rest.title || fileTitle || "PDF Document";
    const { markdown, pdfExtension } = buildPdfDocument({ ...rest, title, pageCount: opened.numPages, processedPages: pages, source: JSON.parse(source) });
    return { title, markdown, extension: pdfExtension };
  });

/** The width of each letter of each font, taken from the letters that the page draws. */
function letterWidths({ fnArray, argsArray }) {
  const fonts = {};
  let widths = null;
  fnArray.forEach((operator, index) => {
    if (operator === pdfjs.OPS.setFont) widths = fonts[argsArray[index][0]] ??= {};
    if (operator !== pdfjs.OPS.showText || !widths) return;
    for (const glyph of argsArray[index][0]) {
      const letters = [...String(glyph?.unicode ?? "").normalize("NFKC")];
      for (const letter of letters) widths[letter] = glyph.width / letters.length;
    }
  });
  return fonts;
}

/** Where each letter ends, by the widths in the font, for text whose letters have no exact places: pieces that pdf.js has joined, and text from right to left. */
function measuredBounds(item, widths = {}) {
  const known = Object.values(widths);
  const usual = known.reduce((sum, width) => sum + width, 0) / known.length || 500;
  const bounds = [0];
  for (const letter of item.str) {
    const from = bounds.at(-1);
    const width = Math.max(widths[letter] ?? usual, 0);
    for (let unit = 1; unit <= letter.length; unit += 1) bounds.push(from + (width * unit) / letter.length);
  }
  const scale = item.width / (bounds.at(-1) || 1);
  return bounds.map((bound) => (item.dir === "rtl" ? item.width - bound * scale : bound * scale));
}

/** The texts of a page with their places, in points of the page. */
globalThis.pageTexts = (number) =>
  run(async () => {
    const page = await opened.getPage(number);
    const [content, operators] = await Promise.all([page.getTextContent({ includeMarkedContent: true }), page.getOperatorList()]);
    const items = content.items.filter((item) => typeof item?.str === "string");
    const bounds = exactTextItemMetrics(items, operators, pdfjs.OPS.showText);
    page.cleanup();
    const widths = letterWidths(operators);
    return items.map((item, index) => {
      const { ascent, descent, vertical } = content.styles[item.fontName] ?? {};
      const { str, width, height, transform, hasEOL } = item;
      const or = (value, other) => (Number.isFinite(Number(value)) ? Number(value) : other);
      return { str, width, height, transform, hasEOL, vertical, ascent: or(ascent, 1), descent: or(descent, 0), bounds: bounds[index] ?? measuredBounds(item, widths[item.fontName]) };
    });
  });

/** The links on a page: an address, or a page with the height on it. */
globalThis.pageLinks = (number) =>
  run(async () => {
    const page = await opened.getPage(number);
    const links = (await page.getAnnotations()).filter((annotation) => annotation.subtype === "Link");
    return Promise.all(links.map(async ({ rect, url, unsafeUrl, dest }) => {
      const place = typeof dest === "string" ? await opened.getDestination(dest) : dest;
      if (!Array.isArray(place)) return { rect, address: url ?? unsafeUrl };
      const index = typeof place[0] === "object" ? await opened.getPageIndex(place[0]).catch(() => null) : place[0];
      const top = { XYZ: place[3], FitH: place[2], FitBH: place[2], FitR: place[5] }[place[1]?.name];
      return { rect, page: index == null ? null : index + 1, top };
    }));
  });
