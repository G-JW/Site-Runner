// Development entry. Bundle only the repository's fixed TypeScript modules.
import { buildSync } from "esbuild";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
const dir = mkdtempSync(join(tmpdir(), "lab-portable-"));
try {
  const output = join(dir, "portable.mjs");
  buildSync({
    platform: "node",
    format: "esm",
    bundle: true,
    entryPoints: [fileURLToPath(new URL("./portable.ts", import.meta.url))],
    outfile: output,
  });
  const r = spawnSync(process.execPath, [output, ...process.argv.slice(2)], {
    stdio: "inherit",
  });
  process.exitCode = r.status ?? 1;
} finally {
  rmSync(dir, { recursive: true, force: true });
}
