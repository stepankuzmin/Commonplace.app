// Copies what the original's MCP server says about itself and its tools: node scripts/make-mcp-wire.mjs PATH-TO-RABBITHOLE
// Both variants are asked for, with and without AI images. A stand-in for Codex makes the images available.
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createRequire } from "node:module";
const original = process.argv[2];
const require = createRequire(`${original}/package.json`);
const { Client } = await import(require.resolve("@modelcontextprotocol/sdk/client/index.js"));
const { StdioClientTransport } = await import(require.resolve("@modelcontextprotocol/sdk/client/stdio.js"));
const home = mkdtempSync(join(tmpdir(), "rabbithole-wire-"));
const codex = join(home, "codex");
writeFileSync(codex, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
const wire = {};
for (const images of ["on", "off"]) {
  const folder = join(home, images);
  mkdirSync(folder);
  writeFileSync(join(folder, "preferences.json"), JSON.stringify({ version: 1, values: { "rh-ai-images": images } }));
  const env = { ...process.env, HOME: home, RABBITHOLE_DIR: folder, RABBITHOLE_NO_BROWSER: "1", RABBITHOLE_CODEX_BIN: codex };
  const client = new Client({ name: "wire", version: "1" });
  await client.connect(new StdioClientTransport({ command: "node", args: [`${original}/bin/rabbithole.js`, "mcp"], env, stderr: "ignore" }));
  wire[images] = { instructions: client.getInstructions(), tools: (await client.listTools()).tools };
  await client.close();
}
rmSync(home, { recursive: true });
writeFileSync(new URL("../src/mcp/wire.json", import.meta.url), `${JSON.stringify(wire, null, 1)}\n`);
