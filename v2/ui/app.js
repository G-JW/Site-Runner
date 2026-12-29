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
      (key > data.today
        ? "future"
        : !s && data.incomplete?.includes(key)
          ? "incomplete"
          : style(s)) + (selected === key ? " picked" : ""),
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
    if (!s && data.incomplete?.includes(key)) b.title = key + " 历史记录不全";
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
    make(
      p,
      "h1",
      data.incomplete?.includes(selected)
        ? "历史记录不全"
        : today
          ? "今天没有计划"
          : "这一天没有计划",
    );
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
  const jobs = data.jobs.filter(
    (j) => j.day === selected && !["trial", "manual"].includes(j.source),
  );
  if (today && s.pending) button(p, "停止当前组剩余任务", () => action("stop"));
  const seen = new Set();
  for (const j of jobs.filter((j) =>
    ["unknown", "failed", "missed", "stopped"].includes(j.state),
  )) {
    if (j.code === "LOGIN_REQUIRED" && seen.has(j.scope)) continue;
    if (j.code === "LOGIN_REQUIRED") seen.add(j.scope);
    const affected =
      j.code === "LOGIN_REQUIRED"
        ? jobs.filter((x) => x.code === j.code && x.scope === j.scope).length
        : 1;
    const line = make(
      p,
      "div",
      (affected > 1 ? affected + " 项" : names[j.name] || j.name) +
        " · " +
        (codes[j.code] || j.code),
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
  for (const {
    message: m,
    state,
    tries,
    next,
    response,
    uncertain,
  } of data.notices) {
    const line = make(
      el("messages"),
      "div",
      (m.channel === "desktop" ? "电脑" : "手机") + " · " + m.title,
      "line",
    );
    make(line, "p", m.body);
    const label = {
      accepted: data.simulation ? "模拟接收" : "已交给渠道",
      failed: "未送达",
      pending: "等待发送",
      cancelled: "目的地已变更或停用",
      sending: "发送中",
    };
    make(
      line,
      "p",
      m.channel +
        " · " +
        label[state] +
        " · 尝试 " +
        tries +
        " 次" +
        (response ? " · " + response : "") +
        (uncertain ? " · 可能重复" : "") +
        (state === "pending" && next ? " · 下次 " + time(next) : ""),
    );
    if (state === "failed")
      button(line, "仅重试消息", () => action("resend", { id: m.id }));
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
  if (data.route) {
    selected = localStorage.selected = data.route;
    view("home");
  }
  selected ||= data.today;
  const live = data.simulation === false;
  el("noticeHeading").textContent = live ? "通知投递" : "模拟通知";
  el("routeInfo").textContent = live
    ? "已启用渠道 · " + (data.routes.join("、") || "无")
    : "仅记录模拟消息。未连接真实渠道。";
  el("foot").textContent = live
    ? "本地模拟站点 · 通知按私有配置投递"
    : "本地验证 · 仅模拟站点和通知";
  if (!data.error && data.notices.some((n) => n.state === "failed"))
    el("notice").textContent = "有通知未送达，请在记录中查看。";
  for (const s of data.sites) names[s.id] = s.name;
  renderSites();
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

const form = el("siteForm");
const scenarios = {
  ready: "可签到",
  done: "已签到",
  login: "未登录",
  wrong: "账号不符",
  challenge: "需要验证",
  late: "延迟已签",
  double: "重复按钮",
  extra: "只有补签",
  conflict: "状态冲突",
  rate: "请求限流",
  flaky: "短暂故障",
  lost: "回执丢失",
  offline: "提交断网",
  rejected: "明确拒绝",
  empty: "无业务证据",
  midnight: "跨业务日",
  redirect: "越界跳转",
};
for (const [key, label] of Object.entries(scenarios))
  make(el("adapter"), "option", label).value = key;
function siteValue() {
  const value = Object.fromEntries(new FormData(form));
  value.enabled = form.elements.enabled.checked;
  if (el("policy").value !== "custom") value.cron = el("policy").value;
  return value;
}
function edit(s) {
  for (const [k, v] of Object.entries(s)) {
    if (k === "enabled") form.elements.enabled.checked = v;
    else if (form.elements.namedItem(k)) form.elements.namedItem(k).value = v;
  }
  el("policy").value = !s.cron
    ? ""
    : s.cron === "inherit"
      ? "inherit"
      : "custom";
  el("custom").hidden = el("policy").value !== "custom";
  if (el("custom").hidden) form.elements.cron.value = "";
  el("editError").textContent = "";
  el("editor").showModal();
}
el("policy").onchange = () =>
  (el("custom").hidden = el("policy").value !== "custom");
form.oninput = () => (localStorage.draft = JSON.stringify(siteValue()));
el("discard").onclick = () => {
  delete localStorage.draft;
  el("editor").close();
};
el("new").onclick = () =>
  edit({
    id: "",
    name: "",
    adapter: "ready",
    profile: "",
    group: "",
    cron: "",
    enabled: false,
  });
const change = async (op, value) => {
  await invoke("catalog", { op, value });
  await refresh();
};
form.onsubmit = async (event) => {
  event.preventDefault();
  const value = siteValue();
  if (el("policy").value === "custom" && !value.cron.trim()) {
    el("editError").textContent = "请填写 Cron";
    return;
  }
  try {
    await change("save", value);
    delete localStorage.draft;
    el("editor").close();
  } catch (e) {
    el("editError").textContent = String(e);
  }
};
function filtered() {
  const q = el("query").value.trim().toLowerCase();
  return data.sites.filter((s) =>
    (s.name + " " + s.group).toLowerCase().includes(q),
  );
}
function renderSites() {
  const p = el("sites");
  p.replaceChildren();
  if (localStorage.draft)
    button(p, "恢复未保存的草稿", () => edit(JSON.parse(localStorage.draft)));
  for (const s of filtered()) {
    const line = make(p, "div", "", "line row");
    const info = make(line, "div", s.name, "info");
    make(
      info,
      "small",
      (s.group || "未分类") +
        " · " +
        scenarios[s.adapter] +
        " · " +
        (!s.enabled
          ? "已停用"
          : data.daily.enabled
            ? "全局每日"
            : s.cron === "inherit"
              ? "分组计划"
              : s.cron || "仅手动"),
    );
    const op = async (name, value) => {
      try {
        await change(name, value);
      } catch (e) {
        el("notice").textContent = String(e);
      }
    };
    button(line, "运行", async (e) => {
      e.target.disabled = true;
      await op("manual", { id: s.id });
      view("log");
    });
    button(line, s.enabled ? "停用" : "启用", () =>
      op("save", { ...s, enabled: !s.enabled }),
    );
    button(line, "编辑", () => edit(s));
    button(line, "复制", () =>
      edit({ ...s, id: "", name: s.name + " 副本", enabled: false }),
    );
    if (!["ready", "done", "login"].includes(s.id))
      button(line, "删除", (e) => {
        const b = e.target;
        b.textContent = "确认删除";
        b.onclick = () => op("remove", { id: s.id });
      });
  }
}
el("query").oninput = renderSites;
el("setFolder").onclick = async () => {
  try {
    await change("group", {
      group: el("folder").value.trim(),
      cron: el("expression").value.trim(),
    });
  } catch (e) {
    el("notice").textContent = String(e);
  }
};
el("rules").onclick = () => {
  el("importError").textContent = "";
  el("ruleText").value = JSON.stringify(filtered(), null, 2);
  el("transfer").showModal();
};
el("cancelImport").onclick = () => el("transfer").close();
el("import").onclick = async () => {
  try {
    await change("import", JSON.parse(el("ruleText").value));
    el("transfer").close();
  } catch (e) {
    el("importError").textContent = String(e);
  }
};
listen("changed", refresh).then(refresh);
