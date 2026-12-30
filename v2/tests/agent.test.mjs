import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import assert from "node:assert/strict";
test("CLI and MCP share disabled drafts; cannot execute or publish", (t) => {
  const root = mkdtempSync(join(tmpdir(), "runner-agent-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const call = (mode, ...requests) => {
    const r = spawnSync(
      process.env.RUNNER_CTL || "target/debug/runnerctl",
      [mode, root],
      {
        input: requests.map(JSON.stringify).join("\n") + "\n",
        encoding: "utf8",
      },
    );
    assert.equal(r.status, 0, r.stderr);
    return r.stdout.trim().split("\n").map(JSON.parse);
  };
  const draft = {
    version: "checkin/v2",
    id: "demo",
    expected: 0,
    request: "test1",
    name: "ready",
    cron: "0 9 * * *",
  };
  const save = { name: "save_draft", arguments: draft };
  const report = {
    name: "trial_report",
    arguments: { id: draft.id, request: draft.request },
  };
  assert.match(call("cli", save, report)[1].error, /authorization/);
  assert.match(call("cli", save)[0].error, /authorization/);
  const db = new DatabaseSync(join(root, "runner.sqlite"));
  db.exec(
    "INSERT INTO permissions VALUES('cli',unixepoch()+60),('mcp',unixepoch()+60)",
  );
  db.close();
  const [saved] = call("cli", save);
  assert.deepEqual(saved, { id: "demo", revision: 1, enabled: false });
  const msg = (id, params) => ({
    id,
    jsonrpc: "2.0",
    method: "tools/call",
    params,
  });
  const [init, replay, conflict, denied, bad] = call(
    "mcp",
    { id: 1, jsonrpc: "2.0", method: "initialize" },
    msg(2, save),
    msg(3, { ...save, arguments: { ...draft, request: "test2" } }),
    msg(4, { name: "publish" }),
    msg(5, { ...save, arguments: { ...draft, script: "anything" } }),
  );
  const site = {
    ...draft,
    id: "web",
    name: "site",
    request: "web1",
    site: { url: "https://example.invalid/public" },
    cron: "",
  };
  const [web] = call("mcp", msg(7, { name: "save_draft", arguments: site }));
  const raw = web.result.content[0].text;
  assert.doesNotMatch(raw, /example.invalid/);
  const result = JSON.parse(raw);
  assert.equal(result.enabled, false);
  assert.equal(result.executable, false);
  assert.ok(result.missing.includes("zone"));
  const [validated] = call("cli", {
    name: "validate",
    arguments: { ...site, site: { ...site.site, zone: "Asia/Shanghai" } },
  });
  assert.equal(validated.valid, true);
  assert.ok(!validated.missing.includes("zone"));
  const [summary] = call("mcp", msg(6, report));
  assert.deepEqual(JSON.parse(summary.result.content[0].text), {
    revision: 1,
    stage: "disabled",
    state: null,
    result: null,
    writes: null,
    target: "loopback",
  });
  assert.equal(init.result.serverInfo.name, "Site Runner Lab");
  assert.deepEqual(JSON.parse(replay.result.content[0].text), saved);
  for (const r of [conflict, denied, bad]) assert.equal(r.result.isError, true);
});
