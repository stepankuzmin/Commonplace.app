// Shows one diagram or page of HTML large and alive, by the rules of the original (src/ui/lightbox.js).
// It tells the app what happened: { close }, or { text, area } when words were selected.
const tell = (news) => webkit.messageHandlers.app.postMessage(JSON.stringify(news));
const CLOSE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>';

async function lightbox(job) {
  const page = document.documentElement;
  page.dataset.theme = job.dark ? "dark" : "light";
  page.classList.add("lightbox");
  const style = document.createElement("style");
  style.textContent = LIGHTBOX_CSS;
  document.head.append(style);
  document.getElementById("stage").remove();

  const overlay = document.createElement("div");
  overlay.className = "cp-lightbox";
  overlay.classList.toggle("visible", !document.hidden);
  const viewport = document.createElement("div");
  viewport.className = "cp-lightbox-viewport";
  const { content, root } = job.kind === "mermaid" ? await largeDiagram(job) : largePage(job);
  content.classList.add("cp-lightbox-content");
  viewport.append(content);
  const close = document.createElement("button");
  close.className = "cp-lightbox-close";
  close.setAttribute("aria-label", "Close");
  close.innerHTML = CLOSE;
  overlay.append(viewport, close);
  document.body.append(overlay);
  const fit = () => job.kind === "mermaid" && fitDiagram(content, viewport);
  fit();
  addEventListener("resize", fit);

  const state = { scale: 1, x: 0, y: 0 };
  const show = () => {
    content.style.setProperty("--cp-zoom", state.scale);
    content.style.setProperty("--cp-pan-x", `${Math.round(state.x)}px`);
    content.style.setProperty("--cp-pan-y", `${Math.round(state.y)}px`);
    overlay.classList.toggle("zoomed", state.scale > 1);
  };
  const inside = (event) => event.composedPath().includes(content);

  // The point under the pointer stays where it is.
  function zoomTo(scale, x, y) {
    const next = Math.max(0.25, Math.min(6, scale));
    if (next <= 1) {
      state.x = state.y = 0;
    } else {
      const box = content.getBoundingClientRect();
      const [cx, cy] = [box.left + box.width / 2 - state.x, box.top + box.height / 2 - state.y];
      const ratio = next / state.scale;
      state.x = x - cx - ratio * (x - cx - state.x);
      state.y = y - cy - ratio * (y - cy - state.y);
    }
    state.scale = next;
    show();
  }
  overlay.addEventListener("wheel", (event) => {
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? innerHeight : 1;
    const rate = event.ctrlKey ? 0.01 : 0.0015;
    zoomTo(state.scale * Math.max(0.8, Math.min(1.25, Math.exp(-event.deltaY * unit * rate))), event.clientX, event.clientY);
  }, { passive: false });
  // WebKit sends a pinch in its own events.
  let pinched = 1;
  addEventListener("gesturestart", (event) => {
    event.preventDefault();
    pinched = state.scale;
  });
  addEventListener("gesturechange", (event) => {
    event.preventDefault();
    zoomTo(pinched * event.scale, event.clientX, event.clientY);
  });

  let start = null;
  overlay.addEventListener("pointerdown", (event) => {
    if (event.button !== 0 || close.contains(event.target)) return;
    start = { x: event.clientX, y: event.clientY, ox: state.x, oy: state.y, inside: inside(event), pans: inside(event) && state.scale > 1 };
    if (start.pans) event.preventDefault();
  });
  addEventListener("pointermove", (event) => {
    if (!start?.pans) return;
    state.x = start.ox + event.clientX - start.x;
    state.y = start.oy + event.clientY - start.y;
    show();
  });
  addEventListener("pointerup", (event) => {
    const from = start;
    start = null;
    if (!from || from.pans) return;
    const moved = Math.hypot(event.clientX - from.x, event.clientY - from.y) >= 5;
    // A click beside the content closes it.
    if (!from.inside) return moved ? undefined : tell({ close: true });
    const words = selected(root);
    if (words && job.asks) tell(words);
  });
  overlay.addEventListener("dblclick", (event) => {
    if (!inside(event) || selected(root)) return;
    Object.assign(state, { scale: state.scale === 1 ? 2 : 1, x: 0, y: 0 });
    show();
  });
  close.addEventListener("click", () => tell({ close: true }));
  addEventListener("keydown", (event) => {
    if (event.key === "Escape") tell({ close: true });
  });
  show();
  overlay.tabIndex = -1;
  overlay.style.outline = "none";
  overlay.focus();
  return "{}";
}

/** The selected words and the box around them. */
function selected(root) {
  const selection = getSelection();
  const shadow = root.getRootNode();
  const ranges = selection.getComposedRanges ? selection.getComposedRanges({ shadowRoots: shadow.host ? [shadow] : [] }) : [];
  for (const { startContainer, startOffset, endContainer, endOffset } of ranges) {
    if (!root.contains(startContainer) || !root.contains(endContainer)) continue;
    const range = document.createRange();
    range.setStart(startContainer, startOffset);
    range.setEnd(endContainer, endOffset);
    const text = range.toString().trim();
    if (text) return { text, area: area(range.getBoundingClientRect()) };
  }
  return null;
}

function largePage(job) {
  const content = document.createElement("div");
  content.className = "cp-lightbox-show";
  const root = content.attachShadow({ mode: "open" });
  root.innerHTML = '<style></style><div class="cp-viz-frame"><div class="cp-viz-content"></div></div>';
  root.querySelector("style").textContent = VISUAL_CSS;
  const inner = root.querySelector(".cp-viz-content");
  inner.innerHTML = clean(job.source);
  if (!job.open) holdPlaces(inner);
  return { content, root: inner };
}

async function largeDiagram(job) {
  const holder = document.createElement("div");
  holder.innerHTML = clean(await diagram(job));
  const content = holder.querySelector("svg");
  for (const name of ["width", "height"]) content.removeAttribute(name);
  for (const name of ["width", "height", "max-width"]) content.style.removeProperty(name);
  content.setAttribute("preserveAspectRatio", "xMidYMid meet");
  content.classList.add("cp-lightbox-diagram");
  return { content, root: content };
}

function fitDiagram(content, viewport) {
  const box = content.viewBox?.baseVal;
  const aspect = box?.width > 0 && box?.height > 0 ? box.width / box.height : 1;
  const style = getComputedStyle(viewport);
  const [padX, padY] = [parseFloat(style.paddingLeft) + parseFloat(style.paddingRight), parseFloat(style.paddingTop) + parseFloat(style.paddingBottom)];
  let width = Math.max(1, Math.min(innerWidth * 0.96, innerWidth - 112) - padX);
  const most = Math.max(1, Math.min(innerHeight * 0.92, innerHeight - 32) - padY);
  if (width / aspect > most) width = most * aspect;
  viewport.style.width = `${width + padX}px`;
  viewport.style.height = `${width / aspect + padY}px`;
}
