import { createServer } from "node:http";
import { once } from "node:events";
import { checkin, validate } from "./checkin.mjs";
export async function scenario(
  browser,
  {
    name,
    day,
    login = false,
    readOnly = false,
    diagnostics = false,
    visit = null,
  },
  permit,
  progress,
) {
  if (!/^\d{4}-\d\d-\d\d$/.test(day)) throw Error("day");
  let writes = 0,
    opens = 0,
    done = name === "done",
    result;
  const logged = name !== "login" || login;
  const fixture = createServer((req, res) => {
    if (req.url === "/state") {
      if (name === "offline") return res.destroy();
      if (name === "stale503") res.statusCode = 503;
      return res.end(
        JSON.stringify({
          account: "A",
          logged: name === "notLogged" ? "false" : logged,
          day,
          done,
          rejected: name === "rejected" || name === "contradiction",
        }),
      );
    }
    if (req.method === "POST") {
      writes++;
      if (!["offline", "empty", "rejected"].includes(name)) done = true;
      if (name === "offline") return res.destroy();
      return res.end(
        done &&
          !["lost", "stale503", "notLogged", "contradiction"].includes(name)
          ? "done"
          : "unknown",
      );
    }
    if (req.url !== "/") return res.writeHead(404).end();
    opens++;
    if (name === "rate") return res.writeHead(429).end();
    if (name === "flaky" && opens === 1) return res.writeHead(503).end();
    if (name === "redirect")
      return res.writeHead(302, { location: "http://localhost:1/" }).end();
    const button = "<button>签到</button>";
    res.setHeader("Content-Type", "text/html;charset=utf-8");
    res.end(`<main data-account="${name === "wrong" ? "B" : "A"}" data-day="${day}" data-challenge="${name === "challenge" ? "yes" : "no"}" data-status="${done || name === "conflict" ? "done" : "available"}"><p>昨天已签到</p>
 ${!logged ? "<form>请登录</form>" : done ? "<button disabled>已签到</button>" : name === "extra" ? "<button>补签</button>" : button + (name === "double" ? button : "")}</main>
 <script>
 if(${name === "automatic"})fetch('/check',{method:'POST'}).catch(()=>{})
 const m=document.querySelector('main')
 setTimeout(()=>{m.dataset.auth='${logged ? "ok" : "login"}';m.dataset.ready='yes'},50)
 m.addEventListener('pointerover',()=>{if(${name === "late"}){m.dataset.status='done';m.querySelector('button').disabled=true}if(${name === "midnight"})m.dataset.day='next'})
 m.onclick=async()=>{try{if(await (await fetch('/check',{method:'POST'})).text()==='done')m.dataset.status='done'}finally{m.dataset.response='yes'}}
 </script>`);
  });
  fixture.listen(0, "127.0.0.1");
  await once(fixture, "listening");
  const url = "http://127.0.0.1:" + fixture.address().port + "/";
  const context = await browser.newContext({ serviceWorkers: "block" });
  try {
    let forwarded = false,
      armed = false;
    await context.route("**/*", async (route) => {
      const req = route.request();
      if (!req.url().startsWith(url)) return route.abort();
      if (req.method() === "GET")
        return req.url() === url ? route.continue() : route.abort();
      if (
        !armed ||
        readOnly ||
        req.method() !== "POST" ||
        req.url() !== url + "check" ||
        forwarded
      )
        return route.abort();
      forwarded = true;
      try {
        const response = await route.fetch({
          maxRetries: 0,
          maxRedirects: 0,
          timeout: 4000,
        });
        await route.fulfill({ response });
      } catch {
        await route.abort();
      }
    });
    const page = await context.newPage();
    if (visit) {
      progress?.("open");
      const outcome = (code) => ({
        version: "visit",
        trace: [["open", 0]],
        day,
        phase: "open",
        code,
        evidence: "page-state",
        clicks: 0,
      });
      if (
        !Number.isInteger(visit.stayMs) ||
        visit.stayMs < 0 ||
        visit.stayMs > 60000 ||
        typeof visit.detectChallenges !== "boolean"
      )
        result = outcome("CONTRACT_INVALID");
      else
        try {
          const response = await page.goto(url, { timeout: 10000 });
          if (!response?.ok() || page.url() !== url)
            result = outcome("SITE_UNAVAILABLE");
          else {
            await page
              .locator("main[data-ready=yes]")
              .waitFor({ timeout: 3000 });
            if (visit.stayMs) await page.waitForTimeout(visit.stayMs);
            result = outcome(
              visit.detectChallenges &&
                (await page.locator("main[data-challenge=yes]").count())
                ? "CHALLENGE_REQUIRED"
                : "VISITED",
            );
          }
        } catch {
          result = outcome("NETWORK_ERROR");
        }
    } else
      result = await checkin(
        page,
        {
          url,
          day,
          profile: "A",
          entry: name === "visit" ? "write" : "readOnly",
          button: "签到",
          readOnly,
        },
        permit,
        () => {
          armed = true;
        },
        progress,
      );
    // Only this synthetic fixture can produce an image. Never capture a
    // redirect target or any page from a persistent account context.
    if (
      diagnostics &&
      page.url() === url &&
      !["VISITED", "CHECKED_IN", "CONFIRMED_DONE", "ALREADY_DONE"].includes(
        visit ? result.code : validate(result),
      )
    ) {
      try {
        const png = await page.screenshot({
          type: "png",
          timeout: 1500,
          clip: { x: 0, y: 0, width: 640, height: 320 },
        });
        if (png.length <= 192 * 1024) result.png = png.toString("base64");
      } catch {
        /* a missing screenshot must not change the business outcome */
      }
    }
    await page.close();
    return {
      ...result,
      code: visit ? result.code : validate(result),
      writes,
      opens,
      pages: context.pages().length,
    };
  } finally {
    fixture.close();
    await context.close();
  }
}
