// A stand-in for an AI provider on this Mac. Usage: node provider.mjs ADDRESS_FILE LOG_FILE
// The question decides what happens: SLOW writes for a minute, FAIL is refused with HTTP 500, PICTURE answers with a picture from the web.
import { appendFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { setTimeout as pause } from "node:timers/promises";

const [addressFile, logFile] = process.argv.slice(2);
const models = [
  { id: "stand-in", name: "Stand-in", architecture: { input_modalities: ["text", "image"] }, pricing: { prompt: "0.000001", completion: "0.000002" } },
  { id: "stand-in-blind", name: "Stand-in without pictures", architecture: { input_modalities: ["text"] }, pricing: { prompt: "0", completion: "0" } },
];

const words = (content) => (typeof content === "string" ? content : content.map((part) => part.text ?? "[picture]").join("\n"));

function answer(question, title) {
  if (question.includes("PICTURE")) return `${title("A picture from the web")}Before the picture.\n\n![A square](https://example.com/square.png)\n\nAfter the picture.`;
  if (question.includes("SLOW")) return `${title("A slow answer")}${"One more slow sentence. ".repeat(600)}`;
  return `${title("Stand-in answer")}The stand-in answered this question.\n\nA second paragraph mentions the harbour.`;
}

const server = createServer(async (request, response) => {
  let body = "";
  for await (const part of request) body += part;
  const messages = body ? JSON.parse(body).messages ?? [] : [];
  const question = messages.length ? words(messages.at(-1).content) : "";
  appendFileSync(logFile, `${JSON.stringify({ method: request.method, url: request.url, question })}\n`);
  // Not every request asks for a title.
  const title = (text) => (messages.some((message) => words(message.content).includes("TITLE:")) ? `TITLE: ${text}\n\n` : "");
  const json = (status, value) => response.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify(value));
  if (request.url.endsWith("/models")) return json(200, { data: models });
  if (request.url.endsWith("/key")) return json(200, { data: { label: "Stand-in" } });
  if (!request.url.endsWith("/chat/completions")) return json(404, { error: { message: "The stand-in does not know this address" } });
  if (question.includes("FAIL")) return json(500, { error: { message: "The stand-in fails when it is asked to" } });
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  for (const part of answer(question, title).match(/[^]{1,24}/g)) {
    if (response.destroyed) return;
    response.write(`data: ${JSON.stringify({ choices: [{ delta: { content: part } }] })}\n\n`);
    await pause(question.includes("SLOW") ? 100 : 15);
  }
  response.end("data: [DONE]\n\n");
});
server.listen(0, "127.0.0.1", () => writeFileSync(addressFile, `http://127.0.0.1:${server.address().port}/v1`));
