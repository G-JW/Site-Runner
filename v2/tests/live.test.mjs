import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "node:http";
import { once } from "node:events";
import { liveCheck, login } from "../live.mjs";

test(
  "Edge login persists, verified TS submits once and later wake only reads",
  { timeout: 60000 },
  async (t) => {
    let writes = 0,
      redirect = false,
      optimistic = false,
      done = false;
    const root = mkdtempSync(join(tmpdir(), "site-live-"));
    const server = createServer((req, res) => {
      res.setHeader("Content-Type", "text/html");
      if (req.url === "/login") {
        res.setHeader(
          "Set-Cookie",
          "account=fixture; Max-Age=3600; HttpOnly; SameSite=Strict; Path=/",
        );
        return res.end("signed in");
      }
      if (req.url === "/second" && req.method === "POST") {
        writes++;
        return res.end("unexpected");
      }
      if (req.url === "/claim" && req.method === "POST") {
        if (!req.headers.cookie?.includes("account=fixture")) {
          res.statusCode = 401;
          return res.end();
        }
        if (redirect) {
          writes++;
          res.writeHead(307, { Location: "/second" });
          return res.end();
        }
        writes++;
        done = !optimistic;
        return res.end("ok");
      }
      if (!req.headers.cookie?.includes("account=fixture"))
        return res.end('<main id="login">login</main>');
      res.end(
        '<main id="member"><span id="expected">correct</span>' +
          (done
            ? '<p id="today">today</p>'
            : "<button id=\"claim\" onclick=\"fetch('/claim',{method:'POST'}).then(()=>{this.id='today'})\">claim</button>") +
          "</main>",
      );
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    t.after(() => {
      server.close();
      rmSync(root, {
        force: true,
        recursive: true,
        maxRetries: 5,
        retryDelay: 100,
      });
    });
    const url = "http://127.0.0.1:" + server.address().port + "/";
    const site = {
      url,
      entry: "readOnly",
      zone: "UTC",
      loggedIn: "#member",
      accountCheck: "#expected",
      challenge: "#challenge",
      loginRequired: "#login",
      available: "#claim",
      button: "#claim",
      doneToday: "#today",
      rejected: "#rejected",
      statusPath: "/status",
    };
    const day = new Date().toISOString().slice(0, 10);
    const opts = {
      day,
      live: {
        site,
        dir: root,
        path: "/claim",
        mode: "typescript",
        source:
          'export default async function run({page,log}:any){log.warn("sensitive-test");await page.locator("#claim").click();return false;}',
      },
    };
    let permits = 0;
    const run = () =>
      liveCheck(opts, async () => {
        permits++;
        return true;
      });
    assert.equal((await run()).code, "LOGIN_REQUIRED");
    await login(opts.live, async (page) => {
      await page.goto(url + "login");
    });
    site.accountCheck = "#other";
    assert.equal((await run()).code, "ACCOUNT_MISMATCH");
    site.accountCheck = "#expected";
    opts.readOnly = true;
    assert.equal((await run()).code, "SUBMISSION_UNKNOWN");
    opts.readOnly = false;
    const original = opts.live.source;
    opts.live.source =
      "export default async function run() {\n const broken = ; }";
    const invalid = await run();
    assert.equal(invalid.code, "SCRIPT_ERROR");
    assert.equal(invalid.metrics.syntaxLine, 2);
    assert.equal(permits, 0);
    opts.live.source = original;
    const result = await run();
    assert.equal(result.metrics.postStatus, 200);
    assert.equal(result.metrics.checkStatus, 200);
    assert.equal(result.metrics.warn, 1);
    assert.ok(result.metrics.elapsed >= result.trace.at(-1)[1]);
    assert.ok(!JSON.stringify(result).includes("sensitive-test"));
    assert.ok(
      ["CHECKED_IN", "CONFIRMED_DONE"].includes(result.code),
      JSON.stringify(result),
    );
    assert.equal(result.pages, 0);
    assert.equal(result.writes, 1);
    assert.equal((await run()).code, "ALREADY_DONE");
    assert.equal(permits, 1);
    assert.equal(writes, 1);
    done = false;
    opts.live.mode = "click";
    assert.equal((await liveCheck(opts, async () => false)).code, "CANCELLED");
    assert.equal(writes, 1);
    assert.ok(["CHECKED_IN", "CONFIRMED_DONE"].includes((await run()).code));
    assert.equal(writes, 2);
    optimistic = true;
    done = false;
    assert.equal((await run()).code, "SUBMISSION_UNKNOWN");
    opts.readOnly = true;
    assert.equal((await run()).code, "SUBMISSION_UNKNOWN");
    assert.equal(writes, 3);
    opts.readOnly = false;
    redirect = true;
    const redirected = await run();
    assert.equal(redirected.code, "SUBMISSION_UNKNOWN");
    assert.equal(writes, 4, "307 must not replay a committed POST");
    assert.equal(redirected.metrics.postStatus, 307);
  },
);

test(
  "read-only steps, dialog, popup, iframe, API and daily verification",
  { timeout: 90000 },
  async (t) => {
    const dir = mkdtempSync(join(tmpdir(), "sr-steps-"));
    let writes = 0,
      done = false,
      unsafe = false;
    const server = createServer((req, res) => {
      res.setHeader("Content-Type", "text/html");
      if (req.url === "/jump") {
        res.writeHead(302, { Location: "/visit" });
        return res.end();
      }
      if (req.method === "POST" || req.url === "/visit") {
        writes++;
        done = true;
        return res.end("ok");
      }
      const html = {
        "/": `<button id="open" onclick="document.querySelector('dialog').showModal()">Open</button><dialog><a target="_blank" href="/next">Next</a></dialog><button id="unsafe" onclick="fetch('/claim',{method:'POST'}).catch(()=>{})">bad</button>`,
        "/next": '<iframe src="/inner"></iframe>',
        "/inner":
          "<button id=\"claim\" onclick=\"fetch('/claim',{method:'POST'}).then(()=>this.id='done')\">Submit</button>",
        "/check": done ? '<p id="done">done</p>' : "",
        "/status": done
          ? '<p id="done">done</p>'
          : '<p id="available">available</p>',
      };
      res.end(
        '<main><b id="member">me</b>' +
          (unsafe && req.url === "/inner" ? '<p id="captcha">stop</p>' : "") +
          html[req.url] +
          "</main>",
      );
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    t.after(() => {
      server.close();
      rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
    });
    const site = {
      url: "http://127.0.0.1:" + server.address().port + "/",
      entry: "readOnly",
      zone: "UTC",
      loginRequired: "#login",
      loggedIn: "main",
      accountCheck: "#member",
      challenge: "#captcha",
      available: "#claim, #available",
      button: "#claim",
      doneToday: "#done",
      statusPath: "/status",
    };
    const live = { site, mode: "click", path: "/claim", dir };
    let grants = 0;
    const run = () =>
      liveCheck(
        { day: new Date().toISOString().slice(0, 10), live },
        async () => {
          grants++;
          return true;
        },
      );
    site.steps = JSON.stringify([
      ["click", "#unsafe"],
      ["wait", "#open"],
    ]);
    assert.equal((await run()).code, "STATE_CONFLICT");
    site.steps = JSON.stringify([
      ["click", "#open"],
      ["wait", "dialog[open]"],
      ["popup", "a"],
      ["frame", "iframe"],
    ]);
    unsafe = true;
    assert.equal((await run()).code, "CHALLENGE_REQUIRED");
    unsafe = false;
    assert.equal(grants, 0);
    assert.equal(writes, 0);
    const ok = await run();
    assert.equal(ok.code, "CONFIRMED_DONE", JSON.stringify(ok));
    assert.equal(ok.metrics.step, 4);
    assert.equal((await run()).code, "ALREADY_DONE");
    assert.equal(writes, 1);
    assert.equal(grants, 1);
    done = false;
    delete site.steps;
    delete site.button;
    site.url += "status";
    live.mode = "api";
    site.statusPath = "/check";
    const api = await run();
    assert.equal(api.metrics.postStatus, 200, JSON.stringify(api));
    assert.equal(api.code, "CONFIRMED_DONE");
    assert.equal(writes, 2);
    done = false;
    live.mode = "get";
    live.path = "/status";
    assert.equal((await run()).code, "CONTRACT_INVALID");
    live.path = "/visit";
    site.statusPath = "/jump";
    assert.equal((await run()).code, "NETWORK_ERROR");
    assert.equal(writes, 2);
    site.statusPath = "/check";
    assert.equal((await run()).code, "CONFIRMED_DONE");
    assert.equal(writes, 3);
  },
);
