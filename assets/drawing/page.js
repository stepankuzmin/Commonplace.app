// Draws formulas, diagrams and pages of HTML. It runs in a world of its own: the page has no scripts,
// and what documents bring is cleaned by DOMPurify.
const ALLOWED_ADDRESS = /^(?:(?:https?:)?\/\/|https?:|\/|\.\/|\.\.\/|#|data:image\/(?:png|jpe?g|gif|webp);base64,|[^:]*$)/i;
const RULES = {
  USE_PROFILES: { html: true, svg: true, svgFilters: true },
  ADD_TAGS: ["style"],
  ADD_ATTR: ["style"],
  FORCE_BODY: true,
  FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
  FORBID_ATTR: ["srcdoc"],
  ALLOWED_URI_REGEXP: ALLOWED_ADDRESS,
};
DOMPurify.addHook("uponSanitizeAttribute", (_node, data) => {
  if (/^on/i.test(data.attrName)) data.keepAttr = false;
  // This page has no address with https, so an address without a scheme gets one.
  if (data.attrValue.startsWith("//")) data.attrValue = `https:${data.attrValue}`;
});
const clean = (html) => DOMPurify.sanitize(html, RULES);

const PAD = 8;
let diagrams = 0;

const area = (box) => [box.left, box.top, box.width, box.height].map((n) => Math.round(n * 100) / 100);

async function drawing(job) {
  const stage = document.getElementById("stage");
  stage.textContent = "";
  document.documentElement.dataset.theme = job.dark ? "dark" : "light";
  const draw = { math: drawFormulas, show: drawPage, mermaid: drawDiagram }[job.kind];
  const drawn = await draw(stage, job);
  await document.fonts.ready;
  return JSON.stringify(drawn);
}

/** Loads the fonts that the page has just started to use. */
async function settle() {
  document.body.getBoundingClientRect();
  await Promise.all([...document.fonts].filter((font) => font.status === "loading").map((font) => font.loaded.catch(() => {})));
}

async function drawFormulas(stage, job) {
  stage.style.cssText = `color:${job.ink};font-size:16px;width:max-content`;
  const rows = job.formulas.map(({ tex, display }) => {
    const row = document.createElement("div");
    row.className = "formula";
    row.innerHTML = katex.renderToString(tex, { displayMode: display, throwOnError: false, strict: "ignore", trust: false });
    const line = row.querySelector(".katex-html");
    const baseline = document.createElement("span");
    baseline.className = "baseline";
    line?.prepend(baseline);
    stage.append(row);
    return { row, baseline };
  });
  await settle();
  const figures = rows.map(({ row, baseline }) => {
    const y = baseline.getBoundingClientRect().bottom;
    const parts = [...row.querySelectorAll(".katex-html > .base, .katex-html > .tag")];
    return {
      tag: !!row.querySelector(".katex-html > .tag"),
      pieces: parts.map((part) => {
        const box = part.getBoundingClientRect();
        return { size: [box.width / 16, (y - box.top) / 16, (box.bottom - y) / 16], area: area({ left: box.left - PAD, top: box.top - PAD, width: box.width + 2 * PAD, height: box.height + 2 * PAD }) };
      }),
    };
  });
  return { page: area(stage.getBoundingClientRect()), figures };
}

/** The letters of a drawing, so that they can be selected in its picture. */
function letters(root) {
  let text = "";
  const boxes = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  while (walker.nextNode() && text.length < 20000) {
    const node = walker.currentNode;
    if (node.parentElement?.closest("style, script, title, desc, defs")) continue;
    let at = 0;
    for (const letter of node.data) {
      range.setStart(node, at);
      at += letter.length;
      range.setEnd(node, at);
      const box = range.getClientRects()[0];
      if (box && box.width > 0 && letter.trim()) boxes.push([text.length, ...area(box)]);
      text += letter;
    }
  }
  return { text, boxes };
}

const links = (root) =>
  [...root.querySelectorAll("a")].flatMap((link) => {
    const address = link.getAttribute("href") || link.getAttribute("xlink:href") || "";
    return /^https?:|^mailto:/i.test(address) ? [...link.getClientRects()].map((box) => ({ address, area: area(box) })) : [];
  });

/** Puts cleaned HTML where its styles cannot reach anything else. The app draws the frame, so margins must not leave the content. */
function host(stage, html, css) {
  const host = document.createElement("div");
  const root = host.attachShadow({ mode: "open" });
  const style = document.createElement("style");
  style.textContent = css + ":host{margin:0;contain:layout style}.cp-viz-frame{border:0;padding:0;border-radius:0;overflow:visible;background:none}.cp-viz-content{display:flow-root}";
  const frame = document.createElement("div");
  frame.className = "cp-viz-frame";
  const content = document.createElement("div");
  content.className = "cp-viz-content";
  content.innerHTML = clean(html);
  frame.append(content);
  root.append(style, frame);
  stage.append(host);
  return { host, frame, content };
}

/** Pictures show the end of an animation. */
function finish(root) {
  for (const animation of root.getAnimations()) {
    try {
      animation.finish();
    } catch {
      animation.pause();
    }
  }
}

/** The pictures from the web, by their addresses. Each counts as done when it is there, when it failed, and after a while. */
const pictures = new Map();

function picture(address) {
  if (!pictures.has(address)) {
    const image = new Image();
    const entry = { image, isDone: false };
    entry.done = Promise.race([new Promise((done) => (image.onload = image.onerror = done)), wait(20000)]).then(() => (entry.isDone = true));
    image.src = address;
    pictures.set(address, entry);
  }
  return pictures.get(address);
}

const wait = (time) => new Promise((done) => setTimeout(done, time));

/** The pictures that a page shows in its elements and its styles. */
function picturesOf(root) {
  const images = [...root.querySelectorAll("img, image")].map((image) => image.currentSrc || image.src || image.href?.baseVal);
  const styles = [...root.querySelectorAll("style, [style]")].map((element) => (element.localName === "style" ? element.textContent : element.getAttribute("style")));
  // Fonts and other styles are not pictures. The rules of the page refuse them.
  const rules = styles.join("\n").replace(/@import[^;]*;|@font-face\s*\{[^}]*\}/gi, "");
  const inStyles = [...rules.matchAll(/url\(\s*["']?(https:[^"')\s]+)/gi)].map((match) => match[1]);
  return [...new Set([...images, ...inStyles])].filter((address) => /^https:/i.test(address)).map(picture);
}

/** Waits until all pictures of the last pages are there. */
async function loaded() {
  await Promise.all([...pictures.values()].map((picture) => picture.done));
  return "null";
}

/** Shows where pictures from the web will be. They load only after a click in the app, and in a web view of their own. */
function holdPlaces(root) {
  const isRemote = (address) => /(?:^|[\s,])(?:https:|\/\/)/i.test(address || "");
  for (const image of root.querySelectorAll("img")) {
    if (!isRemote(image.getAttribute("src")) && !isRemote(image.getAttribute("srcset"))) continue;
    const place = document.createElement("span");
    place.className = image.className;
    place.textContent = image.alt || "Web image";
    const look = "display:inline-flex;align-items:center;justify-content:center;max-width:100%;padding:.4em .6em;overflow:hidden;border:1px dashed var(--border-focus);border-radius:6px;background:var(--code-bg);color:var(--fg-dim);font:.82em/1.4 var(--font-ui)";
    const size = ["width", "height"].map((side) => [side, image.getAttribute(side)]).filter(([, value]) => /^\d/.test(value || ""));
    place.style.cssText = `${look};${size.map(([side, value]) => `${side}:${/^[\d.]+$/.test(value) ? `${value}px` : value}`).join(";")};${image.style.cssText}`;
    image.replaceWith(place);
  }
  for (const image of root.querySelectorAll("image")) {
    if (!isRemote(image.getAttribute("href") || image.getAttribute("xlink:href"))) continue;
    const place = document.createElementNS("http://www.w3.org/2000/svg", "rect");
    for (const name of ["x", "y", "width", "height", "transform"]) if (image.hasAttribute(name)) place.setAttribute(name, image.getAttribute(name));
    place.style.cssText = "fill:var(--code-bg);stroke:var(--border-focus);stroke-dasharray:3 3";
    image.replaceWith(place);
  }
}

async function drawPage(stage, job) {
  stage.style.cssText = `width:${job.width}px;font-size:${job.em}px;background:var(--card-bg)`;
  const { host: around, frame, content } = host(stage, job.source, VISUAL_CSS);
  await settle();
  // A slow picture does not hold up the page. The app asks for the page again when it is there.
  if (!job.open) holdPlaces(content);
  const shown = job.open ? picturesOf(content) : [];
  await Promise.race([Promise.all(shown.map((picture) => picture.done)), wait(300)]);
  await Promise.race([Promise.all([...content.querySelectorAll("img")].map((image) => image.decode().catch(() => {}))), wait(300)]);
  const loading = shown.some((picture) => !picture.isDone);
  finish(around.shadowRoot);
  const width = Math.max(job.width, frame.scrollWidth, content.scrollWidth);
  const height = Math.min(Math.max(1, frame.scrollHeight), 16000);
  stage.style.width = `${width}px`;
  around.style.width = `${job.width}px`;
  stage.style.height = `${height}px`;
  return { page: [0, 0, width, height], figures: [{ pieces: [{ size: [width, height, 0], area: [0, 0, width, height] }] }], letters: letters(content), links: links(content), loading };
}

/** An empty picture in place of one from the web. */
const EMPTY = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI4MCIgaGVpZ2h0PSI2MCIvPg==";

async function diagram({ source, dark, open }) {
  if (!open) source = source.replace(/(\bimg"?\s*:\s*)(?:"[^"\n]*"|'[^'\n]*'|[^\s,}]+)/g, (whole, name) => (/https:|\/\//i.test(whole) && !/^["']?\s*data:/i.test(whole.slice(name.length)) ? `${name}"${EMPTY}"` : whole));
  // The bundle of Mermaid leaves the module under this name.
  const mermaid = globalThis.mermaid?.render ? globalThis.mermaid : __esbuild_esm_mermaid_nm.mermaid.default;
  mermaid.initialize({
    startOnLoad: false,
    // The data of a picture is part of the text.
    maxTextSize: 2e8,
    securityLevel: "strict",
    htmlLabels: false,
    suppressErrorRendering: true,
    theme: dark ? "dark" : "default",
    flowchart: { htmlLabels: false, useMaxWidth: true },
    sequence: { useMaxWidth: true },
  });
  let svg;
  try {
    ({ svg } = await mermaid.render(`cp-mermaid-${++diagrams}`, source));
  } catch (error) {
    // A picture from the web that is not there must not take the whole diagram away.
    if (!open) throw error;
    return diagram({ source, dark, open: false });
  }
  if (!/<svg/i.test(svg || "")) throw new Error("Mermaid produced no SVG");
  return svg;
}

async function drawDiagram(stage, job) {
  let svg;
  stage.style.cssText = "width:1000px;font-size:16px;background:var(--card-bg)";
  try {
    svg = await diagram(job);
  } catch {
    return { failed: true };
  } finally {
    // Mermaid leaves its own elements behind when it fails.
    document.querySelectorAll("body > :not(#stage):not(style)").forEach((element) => element.remove());
  }
  const { content } = host(stage, svg, VISUAL_CSS);
  const picture = content.querySelector("svg");
  const box = picture.viewBox.baseVal;
  const [width, height] = box?.width > 0 ? [box.width, box.height] : [picture.getBoundingClientRect().width, picture.getBoundingClientRect().height];
  picture.style.cssText += `;display:block;width:${width}px!important;max-width:none!important;height:${height}px`;
  stage.style.width = `${width}px`;
  await settle();
  return { page: [0, 0, width, height], figures: [{ pieces: [{ size: [width, height, 0], area: [0, 0, width, height] }] }], letters: letters(content), links: links(content) };
}
