// A stand-in for an AI provider on this Mac. Usage: node provider.mjs ADDRESS_FILE LOG_FILE
// The question decides what happens: SLOW writes for a minute, FAIL is refused with HTTP 500, PICTURE answers with a picture from the web,
// ADD puts a card and a connection on the canvas with a tool, WEB reads example.com, COMPACT suggests to bring a branch back into the card above it, and SERVER uses the
// last tool of the MCP servers with arguments for DeepWiki.
import { appendFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { setTimeout as pause } from "node:timers/promises";

const [addressFile, logFile] = process.argv.slice(2);
const models = [
  { id: "stand-in", name: "Stand-in", supported_parameters: ["tools"], architecture: { input_modalities: ["text", "image"] }, pricing: { prompt: "0.000001", completion: "0.000002" } },
  { id: "stand-in-blind", name: "Stand-in without pictures", supported_parameters: ["tools"], architecture: { input_modalities: ["text"] }, pricing: { prompt: "0", completion: "0" } },
  { id: "stand-in-talker", name: "Stand-in without tools", supported_parameters: [], architecture: { input_modalities: ["text"] }, pricing: { prompt: "0", completion: "0" } },
];

const words = (content) => (typeof content === "string" ? content : content.map((part) => part.text ?? "[picture]").join("\n"));

function answer(question, title) {
  if (question.includes("PICTURE")) return `${title("A picture from the web")}Before the picture.\n\n![A square](https://example.com/square.png)\n\nAfter the picture.`;
  if (question.includes("SLOW")) return `${title("A slow answer")}${"One more slow sentence. ".repeat(600)}`;
  return `${title("Stand-in answer")}The stand-in answered this question.\n\nA second paragraph mentions the harbour.`;
}

// The next tool that the stand-in uses for a question, or nothing when it has everything.
function nextCall(question, messages, tools) {
  const [, document, sourceId, canvas, revision] = /document (\S+), below document (\S+), in the canvas (\S+) at revision (\S+)\./.exec(words(messages[0].content)) ?? [];
  const results = messages.filter((message) => message.role === "tool").map((message) => JSON.parse(message.content));
  if (!document) return null;
  if (question.includes("ADD") && results.length === 0) {
    const actions = [{ op: "add", title: "From the model", text: "The model put this card here.", alias: "new" }, { op: "link", source: "new", target: sourceId, label: "about" }];
    return { name: "change", arguments: { canvas, revision, operation_id: `add-${document}`, actions } };
  }
  if (question.includes("WEB") && results.length === 0) return { name: "web_page", arguments: { url: "https://example.com" } };
  if (question.includes("SERVER") && results.length === 0) return { name: tools.at(-1).function.name, arguments: { repoName: "facebook/react" } };
  if (!question.includes("COMPACT") || results.length > 1) return null;
  if (results.length === 0) return { name: "read", arguments: { canvas, view: "ancestors", ids: [sourceId] } };
  const [target, source] = results[0].rows.slice(-2);
  return { name: "compact", arguments: { canvas, revision: results[0].revision, operation_id: `compact-${document}`, target: target.id, sources: [source.id], scope: "branch", text: "The harbour lies where the river **slows down**." } };
}

const server = createServer(async (request, response) => {
  let body = "";
  for await (const part of request) body += part;
  const { messages = [], tools = [] } = body ? JSON.parse(body) : {};
  const question = messages.length ? words(messages.findLast((message) => message.role === "user").content) : "";
  const tool = messages.at(-1)?.role === "tool" ? messages.at(-1).content : undefined;
  appendFileSync(logFile, `${JSON.stringify({ method: request.method, url: request.url, question, tool })}\n`);
  // Not every request asks for a title.
  const title = (text) => (messages.some((message) => words(message.content).includes("TITLE:")) ? `TITLE: ${text}\n\n` : "");
  const json = (status, value) => response.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify(value));
  if (request.url.endsWith("/models")) return json(200, { data: models });
  if (request.url.endsWith("/key")) return json(200, { data: { label: "Stand-in" } });
  if (!request.url.endsWith("/chat/completions")) return json(404, { error: { message: "The stand-in does not know this address" } });
  if (question.includes("FAIL")) return json(500, { error: { message: "The stand-in fails when it is asked to" } });
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  const next = nextCall(question, messages, tools);
  if (next) {
    const call = { index: 0, id: `call-${messages.length}`, type: "function", function: { name: next.name, arguments: JSON.stringify(next.arguments) } };
    response.write(`data: ${JSON.stringify({ choices: [{ delta: { tool_calls: [call] } }] })}\n\n`);
    return response.end("data: [DONE]\n\n");
  }
  for (const part of answer(question, title).match(/[^]{1,24}/g)) {
    if (response.destroyed) return;
    response.write(`data: ${JSON.stringify({ choices: [{ delta: { content: part } }] })}\n\n`);
    await pause(question.includes("SLOW") ? 100 : 15);
  }
  response.end("data: [DONE]\n\n");
});
server.listen(0, "127.0.0.1", () => writeFileSync(addressFile, `http://127.0.0.1:${server.address().port}/v1`));
