import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { once } from "node:events";
import { createInterface } from "node:readline";
for (const allow of [false, true])
  test("Edge writes only on permission: " + allow, async () => {
    const child = spawn(
      process.execPath,
      [fileURLToPath(new URL("../probe.mjs", import.meta.url))],
      { timeout: 30000 },
    );
    const exit = once(child, "exit");
    const lines = createInterface({ input: child.stdout });
    const replies = [];
    for await (const line of lines) {
      if (line === "intent:ready") {
        child.stdin.end(allow ? "grant\n" : "deny\n");
      } else replies.push(JSON.parse(line));
    }
    assert.equal((await exit)[0], 0);
    assert.deepEqual(replies, [
      {
        results: [
          "ALREADY_DONE",
          allow ? "CHECKED_IN" : "DENIED",
          "LOGIN_REQUIRED",
        ],
        writes: Number(allow),
        pages: 0,
      },
    ]);
  });
