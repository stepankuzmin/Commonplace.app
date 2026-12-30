// Bundles pdf.js and the web viewer's reading of PDFs, from a checkout of the viewer's source with npm dependencies installed:
//   node scripts/make-pdf-text.mjs PATH-TO-CHECKOUT
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
const dir = resolve(process.argv[2]);
const pdfjs = `${dir}/node_modules/pdfjs-dist`;
const view = readFileSync(`${dir}/src/ui/pdf-view.js`, "utf8");
const taken = (name) => new RegExp(`^function ${name}\\([\\s\\S]*?^}`, "m").exec(view)[0];
const require = createRequire(`${dir}/package.json`);
await require("esbuild").build({
  entryPoints: ["scripts/pdf-text/main.js"],
  plugins: [{
    name: "viewer",
    setup(build) {
      build.onResolve({ filter: /^pdfjs-dist\// }, ({ path }) => ({ path: `${dir}/node_modules/${path}` }));
      build.onResolve({ filter: /^viewer\// }, ({ path }) => ({ path: dir + path.slice("viewer".length) }));
      build.onResolve({ filter: /^viewer-metrics$/ }, ({ path }) => ({ path, namespace: "metrics" }));
      // The last lines wait for the module and name its parts again. A plain script cannot wait, so `open` does.
      build.onLoad({ filter: /build\/pdf\.mjs$/ }, ({ path }) => ({ contents: readFileSync(path, "utf8").replace(/__webpack_exports__ = globalThis\.pdfjsLib = await[\s\S]*/, "globalThis.pdfjsLibPromise = __webpack_exports__;") }));
      build.onLoad({ filter: /./, namespace: "metrics" }, () => ({ contents: `export ${taken("exactTextItemMetrics")}\n${taken("glyphBoundaryMetrics")}\n${taken("compactText")}` }));
    },
  }],
  external: ["canvas", "fs", "http", "https", "url", "path2d-polyfill"],
  banner: { js: "/*! pdf.js, Copyright Mozilla Foundation, Apache License 2.0 (http://www.apache.org/licenses/LICENSE-2.0) */" },
  bundle: true, format: "iife", minify: true, legalComments: "none", target: "safari17", define: { "import.meta.url": '""' }, outfile: "assets/pdf/text.js",
});
// The character maps of Asian fonts, and the two fonts whose letters pdf.js cannot guess.
const files = {};
for (const name of readdirSync(`${pdfjs}/cmaps`)) if (name.endsWith(".bcmap")) files[name] = readFileSync(`${pdfjs}/cmaps/${name}`).toString("base64");
for (const name of ["FoxitSymbol.pfb", "FoxitDingbats.pfb"]) files[name] = readFileSync(`${pdfjs}/standard_fonts/${name}`).toString("base64");
writeFileSync("assets/pdf/maps.json", JSON.stringify(files));
