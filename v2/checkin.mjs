import contract from "./contract.json" with { type: "json" };
export function validate(v) {
  if (
    v?.version !== contract.version ||
    ![
      "prepare",
      "open",
      "identify",
      "inspect",
      "prepareAction",
      "commit",
      "verify",
      "reconcile",
    ].includes(v.phase) ||
    typeof v.day !== "string" ||
    !/^\d{4}-\d{2}-\d{2}$/.test(v.day) ||
    !Number.isFinite(Date.parse(v.day)) ||
    new Date(v.day).toISOString().slice(0, 10) !== v.day ||
    !["daily-status", "page-state"].includes(v.evidence) ||
    ![0, 1].includes(v.clicks)
  )
    return "CONTRACT_INVALID";
  if (v.code === "SITE_REJECTED") {
    return v.phase === "reconcile" &&
      v.evidence === "daily-status" &&
      v.clicks === 1
      ? v.code
      : "CONTRACT_INVALID";
  }
  if (contract.success.includes(v.code)) {
    const required = {
      CHECKED_IN: "verify",
      CONFIRMED_DONE: "reconcile",
      ALREADY_DONE: "inspect",
    };
    if (
      v.phase !== required[v.code] ||
      v.evidence !== "daily-status" ||
      (v.code === "CHECKED_IN") !== (v.clicks === 1 && v.phase === "verify") ||
      (v.code === "ALREADY_DONE" && v.clicks !== 0)
    )
      return "CONTRACT_INVALID";
    return v.code;
  }
  return contract.failure.includes(v.code) ? v.code : "CONTRACT_INVALID";
}

// Only the host owns the page and the permit callback. Adapters provide data.
export async function checkin(
  page,
  { url, day, profile, entry, button, readOnly = false },
  permit,
  arm,
  progress,
) {
  const until = Date.now() + 30000;
  let phase = "prepare",
    clicks = 0,
    intent = false;
  const started = performance.now(),
    trace = [["prepare", 0]];
  function enter(next) {
    if (next !== phase)
      trace.push([next, Math.round(performance.now() - started)]);
    if (next !== phase) progress?.(next);
    phase = next;
  }
  const result = (code, evidence = "page-state") => ({
    version: contract.version,
    trace,
    phase,
    day,
    code,
    evidence,
    clicks,
  });
  if (entry !== "readOnly" || !day || !button || !profile)
    return result("CONTRACT_INVALID");
  const origin = new URL(url).origin;
  const trusted = () => new URL(page.url()).origin === origin;
  const timeout = () => Math.max(1, Math.min(5000, until - Date.now()));
  const observe = () =>
    page.locator("main").evaluate(
      (m) => ({
        day: m.dataset.day,
        account: m.dataset.account,
        auth: m.dataset.auth,
        status: m.dataset.status,
        challenge: m.dataset.challenge === "yes",
      }),
      undefined,
      { timeout: timeout() },
    );
  const identify = (s) =>
    s.challenge
      ? "CHALLENGE_REQUIRED"
      : s.auth === "login"
        ? "LOGIN_REQUIRED"
        : s.auth !== "ok"
          ? "AUTH_UNKNOWN"
          : s.account !== profile
            ? "ACCOUNT_MISMATCH"
            : s.day !== day
              ? "STATE_UNKNOWN"
              : null;
  const valid = (s) => !identify(s) && s.status === "done";
  try {
    enter("open");
    for (let i = 0; i < 3; i++) {
      let observed;
      const record = (r) => {
        if (r.url() === url) observed = r;
      };
      page.on("response", record);
      const response = await page
        .goto(url, { timeout: timeout() })
        .catch(() => observed);
      page.off("response", record);
      if (response?.status() >= 300 && response.status() < 400)
        return result("UNEXPECTED_ORIGIN");
      if (!response && !trusted()) return result("UNEXPECTED_ORIGIN");
      if (response?.ok()) break;
      const status = response?.status();
      if (status === 429) return result("RATE_LIMITED");
      if (i === 2 || status < 500)
        return result(status ? "SITE_UNAVAILABLE" : "NETWORK_ERROR");
      await new Promise((resolve) =>
        setTimeout(resolve, [1000, 3000][i] + Math.random() * 100),
      );
    }
    if (!trusted()) return result("UNEXPECTED_ORIGIN");
    enter("identify");
    await page.locator("main[data-ready=yes]").waitFor({ timeout: timeout() });
    const target = page
      .locator("main")
      .getByRole("button", { name: button, exact: true, disabled: false });
    for (const step of ["inspect", "prepareAction"]) {
      const s = await observe();
      if (!trusted()) return result("UNEXPECTED_ORIGIN");
      const failure = identify(s);
      if (failure) return result(failure);
      enter(step);
      const n = await target.count();
      if (valid(s)) {
        if (n) return result("STATE_CONFLICT");
        enter(readOnly ? "reconcile" : "inspect");
        return result(
          readOnly ? "CONFIRMED_DONE" : "ALREADY_DONE",
          "daily-status",
        );
      }
      if (readOnly) {
        enter("reconcile");
        return result("SUBMISSION_UNKNOWN");
      }
      if (s.status !== "available") return result("STATE_UNKNOWN");
      if (n !== 1) return result(n ? "TARGET_AMBIGUOUS" : "TARGET_MISSING");
      if (step === "inspect")
        await target.click({ trial: true, timeout: timeout() });
    }
    if (until - Date.now() < 10000) return result("TIMEOUT");
    enter("commit");
    if (!(await permit())) return result("CANCELLED");
    intent = true;
    const final = await observe();
    if (
      !trusted() ||
      identify(final) ||
      final.status !== "available" ||
      (await target.count()) !== 1
    )
      return result("SUBMISSION_UNKNOWN");
    arm();
    clicks++;
    await target.click({ timeout: timeout() });
    enter("verify");
    await page
      .locator("main[data-response]")
      .waitFor({ timeout: timeout() })
      .catch(() => {});
    if (trusted() && valid(await observe()))
      return result("CHECKED_IN", "daily-status");
    enter("reconcile");
    const status = await page.request.get(new URL("state", url).href, {
      timeout: timeout(),
      maxRedirects: 0,
    });
    if (!status.ok()) return result("SUBMISSION_UNKNOWN");
    const state = await status.json();
    if (
      state.account === profile &&
      state.day === day &&
      state.logged === true &&
      typeof state.rejected === "boolean"
    ) {
      if (state.done === true && !state.rejected)
        return result("CONFIRMED_DONE", "daily-status");
      if (state.done === false && state.rejected === true)
        return result("SITE_REJECTED", "daily-status");
    }
    return result("SUBMISSION_UNKNOWN");
  } catch (e) {
    return result(
      intent
        ? "SUBMISSION_UNKNOWN"
        : e.name === "TimeoutError"
          ? "TIMEOUT"
          : "SCRIPT_ERROR",
    );
  }
}
