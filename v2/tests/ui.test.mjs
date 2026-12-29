import { test } from "node:test";
import { chromium } from "playwright";
import { expect } from "playwright/test";
import { readFile } from "node:fs/promises";
test("calendar navigation, drafts and responsive layout in Edge", async (t) => {
  const browser = await chromium.launch({ channel: "msedge" });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 960, height: 636 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.route("**/*", async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1);
    if (!["app.js", "style.css", "index.html"].includes(file))
      return route.abort();
    await route.fulfill({
      body: await readFile(new URL("../ui/" + file, import.meta.url)),
      contentType: file.endsWith("js")
        ? "text/javascript"
        : file.endsWith("css")
          ? "text/css"
          : "text/html",
    });
  });
  await page.addInitScript(() => {
    localStorage.choice = "later";
    const days = {};
    for (let i = 1; i <= 29; i++) {
      const done = i === 29 ? 2 : i === 13 ? 0 : 3;
      days["2026-12-" + String(i).padStart(2, "0")] = {
        done,
        total: 3,
        failed: 3 - done,
        pending: 0,
        unknown: 0,
        missed: 0,
        recovered: 0,
      };
    }
    const data = {
      today: "2026-12-29",
      days,
      jobs: ["done", "ready", "login"].map((name, i) => ({
        day: "2026-12-29",
        name,
        state: i === 2 ? "failed" : "done",
        code: ["ALREADY_DONE", "CHECKED_IN", "LOGIN_REQUIRED"][i],
      })),
      notices: [],
      attempts: [],
      daily: { hour: 9, minute: 0, enabled: true },
      drafts: [],
      sites: [],
    };
    window.__TAURI__ = {
      core: { invoke: async (op) => (op === "status" ? data : false) },
      event: { listen: async (_, callback) => (window.update = callback) },
    };
  });
  await page.goto("https://fixture.invalid/index.html");
  await expect(page.locator("h1")).toHaveText("完成 2/3");
  if (process.env.PREVIEW) await page.screenshot({ path: process.env.PREVIEW });
  await page.locator('[data-date="2026-12-13"]').click();
  await page.evaluate(() => window.update());
  await expect(page.locator("h1")).toHaveText("完成 0/3");
  for (const width of [390, 700, 815, 960]) {
    await page.setViewportSize({ width, height: 640 });
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    ).toBeTruthy();
  }
  await page.locator("[data-view=plans]").click();
  await page.locator("#new").click();
  await page.locator("[name=name]").fill("测试任务");
  await page.reload();
  await page.locator("[data-view=plans]").click();
  await page.getByText("恢复未保存的草稿").click();
  await expect(page.locator("[name=name]")).toHaveValue("测试任务");
  expect(errors).toEqual([]);
});
