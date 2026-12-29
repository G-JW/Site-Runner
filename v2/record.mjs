// Interactive lab only. The renderer cannot supply a URL or browser profile.
import { lab } from "./tests/lab.mjs";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm, stat } from "node:fs/promises";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { pathToFileURL } from "node:url";
import { createRequire } from "node:module";
import { existsSync } from "node:fs";
const bundled = new URL("./convert.ts", import.meta.url);
const { convertRecording } = await import(
  existsSync(bundled)
    ? bundled
    : new URL("../src/main/recording/convert.ts", import.meta.url)
);
export function convertLab(source, origin) {
  const code = convertRecording(source);
  // The ephemeral test server will not exist next time. Templates start with
  // an already opened page, so strip the initial lab navigation.
  const rows = code
    .split("\n")
    .filter(
      (line) =>
        !["'", '"'].some(
          (q) =>
            line.trim() ===
            "await page.goto(" + q + origin + "/ready/" + q + ");",
        ),
    );
  const script = rows.join("\n");
  if (script.includes(origin) || /\.goto\s*\(/.test(script))
    throw Error("仅支持当前模拟页面内的操作");
  if (!script.includes("await ")) throw Error("没有可用的录制动作");
  return script;
}
async function run() {
  const root = await mkdtemp(join(tmpdir(), "runner-record-"));
  const file = join(root, "probe.js");
  const mock = await lab();
  let cancelled = false;
  try {
    const cli = join(
      dirname(
        createRequire(import.meta.url).resolve("playwright/package.json"),
      ),
      "cli.js",
    );
    const child = spawn(
      process.execPath,
      [
        cli,
        "codegen",
        "--channel=msedge",
        "--target=playwright-test",
        "--output",
        file,
        mock.url + "/ready/",
      ],
      { stdio: "ignore" },
    );
    const cancel = () => {
      cancelled = true;
      child.kill();
    };
    const timer = setTimeout(cancel, 15 * 60 * 1000);
    if (process.argv.includes("--ipc")) {
      process.stdin.once("end", cancel);
      process.stdin.once("data", cancel);
      process.stdin.resume();
    }
    try {
      const [code] = await once(child, "exit");
      if (cancelled || code !== 0) throw Error("录制已取消");
      if ((await stat(file)).size > 1000000) throw Error("录制过长");
      const script = convertLab(await readFile(file, "utf8"), mock.url);
      if (process.argv.includes("--ipc"))
        console.log(JSON.stringify({ script }));
      else
        console.log(
          "已转换为旧版脚本，字符数",
          script.length,
          "模拟请求数",
          mock.writes.length,
        );
    } finally {
      clearTimeout(timer);
      if (process.argv.includes("--ipc")) process.stdin.destroy();
      process.stdin.removeListener("end", cancel);
      process.stdin.removeListener("data", cancel);
    }
  } finally {
    mock.close();
    await rm(root, { recursive: true, force: true });
  }
}
if (
  process.argv[1] &&
  pathToFileURL(process.argv[1]).href === import.meta.url
) {
  try {
    await run();
  } catch {
    process.exitCode = 1;
    console.error("录制取消或格式无效");
  }
}
