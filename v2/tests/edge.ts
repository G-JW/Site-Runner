import { chromium } from "playwright";
const launch = chromium.launch.bind(chromium),
  persistent = chromium.launchPersistentContext.bind(chromium);
chromium.launch = (options) => launch({ ...options, channel: "msedge" });
chromium.launchPersistentContext = (path, options) =>
  persistent(path, { ...options, channel: "msedge" });
