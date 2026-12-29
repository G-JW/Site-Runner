import { test } from "node:test";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import assert from "node:assert/strict";
test("v2 CLI list, argument validation and manual deduplication", (t) => {
  const root = mkdtempSync(join(tmpdir(), "cli 测试-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  function run(...args) {
    return spawnSync(
      process.env.RUNNER_CTL || "target/debug/runnerctl",
      ["--user-data", root, ...args],
      { encoding: "utf8", timeout: 35000 },
    );
  }
  assert.equal(run("--list-sites", "--run-all").status, 2);
  assert.equal(run("--run-site", "unknown").status, 2);
  assert.equal(JSON.parse(run("--list-sites").stdout).sites.length, 3);
  assert.equal(JSON.parse(run("--list-folders").stdout).folders.length, 1);
  const first = run("--run-site", "ready", "--headless");
  assert.equal(first.status, 0, first.stderr);
  assert.equal(JSON.parse(first.stdout).results[0].code, "CHECKED_IN");
  assert.equal(
    JSON.parse(run("--run-site", "可签示例").stdout).results[0].code,
    "CONFIRMED_DONE",
  );
  assert.equal(run("--run-site", "login").status, 1);
  assert.deepEqual(JSON.parse(run("--summary").stdout).days, {});
});
