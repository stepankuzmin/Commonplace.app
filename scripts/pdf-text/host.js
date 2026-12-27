// The few things of a browser that pdf.js needs to read text. JavaScriptCore on its own has none of them.
const jobs = [];
/** Runs what waits, and says how much that was. */
globalThis.runJobs = () => {
  const now = jobs.splice(0);
  for (const job of now) job();
  return now.length;
};
globalThis.setTimeout = (job) => jobs.push(job);
globalThis.clearTimeout = () => {};
globalThis.console ??= { log() {}, warn() {}, error() {} };
globalThis.URL ??= class URL {
  constructor() {
    throw new TypeError("Reading text needs no addresses.");
  }
};
globalThis.structuredClone ??= function copy(value) {
  if (!value || typeof value !== "object") return value;
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer) return value.slice();
  if (value instanceof Map) return new Map([...value].map(([key, item]) => [key, copy(item)]));
  if (value instanceof Set) return new Set([...value].map(copy));
  if (Array.isArray(value)) return value.map(copy);
  if (value instanceof Error) return value;
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, copy(item)]));
};
globalThis.TextDecoder ??= class TextDecoder {
  constructor(encoding = "utf-8", { fatal = false } = {}) {
    Object.assign(this, { encoding, fatal });
  }
  decode(bytes) {
    if (this.encoding !== "utf-8") {
      const [high, low] = this.encoding === "utf-16be" ? [0, 1] : [1, 0];
      if (bytes.length % 2 && this.fatal) throw new TypeError("Odd length.");
      let text = "";
      for (let at = 0; at + 1 < bytes.length; at += 2) text += String.fromCharCode((bytes[at + high] << 8) | bytes[at + low]);
      return text.replace(/^\ufeff/, "");
    }
    let coded = "";
    for (const byte of bytes) coded += `%${byte.toString(16).padStart(2, "0")}`;
    return decodeURIComponent(coded).replace(/^\ufeff/, "");
  }
};
// It never asks the sender to wait, because one page fits into memory.
globalThis.ReadableStream ??= class ReadableStream {
  constructor(source) {
    const chunks = [];
    let wake = () => {};
    let end = null;
    const finish = (reason) => {
      end ??= reason;
      wake();
    };
    const control = { desiredSize: 1, enqueue: (chunk) => (chunks.push(chunk), wake()), close: () => finish({}), error: (error) => finish({ error }) };
    source.start?.(control);
    this.getReader = () => ({
      async read() {
        while (!chunks.length && !end) {
          const woken = new Promise((resolve) => (wake = resolve));
          source.pull?.(control);
          await woken;
        }
        if (chunks.length) return { value: chunks.shift(), done: false };
        if (end.error) throw end.error;
        return { value: undefined, done: true };
      },
      cancel: async (reason) => source.cancel?.(reason),
    });
  }
};
