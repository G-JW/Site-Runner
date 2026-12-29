import { test } from "node:test";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { spawn } from "node:child_process";
import assert from "node:assert/strict";
test("batch worker shares Edge, fences grants, releases context and exits on EOF", async (t) => {
  const child = spawn(process.execPath, ["v2/worker.mjs"], { timeout: 20000 });
  const exit = once(child, "exit");
  t.after(() => {
    if (child.exitCode === null) child.kill();
  });
  const lines = createInterface({ input: child.stdout })[
    Symbol.asyncIterator
  ]();
  async function receive() {
    const { value } = await lines.next();
    assert.ok(value);
    return JSON.parse(value);
  }
  for (const id of [1, 2, 3]) {
    child.stdin.write(
      JSON.stringify({ name: "ready", day: "2026-12-29", id }) + "\n",
    );
    assert.deepEqual(await receive(), { intent: id });
    child.stdin.write(JSON.stringify({ grant: id === 1 ? 0 : id }) + "\n");
    const r = await receive();
    assert.equal(r.id, id);
    assert.equal(r.pages, 0);
    assert.equal(r.writes, Number(id > 1));
    assert.equal(r.code, id === 1 ? "CANCELLED" : "CHECKED_IN");
  }
  child.stdin.end();
  assert.equal((await exit)[0], 0);
});
test("recorded templates strip the transient lab address and reject other navigation", async () => {
  const { convertLab } = await import("../record.mjs");
  const origin = "http://127.0.0.1:10000";
  const sample = (action) =>
    "test('local',async({page})=>{\n await page.goto('" +
    origin +
    "/ready/');\n " +
    action +
    "\n})";
  const code = convertLab(
    sample("await page.getByRole('button').click();"),
    origin,
  );
  assert.ok(!code.includes(origin) && code.includes(".click()"));
  assert.throws(() => convertLab(sample(""), origin));
  assert.throws(() =>
    convertLab(sample("await page.goto('https://fixture.invalid');"), origin),
  );
});
