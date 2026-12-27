// Copies the prompts of the original, and records how it packs context, so that tests can compare:
//   node scripts/make-prompts.mjs PATH-TO-RABBITHOLE
import { writeFileSync } from "node:fs";
const original = process.argv[2];
const { buildAnswerMessages } = await import(`${original}/src/core/prompts/answering-v1.js`);
const { buildAuthorMessages, GENERATE_IMAGE_GUIDANCE_V1, AUTHORING_VOCABULARY_V1 } = await import(`${original}/src/core/prompts/authoring-v1.js`);
const { buildExplainerMessages } = await import(`${original}/src/core/prompts/explainer-v1.js`);
const { TRANSCRIBE_V1_RULES } = await import(`${original}/src/core/prompts/transcribe-v1.js`);
const { TitleSentinelParser } = await import(`${original}/src/web/provider/title-sentinel.js`);
const save = (name, text) => writeFileSync(`assets/prompts/${name}.txt`, text);
save("answer", buildAnswerMessages({})[0].content);
save("author", buildAuthorMessages({})[0].content);
save("explain", buildExplainerMessages({})[0].content);
save("transcribe", TRANSCRIBE_V1_RULES);
save("vocabulary", AUTHORING_VOCABULARY_V1);
save("images", GENERATE_IMAGE_GUIDANCE_V1);

const long = "word ".repeat(12000);
const note = (content, more = {}) => ({ note_id: "n", on_node_id: null, on_selected_text: null, content, created_at: null, ...more });
const base = { root_title: "Root", parent_id: "p", parent_title: "Parent", parent_markdown: "Parent *text*", ancestors: [], notes: [], selected_text: "", question: "Why?", lens: null, instruction: null, anchor: null };
const contexts = [
  base,
  { ...base, selected_text: " a passage ", question: "", lens: "eli5", instruction: "Explain like I'm five." },
  { ...base, lens: "custom", instruction: "Do it", anchor: { block: { block_id: "ab12", selected_text: "x" } } },
  { ...base, ancestors: [{ id: "r", title: "Root", markdown: long }, { id: "a", title: "", markdown: "b\n\nc" }], notes: [note("free   note\nhere"), note("on parent", { on_node_id: "p" }), note("by agent", { on_node_id: "r", author: "agent" }), note("quoted", { on_selected_text: "some " + long }), note("elsewhere", { on_node_id: "zz" })] },
  { ...base, parent_markdown: long + "end", notes: [note(long)] },
  { ...base, parent_markdown: long, notes: Array.from({ length: 300 }, (_, i) => note(`${i} ${long}`)), ancestors: Array.from({ length: 80 }, (_, i) => ({ id: `${i}`, title: `T${i} é漢👩`, markdown: long })) },
  { ...base, parent_markdown: "x", question: long, selected_text: long },
];
const chunkings = ["TITLE: A name\n\n\nText\n\nmore", "TITLE:   Spaced name  \nText", "No title here\nText", "TITLE: only a title", "", "TITLE: " + "long ".repeat(40) + "\nx", "x".repeat(300), "\nTITLE: late\ntext"];
const titles = chunkings.flatMap((text) => [1, 7, 1000].map((size) => {
  const parser = new TitleSentinelParser({ fallbackTitle: "Fallback" });
  let out = "";
  for (let i = 0; i < text.length; i += size) out += parser.push(text.slice(i, i + size));
  out += parser.finish();
  return { text, size, title: parser.title, out };
}));
// The long text appears hundreds of times, so the file has a short name for it.
writeFileSync("tests/fixtures/prompts.json", JSON.stringify({
  contexts: contexts.map((context) => ({ context, packed: buildAnswerMessages(context)[1].content })),
  titles,
  author: buildAuthorMessages({ title: "T", base_url: "https://a.b", kind: "pasted text", markdown: "a\r\nb " })[1].content,
  explain: buildExplainerMessages({ question: " What? " })[1].content,
}, null, 1).replaceAll(long, "<LONG>"));
