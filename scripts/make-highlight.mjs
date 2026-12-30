// Bundles the same grammars as the web viewer, from a checkout of the viewer's source with npm dependencies installed.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
const dir = resolve(process.argv[2]);
const require = createRequire(dir + "/package.json");
const source = readFileSync(dir + "/src/core/markdown-renderer.js", "utf8");
const grammar = source.split("\n").filter(line => line.includes('from "highlight.js/') || line.startsWith("hljs.registerLanguage("));
if (!grammar.length) throw Error("No grammars found");
require("esbuild").buildSync({
  stdin: { contents: grammar.join("\n") + `
    globalThis.tokens = function(language, text) {
      if (!hljs.getLanguage(language)) return null;
      const spans = [];
      function visit(node, scope) {
        if (typeof node === "string") spans.push([scope, node]);
        else for (const child of node.children) visit(child, node.scope || scope);
      }
      visit(hljs.highlight(text, {language, ignoreIllegals:true})._emitter.rootNode, "");
      return JSON.stringify(spans);
    };`, resolveDir: dir },
  banner: { js: "/*!\n" + readFileSync(dir + "/node_modules/highlight.js/LICENSE", "utf8") + "\n*/" },
  bundle: true, supported: { "template-literal": false }, minify: true, outfile: "assets/highlight.js",
});
