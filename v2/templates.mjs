// Generate the renderer's data-only copy from the public 0.4.4 definitions.
import { defaultScriptTemplates as defaults } from "../src/shared/script-templates.ts";
import { writeFile } from "node:fs/promises";
await writeFile(
  new URL("templates.json", import.meta.url),
  JSON.stringify(defaults, null, 2) + "\n",
);
