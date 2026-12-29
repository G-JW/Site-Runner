import test from "node:test";
import assert from "node:assert/strict";
import { lab } from "./lab.mjs";

test("isolated clock, duplicate requests, lost response and notification failure", async (t) => {
  const mock = await lab();
  t.after(mock.close);
  const send = (path) => fetch(mock.url + path, { method: "POST" });
  assert.equal((await send("/login/check")).status, 401);
  assert.equal((await send("/done/check")).status, 409);
  mock.disconnect = true;
  await assert.rejects(send("/ready/check"));
  assert.equal((await send("/ready/check")).status, 409);
  assert.equal(mock.writes.length, 4);
  assert.equal(mock.awards.length, 1);
  mock.day = "2026-12-30";
  mock.disconnect = false;
  assert.equal((await send("/ready/check")).status, 200);
  mock.status = 503;
  assert.equal((await send("/proxy/")).status, 503);
  assert.equal(mock.messages.length, 1);
});

import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import { spawn } from "node:child_process";
import { once } from "node:events";

for (const point of ["intent", "submitted"])
  test("kill after " + point, async (t) => {
    const mock = await lab();
    const dir = mkdtempSync(join(tmpdir(), "runner-"));
    t.after(() => {
      mock.close();
      rmSync(dir, { recursive: true, force: true });
    });
    const file = join(dir, "fixture.sqlite");
    const args = [
      fileURLToPath(new URL("./crash.mjs", import.meta.url)),
      file,
      mock.url,
      point,
    ];
    const [code, signal] = await once(spawn(process.execPath, args), "exit");
    if (process.platform === "win32") assert.notEqual(code, 0);
    else assert.equal(signal, "SIGKILL");
    const db = new DatabaseSync(file);
    assert.equal(
      db.prepare("SELECT phase FROM journal ORDER BY rowid DESC LIMIT 1").get()
        .phase,
      point,
    );
    db.close();
    assert.equal(mock.writes.length, Number(point === "submitted"));
  });
