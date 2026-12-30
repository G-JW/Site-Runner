// Assemble a local-only test bundle. This is intentionally outside the release pipeline.
import { buildSync } from "esbuild";
import { cpSync, mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
const mac = process.platform === "darwin";
const extension = process.platform === "win32" ? ".exe" : "";
const variant = process.argv.includes("--debug") ? "debug" : "release";
const target = resolve(process.env.CARGO_TARGET_DIR || "v2/target");
const app = join(target, mac ? "Site Runner Lab.app" : "Site Runner Lab");
const bin = join(app, mac ? "Contents/MacOS" : "bin");
const assets = join(app, mac ? "Contents/Resources" : "Resources");
mkdirSync(app);
mkdirSync(bin, { recursive: true });
mkdirSync(assets, { recursive: true });
for (const exe of ["runnerctl", "site-runner-lab"])
  cpSync(join(target, variant, exe + extension), join(bin, exe + extension));
cpSync(process.execPath, join(bin, "node" + extension));
for (const file of [
  "contract.json",
  "scenario.mjs",
  "checkin.mjs",
  "worker.mjs",
  "live.mjs",
  "legacy.mjs",
  "browsers.mjs",
  "record.mjs",
  "tests/lab.mjs",
])
  cpSync(join("v2", file), join(assets, file));
cpSync("src/main/recording/convert.ts", join(assets, "convert.ts"));
buildSync({
  platform: "node",
  format: "esm",
  bundle: true,
  entryPoints: ["v2/portable.ts"],
  outfile: join(assets, "portable.mjs"),
});
buildSync({
  stdin: {
    contents:
      'export {localBrowserPath} from "./src/main/browsers/browser-service.ts"',
    resolveDir: process.cwd(),
  },
  platform: "node",
  format: "esm",
  bundle: true,
  external: ["playwright"],
  outfile: join(assets, "paths.mjs"),
});
cpSync(
  "src/main/automation/script-runner.ts",
  join(assets, "script-runner.ts"),
);
const esbuildDir = realpathSync("node_modules/esbuild");
const platformPackage = "@esbuild/" + process.platform + "-" + process.arch;
const native = createRequire(join(esbuildDir, "package.json")).resolve(
  platformPackage +
    (process.platform === "win32" ? "/esbuild.exe" : "/bin/esbuild"),
);
cpSync(native, join(assets, "esbuild" + extension));
const playwright = realpathSync("node_modules/playwright");
const core = dirname(
  createRequire(join(playwright, "index.js")).resolve(
    "playwright-core/package.json",
  ),
);
for (const [name, src] of [
  ["esbuild", esbuildDir],
  ["playwright", playwright],
  ["playwright-core", core],
]) {
  cpSync(src, join(assets, "node_modules", name), {
    recursive: true,
    filter: (p) =>
      !p.startsWith(join(src, "node_modules")) &&
      !(src === esbuildDir && p === join(src, "bin")),
  });
}
if (mac) {
  cpSync("assets/branding/icon.icns", join(assets, "icon.icns"));
  writeFileSync(
    join(app, "Contents/Info.plist"),
    `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Site Runner Lab</string>
<key>CFBundleIdentifier</key><string>com.siterunner.lab</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>site-runner-lab</string>
<key>CFBundleShortVersionString</key><string>2.0.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>`,
  );
  execFileSync("codesign", ["--force", "--sign", "-", join(assets, "esbuild")]);
  for (const exe of ["node", "runnerctl"])
    execFileSync("codesign", ["--force", "--sign", "-", join(bin, exe)]);
  execFileSync("codesign", ["--force", "--sign", "-", app]);
  execFileSync("codesign", ["--verify", "--deep", "--strict", app]);
}
console.log(app);
