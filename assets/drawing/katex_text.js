// The text of a formula as a page counts it, after "=". Nothing when KaTeX cannot read the formula.
(function (tex, mode) {
  try {
    const html = katex.renderToString(tex, { displayMode: mode === "display", throwOnError: false, strict: "ignore", trust: false });
    if (html.includes("katex-error")) return "";
    const letters = { "&lt;": "<", "&gt;": ">", "&quot;": '"', "&#x27;": "'", "&amp;": "&" };
    return "=" + html.replace(/<[^>]*>/g, "").replace(/&(?:lt|gt|quot|#x27|amp);/g, (code) => letters[code]);
  } catch {
    return "";
  }
})
