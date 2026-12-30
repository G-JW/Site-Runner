import { liveCheck, login } from "./live.mjs";
import { chromium } from "playwright";
import { createInterface } from "node:readline";
import { scenario } from "./scenario.mjs";
const input = createInterface({ input: process.stdin });
const lines = input[Symbol.asyncIterator]();
let browser, source;
async function openBrowser(options) {
  const channel = options.browser ?? "msedge";
  if (!["msedge", "chrome", "chromium"].includes(channel))
    throw Error("invalid browser source");
  const key = channel + ":" + !!options.headed;
  if (browser && key !== source) {
    await browser.close();
    browser = undefined;
  }
  source = key;
  browser ??= await chromium.launch({
    channel: channel === "chromium" ? undefined : channel,
    headless: !options.headed,
    timeout: 10000,
  });
}
async function execute(options, single = false) {
  const { id } = options;
  const progress =
    !single && options.progress === true
      ? (phase) => console.log(JSON.stringify({ progress: id, phase }))
      : undefined;
  const adapter = options.live ? (_, ...args) => liveCheck(...args) : scenario;
  const result = await adapter(
    browser,
    options,
    async () => {
      console.log(single ? "intent" : JSON.stringify({ intent: id }));
      const reply = await lines.next();
      if (reply.done) return false;
      return single
        ? reply.value === "grant"
        : JSON.parse(reply.value).grant === id;
    },
    progress,
  );
  console.log(JSON.stringify({ ...result, id }));
}
try {
  if (process.argv[2] === "--identity") {
    const live = JSON.parse((await lines.next()).value);
    const result = await liveCheck(
      {
        live: { ...live, identityOnly: true, mode: "click", path: "/" },
        day: live.day,
        readOnly: true,
      },
      async () => false,
    );
    console.log(JSON.stringify(result.code));
  } else if (process.argv[2] === "--login") {
    await login(JSON.parse((await lines.next()).value));
  } else if (process.argv[2]) {
    const options = JSON.parse(process.argv[2]);
    await openBrowser(options);
    await execute(options, true);
  } else
    while (true) {
      const command = await lines.next();
      if (command.done) break;
      const options = JSON.parse(command.value);
      const group = options.batch ?? [options];
      if (
        !Array.isArray(group) ||
        !group.length ||
        group.length > 10 ||
        new Set(group.map((o) => o.id)).size !== group.length ||
        group.some(
          (o) =>
            (typeof o.id !== "string" && !Number.isSafeInteger(o.id)) ||
            o.browser !== group[0].browser ||
            o.headed !== group[0].headed,
        )
      )
        break;
      if (group.some((o) => o.live)) {
        if (group.length !== 1) break;
      } else await openBrowser(group[0]);
      // stdin replies are consumed in intent order and checked against each lease.
      await Promise.all(
        group.map((o) =>
          execute(o).catch(() =>
            console.log(JSON.stringify({ id: o.id, error: true })),
          ),
        ),
      );
    }
} finally {
  input.close();
  await browser?.close();
}
