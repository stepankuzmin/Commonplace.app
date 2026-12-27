// What an agent and a person do together. `check-mcp-with-original.mjs` plays each scene with both apps.
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";

const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=", "base64");
const client = { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "scene", version: "1" } };
const ask = (node_id, parent_id, question, more = {}) => ({ type: "branch_request", node_id, parent_id, question, branch_type: "followup", position: { x: 0, y: 0 }, ...more });
const note = (id, parent_id, markdown, more = {}) => ({ type: "node_create", id, parent_id, markdown, title: "Note", position: { x: 0, y: 0 }, origin: { kind: "note", ...more } });

/** Opens a document and asks the first question. Returns its event and the id of the first document. */
async function opened(play, content = "# Trees\n\nTrees grow.", question = "Why?") {
  await play.begin("open_rabbithole", { title: "Trees", content });
  await play.person(ask("first", play.root ?? null, question));
  return play.hear();
}

export const scenes = {
  protocol: async ({ request, raw, hear }) => {
    await request("ping");
    await request("initialize", client);
    await request("initialize", { ...client, protocolVersion: "1999-01-01" });
    await request("initialize", { protocolVersion: "2025-11-25" });
    raw({ jsonrpc: "2.0", method: "notifications/initialized" });
    await request("tools/list", {});
    for (const method of ["resources/list", "prompts/list", "nope"]) await request(method, {});
    for (const params of [{}, undefined, { name: 3 }, { name: "list_rabbitholes", arguments: 3 }]) await request("tools/call", params);
    for (const line of ["{nope", '{"jsonrpc":"2.0","id":99}', "[]"]) raw(line);
    raw({ jsonrpc: "2.0", id: "text", method: "ping" });
    await hear();
  },

  refusals: async ({ request, folder }) => {
    const wrong = {
      nope: [{}],
      generate_image: [{ session_id: "s", request_id: "r", prompt: "p" }],
      list_rabbitholes: [undefined, {}, { limit: "abc", query: "x", extra: 1 }, { limit: null }, { query: 3 }, { query: "x".repeat(2001) }],
      read_rabbithole: [
        undefined, {}, { hole_id: null }, { hole_id: "x".repeat(201), node_ids: "a", notes: "yes" }, { hole_id: "a", node_ids: Array(21).fill("a") },
        { hole_id: "a", node_ids: ["a", 3, {}] }, { hole_id: "abc" }, { hole_id: "  " }, { hole_id: "../x" },
      ],
      open_rabbithole: [
        {}, { title: "T" }, { title: "T", content: "x", base_url: "ftp://x" }, { title: "T", content: "x", base_url: "zz" }, { title: "T", content: "x", base_url: "https://a:b@c.d" },
        { title: "T", content: "x", assets: [{ name: "A.png", file_path: "/x" }] }, { title: "T", content: "x", assets: [{ name: "a.png" }] },
        { title: "T", content: "x", assets: [{ name: "a.png", file_path: "/nope" }] }, { title: "T", content: "x", assets: [{ name: "a.png", file_path: "/" }] },
        { title: "T", content: "x", assets: [{ name: "a.png", file_path: "" }] }, { title: "T", content: "x", assets: [3] },
        { title: "T", content: "x", assets: Array(51).fill({ name: "a.png", file_path: "/" }) }, { title: "T", file_path: "/nope/x.md" }, { title: "T", file_path: "/usr" },
        { hole_id: "gone" }, { hole_id: "../gone" }, { file_path: "/nope.pdf" }, { title: "T", content: "x", focus: 1 }, { title: 3, content: ["x"] },
      ],
      answer_branch: [
        {}, { session_id: "s", request_id: "r" }, { session_id: "s", request_id: "r", content: "x" }, { session_id: "s", request_id: "r", delegated: true, title: "x" },
        { session_id: "''", request_id: "r" }, { session_id: "s", request_id: " " }, { session_id: "s", request_id: "r", content: "x", base_url: "zz" }, { session_id: "s", request_id: "r", delegated: true },
      ],
      send_to_rabbithole: [
        { hole_id: "s", operation_id: "r", content: " " }, { hole_id: "s", operation_id: "r", content: "x", kind: "zz" }, { hole_id: "s", operation_id: "r", content: "x" },
        { hole_id: "s", operation_id: "r", content: "x", kind: 5 }, { hole_id: "s", operation_id: "", content: "x" }, { hole_id: "", operation_id: "r", content: "x" },
      ],
    };
    for (const [name, calls] of Object.entries(wrong)) for (const args of calls) await request("tools/call", { name, arguments: args });
    writeFileSync(`${folder}/broken.json`, JSON.stringify({ schema_version: 3 }));
    writeFileSync(`${folder}/empty.json`, "{}");
    for (const hole_id of ["broken", "empty"]) for (const name of ["open_rabbithole", "read_rabbithole"]) await request("tools/call", { name, arguments: { hole_id } });
  },

  answers: async (play) => {
    const first = await opened(play);
    const session_id = first.session_id;
    const root = first.parent_node_id;
    const part = (content, more = {}) => play.call("answer_branch", { session_id, request_id: first.request_id, content, partial: true, ...more });
    await part("Because ");
    await play.person(ask("second", root, "Which?", { lens: "explain", instruction: "Short.", selected_text: " grow ", anchor: { offset_start: 9, offset_end: 13 }, branch_type: "selection" }));
    await part("of ", { base_url: "https://example.com/docs/" });
    const second = await play.call("answer_branch", { session_id: `'${session_id}'`, request_id: ` ${first.request_id}`, title: "Light", content: "Because of light." });
    await play.call("answer_branch", { session_id, request_id: first.request_id, content: "again" });
    await play.call("answer_branch", { session_id, request_id: "nope", content: "x" });
    await play.call("answer_branch", { session_id, request_id: "nope", delegated: true });
    // Calling for the next question before the answer gives the same question again.
    await play.call("open_rabbithole", { hole_id: first.hole_id });
    await play.begin("answer_branch", { session_id, request_id: second.request_id, content: "Oaks." });
    await play.person(ask("third", "first", "And?", { anchor: { block: { block_id: "ab12", selected_text: "node" } } }));
    const third = await play.hear();
    await play.begin("answer_branch", { session_id, request_id: third.request_id, title: " ", content: "" });
    await play.call("open_rabbithole", { hole_id: first.hole_id });
    await play.call("read_rabbithole", { hole_id: first.hole_id, node_ids: ["first", "second", "third"] });
    await play.person(ask("canvas", null, "All of it?"));
    await play.hear();
    await play.person({ type: "done" });
    await play.call("answer_branch", { session_id, request_id: third.request_id, content: "late" });
    await play.call("list_rabbitholes", { query: "tree", limit: 1 });
  },

  notes: async (play) => {
    await play.begin("open_rabbithole", { title: "Trees", content: "Trees grow." });
    await play.rest();
    const { holes } = await play.call("list_rabbitholes", {});
    const { map } = await play.call("read_rabbithole", { hole_id: holes[0].hole_id });
    const root = map.nodes[0].id;
    await play.person(note("n1", root, "A note   with\n\nlines and quite a lot of text, so that the preview has to be cut 🌳"));
    await play.person(note("n2", null, "On the canvas"));
    await play.person(note("n3", root, "On a word", { selected_text: "grow", anchor: { offset_start: 6, offset_end: 10 } }));
    await play.person(ask("first", root, "Why?"));
    const first = await play.hear();
    await play.person({ type: "node_update", node_id: "n2", title: "Note", markdown: "Changed" });
    await play.person(note("n4", "first", "About the answer"));
    await play.person(ask("reply", "n1", "What do you say?"));
    const reply = await play.call("answer_branch", { session_id: first.session_id, request_id: first.request_id, title: "Light", content: "Light." });
    await play.call("read_rabbithole", { hole_id: first.hole_id, thread_of: "reply", node_ids: ["n1", "first"], notes: true });
    await play.begin("answer_branch", { session_id: first.session_id, request_id: reply.request_id, title: "Yes", content: "Yes." });
    await play.person(note("n5", "reply", "New at the end"));
    await play.person({ type: "done" });
    await play.hear();
  },

  delegation: async (play) => {
    const first = await opened(play);
    const answer = (request_id, more) => play.call("answer_branch", { session_id: first.session_id, request_id, ...more });
    await answer(first.request_id, { delegated: true });
    await play.begin("open_rabbithole", { hole_id: first.hole_id });
    await answer(first.request_id, { delegated: false });
    await play.hear();
    await answer(first.request_id, { delegated: true });
    await play.begin("open_rabbithole", { hole_id: first.hole_id });
    await play.person(ask("second", first.parent_node_id, "How?"));
    const second = await play.hear();
    await answer(first.request_id, { content: "From a ", partial: true });
    await answer(first.request_id, { title: "Done", content: "helper." });
    await answer(first.request_id, { delegated: true });
    await answer(second.request_id, { delegated: true });
    await play.person({ type: "delete_node", node_id: "second" });
    await answer(second.request_id, { content: "x", partial: true });
    await answer(second.request_id, { content: "x", title: "X" });
    await play.person(ask("third", "first", "Did the helper say so?"));
    const third = await play.call("open_rabbithole", { hole_id: first.hole_id });
    await play.person({ type: "delete_node", node_id: "third" });
    await answer(third.request_id, { content: "x", partial: true });
    await play.begin("answer_branch", { session_id: first.session_id, request_id: third.request_id, content: "x", title: "X" });
    await play.person(ask("fourth", "first", "Next"));
    await play.hear();
  },

  returning: async (play) => {
    const first = await opened(play, `# Long\n\n${"Trees grow. ".repeat(2500)}`);
    await play.call("answer_branch", { session_id: first.session_id, request_id: first.request_id, content: "Half", partial: true });
    await play.person(ask("second", first.parent_node_id, "Later?"));
    await play.person(note("n1", first.parent_node_id, "Kept"));
    await play.restart();
    const saved = await play.call("open_rabbithole", { hole_id: first.hole_id });
    const next = await play.call("answer_branch", { session_id: saved.session_id, request_id: saved.request_id, title: "Short", content: "Short." });
    await play.call("read_rabbithole", { hole_id: first.hole_id, node_ids: [first.parent_node_id] });
    await play.begin("answer_branch", { session_id: next.session_id, request_id: next.request_id, title: "S", content: "S" });
    await play.person(ask("third", "first", "More?"));
    await play.hear();
  },

  publishing: async (play) => {
    const first = await opened(play);
    const publish = (operation_id, more) => play.call("send_to_rabbithole", { hole_id: first.hole_id, operation_id, content: " Text. ", ...more });
    const leaf = await publish("a", { title: "Leaf", parent_node_id: first.parent_node_id });
    await publish("a", { title: "Other" });
    await publish("b", { kind: "note", parent_node_id: leaf.node_id });
    await publish("c", { kind: "note" });
    await publish("d", { parent_node_id: "nope" });
    await play.person(ask("under", leaf.node_id, "More?"));
    await play.call("answer_branch", { session_id: first.session_id, request_id: first.request_id, title: "A", content: "A" });
    await play.restart();
    await publish("a");
    await publish("e", { title: "" });
    await play.call("read_rabbithole", { hole_id: first.hole_id, thread_of: leaf.node_id, notes: true });
  },

  files: async (play) => {
    const { folder } = play;
    writeFileSync(`${folder}/tree.png`, png);
    writeFileSync(`${folder}/page.md`, "---\nurl: https://example.com/page\n---\n# Page\n\n```mermaid\ngraph TD\n```\n");
    const file = (name) => ({ name, file_path: `${folder}/tree.png` });
    await play.begin("open_rabbithole", { title: "Page", file_path: `${folder}/page.md`, assets: [file("one.png"), file("paste-1.png")] });
    await play.person(ask("first", null, "", { attachment_assets: ["paste-1.png", "gone.png"] }));
    const first = await play.hear();
    const next = { session_id: first.session_id, request_id: first.request_id };
    await play.call("answer_branch", { ...next, content: "![a](asset:two.png)", partial: true, assets: [file("two.png")] });
    await play.call("answer_branch", { ...next, content: "x", assets: [file("Two.png")] });
    await play.call("answer_branch", { ...next, request_id: "nope", content: "x", assets: [file("three.png")] });
    await play.begin("answer_branch", { ...next, title: "Picture", content: "", assets: [file("one.png")] });
    await play.person(ask("second", "first", "Bigger?"));
    await play.hear();
  },

  pages: async (play) => {
    const file_path = `${play.folder}/tree_guide.pdf`;
    copyFileSync(`${play.app}/tests/fixtures/pdfs/mixed.pdf`, file_path);
    const source_sha256 = createHash("sha256").update(readFileSync(file_path)).digest("hex");
    const pdf = { version: 2, source_sha256, kind: "text", fragments: [{ page: 1, quads: [[[20, 20], [120, 20], [120, 60], [20, 60]]] }] };
    await play.begin("open_rabbithole", { file_path, title: "Tree guide" });
    await play.person(ask("first", null, "Whole?"));
    const first = await play.hear();
    const answer = (event, title) => play.begin("answer_branch", { session_id: event.session_id, request_id: event.request_id, title, content: title });
    await answer(first, "One");
    await play.person(ask("second", first.parent_node_id, "This?", { request_id: "aaaaaaa2", selected_text: "tree", branch_type: "selection", anchor: { offset_start: 0, offset_end: 0, pdf } }));
    const second = await play.hear();
    const size = readFileSync(second.region.image_path).subarray(16, 24);
    play.note([size.readUInt32BE(0), size.readUInt32BE(4)]);
    await answer(second, "Two");
    await play.person(ask("third", "second", "Still there?"));
    const third = await play.hear();
    play.note([existsSync(second.region.image_path), existsSync(third.region.image_path)]);
    await play.restart();
    await play.call("open_rabbithole", { hole_id: first.hole_id });
    await play.call("read_rabbithole", { hole_id: first.hole_id, node_ids: [first.parent_node_id] });
  },

  texts: async (play) => {
    const file_path = `${play.folder}/tree_guide.pdf`;
    copyFileSync(`${play.app}/tests/fixtures/pdfs/mixed.pdf`, file_path);
    await play.begin("open_rabbithole", { file_path });
    await play.person({ type: "view_state", state: {} });
    await play.rest();
    const { holes } = await play.call("list_rabbitholes", {});
    const { hole_id } = holes[0];
    const { map } = await play.call("read_rabbithole", { hole_id });
    const node_id = map.nodes[0].id;
    const convert = () => play.person({ type: "convert_pdf", node_id });
    const read = () => play.call("read_rabbithole", { hole_id, node_ids: [node_id] });
    await convert();
    const first = await play.hear();
    play.note(first.pages.map((page) => [20, 16].map((at) => readFileSync(page.image_path).readUInt32BE(at))));
    const answer = (event, more) => play.call("answer_branch", { session_id: event.session_id, request_id: event.request_id, ...more });
    await answer(first, { delegated: true });
    await answer(first, { content: "# Guide\n\n", partial: true });
    // The call for the next event gives the same request again, because there is no answer yet.
    await play.begin("open_rabbithole", { hole_id });
    await play.person({ type: "convert_cancel", node_id });
    await read();
    await convert();
    const second = await play.hear();
    await answer(second, { content: "# Guide\n\n", partial: true });
    await play.begin("answer_branch", { session_id: second.session_id, request_id: second.request_id, content: "![Tree](figure:page-001:0.1,0.1,0.5,0.5)\n\n![Lost](figure:page-099:0,0,1,1)\n\nEnd.", title: "Ignored" });
    await play.rest();
    await read();
    await play.person(ask("first", node_id, "What is it?"));
    await play.hear();
  },

  waiting_text: async (play) => {
    const file_path = `${play.folder}/tree_guide.pdf`;
    copyFileSync(`${play.app}/tests/fixtures/pdfs/mixed.pdf`, file_path);
    await play.begin("open_rabbithole", { file_path });
    await play.person({ type: "view_state", state: {} });
    await play.rest();
    const { holes } = await play.call("list_rabbitholes", {});
    const { hole_id } = holes[0];
    const { map } = await play.call("read_rabbithole", { hole_id });
    const node_id = map.nodes[0].id;
    await play.person({ type: "convert_pdf", node_id });
    await play.hear();
    await play.restart();
    const again = await play.call("open_rabbithole", { hole_id });
    await play.call("answer_branch", { session_id: again.session_id, request_id: again.request_id, content: "Half", partial: true });
    await play.restart();
    await play.call("read_rabbithole", { hole_id, node_ids: [node_id] });
  },

  images: async (play) => {
    writeFileSync(`${play.folder}/preferences.json`, JSON.stringify({ version: 1, values: { "rh-ai-images": "on" } }));
    await play.restart();
    await play.request("initialize", client);
    await play.request("tools/list", {});
    const first = await opened(play);
    const draw = (more, request_id = first.request_id) => play.call("generate_image", { session_id: first.session_id, request_id, prompt: "A labelled tree. Keep it v1.2 clear!", ...more });
    const tree = await draw({ aspect: "landscape", caption: "The tree" });
    await draw({ edit_of: tree.asset });
    await draw({ reference: tree.asset, prompt: "No end" });
    await draw({ edit_of: "gen-nothing.png" });
    await draw({ reference: "../../secret.png" });
    await draw({ reference: "/etc/passwd" });
    await draw({ reference: tree.asset, edit_of: tree.asset });
    await draw({ aspect: "round" });
    await draw({}, "nope");
    await draw({ prompt: "x".repeat(4001) });
    for (const [FAKE_CODEX_IMAGE_MODE, more] of [["login_text"], ["signed_out"], ["turn_failed_auth"], ["quota"], ["nopng"], ["hang", { RABBITHOLE_IMAGE_DEADLINE_MS: "300" }]]) {
      await play.restart({ FAKE_CODEX_IMAGE_MODE, ...more });
      const again = await play.call("open_rabbithole", { hole_id: first.hole_id });
      await play.call("generate_image", { session_id: again.session_id, request_id: again.request_id, prompt: "A tree" });
    }
    await play.restart({ FAKE_CODEX_IMAGE_MODE: "hang" });
    const last = await play.call("open_rabbithole", { hole_id: first.hole_id });
    await play.begin("generate_image", { session_id: last.session_id, request_id: last.request_id, prompt: "A tree" });
    await play.person({ type: "done" });
    await play.hear();
    await play.call("generate_image", { session_id: last.session_id, request_id: last.request_id, prompt: "A tree" });
  },

  cancelling: async (play) => {
    await play.begin("open_rabbithole", { title: "Trees", content: "Trees grow." });
    play.raw({ jsonrpc: "2.0", method: "notifications/cancelled", params: { requestId: 1, reason: "x" } });
    await play.rest();
    const { holes } = await play.call("list_rabbitholes", {});
    await play.person(ask("first", null, "Heard?"));
    const first = await play.call("open_rabbithole", { hole_id: holes[0].hole_id, focus: false });
    await play.begin("answer_branch", { session_id: first.session_id, request_id: first.request_id, title: "Yes", content: "Yes." });
    await play.begin("open_rabbithole", { hole_id: holes[0].hole_id });
    await play.hear();
  },
};
