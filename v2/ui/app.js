const {
  core: { invoke },
  event: { listen },
} = window.__TAURI__;
const el = (id) => document.getElementById(id);
const pad = (n) => String(n).padStart(2, "0");
const iso = (d) =>
  [d.getFullYear(), pad(d.getMonth() + 1), pad(d.getDate())].join("-");
const time = (t) =>
  new Date(t * 1000).toLocaleString("zh-CN", { hour12: false });
const names = { done: "已签示例", ready: "可签示例", login: "登录示例" };
const codes = {
  ALREADY_DONE: "今日已签到",
  CHECKED_IN: "签到成功",
  CONFIRMED_DONE: "已核对完成",
  SUBMISSION_UNKNOWN: "可能已提交",
  LOGIN_REQUIRED: "登录失效",
  OFFLINE: "错过计划",
  CANCELLED: "已停止",
  BROWSER_UNAVAILABLE: "浏览器不可用",
};
const make = (parent, tag, text, cls = "") => {
  const n = document.createElement(tag);
  n.className = cls;
  n.textContent = text;
  parent.append(n);
  return n;
};
function button(p, text, fn, cls) {
  const b = make(p, "button", text, cls);
  b.onclick = fn;
  return b;
}
let data,
  selected = localStorage.selected,
  active;
function view(name) {
  for (const id of ["home", "log", "plans", "settings"])
    el(id).hidden = id !== name;
  for (const b of document.querySelectorAll("[data-view]"))
    b.classList.toggle("active", b.dataset.view === name);
}
for (const b of document.querySelectorAll("[data-view]"))
  b.onclick = () => view(b.dataset.view);
function select(d) {
  localStorage.selected = selected = d;
  view("home");
  draw();
}
function move(n) {
  const d = new Date(selected + "T12:00:00");
  d.setDate(1);
  d.setMonth(d.getMonth() + n);
  select(iso(d));
}
el("prev").onclick = () => move(-1);
el("next").onclick = () => move(1);
el("today").onclick = () => select(data.today);
function style(s) {
  if (!s?.total) return "";
  if (s.unknown || s.missed) return "warn";
  if (s.pending) return "progress";
  return s.done === s.total ? "good" : s.failed === s.total ? "fail" : "some";
}
function draw() {
  const focus = document.activeElement.dataset.date;
  const start = new Date(selected + "T12:00:00");
  start.setDate(1);
  el("label").textContent =
    start.getFullYear() + " 年 " + (start.getMonth() + 1) + " 月";
  const grid = el("grid");
  grid.replaceChildren();
  for (const w of "一二三四五六日") make(grid, "small", "周" + w);
  for (let i = 0; i < (start.getDay() + 6) % 7; i++) make(grid, "span", "");
  for (let i = 1; start.getDate() === i; i++, start.setDate(i)) {
    const key = iso(start),
      s = data.days[key];
    const b = button(
      grid,
      i,
      () => select(key),
      (key > data.today ? "future" : style(s)) +
        (selected === key ? " picked" : ""),
    );
    b.dataset.date = key;
    b.setAttribute("aria-pressed", String(selected === key));
    b.title =
      key +
      (s
        ? " 完成 " +
          s.done +
          "/" +
          s.total +
          "，失败 " +
          s.failed +
          "，待核对 " +
          s.unknown +
          "，遗漏或停止 " +
          s.missed +
          "，待运行或运行中 " +
          s.pending
        : " 无计划");
    b.setAttribute("aria-label", b.title);
    if (s)
      b.style.setProperty(
        "--ratio",
        (100 * (s.total - s.pending)) / s.total + "%",
      );
    if (key === focus) b.focus();
  }
  const p = el("summary"),
    s = data.days[selected];
  const open = p.querySelector("details")?.open;
  p.replaceChildren();
  const today = selected === data.today;
  make(p, "small", (today ? "今天 · " : "") + selected);
  if (!s) {
    make(p, "h1", today ? "今天没有计划" : "这一天没有计划");
    if (today) button(p, "安排模拟任务", () => view("plans"), "primary");
    return;
  }
  make(p, "h1", "完成 " + s.done + "/" + s.total);
  if (s.done === s.total)
    make(
      p,
      "p",
      (today ? "今天" : "当天") +
        "全部完成" +
        (s.recovered ? " · " + s.recovered + " 项已恢复" : ""),
    );
  if (s.next) make(p, "p", "下次计划 · " + time(s.next));
  if (s.pending && !s.next) make(p, "p", "正在执行");
  const jobs = data.jobs.filter((j) => j.day === selected);
  for (const j of jobs.filter((j) =>
    ["unknown", "failed", "missed", "stopped"].includes(j.state),
  )) {
    const line = make(
      p,
      "div",
      (names[j.name] || j.name) + " · " + (codes[j.code] || j.code),
      "line row",
    );
    if (today && (j.code === "LOGIN_REQUIRED" || j.state === "unknown"))
      button(
        line,
        j.state === "unknown" ? "核对结果" : "模拟重新登录",
        () => action("retry", { id: j.id }),
        "primary",
      );
  }
  if (s.done) {
    const d = make(p, "details", "");
    d.open = !!open;
    make(d, "summary", "已完成 " + s.done + " 项");
    for (const j of jobs.filter((j) => j.state === "done"))
      make(d, "p", (names[j.name] || j.name) + " · " + codes[j.code]);
  }
  make(p, "hr", "");
  button(p, "查看尝试历史", () => view("log"));
}
function history() {
  el("messages").replaceChildren();
  for (const { message: m } of data.notices) {
    const line = make(
      el("messages"),
      "div",
      (m.channel === "desktop" ? "电脑" : "手机") + " · " + m.title,
      "line",
    );
    make(line, "p", m.body);
    button(line, "查看 " + m.day, () => select(m.day));
  }
  el("attempts").replaceChildren();
  for (const a of data.attempts) {
    const j = data.jobs.find((j) => j.id === a.id);
    make(
      el("attempts"),
      "div",
      time(a.time) +
        " · " +
        (names[j?.name] || a.id) +
        " · " +
        (codes[a.code] || a.code || a.phase) +
        " · 写入 " +
        (a.writes ?? "未知"),
      "line",
    );
  }
}
async function refresh() {
  data = await invoke("status");
  el("notice").textContent = data.error || "";
  if (!data.today) return;
  selected ||= data.today;
  draw();
  history();
  el("drafts").replaceChildren();
  if (!data.drafts.length) make(el("drafts"), "p", "暂无本地草稿");
  for (const d of data.drafts) {
    const item = make(
      el("drafts"),
      "div",
      d.name + " · v" + d.revision + " · " + names[d.target] + " · " + d.cron,
      "line",
    );
    make(
      item,
      "p",
      "仅本机模拟档案。检查当日状态，最多点击一次签到，按当日完成标记核验。",
    );
    const [op, text] =
      d.stage === "active"
        ? ["disable", "停止模拟计划"]
        : d.stage === "tested"
          ? ["activate", "试运行通过，确认启用模拟计划"]
          : [
              "trial",
              d.stage === "failed" ? "未通过，重新试运行" : "确认模拟试运行",
            ];
    button(item, text, () => action(op, { id: d.row }));
  }
  const d = data.daily,
    t = pad(d.hour) + ":" + pad(d.minute);
  if (!el("time").value) el("time").value = t;
  el("pause").disabled = !d.enabled;
  el("planStatus").textContent = d.enabled
    ? "每天 " + t + " 运行 · 暂停后保留已到期的任务"
    : "未启用";
  await invoke("rendered", { done: data.days[data.today]?.done || 0 });
}
async function action(op, params = {}) {
  try {
    await invoke("action", { op, ...params });
  } catch (e) {
    el("notice").textContent = String(e);
  }
}
el("once").onclick = () => {
  select(data.today);
  action("schedule");
};
el("save").onclick = () => {
  if (!el("time").reportValidity()) return;
  const [hour, minute] = el("time").value.split(":").map(Number);
  action("daily", { hour, minute, enabled: true });
};
el("pause").onclick = () => action("pause");
el("quit").onclick = () => invoke("quit");
async function check(enabled) {
  el("toggle").disabled = true;
  try {
    active = await invoke("startup", { enabled });
    el("mode").textContent = active ? "登录自启已启用" : "登录自启未启用";
    el("toggle").textContent = active ? "关闭自启" : "启用自启";
    el("toggle").disabled = false;
  } catch (e) {
    el("mode").textContent = String(e);
  }
}
el("later").onclick = () => {
  localStorage.choice = "later";
  view("home");
};
el("toggle").onclick = () => {
  localStorage.choice = "chosen";
  check(!active);
};
view(localStorage.choice ? "home" : "settings");
check(null);
listen("changed", refresh).then(refresh);
