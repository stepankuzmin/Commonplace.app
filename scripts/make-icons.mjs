// Writes the original's icons as SVG files.
import { writeFileSync, mkdirSync } from "node:fs";
const [source, out] = process.argv.slice(2);
const { iconSvg } = await import(source + "/src/core/html/icons.js");
mkdirSync(out, { recursive: true });
for (const name of ["bunny","zoom-out","zoom-in","tidy","share","theme","settings","search","close","more","expand","contract","collapse","restore","fold-self","fold-branch","fold-children","area-select","file-text","question","file","paste","link","plus","delete","eye","eye-off","chevron","copy","trail","download","package","rename","pin","pin-active","locate","check","info","rail","new"]) {
  writeFileSync(`${out}/${name}.svg`, iconSvg(name).replace("<svg", '<svg xmlns="http://www.w3.org/2000/svg"').replace(/ focusable="false" aria-hidden="true"/, "").replaceAll("currentColor", "#000") + "\n");
}
