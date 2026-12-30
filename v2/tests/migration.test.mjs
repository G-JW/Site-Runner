import { test } from "node:test";
import {
  mkdtempSync,
  mkdirSync,
  rmSync,
  readFileSync,
  writeFileSync,
  existsSync,
  statSync,
} from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { DatabaseSync } from "node:sqlite";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { AppDatabase } from "../../src/main/database/database.ts";
test("shadow a synthetic v6 WAL database and restore with automation paused", (t) => {
  const root = mkdtempSync(join(tmpdir(), "迁移 验证-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const file = join(root, "legacy.sqlite");
  const legacy = new AppDatabase(file);
  const sql = legacy.connection;
  sql.exec(`INSERT INTO browser_profiles VALUES('p','fixture','now');
 INSERT INTO sites(id,name,url,enabled,script,browser_profile_id,timeout_ms,schedule_enabled,schedule_cron,created_at,updated_at,schedule_mode)
 VALUES('s','test','https://example.invalid/',1,'fixture script','p',30000,0,'0 9 * * *','now','now','manual');
 INSERT INTO run_records(id,site_id,started_at,finished_at,status,trigger) VALUES('r','s','2026-12-29','2026-12-29','success','manual');
 INSERT INTO notification_channels VALUES('n','demo','ntfy',1,'all','{}','now','now');`);
  const insertChannel = sql.prepare(
    "INSERT INTO notification_channels VALUES(?,?,?,1,?,?,'now','now')",
  );
  insertChannel.run(
    "n2",
    "lab",
    "ntfy",
    "alert",
    JSON.stringify({
      serverUrl: "https://fixture.invalid/proxy/",
      topic: "test",
      token: "synthetic-marker",
    }),
  );
  insertChannel.run(
    "w",
    "w",
    "webhook",
    "normal",
    JSON.stringify({ url: "https://fixture.invalid/private", method: "PATCH" }),
  );
  insertChannel.run(
    "w2",
    "w2",
    "webhook",
    "all",
    JSON.stringify({ url: "https://fixture.invalid/private" }),
  );
  const dir = join(root, "snapshot");
  function ctl(...args) {
    return spawnSync(process.env.RUNNER_CTL || "target/debug/runnerctl", args, {
      encoding: "utf8",
    });
  }
  const r = ctl("shadow", file, dir);
  assert.equal(r.status, 0, r.stderr);
  assert.equal(ctl("shadow", file, dir).status, 1);
  assert.equal(JSON.parse(r.stdout).sites, 1);
  assert.deepEqual(JSON.parse(r.stdout).channelReview, {
    confirmFormat: 2,
    manual: 2,
    enabled: 0,
  });
  assert.doesNotMatch(r.stdout + r.stderr, /synthetic-marker|fixture.invalid/);
  assert.equal(
    sql.prepare("SELECT count(*) n FROM sqlite_master WHERE name='jobs'").get()
      .n,
    0,
  );
  const stage = join(root, "converted");
  const imported = ctl("stage-sites", join(dir, "before.sqlite"), stage);
  assert.equal(imported.status, 0, imported.stderr);
  assert.deepEqual(JSON.parse(imported.stdout), {
    imported: 1,
    skipped: 0,
    scripts: 1,
    records: 1,
    enabled: 0,
  });
  assert.doesNotMatch(imported.stdout, /fixture|secret/);
  const converted = new DatabaseSync(join(stage, "runner.sqlite"));
  assert.equal(
    converted.prepare("select source from site_scripts").get().source,
    "fixture script",
  );
  assert.equal(
    converted.prepare("select count(*) n from live_plans").get().n,
    0,
  );
  assert.equal(converted.prepare("select count(*) n from actions").get().n, 0);
  assert.equal(
    converted.prepare("select status from imported_runs").get().status,
    "success",
  );
  assert.equal(
    converted.prepare("select stage from drafts").get().stage,
    "disabled",
  );
  converted.close();
  legacy.close();
  const db = new DatabaseSync(join(dir, "runner.sqlite"));
  assert.equal(
    db.prepare("SELECT effective FROM legacy_plan").get().effective,
    "daily",
  );
  assert.ok(
    db.prepare("SELECT value FROM preferences WHERE name='paused_at'").get(),
  );
  assert.equal(db.prepare("SELECT count(*) n FROM events").get().n, 0);
  assert.equal(
    db.prepare("SELECT count(*) n FROM channel_review WHERE enabled").get().n,
    0,
  );
  assert.equal(
    db.prepare("SELECT policy FROM channel_review WHERE source='n2'").get()
      .policy,
    "alert",
  );
  assert.equal(
    db.prepare("SELECT review FROM channel_review WHERE source='w'").get()
      .review,
    "manual",
  );
  db.exec("INSERT INTO actions VALUES('synthetic',1,1,1,0)");
  db.close();
  assert.ok(existsSync(join(dir, "before.sqlite.sha256")));
  const preview = ctl("preview-channels", dir);
  assert.equal(preview.status, 0, preview.stderr);
  assert.doesNotMatch(
    preview.stdout + preview.stderr,
    /synthetic-marker|fixture.invalid|demo|lab/,
  );
  assert.deepEqual(
    JSON.parse(preview.stdout).map((c) => c.ready),
    [false, true, false, true],
  );
  const review = join(root, "review");
  assert.equal(ctl("stage-channels", dir, review, "3").status, 1);
  assert.equal(ctl("stage-channels", dir, review, "4", "4").status, 1);
  assert.ok(!existsSync(review));
  const staged = ctl("stage-channels", dir, review, "2", "4");
  assert.equal(staged.status, 0, staged.stderr);
  assert.doesNotMatch(
    staged.stdout + staged.stderr,
    /synthetic-marker|fixture.invalid/,
  );
  const draft = join(review, "channels.review.json");
  assert.ok(!existsSync(join(review, "channels.private.json")));
  if (process.platform !== "win32")
    assert.equal(statSync(draft).mode & 0o777, 0o600);
  const settings = JSON.parse(readFileSync(draft, "utf8"));
  assert.equal(settings.ntfy_manual, "alert");
  assert.equal(settings.webhook_manual, "all");
  assert.equal(settings.webhook_format, "legacy");
  assert.equal(settings.token, "synthetic-marker");
  assert.equal(settings.scheduled, false);
  assert.equal(settings.webhook_site_names, false);
  assert.equal(ctl("stage-channels", dir, review, "2").status, 1);
  const rollback = ctl("rollback", dir);
  assert.equal(rollback.status, 0, rollback.stderr);
  assert.equal(JSON.parse(rollback.stdout).unresolved, 1);
  const restored = new AppDatabase(join(dir, "restore.sqlite"));
  assert.equal(
    restored.connection.prepare("SELECT enabled FROM sites").get().enabled,
    0,
  );
  assert.equal(
    restored.connection.prepare("SELECT script FROM sites").get().script,
    "fixture script",
  );
  assert.equal(
    restored.connection.prepare("SELECT count(*) n FROM run_records").get().n,
    1,
  );
  restored.close();
  writeFileSync(join(dir, "before.sqlite.sha256"), "0".repeat(64));
  const rejected = join(root, "untrusted");
  assert.equal(ctl("preview-channels", dir).status, 1);
  assert.equal(ctl("stage-channels", dir, rejected, "2").status, 1);
  assert.ok(!existsSync(rejected));
});
test("private snapshot restores to a paused copy without replay or inherited permissions", (t) => {
  const root = mkdtempSync(join(tmpdir(), "lab-archive-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const call = (...args) =>
    spawnSync(process.env.RUNNER_CTL || "target/debug/runnerctl", args, {
      encoding: "utf8",
    });
  assert.equal(call("--list-sites", "--user-data", root).status, 0);
  const src = join(root, "runner.sqlite"),
    out = join(root, "archive"),
    copy = join(root, "restored");
  const db = new DatabaseSync(src);
  db.exec(
    "PRAGMA journal_mode=WAL;INSERT INTO permissions VALUES('cli',9999999999); INSERT INTO actions VALUES('fake-action',1,1,1,0); INSERT INTO preferences VALUES('retention','{}')",
  );
  const result = call("backup-lab", src, out);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(call("backup-lab", src, out).status, 1);
  assert.equal(db.prepare("SELECT count(*) n FROM permissions").get().n, 1);
  db.close();
  const checkFile = join(out, "snapshot.sqlite.sha256");
  const checksum = readFileSync(checkFile, "utf8");
  assert.match(checksum, /^[a-f0-9]{64}$/);
  writeFileSync(checkFile, "0".repeat(64));
  assert.equal(
    call("restore-lab", join(out, "snapshot.sqlite"), copy).status,
    1,
  );
  assert.equal(existsSync(copy), false);
  writeFileSync(checkFile, checksum);
  const restored = call("restore-lab", join(out, "snapshot.sqlite"), copy);
  assert.equal(restored.status, 0, restored.stderr);
  assert.deepEqual(JSON.parse(restored.stdout), {
    actions: 1,
    unresolved: 1,
    restoredPaused: true,
  });
  const snapshot = new DatabaseSync(join(copy, "runner.sqlite"));
  assert.equal(
    snapshot.prepare("SELECT count(*) n FROM permissions").get().n,
    0,
  );
  assert.equal(
    snapshot
      .prepare("SELECT count(*) n FROM preferences WHERE name='paused_at'")
      .get().n,
    1,
  );
  assert.equal(
    snapshot
      .prepare("SELECT count(*) n FROM preferences WHERE name='retention'")
      .get().n,
    0,
  );
  snapshot.close();
  const after = join(root, "post"),
    before = join(out, "snapshot.sqlite"),
    newer = join(after, "snapshot.sqlite"),
    rolled = join(root, "rolled");
  const live = new DatabaseSync(src);
  live.exec(
    "UPDATE actions SET confirmed=1; INSERT INTO actions VALUES('later-action',99,1,10,0),('done-action',101,1,11,1)",
  );
  live.close();
  assert.equal(call("backup-lab", src, after).status, 0);
  const recovery = call("rollback-lab", before, newer, rolled);
  assert.equal(recovery.status, 0, recovery.stderr);
  assert.deepEqual(JSON.parse(recovery.stdout), {
    actions: 3,
    unresolved: 1,
    restoredPaused: true,
  });
  assert.doesNotMatch(recovery.stdout, /later-action|done-action/);
  const restoredDb = new DatabaseSync(join(rolled, "runner.sqlite"));
  assert.equal(
    restoredDb
      .prepare("SELECT confirmed FROM actions WHERE key='fake-action'")
      .get().confirmed,
    1,
  );
  assert.equal(
    restoredDb.prepare("SELECT job FROM actions WHERE key='later-action'").get()
      .job,
    0,
  );
  assert.ok(
    restoredDb
      .prepare("SELECT value FROM preferences WHERE name='paused_at'")
      .get(),
  );
  restoredDb.close();
  assert.equal(call("rollback-lab", before, newer, rolled).status, 1);
  const other = join(root, "other");
  mkdirSync(other);
  assert.equal(call("--list-sites", "--user-data", other).status, 0);
  const unrelated = join(root, "unrelated"),
    denied = join(root, "refused");
  assert.equal(
    call("backup-lab", join(other, "runner.sqlite"), unrelated).status,
    0,
  );
  assert.equal(
    call("rollback-lab", before, join(unrelated, "snapshot.sqlite"), denied)
      .status,
    1,
  );
  assert.ok(!existsSync(denied));
  writeFileSync(newer + ".sha256", "0".repeat(64));
  assert.equal(call("rollback-lab", before, newer, denied).status, 1);
  assert.ok(!existsSync(denied));
});

test("archive cleanup protects latest, altered, unrecognized and linked snapshots", async (t) => {
  const { utimesSync, symlinkSync } = await import("node:fs");
  const parent = mkdtempSync(join(tmpdir(), "lab-retention-"));
  t.after(() => rmSync(parent, { force: true, recursive: true }));
  const call = (...args) =>
    spawnSync(process.env.RUNNER_CTL || "target/debug/runnerctl", args, {
      encoding: "utf8",
    });
  assert.equal(call("--list-sites", "--user-data", parent).status, 0);
  for (const [i, name] of ["one", "two", "newest"].entries()) {
    const folder = join(parent, name);
    assert.equal(
      call("backup-lab", join(parent, "runner.sqlite"), folder).status,
      0,
    );
    for (const file of ["snapshot.sqlite", "snapshot.sqlite.sha256"])
      utimesSync(join(folder, file), 100 + i, 100 + i);
  }
  symlinkSync(
    join(parent, "one"),
    join(parent, "alias"),
    process.platform === "win32" ? "junction" : "dir",
  );
  assert.notEqual(
    call("preview-backups", join(parent, "alias"), "30").status,
    0,
  );
  const preview = () =>
    JSON.parse(call("preview-backups", parent, "30").stdout);
  const plan = preview();
  assert.equal(plan.count, 2);
  const apply = (token) => call("clean-backups", parent, "30", token);
  assert.notEqual(apply("0-" + plan.token.split("-")[1]).status, 0);
  const file = join(parent, "two", "snapshot.sqlite");
  utimesSync(file, Date.now() / 1000, Date.now() / 1000);
  assert.notEqual(apply(plan.token).status, 0);
  assert.ok(existsSync(join(parent, "one", "snapshot.sqlite")));
  writeFileSync(join(parent, "two", "extra"), "protected");
  const next = preview();
  assert.equal(next.count, 1);
  assert.equal(apply(next.token).status, 0);
  assert.ok(!existsSync(join(parent, "one", "snapshot.sqlite")));
  assert.ok(existsSync(file));
  assert.ok(existsSync(join(parent, "newest", "snapshot.sqlite")));
});
