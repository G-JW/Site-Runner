import { defaultScriptTemplates } from "../../src/shared/script-templates.ts";
import { parseTemplateFile } from "../../src/main/template-files.ts";
import { test } from "node:test";
import { chromium } from "playwright";
import { expect } from "playwright/test";
import { readFile } from "node:fs/promises";
test("Calendar and drafts in Edge", { timeout: 60000 }, async (t) => {
  const browser = await chromium.launch({ channel: "msedge" });
  t.after(() => browser.close());
  const page = await browser.newPage({
    viewport: { width: 960, height: 636 },
  });
  page.setDefaultTimeout(15000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.route("**/*", async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1);
    if (
      ![
        "app.js",
        "english.js",
        "style.css",
        "index.html",
        "generated/editor.js",
        "generated/flow.js",
        "generated/guide.js",
        "generated/editor.css",
        "generated/worker.js",
        "generated/syntax.js",
      ].includes(file)
    )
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
  await page.addInitScript((templates) => {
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
      notices: [
        {
          message: {
            channel: "mobile",
            title: "历史日报",
            body: "2/3",
            day: "2026-12-29",
          },
          state: "accepted",
          mock: true,
          tries: 1,
        },
      ],
      attempts: [],
      daily: { hour: 9, minute: 0, enabled: true },
      permissions: { "mcp-ABCDEF123456": -Math.floor(Date.now() / 1000) - 600 },
      drafts: [
        {
          row: 3,
          name: "guided",
          revision: 1,
          target: "site",
          cron: "0 9 * * *",
          postPath: "/claim",
          demoDay: "2026-12-29",
          site: {
            url: "https://example.invalid/",
            profile: "fixture",
            entry: "readOnly",
            zone: "UTC",
            doneToday: "#today",
          },
        },
        {
          row: 2,
          name: "pending",
          revision: 2,
          target: "site",
          site: {
            url: "https://example.invalid/",
            entry: "write",
            statusPath: "/status",
          },
          missing: ["zone"],
        },
        {
          row: 1,
          name: "demo",
          revision: 1,
          target: "ready",
          cron: "0 9 * * *",
          stage: "disabled",
        },
      ],
      sites: [
        {
          name: "示例",
          id: "ready",
          adapter: "ready",
          enabled: true,
          group: "工作",
        },
      ],
    };
    window.linkProfiles = () => {
      data.jobs[2].scope = ["same", "activity"];
      data.jobs.push({ ...data.jobs[2], scope: ["same", "activity"] });
      data.days[data.today].total = 4;
      return window.update();
    };
    window.setSchedule = (paused) => {
      data.drafts[0].live = {
        enabled: !paused,
        paused,
        passed: 1,
        trial: 42,
        expected: 1,
        mode: "typescript",
        path: "/claim",
        code: "ALREADY_DONE",
        next: paused ? null : 1800000000,
      };
      return window.update();
    };
    window.__TAURI__ = {
      core: {
        invoke: async (op, args) =>
          op === "profile_info"
            ? { bytes: 1048576, code: "SIGNED_IN" }
            : op === "site_script"
              ? {
                  row: args.row,
                  name: "pending",
                  revision: 2,
                  version: 1,
                  bound: 1,
                  url: "https://example.invalid/",
                  source: "original",
                }
              : op === "review_page"
                ? args.confirmed
                  ? (window.reviewed = args)
                  : "https://example.invalid/status"
                : op === "scratch"
                  ? "value" in args
                    ? (window[args.slot + "Scratch"] = args.value)
                    : window[args.slot + "Scratch"]
                  : op === "recording_state"
                    ? window.recording
                    : op === "record_lab"
                      ? (window.recording = args.cancel
                          ? null
                          : { running: true, draft: args.draft })
                      : op === "automation_paths"
                        ? {
                            platform: "macos",
                            executable: "/app/runnerctl",
                            userData: "/app/data",
                          }
                        : op === "preview_schedule" || op === "preview_agent"
                          ? {
                              source: "daily",
                              changed: ["entry", "cron"],
                              zone: "UTC",
                              times: ["2026-12-30 09:00"],
                            }
                          : op === "try_draft"
                            ? {
                                code: "CHECKED_IN",
                                writes: 1,
                                evidence: "daily-status",
                              }
                            : op === "catalog"
                              ? (window.lastEdit = args)
                              : op === "templates"
                                ? templates
                                : op === "status"
                                  ? data
                                  : op === "day_jobs"
                                    ? {
                                        jobs: data.jobs,
                                        days: data.days,
                                        incomplete: data.incomplete,
                                      }
                                    : op === "records"
                                      ? [
                                          {
                                            time: 100,
                                            metrics: {
                                              elapsed: 325,
                                              entryStatus: 200,
                                              warn: 1,
                                            },
                                            name: "历史任务",
                                            stage: "inspect",
                                            trace: [
                                              ["open", 0],
                                              ["inspect", 217],
                                            ],
                                            evidence: "daily-status",
                                            opens: 1,
                                            clicks: 0,
                                            code: "ALREADY_DONE",
                                            generation: 1,
                                            writes: 0,
                                          },
                                        ]
                                      : false,
      },
      event: {
        listen: async (name, callback) => {
          if (name === "changed") window.update = callback;
          else if (name === "execution-phase")
            window.phase = (payload) => callback({ payload });
          else window.onRecorded = callback;
        },
      },
    };
  }, defaultScriptTemplates);
  await page.goto("https://fixture.invalid/index.html");
  await expect(page.locator("h1")).toHaveText("完成 2/3");
  if (process.env.PREVIEW) await page.screenshot({ path: process.env.PREVIEW });
  await page.evaluate(() => window.linkProfiles());
  await expect(page.getByText("模拟重新登录")).toHaveCount(1);
  await page.getByText("查看尝试历史").click();
  await expect(page.locator("#filterDay")).toHaveValue("2026-12-29");
  await expect(page.locator("#attempts")).toContainText("历史任务");
  await page.getByText("执行过程").click();
  await expect(page.getByText("+217 ms · 状态判断")).toBeVisible();
  await expect(page.locator("#attempts")).toContainText("入口 HTTP 200");
  await expect(page.locator("#attempts")).toContainText("状态判断 · 108 ms");
  await page.getByText("选中脱敏诊断").click();
  await expect(page.locator("#attempts textarea")).not.toHaveValue(/历史任务/);
  await expect(
    page.locator("#filterSite option[value='web/guided']"),
  ).toHaveCount(1);
  await expect(page.locator("#messages")).toContainText("模拟接收");
  await page.locator("[data-view=home]").click();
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
  await page.evaluate(() =>
    window.phase({
      serial: 2,
      active: [
        { task: "ready", phase: "verify" },
        { task: "login", phase: "inspect" },
      ],
    }),
  );
  await expect(page.locator("#activity")).toContainText(
    "运行中 · 示例 · 核验 · 登录示例 · 状态判断",
  );
  await page.evaluate(() => {
    window.phase({ serial: 3, active: null });
    window.phase({ serial: 1, active: [{ task: "ready", phase: "open" }] });
  });
  await expect(page.locator("#activity")).toBeHidden();
  await expect(page.locator("#simTools")).not.toHaveAttribute("open", "");
  await page.locator("#webQuery").fill("fixture");
  await expect(page.locator("#webCount")).toHaveText("1 / 2");
  await page.locator("#webQuery").fill("");
  await page.locator("#simTools > summary").click();
  await expect(page.locator("#concurrency")).toHaveValue("3");
  await page.locator("#concurrency").selectOption("2");
  await expect
    .poll(() => page.evaluate(() => window.lastEdit))
    .toEqual({ op: "concurrency", value: { limit: 2 } });
  await page.locator("#accountManager").click();
  await page
    .locator("#accounts")
    .getByText("检查登录", { exact: true })
    .click();
  await expect(page.locator("#accounts")).toContainText("已登录，账号匹配");
  await page.locator("#accounts").getByText("查看占用").click();
  await expect(page.locator("#accounts")).toContainText("1.0 MiB");
  await page.locator("#accounts").getByText("添加另一账号").click();
  await expect(page.locator("#intake [name=profile]")).toHaveValue("");
  await expect(page.locator("#intake [name=accountCheck]")).toHaveValue("");
  await page.locator("#closeIntake").click();
  await page.locator("#agentGuide").click();
  await expect(page.locator("#agentConfig")).toHaveValue(/runnerctl/);
  await page.locator("#agentClose").click();
  await page.getByText("审核 Agent 签到").click();
  await expect(page.locator("#livePanel")).toContainText("POST /claim");
  await expect(page.locator("#livePanel select")).toHaveValue("typescript");
  await page.locator("#livePanel input[type=checkbox]").check();
  await expect(
    page.locator("#livePanel").getByText("真实试运行一次"),
  ).toBeEnabled();
  await expect(
    page.locator("#livePanel").getByText("启用定时自动签到"),
  ).toBeDisabled();
  await page.locator("#livePanel").getByText("关闭", { exact: true }).click();
  await page.evaluate(() => window.setSchedule(false));
  await expect(page.locator("#drafts")).toContainText("下次计划");
  await page.getByText("审核 Agent 签到").click();
  await page.getByText("暂停自动签到", { exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => window.lastEdit.op))
    .toBe("live_pause");
  await page.locator("#livePanel").getByText("关闭", { exact: true }).click();
  await page.evaluate(() => window.setSchedule(true));
  await page.getByText("审核 Agent 签到").click();
  await page.getByText("恢复自动签到", { exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => window.lastEdit.op))
    .toBe("live_resume");
  await page.locator("#livePanel").getByText("查看诊断").click();
  await expect(page.locator("#filterSite")).toHaveValue("web/guided");
  await page.locator("[data-view=plans]").click();
  const pending = page.locator("#drafts .line").filter({ hasText: "pending" });
  await expect(pending).toContainText("重置时区");
  await expect(pending.getByRole("button")).toHaveCount(5);
  await pending.getByText("登录与自动签到").click();
  await expect(page.locator("#livePanel")).toBeVisible();
  await expect(page.getByText("真实试运行一次")).toBeDisabled();
  await page.locator("#livePanel").getByText("关闭", { exact: true }).click();
  await pending.getByText("编辑站点脚本").click();
  await expect(page.locator("#scriptWarning")).toContainText("站点资料已变更");
  await expect(page.locator("#source")).toHaveValue("original");
  await page.locator("#scriptTemplates").selectOption("1");
  await page.locator("#copyScript").click();
  await expect(page.locator("#source")).toHaveValue("original");
  await page.locator("#copyScript").click();
  await expect(page.locator("#source")).toHaveValue(
    defaultScriptTemplates[1].script,
  );
  await page.locator("#templateForm .primary").click();
  await expect(page.locator("#templateEditor")).toBeHidden();
  expect(await page.evaluate(() => window.lastEdit)).toEqual({
    op: "site_script",
    value: { row: 2, expected: 1, source: defaultScriptTemplates[1].script },
  });
  await pending.getByText("手动核对").click();
  await expect(page.locator("#reviewTarget")).toHaveText(
    "https://example.invalid/status",
  );
  await page.locator("#cancelReview").click();
  expect(await page.evaluate(() => window.reviewed)).toBeUndefined();
  await pending.getByText("手动核对").click();
  await page.locator("#confirmReview").click();
  expect(await page.evaluate(() => window.reviewed)).toEqual({
    row: 2,
    confirmed: "https://example.invalid/status",
  });
  await pending.getByText("查看变更与计划").click();
  await expect(pending).toContainText("相较上一版已修改");
  await expect(pending).toContainText("仅预览，不会执行");
  await pending.getByText("编辑站点资料").click();
  await page.locator("#stepsBox summary").click();
  await page.locator("#addSiteStep").click();
  await page.locator("#siteStepList input").fill("#panel");
  await page.locator("#siteStepList select").selectOption("wait");
  await expect(page.locator("#intake [name=steps]")).toHaveValue(
    '[["wait","#panel"]]',
  );
  await page.locator("#siteStepList").getByText("移除").click();
  await expect(page.locator("#intake [name=url]")).toHaveValue(
    "https://example.invalid/",
  );
  await page.locator("#intake [name=zone]").fill("Asia/Shanghai");
  expect(await page.evaluate(() => window.intakeScratch.site.zone)).toBe(
    "Asia/Shanghai",
  );
  await page.locator("#intake .primary").click();
  await expect(page.locator("#intake")).toBeHidden();
  expect(await page.evaluate(() => window.lastEdit.value)).toMatchObject({
    expected: 2,
    name: "site",
    site: { zone: "Asia/Shanghai" },
  });
  await page.locator("#simDrafts").getByText("预览未来三次计划").click();
  await expect(page.locator("#simDrafts")).toContainText(
    "UTC · 2026-12-30 09:00",
  );
  await page.locator("#library").click();
  await expect(page.locator("#templateList .line")).toHaveCount(6);
  await page.getByLabel("导出 只打开网页").check();
  await page.locator("#exportTemplates").click();
  const raw = await page.locator("#templateText").inputValue();
  expect(parseTemplateFile(JSON.parse(raw))).toHaveLength(1);
  await page.locator("#importTemplates").click();
  await page.locator("#templateText").fill(raw);
  await expect(page.locator("#confirmTemplates")).toBeVisible();
  await page.locator("#templateText").fill("{}");
  await expect(page.locator("#confirmTemplates")).toBeHidden();
  await page
    .locator("#templateList")
    .getByText("复制", { exact: true })
    .nth(1)
    .click();
  await expect(page.locator("#source")).toHaveValue(
    defaultScriptTemplates[1].script,
  );
  await page.locator("#flowMode").click({ timeout: 2000 });
  await expect(page.locator("#applyFlow")).toBeDisabled();
  await page.locator("#cancelFlow").click();
  await expect(page.locator("#source")).toHaveValue(
    defaultScriptTemplates[1].script,
  );
  await page.locator("#source").fill("");
  await page.locator("#flowMode").click();
  await page.locator("#addStep").click();
  await page.locator("#steps input").first().fill("查看状态");
  expect(
    await page.evaluate(() => window.templateScratch.flow.steps[0].target),
  ).toBe("查看状态");
  await page.locator("#applyFlow").click();
  expect(await page.locator("#source").inputValue()).toContain(
    'name: "查看状态"',
  );
  await page.locator("#flowMode").click();
  await expect(page.locator("#steps input").first()).toHaveValue("查看状态");
  await page.locator("#cancelFlow").click();
  await page
    .locator("#source")
    .fill("export default async function run(){return false}");
  await page.locator("#codeMode").click();
  await expect(page.locator("#codeBox .monaco-editor")).toBeVisible();
  await page.locator("#formatCode").click();
  await expect(page.locator("#source")).toHaveValue(/return false;/);
  await page.locator("#codeMode").click();
  await expect(page.locator("#source")).toBeVisible();
  await page.locator("#discardTemplate").click();
  await page.locator("#closeTemplates").click();
  await page.evaluate(() => {
    window.templateScratch = { item: { script: "original" } };
    window.recording = { draft: { script: "before edits" }, running: true };
  });
  await page.locator("#library").click();
  await expect(page.locator("#source")).toHaveValue("original");
  await expect(page.locator("#recordLab")).toHaveText("取消录制");
  await page.evaluate(() => {
    window.recording.running = false;
    window.recording.script = "replacement";
    return window.onRecorded();
  });
  await expect(page.locator("#source")).toHaveValue("original");
  await page.locator("#useRecording").click();
  await expect(page.locator("#source")).toHaveValue("replacement");
  await page.locator("#discardTemplate").click();
  await page.locator("#closeTemplates").click();
  await page.getByLabel("选择 示例").check();
  await expect(page.locator("#moveSites")).toHaveText("移动 1 项");
  await page.locator("#runPicked").click();
  await expect
    .poll(() => page.evaluate(() => window.lastEdit))
    .toEqual({ op: "batch", value: { ids: ["ready"] } });
  await page.locator("#query").fill("其他");
  await expect(page.locator("#moveBar")).toBeHidden();
  await page.locator("[data-view=settings]").click();
  await page.locator("#configureRoutes").click();
  const channel = page.locator("#channelEditor");
  await channel.locator("select").first().selectOption("replace");
  await channel
    .locator("input[type=url]")
    .first()
    .fill("https://example.invalid/");
  await channel.locator("input[placeholder=topic]").fill("fixture");
  await channel.getByText("保存并应用").click();
  await expect
    .poll(() => page.evaluate(() => window.lastEdit.op))
    .toBe("notification_settings");
  await expect(channel).toBeHidden();
  await expect(page.locator("#permissions")).toContainText(
    "mcp-ABCDEF123456 · 等待配对至",
  );
  await page.locator("#guide summary").click();
  await page.locator("#generateGuide").click();
  await expect(page.locator("#guideOutput textarea").nth(1)).toHaveValue(
    /--run-due/,
  );
  await page.locator("#guideScope").selectOption("site");
  await expect(page.locator("#guideOutput")).toBeEmpty();
  await page.locator("#generateGuide").click();
  await expect(page.locator("#guideOutput textarea").nth(1)).toHaveValue(
    /--run-site/,
  );
  await page.locator("#theme").selectOption("dark");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.locator("[data-view=plans]").click();
  await page.locator("#new").click();
  await page.locator("#taskType").selectOption("visit");
  await page.locator("#stayMs").fill("0");
  await page.locator("#detectChallenges").uncheck();
  await page.locator("[name=name]").fill("测试任务");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.locator("[data-view=plans]").click();
  await page.locator("#simTools > summary").click();
  await page.getByText("恢复未保存的草稿").click();
  await expect(page.locator("[name=name]")).toHaveValue("测试任务");
  await expect(page.locator("#stayMs")).toHaveValue("0");
  await expect(page.locator("#detectChallenges")).not.toBeChecked();
  await page.locator("#taskType").selectOption("checkin");
  await expect(page.locator("#stayMs")).toBeDisabled();
  await page.locator("#siteForm [name=profile]").fill("A");
  await page.locator("#siteForm [name=enabled]").check();
  await page.locator("#previewSchedule").click();
  await expect(page.locator("#scheduleResult")).toContainText(
    "全局每日 · UTC · 2026-12-30 09:00",
  );
  await page.locator("#siteForm [name=enabled]").uncheck();
  await expect(page.locator("#scheduleResult")).toBeEmpty();
  await page.locator("#siteForm summary").click();
  await page.locator("#tryDraft").click();
  await expect(page.locator("#trialResult")).toContainText("签到成功");
  await page.locator("#siteForm [name=profile]").fill("B");
  await expect(page.locator("#trialResult")).toBeEmpty();
  await page.locator("#discard").click();
  await page.locator("[data-view=settings]").click();
  await page.locator("#language").selectOption("en");
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await expect(page.locator("[data-view=plans]")).toHaveText("Automation");
  await page.locator("#today").click();
  await expect(page.locator("h1")).toHaveText("Done 2/3");
  await page.locator("[data-view=plans]").click();
  await expect(page.locator("#sites")).toContainText("示例");
  await page.setViewportSize({ width: 390, height: 700 });
  for (const view of ["home", "plans", "log", "settings"]) {
    await page.locator("[data-view=" + view + "]").click();
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
      view,
    ).toBeTruthy();
  }
  expect(errors).toEqual([]);
});

test("template data matches public legacy definitions", async () => {
  expect(
    JSON.parse(
      await readFile(new URL("../templates.json", import.meta.url), "utf8"),
    ),
  ).toEqual(defaultScriptTemplates);
});
