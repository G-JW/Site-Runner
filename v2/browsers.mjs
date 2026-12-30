import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import { chromium } from "playwright";
if (process.argv[2] === "install") {
  const cli = join(
    dirname(createRequire(import.meta.url).resolve("playwright/package.json")),
    "cli.js",
  );
  process.argv = [process.execPath, cli, "install", "chromium"];
  await import(pathToFileURL(cli).href);
} else {
  const bundle = new URL("./paths.mjs", import.meta.url);
  const { localBrowserPath } = await import(
    existsSync(bundle) ? bundle : await devPaths()
  );
  if (process.argv[2] === "edge-path")
    console.log(JSON.stringify(localBrowserPath("msedge")));
  else
    console.log(
      JSON.stringify({
        msedge: !!localBrowserPath("msedge"),
        chrome: !!localBrowserPath("chrome"),
        chromium: existsSync(chromium.executablePath()),
      }),
    );
}
async function devPaths() {
  const { buildSync } = await import("esbuild");
  const { fileURLToPath } = await import("node:url");
  const result = buildSync({
    stdin: {
      contents:
        'export {localBrowserPath} from "../src/main/browsers/browser-service.ts"',
      resolveDir: fileURLToPath(new URL(".", import.meta.url)),
    },
    platform: "node",
    bundle: true,
    format: "esm",
    external: ["playwright"],
    write: false,
  });
  return (
    "data:text/javascript;base64," +
    Buffer.from(result.outputFiles[0].contents).toString("base64")
  );
}
