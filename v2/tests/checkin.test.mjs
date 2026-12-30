import { test } from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { scenario } from "../scenario.mjs";
import { validate } from "../checkin.mjs";
test("evidence and request matrix", { timeout: 90000 }, async (t) => {
  const browser = await chromium.launch({ channel: "msedge" });
  t.after(() => browser.close());
  for (const [name, code, writes = 0] of [
    ["login", "LOGIN_REQUIRED"],
    ["wrong", "ACCOUNT_MISMATCH"],
    ["challenge", "CHALLENGE_REQUIRED"],
    ["done", "ALREADY_DONE"],
    ["late", "ALREADY_DONE"],
    ["ready", "CHECKED_IN", 1],
    ["double", "TARGET_AMBIGUOUS"],
    ["extra", "TARGET_MISSING"],
    ["conflict", "STATE_CONFLICT"],
    ["rate", "RATE_LIMITED"],
    ["flaky", "CHECKED_IN", 1],
    ["lost", "CONFIRMED_DONE", 1],
    ["stale503", "SUBMISSION_UNKNOWN", 1],
    ["notLogged", "SUBMISSION_UNKNOWN", 1],
    ["contradiction", "SUBMISSION_UNKNOWN", 1],
    ["offline", "SUBMISSION_UNKNOWN", 1],
    ["rejected", "SITE_REJECTED", 1],
    ["empty", "SUBMISSION_UNKNOWN", 1],
    ["midnight", "STATE_UNKNOWN"],
    ["visit", "CONTRACT_INVALID"],
    ["redirect", "UNEXPECTED_ORIGIN"],
  ])
    await t.test(name, async () => {
      const r = await scenario(
        browser,
        { name, day: "2026-12-29" },
        async () => true,
      );
      if (name === "ready")
        assert.deepEqual(
          r.trace.map(([step]) => step),
          [
            "prepare",
            "open",
            "identify",
            "inspect",
            "prepareAction",
            "commit",
            "verify",
          ],
        );
      assert.deepEqual(
        [r.code, r.writes, r.clicks, r.pages],
        [code, writes, writes, 0],
      );
    });
});
test("no evidence", () => {
  for (const value of [false, null, {}, "success"])
    assert.equal(validate(value), "CONTRACT_INVALID");
});

test("read-only reconciliation rejects a spontaneous write from page script", async (t) => {
  const browser = await chromium.launch({ channel: "msedge" });
  t.after(() => browser.close());
  const r = await scenario(
    browser,
    { name: "automatic", day: "2026-12-29", readOnly: true },
    () => {
      throw Error("never permit");
    },
  );
  assert.equal(r.writes, 0);
  assert.equal(r.code, "SUBMISSION_UNKNOWN");
});
test("visit checks challenge without acquiring a write permit", async (t) => {
  const browser = await chromium.launch({ channel: "msedge" });
  t.after(() => browser.close());
  for (const [name, detectChallenges, code] of [
    ["ready", true, "VISITED"],
    ["challenge", true, "CHALLENGE_REQUIRED"],
    ["challenge", false, "VISITED"],
  ]) {
    const r = await scenario(
      browser,
      { name, day: "2026-12-30", visit: { stayMs: 0, detectChallenges } },
      () => assert.fail(),
    );
    assert.deepEqual(
      [r.version, r.code, r.writes, r.clicks, r.pages, r.opens],
      ["visit", code, 0, 0, 0, 1],
    );
  }
});

test("malformed success evidence is never accepted", () => {
  const good = {
    version: "checkin/v2",
    phase: "reconcile",
    day: "2026-12-30",
    clicks: 0,
    code: "CONFIRMED_DONE",
    evidence: "daily-status",
  };
  for (const bad of [
    { clicks: 2 },
    { clicks: -1 },
    { clicks: null },
    { day: "not-a-day" },
  ])
    assert.equal(validate({ ...good, ...bad }), "CONTRACT_INVALID");
});

test("a rejection needs a click and independent current-day evidence", () => {
  const rejected = {
    version: "checkin/v2",
    phase: "reconcile",
    day: "2026-12-30",
    clicks: 1,
    code: "SITE_REJECTED",
    evidence: "daily-status",
  };
  assert.equal(validate(rejected), "SITE_REJECTED");
  for (const bad of [
    { phase: "commit" },
    { clicks: 0 },
    { evidence: "page-state" },
    { day: "2026-02-30" },
  ])
    assert.equal(validate({ ...rejected, ...bad }), "CONTRACT_INVALID");
});
