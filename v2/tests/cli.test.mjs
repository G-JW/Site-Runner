import { test } from "node:test";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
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
  const batch = run("--run-all");
  assert.equal(batch.status, 1, batch.stderr);
  const summary = JSON.parse(batch.stdout);
  assert.equal(summary.failed, 1);
  assert.deepEqual(
    summary.results.map((r) => r.siteId),
    ["done", "ready", "login"],
  );
  assert.deepEqual(
    summary.results.map((r) => r.code),
    ["ALREADY_DONE", "CONFIRMED_DONE", "LOGIN_REQUIRED"],
  );
  assert.deepEqual(JSON.parse(run("--summary").stdout).days, {});
});
test("external one-shot wake claims due jobs only and releases the lock", async (t) => {
  const { DatabaseSync } = await import("node:sqlite");
  const root = mkdtempSync(join(tmpdir(), "wake-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const run = (...args) =>
    spawnSync(
      process.env.RUNNER_CTL || "target/debug/runnerctl",
      ["--user-data", root, ...args],
      { encoding: "utf8", timeout: 35000 },
    );
  assert.equal(run("--run-due", "--headed").status, 2);
  assert.equal(JSON.parse(run("--run-due").stdout).attempted, 0);
  const db = new DatabaseSync(join(root, "runner.sqlite"));
  const task = {
    id: "a",
    profile: "A",
    activity: "local",
    adapter: "ready",
    site_zone: "UTC",
    zone: "UTC",
    source: "demo",
    group: "",
    cron: "0 9 * * *",
    catch_up: true,
  };
  for (const delta of [0, 3600])
    db.prepare(
      "INSERT INTO jobs(task,spec,day,due,cutoff,logical) VALUES('a',?,date('now'),unixepoch()+?,unixepoch()+7200,?)",
    ).run(JSON.stringify(task), delta, String(delta));
  for (const [id, profile] of [
    ["b", "A"],
    ["c", "B"],
  ]) {
    db.prepare(
      "INSERT INTO jobs(task,spec,day,due,cutoff,logical) VALUES(?,?,date('now'),unixepoch(),unixepoch()+7200,?)",
    ).run(id, JSON.stringify({ ...task, id, profile }), id);
  }
  db.close();
  const first = run("--run-due");
  assert.equal(first.status, 0, first.stderr);
  assert.equal(JSON.parse(first.stdout).attempted, 3);
  const ledger = new DatabaseSync(join(root, "runner.sqlite"));
  assert.equal(ledger.prepare("SELECT sum(writes) n FROM attempts").get().n, 2);
  assert.equal(
    ledger
      .prepare("SELECT count(*) n FROM jobs WHERE code='CONFIRMED_DONE'")
      .get().n,
    1,
  );
  assert.equal(
    ledger.prepare("SELECT count(*) n FROM actions WHERE confirmed").get().n,
    2,
  );
  ledger.close();
  assert.equal(JSON.parse(run("--run-due").stdout).attempted, 0);
  const summary = Object.values(JSON.parse(run("--summary").stdout).days)[0];
  assert.equal(summary.done, 3);
  assert.equal(summary.pending, 1);
});
test("failure screenshots stay in local history and out of CLI output", async (t) => {
  const { DatabaseSync } = await import("node:sqlite");
  const root = mkdtempSync(join(tmpdir(), "lab-failure-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const r = spawnSync(
    process.env.RUNNER_CTL || "target/debug/runnerctl",
    ["--user-data", root, "--run-site", "login"],
    { encoding: "utf8", timeout: 35000 },
  );
  assert.equal(r.status, 1, r.stderr);
  assert.doesNotMatch(r.stdout, /iVBOR|png/);
  const db = new DatabaseSync(join(root, "runner.sqlite"));
  try {
    const row = db.prepare("SELECT * FROM attempt_details").get();
    assert.equal(row.clicks, 0);
    assert.ok(row.png.startsWith("iVBORw0KGgo"));
    db.exec("PRAGMA foreign_keys=ON;DELETE FROM attempts");
    assert.equal(
      db.prepare("SELECT count(*) n FROM attempt_details").get().n,
      0,
    );
  } finally {
    db.close();
  }
});
test("browser inventory is read-only and returns availability only", () => {
  const r = spawnSync(
    process.env.RUNNER_CTL || "target/debug/runnerctl",
    ["browsers"],
    { encoding: "utf8", timeout: 15000 },
  );
  assert.equal(r.status, 0, r.stderr);
  const inventory = JSON.parse(r.stdout);
  assert.deepEqual(Object.keys(inventory).sort(), [
    "chrome",
    "chromium",
    "msedge",
  ]);
  assert.ok(Object.values(inventory).every((v) => typeof v === "boolean"));
});

test("legacy trials need explicit trust and distinguish normal returns from check-ins", () => {
  const run = (input, ...args) =>
    spawnSync(
      process.env.RUNNER_CTL || "target/debug/runnerctl",
      ["legacy-trial", ...args],
      { input, encoding: "utf8", timeout: 35000 },
    );
  assert.notEqual(run("throw Error()").status, 0);
  for (const [body, ok, length] of [
    [
      'await expect(page.getByRole("button")).toBeVisible();log.error("private");return false',
      true,
      0,
    ],
    ['const value:string="x".repeat(1001);return {message:value}', true, 1000],
    ['throw Error("private")', false, 0],
  ]) {
    const proc = run(
      "export default async function run({page,log,config,expect}: AutomationContext){" +
        body +
        "}",
      "--trusted-stdin",
    );
    assert.equal(proc.status, ok ? 0 : 1);
    assert.ok(!proc.stdout.includes("private"));
    const r = JSON.parse(proc.stdout);
    assert.equal(r.version, "legacy-ts/v1");
    assert.equal(r.code, ok ? "EXECUTED" : "SCRIPT_ERROR");
    assert.equal(r.writes, 0);
    assert.equal((r.message || "").length, length);
  }
});

test("offline update verification refuses an unsigned envelope without opening the package", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "update-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const path = join(dir, "manifest.json");
  writeFileSync(path, JSON.stringify({ payload: "e30=", signature: "AAAA" }));
  const res = spawnSync(
    process.env.RUNNER_CTL || "target/debug/runnerctl",
    ["verify-update", path, join(dir, "missing")],
    { encoding: "utf8" },
  );
  assert.equal(res.status, 1);
  assert.match(res.stderr, /signature/);
});
