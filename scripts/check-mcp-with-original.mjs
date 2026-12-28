import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { scenes } from "./mcp-scenes.mjs";
const [original, app, work, only] = process.argv.slice(2);
const target = `${process.env.CARGO_TARGET_DIR ?? `${app}/target`}/debug`;

/** A running program that is spoken to in lines. */
function program(command, args, env) {
  const child = spawn(command, args, { env: { ...process.env, HOME: work, RABBITHOLE_CODEX_BIN: `${app}/tests/stubs/codex-images.mjs`, ...env }, stdio: ["pipe", "pipe", "pipe"] });
  const lines = [];
  const waiting = [];
  createInterface({ input: child.stdout }).on("line", (line) => (waiting.length ? waiting.shift()(line) : lines.push(line)));
  const log = [];
  createInterface({ input: child.stderr }).on("line", (line) => log.push(line));
  return {
    log,
    send: (line) => child.stdin.write(`${typeof line === "string" ? line : JSON.stringify(line)}\n`),
    next: () => (lines.length ? Promise.resolve(lines.shift()) : new Promise((resolve) => waiting.push(resolve))),
    end: () => new Promise((resolve) => (child.on("exit", resolve), child.stdin.end())),
  };
}

/** One side of the comparison: the MCP server, and a way to act as the person. */
const worlds = {
  original: async (folder) => {
    const start = (more) => program("node", [`${original}/bin/rabbithole.js`, "mcp"], { RABBITHOLE_DIR: folder, RABBITHOLE_NO_BROWSER: "1", ...more });
    const pages = new Map();
    const person = async (agent, event) => {
      const find = () => agent.log.map((line) => /listening at (http:\S+)/.exec(line)?.[1]).filter(Boolean).at(-1);
      while (!find()) await new Promise((resolve) => setTimeout(resolve, 20));
      const url = find();
      // A page that listens makes the canvas count as shown.
      if (!pages.has(url)) pages.set(url, await fetch(`${url}/sse`));
      const answer = await fetch(`${url}/events`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(event) });
      if (!answer.ok) throw new Error(await answer.text());
    };
    return { start, person, end: () => {} };
  },
  ours: async (folder) => {
    const env = { COMMONPLACE_APP_DIR: folder };
    const screen = program(`${target}/examples/app_without_window`, [], env);
    await screen.next();
    const start = (more) => program(`${target}/commonplace`, ["mcp"], { ...env, ...more });
    const act = (event) => (screen.send(event), screen.next());
    const person = async (_, event) => {
      while ((await act({ type: "look" })) === "null") await new Promise((resolve) => setTimeout(resolve, 20));
      await act(event);
    };
    return { start, person, end: screen.end };
  },
};

/** Gives ids and times the names of the order in which they appear. */
function plain(lines) {
  const names = new Map();
  const name = (id) => names.get(id) ?? (names.set(id, `<${names.size}>`), names.get(id));
  return lines.map((line) => line.replace(/\d{4}-\d\d-\d\dT[\d:.]+Z/g, "<time>").replace(/ id=[a-z0-9]{5}\b/g, " id=<block>").replace(/[^"\\]*\/(?:region|page)-[^"\\]*\.png/g, "<picture>").replace(/gen-[a-z0-9]{8}/g, "gen-<name>").replace(/elapsed_ms\\":\d+/g, "elapsed_ms").replace(/\b[0-9a-f]{8}\b/g, name));
}

async function play(world, scene, folder) {
  mkdirSync(folder, { recursive: true });
  const heard = [];
  const { start, person, end } = await worlds[world](folder);
  let agent = start();
  let number = 0;
  const pause = () => new Promise((resolve) => setTimeout(resolve, 60));
  const api = {
    folder,
    app,
    raw: (line) => agent.send(line),
    /** Starts a call. The result is heard later. */
    begin: async (name, args) => {
      agent.send({ jsonrpc: "2.0", id: ++number, method: "tools/call", params: { name, arguments: args } });
      await pause();
    },
    /** Hears the next line. */
    hear: async () => {
      const late = new Promise((resolve) => setTimeout(() => resolve("silence"), 4000));
      const line = await Promise.race([agent.next(), late]);
      heard.push(line);
      try {
        return JSON.parse(JSON.parse(line).result.content[0].text);
      } catch {
        return null;
      }
    },
    call: async (name, args) => (await api.begin(name, args), api.hear()),
    request: async (method, params) => (agent.send({ jsonrpc: "2.0", id: ++number, method, params }), api.hear()),
    person: async (event) => (await person(agent, event), pause()),
    /** Compares something else that the scene found out. */
    note: (value) => heard.push(JSON.stringify(value)),
    /** The original saves after a while. */
    rest: () => new Promise((resolve) => setTimeout(resolve, 700)),
    restart: async (env) => (await agent.end(), (agent = start(env))),
  };
  try {
    await scene(api);
  } catch (error) {
    console.log(`${world} said:`, heard.at(-1));
    throw error;
  } finally {
    await agent.end();
    await end();
  }
  return plain(heard);
}

let wrong = 0;
for (const [name, scene] of Object.entries(scenes)) {
  if (only && only !== name) continue;
  const [theirs, ours] = await Promise.all(["original", "ours"].map((world) => play(world, scene, `${work}/${name}-${world[1]}`)));
  const length = Math.max(theirs.length, ours.length);
  for (let line = 0; line < length; line += 1) {
    const [a, b] = [theirs[line] ?? "nothing", ours[line] ?? "nothing"].map((text) => text.replaceAll(`${name}-r`, name).replaceAll(`${name}-u`, name));
    if (a === b) continue;
    wrong += 1;
    const at = [...a].findIndex((letter, index) => letter !== b[index]);
    console.log(`${name}, message ${line + 1}, letter ${at}:\n  original: ${a.slice(Math.max(0, at - 60), at + 160)}\n  this app: ${b.slice(Math.max(0, at - 60), at + 160)}`);
  }
  writeFileSync(`${work}/${name}.json`, JSON.stringify({ theirs, ours }, null, 1));
  console.log(`${name}: ${length} messages`);
}
console.log(wrong ? `${wrong} messages differ.` : "The agent hears the same from this app and from the original.");
process.exitCode = wrong ? 1 : 0;
