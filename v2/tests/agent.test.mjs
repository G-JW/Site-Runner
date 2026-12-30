import { DatabaseSync } from "node:sqlite";
import { chromium } from "playwright";
import { test } from "node:test";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { spawn, spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import assert from "node:assert/strict";
test(
  "CLI and MCP share disabled drafts; cannot execute or publish",
  { timeout: 20000 },
  async (t) => {
    const root = mkdtempSync(join(tmpdir(), "runner-agent-"));
    const clients = [];
    let permissions;
    t.after(async () => {
      for (const close of clients) await close();
      permissions?.close();
      rmSync(root, {
        recursive: true,
        force: true,
        maxRetries: 3,
        retryDelay: 100,
      });
    });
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
    function connect() {
      const child = spawn(process.env.RUNNER_CTL || "target/debug/runnerctl", [
        "mcp",
        root,
      ]);
      const exit = once(child, "close");
      const responses = createInterface({ input: child.stdout })[
        Symbol.asyncIterator
      ]();
      const send = async (request) => {
        child.stdin.write(JSON.stringify(request) + "\n");
        return JSON.parse((await responses.next()).value);
      };
      send.close = async () => {
        if (!child.stdin.writableEnded) child.stdin.end();
        assert.equal((await exit)[0], 0);
      };
      clients.push(send.close);
      return send;
    }
    const first = connect(),
      second = connect();
    const hello = {
      id: 1,
      jsonrpc: "2.0",
      method: "initialize",
      params: { clientInfo: { name: "same", version: "1" } },
    };
    const init = await first(hello);
    const other = await second(hello);
    assert.notEqual(init.result.instructions, other.result.instructions);
    const code = init.result.instructions.match(/mcp-[A-F0-9]{12}/)[0];
    assert.equal((await first(msg(2, save))).result.isError, true);
    permissions = new DatabaseSync(join(root, "runner.sqlite"));
    const grant = permissions.prepare(
      "UPDATE permissions SET expires=unixepoch()+60 WHERE substr(client,1,16)=?",
    );
    assert.equal(grant.run(code).changes, 1);
    const replay = await first(msg(3, save));
    const conflict = await first(
      msg(4, { ...save, arguments: { ...draft, request: "test2" } }),
    );
    const denied = await first(msg(5, { name: "publish" }));
    const bad = await first(
      msg(6, { ...save, arguments: { ...draft, script: "anything" } }),
    );
    assert.equal(
      (await second({ ...msg(2, save), session: code })).result.isError,
      true,
    );
    const site = {
      ...draft,
      id: "web",
      name: "site",
      request: "web1",
      site: { url: "https://example.invalid/public" },
      cron: "",
    };
    const web = await first(msg(7, { name: "save_draft", arguments: site }));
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
    // Model an external browser-capable client. The demonstration is a real
    // click in Edge, with every request intercepted by the local fixture.
    const browser = await chromium.launch({ channel: "msedge" });
    t.after(() => browser.close());
    const page = await browser.newPage();
    let writes = 0;
    await page.route("**/*", (route) => {
      const req = route.request();
      if (req.url() === site.site.url)
        return route.fulfill({
          contentType: "text/html",
          body:
            "<main><b id='expected'>fixture</b>" +
            (writes
              ? "<p id='today'>done</p>"
              : "<button id='claim' onclick=\"fetch('/claim',{method:'POST'}).then(()=>location.reload())\">check in</button>") +
            "</main>",
        });
      if (
        req.url() === "https://example.invalid/claim" &&
        req.method() === "POST"
      ) {
        writes++;
        return route.fulfill({ body: "ok" });
      }
      return route.abort();
    });
    await page.goto(site.site.url);
    const target = page.getByRole("button");
    const button = "#" + (await target.getAttribute("id"));
    const observed = page.waitForRequest((r) => r.method() === "POST");
    await target.click();
    const postPath = new URL((await observed).url()).pathname;
    await page.locator("p").waitFor();
    await page.reload();
    const doneToday = "#" + (await page.locator("p").getAttribute("id"));
    assert.equal(writes, 1);
    await browser.close();
    const proposal = {
      name: "propose_checkin",
      arguments: {
        ...site,
        id: "guided",
        request: "demoOnce",
        cron: "0 9 * * *",
        demoDay: new Date().toISOString().slice(0, 10),
        postPath,
        site: {
          ...site.site,
          zone: "UTC",
          profile: "fixture",
          entry: "readOnly",
          accountCheck: "#expected",
          loggedIn: "main",
          loginRequired: "#login",
          challenge: "#challenge",
          available: button,
          doneToday,
          button,
        },
      },
    };
    const list = await first({
      jsonrpc: "2.0",
      id: 11,
      method: "tools/list",
      params: {},
    });
    assert.ok(list.result.tools.some((t) => t.name === proposal.name));
    assert.equal((await second(msg(12, proposal))).result.isError, true);
    for (const extra of [
      { postPath: "//other.invalid/claim" },
      { source: "malicious()" },
      { site: { ...proposal.arguments.site, button: "" } },
    ]) {
      assert.equal(
        (
          await first(
            msg(13, {
              ...proposal,
              arguments: { ...proposal.arguments, ...extra },
            }),
          )
        ).result.isError,
        true,
      );
    }
    const accepted = await first(msg(14, proposal));
    const receipt = JSON.parse(accepted.result.content[0].text);
    assert.equal(receipt.generated, "clickOnce");
    assert.equal(receipt.enabled, false);
    assert.deepEqual((await first(msg(15, proposal))).result, accepted.result);
    assert.equal(
      (
        await first(
          msg(16, {
            ...proposal,
            arguments: { ...proposal.arguments, postPath: "/different" },
          }),
        )
      ).result.isError,
      true,
    );
    assert.equal(
      permissions.prepare("SELECT count(*) n FROM live_plans").get().n,
      0,
    );
    assert.match(
      permissions
        .prepare("SELECT source FROM site_scripts WHERE id='guided'")
        .get().source,
      /config.button/,
    );
    const summary = await first(msg(8, report));
    await second.close();
    assert.equal(
      permissions
        .prepare("SELECT count(*) n FROM permissions WHERE client LIKE 'mcp-%'")
        .get().n,
      1,
    );
    permissions.exec("DELETE FROM permissions");
    assert.equal((await first(msg(9, report))).result.isError, true);
    await first.close();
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
    for (const r of [conflict, denied, bad])
      assert.equal(r.result.isError, true);
  },
);
