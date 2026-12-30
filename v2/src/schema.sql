PRAGMA foreign_keys=ON;
PRAGMA synchronous=FULL;
CREATE TABLE IF NOT EXISTS versions(
 id INTEGER PRIMARY KEY,task TEXT NOT NULL,spec TEXT NOT NULL,starts INTEGER NOT NULL,ends INTEGER,cursor INTEGER NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS current_plan ON versions(task) WHERE ends IS NULL;
CREATE TABLE IF NOT EXISTS jobs(
 id INTEGER PRIMARY KEY,task TEXT NOT NULL,spec TEXT NOT NULL,version INTEGER REFERENCES versions,
 day TEXT NOT NULL,due INTEGER NOT NULL,cutoff INTEGER NOT NULL,logical TEXT NOT NULL,
 state TEXT DEFAULT 'pending',code TEXT DEFAULT '',generation INTEGER DEFAULT 0,deadline INTEGER,
 repaired INTEGER DEFAULT 0,UNIQUE(task,logical));
CREATE INDEX IF NOT EXISTS pending ON jobs(state,due);
CREATE INDEX IF NOT EXISTS by_day ON jobs(day);
CREATE TABLE IF NOT EXISTS attempts(
 job INTEGER REFERENCES jobs,generation INTEGER,started INTEGER,ended INTEGER,writes INTEGER,phase TEXT,code TEXT,
 PRIMARY KEY(job,generation));
CREATE TABLE IF NOT EXISTS actions(
 key TEXT PRIMARY KEY,job INTEGER,generation INTEGER,stamp INTEGER,confirmed INTEGER DEFAULT 0);
CREATE TABLE IF NOT EXISTS events(
 id INTEGER PRIMARY KEY,day TEXT,kind TEXT,scope TEXT,reason TEXT,snapshot TEXT,created INTEGER,resolved INTEGER DEFAULT 0);
CREATE UNIQUE INDEX IF NOT EXISTS one_report ON events(day) WHERE kind='daily';
CREATE UNIQUE INDEX IF NOT EXISTS incident ON events(scope,reason) WHERE kind='alert' AND resolved=0;
CREATE TABLE IF NOT EXISTS channels(id TEXT PRIMARY KEY,kind TEXT,revision INTEGER,enabled INTEGER);
INSERT OR IGNORE INTO channels VALUES('desktop','desktop',1,1),('mobile','mock',1,1);
CREATE TABLE IF NOT EXISTS deliveries(
 event INTEGER REFERENCES events,channel TEXT,revision INTEGER,state TEXT DEFAULT 'pending',
 tries INTEGER DEFAULT 0,next_try INTEGER DEFAULT 0,response INTEGER,uncertain INTEGER DEFAULT 0,
 PRIMARY KEY(event,channel));
CREATE TABLE IF NOT EXISTS preferences(name TEXT PRIMARY KEY,value TEXT);
INSERT OR IGNORE INTO preferences(name,value) VALUES('database_lineage',hex(randomblob(16)));
CREATE TABLE IF NOT EXISTS drafts(id TEXT,revision INTEGER,request TEXT UNIQUE,body TEXT,stage TEXT DEFAULT 'disabled',PRIMARY KEY(id,revision));
CREATE TABLE IF NOT EXISTS catalog(id TEXT PRIMARY KEY,name TEXT NOT NULL,folder TEXT NOT NULL,adapter TEXT NOT NULL,profile TEXT NOT NULL,cron TEXT NOT NULL,enabled INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS group_schedule(folder TEXT PRIMARY KEY,cron TEXT NOT NULL);
INSERT OR IGNORE INTO catalog VALUES
 ('done','已签示例','示例','done','done','',1),
 ('ready','可签示例','示例','ready','ready','',1),
 ('login','登录示例','示例','login','login','',1);
CREATE TABLE IF NOT EXISTS permissions(client TEXT PRIMARY KEY,expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS access_log(at INTEGER,client TEXT,operation TEXT,allowed INTEGER);
CREATE TABLE IF NOT EXISTS archived_writes(job INTEGER PRIMARY KEY REFERENCES jobs,total INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS delivery_payload(
 event INTEGER NOT NULL,channel TEXT NOT NULL,attempted INTEGER NOT NULL,message TEXT NOT NULL,
 PRIMARY KEY(event,channel),FOREIGN KEY(event,channel) REFERENCES deliveries(event,channel));
CREATE TABLE IF NOT EXISTS manual_queue(position INTEGER PRIMARY KEY,task TEXT UNIQUE NOT NULL,job INTEGER REFERENCES jobs(id),cancelled INTEGER DEFAULT 0);
CREATE TABLE IF NOT EXISTS attempt_details(
 job INTEGER,generation INTEGER,stage TEXT NOT NULL,evidence TEXT NOT NULL,opens INTEGER NOT NULL,
 clicks INTEGER NOT NULL,png TEXT,PRIMARY KEY(job,generation),
 FOREIGN KEY(job,generation) REFERENCES attempts(job,generation) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS browser_sources(site TEXT PRIMARY KEY REFERENCES catalog(id) ON DELETE CASCADE,browser TEXT NOT NULL CHECK(browser IN ('msedge','chrome','chromium')));
CREATE TABLE IF NOT EXISTS visit_options(site TEXT PRIMARY KEY REFERENCES catalog(id) ON DELETE CASCADE,stay INTEGER NOT NULL CHECK(stay BETWEEN 0 AND 60000),challenges INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS attempt_trace(
 job INTEGER,generation INTEGER,entries TEXT NOT NULL,PRIMARY KEY(job,generation),
 FOREIGN KEY(job,generation) REFERENCES attempts(job,generation) ON DELETE CASCADE);
CREATE INDEX IF NOT EXISTS delivery_queue ON deliveries(state,channel,next_try);
CREATE TABLE IF NOT EXISTS manual_policy(channel TEXT PRIMARY KEY, policy TEXT NOT NULL CHECK(policy IN ('normal','alert','all')));
CREATE TABLE IF NOT EXISTS site_scripts(
    id TEXT PRIMARY KEY, bound INTEGER NOT NULL, version INTEGER NOT NULL,
    source TEXT NOT NULL, FOREIGN KEY(id,bound) REFERENCES drafts(id,revision)
);

CREATE TABLE IF NOT EXISTS live_plans(
 draft INTEGER PRIMARY KEY, id TEXT UNIQUE NOT NULL, script INTEGER NOT NULL,
 mode TEXT NOT NULL, path TEXT NOT NULL, trial INTEGER NOT NULL,
 passed INTEGER DEFAULT 0, enabled INTEGER DEFAULT 0, code TEXT DEFAULT 'PENDING');

CREATE TABLE IF NOT EXISTS attempt_metrics(
 job INTEGER, generation INTEGER, metrics TEXT NOT NULL,
 PRIMARY KEY(job,generation),
 FOREIGN KEY(job,generation) REFERENCES attempts(job,generation) ON DELETE CASCADE);

CREATE TABLE IF NOT EXISTS imported_sites(
 id TEXT PRIMARY KEY,label TEXT NOT NULL,folder TEXT,original_policy TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS imported_runs(
 task TEXT REFERENCES imported_sites(id),started TEXT NOT NULL,finished TEXT NOT NULL,
 status TEXT NOT NULL,trigger TEXT NOT NULL,outcome TEXT);
CREATE INDEX IF NOT EXISTS imported_runs_time ON imported_runs(started DESC);

CREATE INDEX IF NOT EXISTS pending_plan_by_task ON jobs(task,due) WHERE state='pending' AND version IS NOT NULL;
CREATE VIEW IF NOT EXISTS live_overview AS SELECT draft, json_object('row',draft,'expected',script,'mode',mode,'path',path,'enabled',enabled=1,'paused',enabled=2,'next',(SELECT min(due) FROM jobs WHERE task='web/'||live_plans.id AND state='pending' AND version IS NOT NULL AND live_plans.enabled=1),'passed',passed,'code',code,'trial',trial) AS details FROM live_plans;
