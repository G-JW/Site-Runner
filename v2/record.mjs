// Interactive P1 probe. Recording is never run automatically or saved to a user profile.
import { lab } from "./tests/lab.mjs";
import { convertRecording } from "../src/main/recording/convert.ts";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
const root = await mkdtemp(join(tmpdir(), "runner-record-"));
const file = join(root, "probe.js");
const mock = await lab();
try {
  const child = spawn(
    process.execPath,
    [
      fileURLToPath(
        new URL("../node_modules/playwright/cli.js", import.meta.url),
      ),
      "codegen",
      "--channel=msedge",
      "--target=playwright-test",
      "--output",
      file,
      mock.url + "/ready/",
    ],
    { stdio: "inherit" },
  );
  const [code] = await once(child, "exit");
  if (code !== 0) throw Error("录制未完成");
  const script = convertRecording(await readFile(file, "utf8"));
  console.log(
    "已转换为旧版脚本，字符数",
    script.length,
    "模拟请求数",
    mock.writes.length,
  );
} finally {
  mock.close();
  await rm(root, { recursive: true, force: true });
}
