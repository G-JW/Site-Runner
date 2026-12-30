// Desktop-authorized checkin/v2 adapter. No page data, URLs or script output
// are written to the worker protocol.
import { chromium } from "playwright";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

async function profile(dir, headless, browser) {
  const channel = browser || "msedge";
  if (!["msedge", "chrome", "chromium"].includes(channel))
    throw Error("unsupported browser");
  return chromium.launchPersistentContext(dir, {
    channel: channel === "chromium" ? undefined : channel,
    headless,
    serviceWorkers: "block",
    acceptDownloads: false,
    timeout: 10000,
  });
}

export async function login({ dir, site }, fixture) {
  const ctx = await profile(dir, !!fixture, site.browser);
  try {
    const page = ctx.pages()[0] ?? (await ctx.newPage());
    const closed = new Promise((resolve) => ctx.once("close", resolve));
    await page.goto(site.url, {
      waitUntil: "domcontentloaded",
      timeout: 30000,
    });
    if (fixture) await fixture(page);
    else if (!page.isClosed())
      await Promise.race([
        closed,
        new Promise((resolve) => page.once("close", resolve)),
      ]);
  } finally {
    await ctx.close().catch(() => {});
  }
}

function setupCompiler() {
  const bundled = new URL("./script-runner.ts", import.meta.url);
  const packed = existsSync(bundled);
  if (packed)
    process.env.ESBUILD_BINARY_PATH = fileURLToPath(
      new URL(
        "./esbuild" + (process.platform === "win32" ? ".exe" : ""),
        import.meta.url,
      ),
    );
  return packed ? bundled.href : "../src/main/automation/script-runner.ts";
}

async function runSource(source, page, day, button, metrics) {
  const { runTrustedScript } = await import(setupCompiler());
  const noop = () => {};
  const saved = globalThis.console;
  try {
    globalThis.console = new Proxy(saved, { get: () => noop });
    await runTrustedScript(source, {
      page,
      config: { day, button },
      log: {
        info: () => metrics.info++,
        warn: () => metrics.warn++,
        error: () => metrics.error++,
      },
    });
  } finally {
    globalThis.console = saved;
  }
}

export async function liveCheck({ day, live, readOnly }, permit, progress) {
  const { site, dir, path, mode, source } = live;
  const origin = new URL(site.url).origin;
  const endpoint = new URL(path, site.url);
  const api = mode === "api" || mode === "get";
  const method = mode === "get" ? "GET" : "POST";
  let ctx,
    page,
    phase = "prepare",
    writes = 0,
    clicks = 0,
    opens = 0,
    armed = false,
    intent = false;
  let submission, settlement;
  const metrics = { info: 0, warn: 0, error: 0, blocked: 0 };
  const trace = [["prepare", 0]],
    start = performance.now();
  const enter = (p) => {
    phase = p;
    trace.push([p, Math.round(performance.now() - start)]);
    progress?.(p);
  };
  const result = (code, evidence = "page-state") => ({
    version: "checkin/v2",
    day,
    phase,
    code,
    evidence,
    clicks,
    writes,
    opens,
    trace,
    metrics: { ...metrics, elapsed: Math.round(performance.now() - start) },
    pages: 0,
  });
  const unknown = () => result("SUBMISSION_UNKNOWN");
  const today = () =>
    new Intl.DateTimeFormat("sv-SE", {
      timeZone: site.zone,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
    }).format(new Date()) === day;
  let frame;
  const trusted = () =>
    new URL(page.url()).origin === origin &&
    (!frame || new URL(frame.url()).origin === origin);
  const locator = (k) =>
    (frame ?? page).locator("css=" + site[k].replaceAll("{day}", day));
  const visible = async (k) =>
    site[k] && (await locator(k).first().isVisible());
  async function inspect(identityOnly = false) {
    if (!trusted()) return "UNEXPECTED_ORIGIN";
    if (!today()) return "STATE_UNKNOWN";
    if (await visible("challenge")) return "CHALLENGE_REQUIRED";
    const logged = await visible("loggedIn");
    if (await visible("loginRequired"))
      return logged ? "STATE_CONFLICT" : "LOGIN_REQUIRED";
    if (!logged) return "AUTH_UNKNOWN";
    if (
      !(await visible("accountCheck")) ||
      (await locator("accountCheck").count()) !== 1
    )
      return "ACCOUNT_MISMATCH";
    if (identityOnly) return "identified";
    const done = await visible("doneToday"),
      available = await visible("available"),
      rejected = await visible("rejected");
    if (done && (available || rejected)) return "STATE_CONFLICT";
    if (done) return "done";
    if (rejected) return "rejected";
    return available ? "available" : "STATE_UNKNOWN";
  }
  async function observe(ms, identityOnly = false) {
    const end = Date.now() + ms;
    let state;
    do {
      try {
        state = await inspect(identityOnly);
      } catch (e) {
        if (page.isClosed()) throw e;
        state = "STATE_UNKNOWN";
      }
      if (
        !["AUTH_UNKNOWN", "STATE_UNKNOWN", "ACCOUNT_MISMATCH"].includes(state)
      )
        break;
      await page.waitForTimeout(150);
    } while (Date.now() < end);
    return state;
  }
  async function navigate(url) {
    opens++;
    const response = await page.goto(url, {
      waitUntil: "domcontentloaded",
      timeout: 6500,
    });
    metrics[phase === "open" ? "entryStatus" : "checkStatus"] =
      response?.status();
    if (!trusted()) return "UNEXPECTED_ORIGIN";
    if (response?.status() === 429) return "RATE_LIMITED";
    if (!response?.ok()) return "SITE_UNAVAILABLE";
  }
  try {
    if (
      site.entry !== "readOnly" ||
      endpoint.origin !== origin ||
      !["click", "typescript", "api", "get"].includes(mode) ||
      !today()
    )
      return result("CONTRACT_INVALID");
    const steps = site.steps ? JSON.parse(site.steps) : [];
    if (
      !Array.isArray(steps) ||
      steps.length > 8 ||
      ((steps.length || api) && !site.statusPath)
    )
      return result("CONTRACT_INVALID");
    if (
      mode === "get" &&
      [site.url, new URL(site.statusPath, site.url).href].includes(
        endpoint.href,
      )
    )
      return result("CONTRACT_INVALID");
    ctx = await profile(dir, true, site.browser);
    ctx.setDefaultTimeout(3500);
    page = ctx.pages()[0] ?? (await ctx.newPage());
    ctx.on("response", (r) => {
      if (r.request() === submission) metrics.postStatus = r.status();
    });
    ctx.on("requestfailed", (r) => {
      if (r === submission) metrics.postFailed = 1;
    });
    // Redirected requests can bypass a second route handler. Resolve exactly
    // one HTTP hop here, never letting a 307/308 replay the write.
    async function singleHop(route, write) {
      let response;
      try {
        response = await route.fetch({
          maxRedirects: 0,
          maxRetries: 0,
          timeout: 6500,
        });
        if (write) metrics.postStatus = response.status();
        if (response.status() >= 300 && response.status() < 400) {
          metrics.blocked++;
          await route.abort();
        } else await route.fulfill({ response });
      } catch {
        if (write) metrics.postFailed = 1;
        await route.abort().catch(() => {});
      } finally {
        await response?.dispose().catch(() => {});
      }
    }
    await ctx.route("**/*", async (route) => {
      const req = route.request(),
        url = new URL(req.url());
      if (req.isNavigationRequest() && url.origin !== origin)
        return route.abort();
      const submitGet =
        mode === "get" &&
        req.method() === "GET" &&
        url.origin === origin &&
        url.pathname === endpoint.pathname;
      if (!submitGet && ["GET", "HEAD", "OPTIONS"].includes(req.method())) {
        // Even a read-only navigation redirect must not reach the GET action.
        if (mode === "get" && req.method() === "GET")
          return singleHop(route, false);
        return route.continue();
      }
      if (
        !armed ||
        req.frame() !== (frame ?? page.mainFrame()) ||
        writes ||
        req.method() !== method ||
        (api && url.href !== endpoint.href) ||
        url.origin !== origin ||
        url.pathname !== endpoint.pathname ||
        !today()
      ) {
        metrics.blocked++;
        return route.abort();
      }
      submission = req;
      writes++;
      armed = false;
      settlement = singleHop(route, true);
      await settlement;
    });
    await ctx.routeWebSocket("**/*", (socket) => socket.close());
    enter("open");
    if ((steps.length || api) && !readOnly) {
      const error = await navigate(new URL(site.statusPath, site.url).href);
      if (error) return result(error);
      enter("inspect");
      const initial = await observe(1800);
      if (initial === "done") return result("ALREADY_DONE", "daily-status");
      if (!["available", "STATE_UNKNOWN"].includes(initial))
        return result(initial === "rejected" ? "STATE_UNKNOWN" : initial);
      enter("open");
    }
    const problem = await navigate(
      readOnly && site.statusPath
        ? new URL(site.statusPath, site.url).href
        : site.url,
    );
    if (problem) return result(problem);
    enter("identify");
    if (live.identityOnly) {
      const identity = await observe(2600, true);
      return result(identity === "identified" ? "SIGNED_IN" : identity);
    }
    let state;
    if (!readOnly && steps.length) {
      const end = Date.now() + 12000;
      for (const [i, [op, selector]] of steps.entries()) {
        metrics.step = i + 1;
        enter("navigate");
        state = await observe(1800, true);
        if (state !== "identified") return result(state);
        const target = (frame ?? page).locator(
          "css=" + selector.replaceAll("{day}", day),
        );
        const timeout = Math.min(3000, end - Date.now());
        if (timeout <= 0) return result("TIMEOUT");
        await target.first().waitFor({ state: "visible", timeout });
        if ((await target.count()) !== 1) return result("TARGET_AMBIGUOUS");
        if ((await inspect(true)) !== "identified")
          return result("STATE_CONFLICT");
        if (op === "frame") {
          frame = await (await target.elementHandle()).contentFrame();
          if (!frame || !trusted()) return result("UNEXPECTED_ORIGIN");
        } else if (op === "popup") {
          const [next] = await Promise.all([
            page.waitForEvent("popup", { timeout }),
            target.click({ timeout }),
          ]);
          page = next;
          frame = undefined;
          opens++;
          await page.waitForLoadState("domcontentloaded", { timeout });
        } else if (op === "click") await target.click({ timeout });
        else if (op !== "wait") return result("CONTRACT_INVALID");
        if (metrics.blocked) return result("STATE_CONFLICT");
      }
      enter("inspect");
    }
    state = await observe(2600);
    if (readOnly) {
      enter("reconcile");
      return state === "done"
        ? result("CONFIRMED_DONE", "daily-status")
        : unknown();
    }
    enter("inspect");
    if (state === "done") return result("ALREADY_DONE", "daily-status");
    if (state !== "available")
      return result(state === "rejected" ? "STATE_UNKNOWN" : state);
    // A human already demonstrated the action. Never repeat it on that day,
    // even if the page still claims it is available.
    if (live.demoDay && day <= live.demoDay) return result("STATE_UNKNOWN");
    const button = api ? locator("available") : locator("button");
    const count = await button.count();
    if (count !== 1)
      return result(count ? "TARGET_AMBIGUOUS" : "TARGET_MISSING");
    if (!api) await button.click({ trial: true });
    enter("prepareAction");
    state = await inspect();
    if (state === "done") {
      enter("inspect");
      return result("ALREADY_DONE", "daily-status");
    }
    if (state !== "available" || !trusted() || (await button.count()) !== 1)
      return result("STATE_CONFLICT");
    if (mode === "typescript") {
      // Syntax checks must happen before taking a non-replayable permit.
      try {
        setupCompiler();
        const { transform } = await import("esbuild");
        await transform(source, {
          loader: "ts",
          format: "cjs",
          target: "node20",
          logLevel: "silent",
        });
      } catch (e) {
        metrics.syntaxLine = e.errors?.[0]?.location?.line;
        return result("SCRIPT_ERROR");
      }
    }
    if (steps.length && metrics.blocked) return result("STATE_CONFLICT");
    enter("commit");
    if (!(await permit())) return result("CANCELLED");
    intent = true;
    if ((await inspect()) !== "available" || !trusted() || !today())
      return unknown();
    clicks = 1;
    armed = true;
    try {
      if (mode === "typescript")
        await runSource(
          source,
          frame ?? page,
          day,
          site.button.replaceAll("{day}", day),
          metrics,
        );
      else if (api) {
        await (frame ?? page).evaluate(
          async ([url, method]) => {
            await fetch(url, {
              method,
              cache: "no-store",
              credentials: "same-origin",
              mode: "same-origin",
              redirect: "error",
            });
          },
          [endpoint.href, method],
        );
      } else await button.click();
      enter("verify");
      const until = Date.now() + 3200;
      while (Date.now() < until) {
        await page.waitForTimeout(150);
        // A client may show optimistic success before the server commits.
        // Always re-read the independent status page or reload the entry.
        if (
          writes &&
          (mode !== "click" ||
            (await inspect()) === "done" ||
            (await visible("success")))
        )
          break;
      }
    } catch {
      metrics.actionError = 1; // Reconcile, never replay.
    }
    armed = false;
    await settlement;
    enter("reconcile");
    if (!writes || !today()) return unknown();
    frame = undefined;
    if (page.isClosed()) page = await ctx.newPage();
    if (await navigate(new URL(site.statusPath || site.url, site.url).href))
      return unknown();
    state = await observe(2300);
    if (state === "done") return result("CONFIRMED_DONE", "daily-status");
    if (state === "rejected") return result("SITE_REJECTED", "daily-status");
    return unknown();
  } catch (e) {
    if (intent || (readOnly && !live.identityOnly)) return unknown();
    return result(
      !ctx
        ? /Singleton|already in use/i.test(String(e))
          ? "PROFILE_BUSY"
          : "BROWSER_UNAVAILABLE"
        : e.name === "TimeoutError"
          ? "TIMEOUT"
          : phase === "open"
            ? "NETWORK_ERROR"
            : "SCRIPT_ERROR",
    );
  } finally {
    await ctx?.close().catch(() => {});
  }
}
