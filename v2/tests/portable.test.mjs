import { test } from "node:test";
import assert from "node:assert/strict";
import {
  mkdtempSync,
  rmSync,
  writeFileSync,
  readFileSync,
  existsSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { DatabaseSync } from "node:sqlite";
import { defaultScriptTemplates } from "../../src/shared/script-templates.ts";
test("stage all legacy portable formats offline, preserving scripts and pausing schedules", (t) => {
  const root = mkdtempSync(join(tmpdir(), "portable-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const rule = {
    name: "public-test",
    enabled: true,
    url: "https://fixture.invalid/",
    script: "throw Error('never execute')",
    timeoutMs: 5000,
    schedule: { cron: "0 9 * * *", enabled: true },
  };
  const save = (name, data) => {
    const p = join(root, name);
    writeFileSync(p, JSON.stringify(data));
    return p;
  };
  const rules = save("sites.json", {
    format: "site-runner-sites",
    version: 1,
    sites: [rule, rule],
    token: "fake-secret",
  });
  const templates = save("templates.json", {
    format: "site-runner-templates",
    version: 1,
    templates: [defaultScriptTemplates[1]],
  });
  const run = (...args) =>
    spawnSync(
      process.env.RUNNER_CTL || "target/debug/runnerctl",
      ["portable", ...args],
      {
        encoding: "utf8",
      },
    );
  const dir = join(root, "out");
  assert.equal(JSON.parse(run("preview", rules, templates).stdout).sites, 2);
  const invalid = save("bad.json", {
    format: "site-runner-templates",
    version: 1,
    templates: [{}],
  });
  assert.equal(run("stage", dir, rules, invalid).status, 1);
  assert.equal(existsSync(dir), false);
  const r = run("stage", dir, rules, templates);
  assert.equal(r.status, 0, r.stderr);
  assert.doesNotMatch(r.stdout, /fixture|never execute|fake-secret/);
  const file = join(dir, "configuration.json");
  const doc = JSON.parse(readFileSync(file, "utf8"));
  assert.doesNotMatch(JSON.stringify(doc), /fake-secret/);
  assert.equal(doc.sites[1].name, "public-test (2)");
  assert.equal(doc.sites[0].script, rule.script);
  assert.equal(doc.settings.dailyRunEnabled, false);
  const restored = join(root, "restored");
  assert.equal(run("stage-settings", restored, file).status, 0);
  const db = new DatabaseSync(join(restored, "legacy.sqlite"));
  assert.equal(
    db
      .prepare("SELECT count(*) n FROM sites WHERE enabled OR schedule_enabled")
      .get().n,
    0,
  );
  assert.equal(db.prepare("SELECT count(*) n FROM sites").get().n, 2);
  db.close();
});
