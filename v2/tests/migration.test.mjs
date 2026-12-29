import { test } from "node:test";
import { mkdtempSync, rmSync } from "node:fs";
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
  legacy.close();
  const db = new DatabaseSync(join(dir, "runner.sqlite"));
  assert.equal(
    db.prepare("SELECT effective FROM legacy_plan").get().effective,
    "daily",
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
});
