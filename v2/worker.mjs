import { chromium } from "playwright";
import { createInterface } from "node:readline";
import { scenario } from "./scenario.mjs";
const input = createInterface({ input: process.stdin });
const lines = input[Symbol.asyncIterator]();
let browser, source;
async function execute(options, single = false) {
  const { id } = options;
  const channel = options.browser ?? "msedge";
  if (!["msedge", "chrome", "chromium"].includes(channel))
    throw Error("invalid browser source");
  const key = channel + ":" + !!options.headed;
  if (browser && key !== source) {
    await browser.close();
    browser = undefined;
  }
  source = key;
  browser ??= await chromium.launch({
    channel: channel === "chromium" ? undefined : channel,
    headless: !options.headed,
    timeout: 10000,
  });
  const progress =
    !single && options.progress === true
      ? (phase) => console.log(JSON.stringify({ progress: id, phase }))
      : undefined;
  const result = await scenario(
    browser,
    options,
    async () => {
      console.log(single ? "intent" : JSON.stringify({ intent: id }));
      const reply = await lines.next();
      if (reply.done) return false;
      return single
        ? reply.value === "grant"
        : JSON.parse(reply.value).grant === id;
    },
    progress,
  );
  console.log(JSON.stringify({ ...result, id }));
}
try {
  if (process.argv[2]) await execute(JSON.parse(process.argv[2]), true);
  else
    while (true) {
      const command = await lines.next();
      if (command.done) break;
      const options = JSON.parse(command.value);
      if (typeof options.id !== "string" && !Number.isSafeInteger(options.id))
        break;
      await execute(options);
    }
} finally {
  input.close();
  await browser?.close();
}
