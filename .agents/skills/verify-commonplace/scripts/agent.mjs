// Acts as Claude Code or Codex: opens a document in the app, answers each question on it, and ends with the session.
// Usage: node agent.mjs BINARY LOG_FILE, with COMMONPLACE_APP_DIR set. `verify agent` does both.
import { spawn } from "node:child_process";
import { appendFileSync } from "node:fs";
import { createInterface } from "node:readline";

const [binary, logFile] = process.argv.slice(2);
const server = spawn(binary, ["mcp"], { stdio: ["pipe", "pipe", "inherit"] });
const waiting = new Map();
let last = 0;
const log = (direction, message) => appendFileSync(logFile, `${JSON.stringify({ direction, message })}\n`);

function call(method, params) {
  const message = { jsonrpc: "2.0", id: ++last, method, params };
  log("sent", message);
  server.stdin.write(`${JSON.stringify(message)}\n`);
  return new Promise((resolve) => waiting.set(last, resolve));
}

async function tool(name, args) {
  const reply = await call("tools/call", { name, arguments: args });
  const text = reply.result?.content?.[0]?.text ?? JSON.stringify(reply.error);
  if (reply.error || reply.result.isError) throw new Error(`${name}: ${text}`);
  return JSON.parse(text);
}

createInterface({ input: server.stdout }).on("line", (line) => {
  const message = JSON.parse(line);
  log("received", message);
  waiting.get(message.id)?.(message);
});

await call("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "1" } });
const { canvas } = await tool("open_canvas", { title: "From the agent", content: "# From the agent\n\nThe agent wrote about glaciers." });
let event = await tool("next_question", { canvas });
while (event.request) {
  console.log(`question: ${event.question}`);
  await tool("answer", { canvas, request: event.request, sequence: 0, text: "The agent answered this question.", final: true, title: "Agent answer" });
  event = await tool("next_question", { canvas });
}
console.log(`end: ${JSON.stringify(event)}`);
server.stdin.end();
