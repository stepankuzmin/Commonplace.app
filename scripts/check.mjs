// Runs the checks in CONSTRAINTS.md on everything that differs from origin/main.
//   node scripts/check.mjs edit      after each edit, about a second
//   node scripts/check.mjs handoff   before an agent hands work back
//   node scripts/check.mjs push      before a push
//   node scripts/check.mjs ci        on GitHub, after a push
//   node scripts/check.mjs strength  on GitHub, every night
// Add --hook when a hook of Codex or Claude Code starts it. Exit codes: 0 passed, 1 failed (2 with --hook, which makes the agent continue).
// The limits, the allowed module links and the exceptions are read from CONSTRAINTS.md.
import { spawn, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

const stage = process.argv[2];
const hook = process.argv.includes("--hook");
if (!["edit", "handoff", "push", "ci", "strength"].includes(stage)) throw new Error("Say edit, handoff, push, ci or strength.");
const pushes = stage === "push" || stage === "ci";
process.chdir(join(import.meta.dirname, ".."));

const git = (...args) => execFileSync("git", args, { encoding: "utf8", maxBuffer: 1 << 28 });
const lines = (text) => text.split("\n").filter(Boolean);
const input = hook ? JSON.parse(readFileSync(0, "utf8")) : {};
if (hook) {
  // A hook with a fixed path checks the main folder while the agent works in a worktree.
  const worksIn = git("-C", input.cwd, "rev-parse", "--show-toplevel").trim();
  if (worksIn !== process.cwd()) {
    console.error(`The hook checks ${process.cwd()}, but the agent works in ${worksIn}. Let the hook command find its folder with git rev-parse --show-toplevel.`);
    process.exit(2);
  }
}
const base = git("merge-base", process.env.CHECK_BASE ?? "origin/main", "HEAD").trim();
const atBase = (file) => {
  try { return execFileSync("git", ["show", `${base}:${file}`], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }); } catch { return null; }
};

const problems = [];   // The agent must fix these.
const approvals = [];  // Only a person can accept these. They stop a push, not a handoff.
const notes = [];

// ---- CONSTRAINTS.md ----

const contract = readFileSync("CONSTRAINTS.md", "utf8");
const cells = (line) => line.split("|").slice(1, -1).map((cell) => cell.trim().replaceAll("`", ""));
const table = (text, heading) => {
  const section = text.split(/^## /m).find((part) => part.startsWith(heading + "\n")) ?? "";
  return section.split("\n").filter((line) => line.startsWith("|")).slice(2).map(cells);
};
const limit = (name) => {
  const row = table(contract, "Limits").find((row) => row[0] === name);
  const number = Number(row?.[1].match(/[\d.]+/)?.[0]);
  if (!Number.isFinite(number)) throw new Error(`CONSTRAINTS.md has no limit called "${name}".`);
  return number;
};
const today = new Date().toISOString().slice(0, 10);
const lastDay = new Date(Date.now() + 90 * 86400_000).toISOString().slice(0, 10);
const exceptions = table(contract, "Exceptions").map(([id, rule, path, , owner, expires]) => ({ id, rule, path, owner, expires }));
for (const one of exceptions) {
  if (!one.owner || !/^\d{4}-\d\d-\d\d$/.test(one.expires)) problems.push(`Exception ${one.id} needs an owner and an end date.`);
  else if (one.expires > lastDay) problems.push(`Exception ${one.id} ends more than 90 days from now.`);
  else if (one.expires < today) problems.push(`Exception ${one.id} ended on ${one.expires}.`);
}
const report = (rule, file, text) => {
  const allowed = exceptions.some((one) => one.rule === rule && one.path === file && one.owner && one.expires >= today);
  if (!allowed) problems.push(`${rule}: ${text}`);
};

// ---- The change ----

const tracked = git("diff", "--name-only", "--no-renames", base).split("\n").filter(Boolean);
const untracked = lines(git("ls-files", "--others", "--exclude-standard"));
const changed = [...new Set([...tracked, ...untracked])];
const present = changed.filter((file) => existsSync(file));
const rust = changed.filter((file) => file.endsWith(".rs"));
const compiled = changed.some((file) => /^(src|tests|bench|assets|examples)\/|^Cargo\.|^rust-toolchain/.test(file));

const added = [];
const removed = [];
let file = "";
let number = 0;
let header = false;
for (const line of git("diff", "--unified=0", "--no-renames", "--no-ext-diff", "--no-color", base).split("\n")) {
  const hunk = /^@@ -\S+ \+(\d+)/.exec(line);
  if (line.startsWith("diff ")) header = true;
  else if (hunk) { header = false; number = Number(hunk[1]); }
  else if (header && line.startsWith("--- a/")) file = line.slice(6).trimEnd();
  else if (header && line.startsWith("+++ b/")) file = line.slice(6).trimEnd();
  else if (!header && line.startsWith("+")) added.push({ file, number: number++, text: line.slice(1) });
  else if (!header && line.startsWith("-")) removed.push({ file, text: line.slice(1) });
}
for (const file of untracked.filter((file) => file.endsWith(".rs"))) {
  readFileSync(file, "utf8").split("\n").forEach((text, index) => added.push({ file, number: index + 1, text }));
}

// ---- Nobody lowers the bar ----

const forbidden = {
  "suppression": /#!?\[\s*(cfg_attr\(.*)?(allow|expect)\s*\(|gitleaks:allow|mutants::(skip|exclude_re)|coverage\(off\)|cfg\(coverage/,
  "stub": /\b(todo|unimplemented)!\s*[([{]|\b(TODO|FIXME)\b|panic!\(\s*"not (yet )?implemented/i,
  "skipped-test": /#\[\s*(cfg_attr\(.*)?ignore\b/,
};
for (const line of added.filter((line) => line.file.endsWith(".rs"))) {
  for (const [rule, pattern] of Object.entries(forbidden)) {
    if (pattern.test(line.text)) report(rule, line.file, `${line.file}:${line.number}`);
  }
}
for (const file of rust) {
  const fewer = (pattern) => removed.filter((line) => line.file === file && pattern.test(line.text)).length
    - added.filter((line) => line.file === file && pattern.test(line.text)).length;
  const tests = fewer(/#\[(gpui::)?test\b/);
  const asserts = fewer(/\bassert(_eq|_ne)?!/);
  if (tests > 0) report("removed-test", file, `${file} has ${tests} fewer tests`);
  else if (asserts > 0) report("removed-assertion", file, `${file} has ${asserts} fewer assertions`);
}

const before = atBase("CONSTRAINTS.md");
if (before !== null && before !== contract) {
  const now = contract.split("\n");
  const old = new Set(before.split("\n"));
  const direction = (text) => /at (least|most) ([\d.]+)/.exec(text ?? "");
  const tighter = (line) => {
    const [name, was] = cells(line);
    const match = now.filter((other) => other.startsWith("|")).map(cells).find((row) => row[0] === name);
    const [a, b] = [direction(was), direction(match?.[1])];
    return a && b && a[1] === b[1] && (a[1] === "least" ? +b[2] >= +a[2] : +b[2] <= +a[2]);
  };
  for (const line of old) {
    if (!line.trim() || now.includes(line) || /^\| *W\d+ *\|/.test(line) || (line.startsWith("|") && tighter(line))) continue;
    approvals.push(`CONSTRAINTS.md changes this line: ${line.slice(0, 120)}`);
  }
  for (const line of now.filter((line) => /^\| *W\d+ *\|/.test(line) && !old.has(line))) approvals.push(`New exception: ${line}`);
}
for (const file of ["scripts/check.mjs", "scripts/hooks/pre-push", ".github/workflows/ci.yml", ".github/workflows/nightly.yml", ".claude/settings.json", ".codex/hooks.json", "clippy.toml", ".clippy.toml"]) {
  if (changed.includes(file) && atBase(file) !== null) approvals.push(`${file} runs or configures the checks and has changed`);
}
for (const file of [".gitleaks.toml", ".gitleaksignore", "osv-scanner.toml", ".cargo/mutants.toml", "clippy.toml", ".clippy.toml"]) {
  if (untracked.includes(file) || (changed.includes(file) && atBase(file) === null)) approvals.push(`${file} is new and can switch off a check`);
}

// ---- Module links ----

const withoutTests = (text) => text.split(/^#\[cfg\(test\)\]\s*mod \w+\s*\{/m)[0];
const isTestFile = (file) => !file.startsWith("src/") || /(^|\/)tests(\.rs$|\/)/.test(file);
const library = readFileSync("src/lib.rs", "utf8").replace(/#\[cfg\(test\)\]\s*mod \w+/g, "");
const modules = new Set([...library.matchAll(/^(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]/gm)].map((match) => match[1]));
const allowed = new Map();
for (const [name, uses] of table(contract, "Module links")) {
  if (!modules.has(name) || allowed.has(name)) problems.push(`Unknown or duplicate module in CONSTRAINTS.md: ${name}`);
  allowed.set(name, new Set(uses === "nothing" ? [] : uses.split(",").map((one) => one.trim())));
}
for (const name of modules) {
  if (!allowed.has(name)) problems.push(`Missing module in CONSTRAINTS.md: ${name}`);
}
if (allowed.get("settings_sheet")?.has("canvas")) problems.push("The settings sheet must not import canvas.");
const imports = new Map([...modules].map((name) => [name, new Map()]));
for (const file of lines(git("ls-files", "--cached", "--others", "--exclude-standard", "src")).filter((file) => file.endsWith(".rs") && existsSync(file) && !isTestFile(file))) {
  const from = /^src\/(\w+)/.exec(file)[1];
  if (!modules.has(from)) continue;
  const moduleDepth = file.split("/").length - (file.endsWith("/mod.rs") ? 2 : 1);
  const text = withoutTests(readFileSync(file, "utf8"))
    .replace(/\/\/.*/g, "")
    .replace(/\s*::\s*/g, "::")
    .replace(/\b(?:super::)+/g, (path) => path === "super::".repeat(moduleDepth) ? "crate::" : path);
  const names = [...text.matchAll(/\bcrate::(\w+|\*)/g)].map((match) => match[1]);
  for (const group of text.matchAll(/\bcrate::\{/g)) {
    let depth = 1;
    let top = "";
    for (let at = group.index + group[0].length; depth > 0 && at < text.length; at++) {
      if (text[at] === "}") depth--;
      if (depth === 1) top += text[at];
      if (text[at] === "{") depth++;
    }
    names.push(...[...top.matchAll(/(?:^|,)\s*(\w+|\*)/g)].map((match) => match[1]));
  }
  for (const to of new Set(names)) {
    if (to === "*") report("module-link", file, `${file} imports every module`);
    if (!modules.has(to) || to === from) continue;
    const links = imports.get(from);
    if (!links.has(to)) links.set(to, []);
    links.get(to).push(file);
    if (!allowed.get(from)?.has(to)) report(`module-link:${to}`, file, `${file} uses ${to}, and ${from} may not`);
  }
}

for (const [from, links] of allowed) {
  for (const to of links) {
    if (!imports.get(from)?.has(to)) problems.push(`Remove the unused link from ${from} to ${to} in CONSTRAINTS.md`);
  }
}

// Start each cycle at its alphabetically first module so it has one name.
function checkCycles(path) {
  const first = path[0];
  for (const [next, files] of imports.get(path.at(-1))) {
    if (next === first) {
      const rule = `module-cycle:${path.join("/")}`;
      for (const file of files) report(rule, file, `${file} closes the cycle by importing ${first}`);
    } else if (next > first && !path.includes(next)) {
      checkCycles([...path, next]);
    }
  }
}
for (const name of modules) checkCycles([name]);

// ---- Glossary ----

const glossary = readFileSync("GLOSSARY.md", "utf8");
for (const [file, terms] of [
  ["src/book/mod.rs", ["Canvas", "Document"]],
  ["src/canvas/mod.rs", ["Canvas View"]],
]) {
  const source = readFileSync(file, "utf8");
  for (const term of terms) {
    const name = term.replaceAll(" ", "");
    if (!glossary.includes(`**${term}**:`) || !source.includes(`pub struct ${name} {`)) {
      problems.push(`Use ${name} in ${file} for ${term} in GLOSSARY.md`);
    }
  }
}
for (const file of ["src/book/tools.rs", "src/mcp/line.rs", "assets/prompts/agent.txt", "assets/prompts/tools.txt", "README.md"]) {
  const source = withoutTests(readFileSync(file, "utf8"));
  const old = source.match(/\b(?:open_book|rename_book|regenerate)\b|--book\b|"book\??"/);
  if (old) problems.push(`${file} uses ${old[0]}. Use canvas or rewrite as defined in GLOSSARY.md.`);
}

// ---- Tools ----

const run = (command, args, options = {}) => new Promise((resolve) => {
  const child = spawn(command, args, { stdio: [options.input ? "pipe" : "ignore", "pipe", "pipe"], ...options });
  let out = "";
  let err = "";
  child.stdout.on("data", (data) => (out += data));
  child.stderr.on("data", (data) => (err += data));
  if (options.input) child.stdin.end(options.input);
  child.on("error", (error) => resolve({ code: 127, out, err: `${command}: ${error.message}` }));
  child.on("close", (code) => resolve({ code, out, err }));
});
const tail = (text) => text.trim().split("\n").slice(-25).join("\n");

async function secrets() {
  const scans = pushes ? [["git", ".", `--log-opts=${base}..HEAD`]] : [];
  scans.push(...present.map((file) => ["dir", file]));
  for (let at = 0; at < scans.length; at += 8) {
    const results = await Promise.all(scans.slice(at, at + 8).map((scan) => run("gitleaks", [...scan, "--redact", "--no-banner", "--no-color"])));
    results.forEach((result, index) => { if (result.code !== 0) problems.push(`secrets: ${scans[at + index].join(" ")}\n${tail(result.err)}`); });
  }
}

async function packages() {
  const result = await run("osv-scanner", ["scan", "source", "--lockfile", "Cargo.lock", "--format", "json"]);
  if (![0, 1].includes(result.code)) return problems.push(`packages: osv-scanner did not run\n${tail(result.err)}`);
  for (const one of JSON.parse(result.out).results.flatMap((found) => found.packages)) {
    for (const group of one.groups ?? []) {
      const advisories = one.vulnerabilities.filter((advisory) => group.ids.includes(advisory.id));
      const notice = advisories.every((advisory) => advisory.affected?.some((item) => item.database_specific?.informational));
      // Many Rust advisories have no score. Those fail too, unless they only say that nobody maintains the package.
      if (group.max_severity ? Number(group.max_severity) >= 7 : !notice) {
        report("package", "Cargo.lock", `${one.package.name} ${one.package.version} has ${group.ids.join(", ")}`);
      }
    }
  }
}

async function clippy() {
  const result = await run("cargo", ["clippy", "--workspace", "--all-targets", "--all-features", "--locked", "--message-format=json"]);
  if (result.code !== 0) return problems.push(`clippy: the code does not compile\n${tail(result.err)}`);
  const warnings = new Set(lines(result.out).map((line) => JSON.parse(line)).filter((item) => item.reason === "compiler-message" && item.message.level === "warning").map((item) => item.message.rendered));
  notes.push(`Clippy warnings: ${warnings.size}`);
  if (warnings.size > limit("Clippy warnings")) {
    const touched = [...warnings].filter((text) => rust.some((file) => text.includes(file)));
    problems.push(`clippy: ${warnings.size} warnings, and the limit is ${limit("Clippy warnings")}. In changed files:\n${touched.join("\n").slice(0, 4000)}`);
  }
}

async function testsAndCoverage() {
  const result = await run("cargo", ["llvm-cov", "--workspace", "--locked", "--lcov", "--output-path", "target/lcov.info"]);
  if (result.code !== 0) return problems.push(`tests: a test failed or did not compile\n${tail(result.out + result.err)}`);
  const hits = new Map();
  let source = "";
  for (const line of readFileSync("target/lcov.info", "utf8").split("\n")) {
    if (line.startsWith("SF:")) source = line.slice(3).replace(process.cwd() + "/", "");
    const data = /^DA:(\d+),(\d+)/.exec(line);
    if (!data) continue;
    if (!hits.has(source)) hits.set(source, new Map());
    hits.get(source).set(Number(data[1]), Math.max(Number(data[2]), hits.get(source).get(Number(data[1])) ?? 0));
  }
  let all = 0;
  let covered = 0;
  const missed = [];
  let changedAll = 0;
  for (const [file, counts] of hits) {
    if (isTestFile(file) || !existsSync(file)) continue;
    const end = withoutTests(readFileSync(file, "utf8")).split("\n").length;
    const fresh = new Set(added.filter((line) => line.file === file).map((line) => line.number));
    for (const [line, count] of counts) {
      if (line >= end && end > 1) continue;
      all++;
      if (count > 0) covered++;
      if (!fresh.has(line)) continue;
      changedAll++;
      if (count === 0) missed.push(`${file}:${line}`);
    }
  }
  const project = (covered / all) * 100;
  notes.push(`Coverage of the app: ${project.toFixed(1)}%`);
  if (project < limit("Coverage of the app")) problems.push(`coverage: the tests run ${project.toFixed(2)}% of the app, and the limit is ${limit("Coverage of the app")}%`);
  if (changedAll === 0) return;
  const share = ((changedAll - missed.length) / changedAll) * 100;
  notes.push(`Coverage of changed lines: ${share.toFixed(0)}% of ${changedAll}`);
  if (share < limit("Coverage of changed lines")) problems.push(`coverage: the tests run ${share.toFixed(0)}% of the changed lines, and the limit is ${limit("Coverage of changed lines")}%. Not run:\n${missed.slice(0, 40).join("\n")}`);
}

// Works on a copy, because it edits the source. The broken code may not write to the home folder outside the copy. macOS runs ps only without these limits.
async function testStrength() {
  const copy = join(process.cwd(), "target/mutants/source");
  const out = join(process.cwd(), "target/mutants/result");
  mkdirSync(copy, { recursive: true });
  mkdirSync(out, { recursive: true });
  const files = lines(git("ls-files", "--cached", "--others", "--exclude-standard")).filter((file) => existsSync(file) && !/^\.(agents|claude|codex)\//.test(file));
  const sync = await run("rsync", ["-a", "--checksum", "--delete", "--files-from=-", ".", copy], { input: files.join("\n") });
  if (sync.code !== 0) return problems.push(`test strength: could not copy the source\n${tail(sync.err)}`);
  for (const file of lines(execFileSync("find", [".", "-name", "*.rs", "-not", "-path", "./target/*"], { cwd: copy, encoding: "utf8" }))) {
    if (!files.includes(file.slice(2))) rmSync(join(copy, file));
  }
  const patch = join(out, "change.diff");
  const untrackedPatch = await Promise.all(untracked.filter((file) => file.endsWith(".rs")).map((file) => run("git", ["diff", "--no-index", "--no-color", "/dev/null", file])));
  writeFileSync(patch, git("diff", "--no-renames", "--no-ext-diff", "--no-color", base, "--", "*.rs") + untrackedPatch.map((one) => one.out).join(""));
  if (!readFileSync(patch, "utf8").trim()) return;
  const common = ["mutants", "--in-diff", patch, "--workspace", "--colors", "never"];
  const listed = await run("cargo", [...common, "--list"], { cwd: copy });
  if (listed.code !== 0) return problems.push(`test strength: cargo-mutants did not run\n${tail(listed.err)}`);
  const total = lines(listed.out).length;
  if (total === 0) return;
  const parts = Math.max(1, Math.floor(total / limit("Breaks tried each night")));
  const data = mkdtempSync(join(tmpdir(), "commonplace-mutants-"));
  const profile = `(version 1)(allow default)(deny file-write* (subpath "${homedir()}"))(allow file-write* (subpath "${homedir()}/.cargo") (subpath "${process.cwd()}/target/mutants"))(allow process-exec* (with no-sandbox) (literal "/bin/ps"))`;
  const result = await run("sandbox-exec", ["-p", profile, "cargo", ...common, "--in-place", "--sharding", "round-robin", "--shard", `0/${parts}`, "-o", out], { cwd: copy, env: { ...process.env, COMMONPLACE_APP_DIR: data } });
  rmSync(data, { recursive: true });
  if (![0, 2, 3].includes(result.code)) return problems.push(`test strength: cargo-mutants did not finish\n${tail(result.out + result.err)}`);
  const list = (name) => lines(readFileSync(join(out, "mutants.out", `${name}.txt`), "utf8"));
  const [caught, missed, late] = [list("caught").length, list("missed"), list("timeout").length];
  const tried = caught + missed.length + late;
  if (tried === 0) return;
  const share = ((caught + late) / tried) * 100;
  notes.push(`Test strength: ${share.toFixed(0)}% of ${tried} breaks noticed, out of ${total} possible`);
  if (share < limit("Test strength")) problems.push(`test strength: the tests noticed ${share.toFixed(0)}% of ${tried} breaks, and the limit is ${limit("Test strength")}%. Not noticed:\n${missed.join("\n")}`);
}

// ---- Run ----

if (hook && stage === "handoff") {
  const waiting = input.background_tasks ?? [];
  if (waiting.length) process.exit(0); // The agent is waiting for its own work, not handing over.
}
const print = createHash("sha256").update(base + stage);
for (const file of present) print.update(file).update(lstatSync(file).isSymbolicLink() ? readlinkSync(file) : readFileSync(file)); // A link can point to a folder.
print.update(changed.filter((file) => !existsSync(file)).join("\n"));
const fingerprint = print.digest("hex");
const passed = `target/checks-passed-${stage}`;
const known = stage === "handoff" && existsSync(passed) && readFileSync(passed, "utf8") === fingerprint;

if (stage === "strength") await testStrength();
else if (!known) {
  await secrets();
  if (stage !== "edit" && compiled) {
    // One after the other: a few tests wait at most 5 seconds for an answer, and fail on a busy Mac.
    await clippy();
    await testsAndCoverage();
  }
  if (stage === "ci" || (stage !== "edit" && changed.includes("Cargo.lock"))) await packages();
}
const accepted = process.env.CONSTRAINTS_APPROVED === "1";
if (pushes && !accepted) problems.push(...approvals.map((text) => `needs a person's approval: ${text}`));
if (problems.length) {
  console.error(`The checks in CONSTRAINTS.md failed:\n\n${problems.join("\n\n")}\n\nFix the code. Do not weaken a check. If a rule should not apply, ask the user.`);
  process.exit(hook ? 2 : 1);
}
if (stage === "handoff") {
  mkdirSync("target", { recursive: true });
  writeFileSync(passed, fingerprint);
}
const asked = approvals.map((text) => `Needs your approval before a push: ${text}`);
if (hook) { if (stage === "handoff" && asked.length && !known) console.log(JSON.stringify({ systemMessage: asked.join("\n") })); }
else console.log([...notes, ...asked, "The checks passed."].join("\n"));
