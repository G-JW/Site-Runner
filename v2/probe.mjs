// Development-only. No URL, profile or script supplied by the renderer.
import { chromium } from "playwright";
import { convertRecording } from "../src/main/recording/convert.ts";
import { runTrustedScript } from "../src/main/automation/script-runner.ts";
import { lab } from "./tests/lab.mjs";

import { createInterface } from "node:readline";
async function permitted() {
  const input = createInterface({ input: process.stdin });
  try {
    console.log("intent:ready");
    for await (const line of input) return line === "grant";
    return false;
  } finally {
    input.close();
  }
}

const fixture = await lab();
const results = [];
let browser;
try {
  browser = await chromium.launch({ channel: "msedge", headless: true });
  const context = await browser.newContext({ serviceWorkers: "block" });
  context.setDefaultTimeout(5000);
  await context.route("**/*", (route) =>
    new URL(route.request().url()).origin === fixture.url
      ? route.continue()
      : route.abort(),
  );
  for (const site of ["done", "ready", "login"]) {
    const page = await context.newPage();
    try {
      await page.goto(fixture.url + "/" + site + "/");
      if (await page.locator("form").count()) {
        results.push("LOGIN_REQUIRED");
        continue;
      }
      if (await page.getByText("今日已签到", { exact: true }).count()) {
        results.push("ALREADY_DONE");
        continue;
      }
      const script = convertRecording(`test("local",async({page})=>{
 await page.getByRole('button',{name:'签到',exact:true}).click()
 await expect(page.getByText('今日已签到',{exact:true})).toBeVisible()
 })`);
      if (site !== "ready" || !(await permitted())) {
        results.push("DENIED");
        continue;
      }
      await runTrustedScript(script, {
        page,
        config: {},
        log: { info() {}, warn() {}, error() {} },
      });
      results.push("CHECKED_IN");
    } finally {
      await page.close();
    }
  }
  console.log(
    JSON.stringify({
      results,
      writes: fixture.writes.length,
      pages: context.pages().length,
    }),
  );
} finally {
  fixture.close();
  await browser?.close();
}
