import { DatabaseSync } from "node:sqlite";
const [file, url, point] = process.argv.slice(2);
const db = new DatabaseSync(file);
db.exec("CREATE TABLE IF NOT EXISTS journal(phase TEXT)");
if (db.prepare("SELECT phase FROM journal").get()) process.exit(0);
function record(phase) {
  db.prepare("INSERT INTO journal VALUES (?)").run(phase);
  if (point === phase) process.kill(process.pid, "SIGKILL");
}
record("intent");
await fetch(url + "/ready/check", { method: "POST" });
record("submitted");
