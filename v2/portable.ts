// Reuse the original parsers. No browser, profile directory or script is opened.
import {
  renameSync,
  existsSync,
  mkdtempSync,
  rmSync,
  chmodSync,
  lstatSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { join, resolve } from "node:path";
import { AppDatabase } from "../src/main/database/database.ts";
import { DataService } from "../src/main/services/data-service.ts";
import {
  exportConfiguration,
  importConfiguration,
  parseConfiguration,
} from "../src/main/configuration.ts";
import { exportSiteRules, parseSiteRules } from "../src/main/site-rules.ts";
import {
  exportTemplates,
  parseTemplateFile,
} from "../src/main/template-files.ts";
function parse(file: string) {
  const info = lstatSync(file);
  if (!info.isFile() || info.size > 10000000) throw Error();
  const raw = JSON.parse(readFileSync(file, "utf8"));
  switch (raw?.format) {
    case "site-runner-configuration":
      return parseConfiguration(raw);
    case "site-runner-sites":
      return {
        format: "site-runner-sites" as const,
        sites: parseSiteRules(raw),
      };
    case "site-runner-templates":
      return {
        format: "site-runner-templates" as const,
        templates: parseTemplateFile(raw),
      };
    default:
      throw Error();
  }
}
function main() {
  const [action, ...args] = process.argv.slice(2);
  if (!["preview", "stage", "stage-settings"].includes(action)) throw Error();
  const out = action === "preview" ? null : args.shift();
  if (!args.length || args.length > 3 || out === "") throw Error();
  const inputs = args.map(parse);
  if (new Set(inputs.map((x) => x.format)).size !== inputs.length)
    throw Error();
  const summary = { sites: 0, templates: 0, profiles: 0, folders: 0 };
  for (const item of inputs) {
    if ("sites" in item) summary.sites += item.sites.length;
    if ("templates" in item) summary.templates += item.templates.length;
    if ("profiles" in item) {
      summary.profiles += item.profiles.length;
      summary.folders += item.folders.length;
    }
  }
  if (Object.values(summary).some((n) => n > 500)) throw Error();
  if (!out) return { preview: true, ...summary };
  // Make the directory only after every input passes validation. Execute
  // original transactions in memory; only emit the final validated snapshot.
  const db = new AppDatabase(":memory:");
  try {
    const data = new DataService(db.connection);
    const config = inputs.find((x) => x.format === "site-runner-configuration");
    if (config) importConfiguration(data, config, action === "stage-settings");
    for (const item of inputs) {
      if (item.format === "site-runner-sites") {
        const id = data.createProfile("Imported rules").id;
        data.importSiteRules(
          item.sites.map((site) => ({ ...site, browserProfileId: id })),
        );
      }
      if (item.format === "site-runner-templates")
        data.importTemplates(item.templates);
    }
    db.connection.exec(
      "INSERT OR REPLACE INTO settings(key,value) VALUES('dailyRunEnabled','false'),('notifyScheduledRuns','false')",
    );
    const portable = exportConfiguration(data);
    if (
      portable.sites.some((x) => x.enabled || x.schedule.enabled) ||
      portable.folders.some((x) => x.schedule.enabled)
    )
      throw Error();
    const files = new Map<string, unknown>([
      ["configuration.json", portable],
      ["templates.json", exportTemplates(data.listTemplates())],
    ]);
    if (portable.sites.length)
      files.set("rules.json", exportSiteRules(data.listSites()));
    const contents = Array.from(files, ([name, obj]) => [
      name,
      JSON.stringify(obj),
    ]);
    if (
      contents.some(([, s]) => Buffer.byteLength(s) > 10000000) ||
      portable.templates.length > 500 ||
      portable.profiles.length > 500
    )
      throw Error();
    parseConfiguration(portable);
    const destination = resolve(out);
    if (existsSync(destination)) throw Error();
    const staging = mkdtempSync(destination + ".partial-");
    try {
      for (const [name, s] of contents)
        writeFileSync(join(staging, name), s, { flag: "wx", mode: 0o600 });
      const path = join(staging, "legacy.sqlite");
      db.connection.prepare("VACUUM INTO ?").run(path);
      chmodSync(path, 0o600);
      if (existsSync(destination)) throw Error();
      renameSync(staging, destination);
    } catch (error) {
      rmSync(staging, { recursive: true, force: true });
      throw error;
    }
    return {
      paused: true,
      ...summary,
      settingsApplied: !!config && action === "stage-settings",
    };
  } finally {
    db.close();
  }
}
try {
  console.log(JSON.stringify(main()));
} catch {
  console.error(
    "无法处理配置。请检查文件格式、大小、关联关系及输出目录是否为新目录。",
  );
  process.exitCode = 1;
}
