import { chromium } from "playwright";
import { createInterface } from "node:readline";
import { scenario } from "./scenario.mjs";
const input = createInterface({ input: process.stdin });
const lines = input[Symbol.asyncIterator]();
let browser;
try {
  const options = JSON.parse(process.argv[2]);
  browser = await chromium.launch({
    channel: "msedge",
    headless: !options.headed,
    timeout: 10000,
  });
  const result = await scenario(browser, options, async () => {
    console.log("intent");
    return (await lines.next()).value === "grant";
  });
  console.log(JSON.stringify(result));
} finally {
  input.close();
  await browser?.close();
}
