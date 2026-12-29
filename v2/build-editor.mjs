import { buildSync } from "esbuild";
import { readFileSync } from "node:fs";
const legacy = readFileSync(
  "src/renderer/components/ScriptCodeEditor.tsx",
  "utf8",
);
const declarations = legacy.match(
  /typescriptDefaults\.addExtraLib\(\s*`([^`]+)`/,
);
if (!declarations) throw Error("Missing legacy automation declarations");
buildSync({
  entryPoints: {
    editor: "v2/editor.mjs",
    syntax:
      "node_modules/monaco-editor/esm/vs/language/typescript/ts.worker.js",
    worker: "node_modules/monaco-editor/esm/vs/editor/editor.worker.js",
  },
  outdir: "v2/ui/generated",
  bundle: true,
  minify: true,
  format: "iife",
  platform: "browser",
  target: "es2022",
  loader: { ".ttf": "dataurl", ".svg": "dataurl" },
  define: { AUTOMATION_TYPES: JSON.stringify(declarations[1]) },
  legalComments: "eof",
});
