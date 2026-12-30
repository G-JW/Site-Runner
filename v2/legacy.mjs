// Trusted host code, never reachable through a renderer, Agent request or saved schedule.
import { chromium } from "playwright";
import { lab } from "./tests/lab.mjs";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
if (process.argv.length !== 3 || process.argv[2] !== "--trusted-stdin")
  process.exit(2);
const chunks = [];
let size = 0;
for await (const part of process.stdin) {
  size += part.length;
  if (size > 1024 * 1024) process.exit(2);
  chunks.push(part);
}
const source = Buffer.concat(chunks).toString("utf8");
if (!source.trim()) process.exit(2);
const bundled = new URL("./script-runner.ts", import.meta.url);
const packed = existsSync(bundled);
if (packed)
  process.env.ESBUILD_BINARY_PATH = fileURLToPath(
    new URL(
      "./esbuild" + (process.platform === "win32" ? ".exe" : ""),
      import.meta.url,
    ),
  );
const { runTrustedScript } = await import(
  packed ? bundled.href : "../src/main/automation/script-runner.ts"
);
const fixture = await lab();
let browser,
  message = null,
  code = "BROWSER_UNAVAILABLE",
  logs = 0;
try {
  browser = await chromium.launch({ channel: "msedge", timeout: 10000 });
  const context = await browser.newContext({ serviceWorkers: "block" });
  context.setDefaultTimeout(5000);
  await context.route("**/*", (route) =>
    new URL(route.request().url()).origin === fixture.url
      ? route.continue()
      : route.abort(),
  );
  const page = await context.newPage();
  await page.goto(fixture.url + "/ready/");
  const count = () => {
    logs++;
  };
  code = "SCRIPT_ERROR";
  message = await runTrustedScript(source, {
    page,
    config: {},
    log: { info: count, warn: count, error: count },
  });
  code = "EXECUTED";
} catch {
  // Never print raw exceptions, which can contain script literals and page data.
  process.exitCode = 1;
} finally {
  await browser?.close();
  fixture.close();
}
console.log(
  JSON.stringify({
    version: "legacy-ts/v1",
    code,
    message,
    logs,
    writes: fixture.writes.length,
  }),
);
