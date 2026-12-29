import { chromium } from "playwright";
import { createInterface } from "node:readline";
import { scenario } from "./scenario.mjs";
const input = createInterface({ input: process.stdin });
const lines = input[Symbol.asyncIterator]();
let browser;
async function execute(options, single = false) {
  const { id } = options;
  browser ??= await chromium.launch({
    channel: "msedge",
    headless: !options.headed,
    timeout: 10000,
  });
  const result = await scenario(browser, options, async () => {
    console.log(single ? "intent" : JSON.stringify({ intent: id }));
    const reply = await lines.next();
    if (reply.done) return false;
    return single
      ? reply.value === "grant"
      : JSON.parse(reply.value).grant === id;
  });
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
