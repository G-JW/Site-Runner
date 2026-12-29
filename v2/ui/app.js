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
const scheme = matchMedia("(prefers-color-scheme: dark)");
el("theme").value = localStorage.theme || "system";
function applyTheme() {
  const value = el("theme").value;
  document.documentElement.dataset.theme =
    value === "system" ? (scheme.matches ? "dark" : "light") : value;
}
scheme.onchange = applyTheme;
el("theme").onchange = () => {
  localStorage.theme = el("theme").value;
  applyTheme();
};
applyTheme();
let data,
  selected = localStorage.selected,
  active;
function view(name) {
  if (name === "log" && data) loadPage();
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
  drawDay();
}
let dayRequest = 0;
async function drawDay() {
  const token = ++dayRequest;
  try {
    const jobs = await invoke("day_jobs", { date: selected });
    if (token !== dayRequest) return;
    data.jobs = jobs;
    draw();
  } catch (error) {
    if (token === dayRequest) el("notice").textContent = String(error);
  }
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
    if (j.code === "LOGIN_REQUIRED" && seen.has(JSON.stringify(j.scope)))
      continue;
    if (j.code === "LOGIN_REQUIRED") seen.add(JSON.stringify(j.scope));
    const affected =
      j.code === "LOGIN_REQUIRED"
        ? jobs.filter(
            (x) =>
              x.code === j.code &&
              JSON.stringify(x.scope) === JSON.stringify(j.scope),
          ).length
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
  button(p, "查看尝试历史", () => {
    el("filterDay").value = selected;
    pageNo = 0;
    view("log");
  });
}
function history() {
  el("messages").replaceChildren();
  for (const {
    message: m,
    attempted,
    mock,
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
      accepted: (mock ?? data.simulation) ? "模拟接收" : "已交给渠道",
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
        (attempted ? " · 最近投递 " + time(attempted) : "") +
        (response ? " · " + response : "") +
        (uncertain ? " · 可能重复" : "") +
        (state === "pending" && next ? " · 下次 " + time(next) : ""),
    );
    if (state === "failed")
      button(line, "仅重试消息", () =>
        action("resend", { id: m.id, client: m.channel }),
      );
    button(line, "查看 " + m.day, () => select(m.day));
  }
  const site = el("filterSite");
  const before = site.value;
  site.replaceChildren();
  make(site, "option", "全部任务").value = "";
  for (const s of data.sites) make(site, "option", s.name).value = s.id;
  site.value = before;
  if (!el("log").hidden) loadPage();
}
let pageNo = 0,
  sequence = 0;
async function loadPage() {
  const token = ++sequence;
  try {
    const attempts = await invoke("records", {
      day: el("filterDay").value,
      task: el("filterSite").value,
      status: el("filterStatus").value,
      index: pageNo,
    });
    if (sequence !== token) return;
    el("attempts").replaceChildren();
    for (const a of attempts) {
      const item = make(
        el("attempts"),
        "div",
        time(a.time) +
          " · " +
          (names[a.name] || a.name) +
          " · " +
          (codes[a.code] || a.code || a.phase),
        "line",
      );
      make(
        item,
        "small",
        "第 " +
          a.generation +
          " 次 · " +
          a.source +
          " · 写入 " +
          (a.writes ?? "未知"),
      );
    }
    if (!attempts.length) make(el("attempts"), "p", "没有匹配的尝试记录");
    el("pageNo").textContent = "第 " + (pageNo + 1) + " 页";
    el("earlier").disabled = pageNo === 0;
    el("more").disabled = attempts.length < 50;
  } catch (e) {
    el("notice").textContent = String(e);
  }
}
for (const id of ["filterDay", "filterSite", "filterStatus"])
  el(id).onchange = () => {
    pageNo = 0;
    loadPage();
  };
el("earlier").onclick = () => {
  pageNo--;
  loadPage();
};
el("more").onclick = () => {
  pageNo++;
  loadPage();
};
el("resetFilter").onclick = () => {
  for (const id of ["filterDay", "filterSite", "filterStatus"])
    el(id).value = "";
  pageNo = 0;
  loadPage();
};
el("keep").oninput = () => {
  el("clean").hidden = true;
  el("cleanInfo").textContent = "";
};
el("preview").onclick = async () => {
  try {
    const n = await invoke("cleanup", { days: el("keep").valueAsNumber });
    el("cleanInfo").textContent = "可以清理 " + n + " 条尝试记录";
    el("clean").hidden = n === 0;
  } catch (e) {
    el("cleanInfo").textContent = String(e);
  }
};
el("clean").onclick = async () => {
  el("clean").hidden = true;
  try {
    await invoke("cleanup", { days: null });
    el("cleanInfo").textContent = "已提交清理请求";
  } catch (e) {
    el("cleanInfo").textContent = String(e);
  }
};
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
  el("testRoutes").replaceChildren();
  for (const channel of data.routes || []) {
    button(el("testRoutes"), (live ? "测试 " : "模拟测试 ") + channel, (e) => {
      const b = e.currentTarget;
      const send = () => {
        b.disabled = true;
        action("test_channel", { client: channel });
        view("log");
      };
      if (!live) return send();
      b.textContent = "确认向 " + channel + " 发送真实测试消息";
      b.onclick = send;
    });
  }
  el("foot").textContent = live
    ? "本地模拟站点 · 通知按私有配置投递"
    : "本地验证 · 仅模拟站点和通知";
  if (!data.error && data.notices.some((n) => n.state === "failed"))
    el("notice").textContent = "有通知未送达，请在记录中查看。";
  for (const s of data.sites) names[s.id] = s.name;
  el("audit").replaceChildren();
  for (const row of data.audit || [])
    make(
      el("audit"),
      "p",
      time(row.at) +
        " · " +
        row.client +
        " · " +
        row.op +
        " · " +
        (row.allowed ? "通过权限检查" : "拒绝"),
    );
  el("permissions").replaceChildren();
  for (const client of ["cli", "mcp"]) {
    const expires = data.permissions?.[client] || 0;
    const allowed = expires * 1000 > Date.now();
    const row = make(
      el("permissions"),
      "div",
      client.toUpperCase() +
        " · " +
        (allowed ? "可提交草稿至 " + time(expires) : "只读"),
      "line row",
    );
    button(row, allowed ? "撤销" : "授权 24 小时", () =>
      action("permission", { client, enabled: !allowed }),
    );
  }
  renderSites();
  await drawDay();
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
  if (!el("time").value) {
    el("time").value = t;
    el("catchUp").checked = d.catchUp !== false;
  }
  el("pause").disabled = !d.enabled;
  el("suspend").textContent = data.paused
    ? "恢复全部自动计划"
    : "暂停全部自动计划";
  el("once").disabled = !!data.paused;
  el("pauseInfo").textContent = data.paused
    ? "全部自动计划已暂停。已到期任务继续执行，恢复后跳过暂停期间的任务。"
    : "";
  if (data.paused && !el("notice").textContent)
    el("notice").textContent = "自动计划已暂停，可在自动化页恢复。";
  el("planStatus").textContent = data.paused
    ? "自动计划已暂停"
    : d.enabled
      ? "每天 " + t + " 运行 · 关闭后按各任务计划运行"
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
  action("daily", {
    hour,
    minute,
    enabled: true,
    catchUp: el("catchUp").checked,
  });
};
el("pause").onclick = () =>
  action("daily", {
    hour: data.daily.hour,
    minute: data.daily.minute,
    catchUp: data.daily.catchUp !== false,
    enabled: false,
  });
el("suspend").onclick = () => action(data.paused ? "resume" : "pause");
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
  const group = el("batchFolder").value;
  return data.sites.filter(
    (s) =>
      (!group || JSON.stringify(s.group) === group) &&
      (s.name + " " + s.group).toLowerCase().includes(q),
  );
}
const pickedSites = new Set();
function updateMove() {
  el("moveBar").hidden = !pickedSites.size;
  el("moveSites").textContent = "移动 " + pickedSites.size + " 项";
}
el("clearSelection").onclick = () => {
  pickedSites.clear();
  renderSites();
};
el("moveSites").onclick = async () => {
  el("moveSites").disabled = true;
  try {
    await change("move", {
      ids: [...pickedSites],
      group: el("destination").value.trim(),
    });
    pickedSites.clear();
    renderSites();
  } catch (error) {
    el("notice").textContent = String(error);
  } finally {
    el("moveSites").disabled = false;
  }
};
let submitting = false;
async function runSelection(ids) {
  if (submitting) return;
  if (!ids.length) {
    el("notice").textContent = "没有符合条件的任务";
    return;
  }
  submitting = true;
  try {
    await change("batch", { ids });
  } catch (error) {
    el("notice").textContent = String(error);
  } finally {
    submitting = false;
  }
}
el("runPicked").onclick = () => runSelection([...pickedSites]);
el("runVisible").onclick = () =>
  runSelection(
    filtered()
      .filter((s) => s.enabled)
      .map((s) => s.id),
  );
el("runAll").onclick = () =>
  runSelection(data.sites.filter((s) => s.enabled).map((s) => s.id));
el("batchFolder").onchange = () => {
  pickedSites.clear();
  renderSites();
};
function renderBatch() {
  const folder = el("batchFolder"),
    before = folder.value;
  folder.replaceChildren();
  make(folder, "option", "全部分组").value = "";
  for (const name of new Set(data.sites.map((s) => s.group)))
    make(folder, "option", name || "未分类").value = JSON.stringify(name);
  folder.value = before;
  if (folder.selectedIndex < 0) folder.value = "";
  const p = el("batchProgress"),
    s = data.manual;
  p.replaceChildren();
  for (const id of [
    "runPicked",
    "runVisible",
    "runAll",
    "moveSites",
    "new",
    "rules",
  ])
    el(id).disabled = !!s?.pending;
  if (!s?.size) return;
  make(
    p,
    "p",
    "手动批次 · 成功 " +
      s.done +
      "/" +
      s.attempted +
      " 次尝试 · 失败 " +
      s.failed.length +
      " · 待核对 " +
      s.unknown +
      " · 未开始 " +
      s.pending +
      " · 已取消 " +
      s.cancelled,
  );
  if (s.pending)
    button(p, "完成当前任务后停止", async (e) => {
      e.currentTarget.disabled = true;
      try {
        await change("stop_batch", {});
      } catch (err) {
        el("notice").textContent = String(err);
      }
    });
  else if (s.failed.length)
    button(p, "重试失败项", () =>
      runSelection(
        s.failed.filter((id) => data.sites.some((t) => t.id === id)),
      ),
    );
}
function renderSites() {
  renderBatch();
  for (const id of pickedSites)
    if (!data.sites.some((s) => s.id === id)) pickedSites.delete(id);
  updateMove();
  const p = el("sites");
  p.replaceChildren();
  if (localStorage.draft)
    button(p, "恢复未保存的草稿", () => edit(JSON.parse(localStorage.draft)));
  for (const s of filtered()) {
    const line = make(p, "div", "", "line row");
    const check = make(line, "input", "");
    check.type = "checkbox";
    check.checked = pickedSites.has(s.id);
    check.setAttribute("aria-label", "选择 " + s.name);
    check.onchange = () => {
      if (check.checked) pickedSites.add(s.id);
      else pickedSites.delete(s.id);
      updateMove();
    };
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
  if (data.manual?.pending)
    for (const b of p.querySelectorAll("button")) b.disabled = true;
}
el("query").oninput = () => {
  pickedSites.clear();
  renderSites();
};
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

// Legacy templates remain inert. No source is sent to the scheduling worker.
const fields = { name: "名称", description: "简介", instructions: "使用说明" };
for (const [field, label] of Object.entries(fields)) {
  for (const lang of ["zh-CN", "en"]) {
    const row = make(el("translations"), "label", label + " · " + lang);
    const input = make(row, "input", "");
    input.name = field + lang;
    input.required = field === "name";
  }
}
let templates = [],
  editingId = "",
  importFile;
function openTemplate(item = {}) {
  editingId = item.id || "";
  for (const field of Object.keys(fields))
    for (const lang of ["zh-CN", "en"])
      el("templateForm").elements.namedItem(field + lang).value =
        item[field]?.[lang] || "";
  el("source").value = item.script || "";
  el("templateError").textContent = "";
  el("source").oninput();
  el("templateEditor").showModal();
}
el("source").oninput = () => {
  const value = el("source").value.trim();
  el("sourceNote").textContent = !value
    ? "仅访问不会证明签到成功。"
    : !value.includes("export default")
      ? "旧版脚本需要默认导出 run 函数。"
      : "旧版按正常返回判定执行成功。请另行检查登录状态、当日状态和提交后的证据。";
};
el("templateForm").onsubmit = async (e) => {
  e.preventDefault();
  const form = new FormData(e.target);
  const item = { id: editingId, script: el("source").value || null };
  for (const key of Object.keys(fields))
    item[key] = { "zh-CN": form.get(key + "zh-CN"), en: form.get(key + "en") };
  try {
    await invoke("catalog", { op: "template_save", value: item });
    el("templateEditor").close();
    await reloadTemplates();
  } catch (err) {
    el("templateError").textContent = String(err);
  }
};
el("discardTemplate").onclick = () => el("templateEditor").close();
el("addTemplate").onclick = () => openTemplate();
async function reloadTemplates() {
  el("templateNotice").textContent = "";
  el("templateFile").hidden = true;
  el("templateText").value = "";
  el("templatePreview").replaceChildren();
  importFile = null;
  el("restoreTemplates").textContent = "恢复六个默认模板";
  templates = await invoke("templates");
  const list = el("templateList");
  list.replaceChildren();
  for (const t of templates) {
    const row = make(list, "div", "", "row line");
    const check = make(row, "input", "");
    check.type = "checkbox";
    check.value = t.id;
    check.setAttribute("aria-label", "导出 " + t.name["zh-CN"]);
    const info = make(row, "div", t.name["zh-CN"], "info");
    make(info, "small", t.description["zh-CN"]);
    button(row, "编辑", () => openTemplate(t));
    button(row, "复制", () => openTemplate({ ...t, id: "" }));
    button(row, "删除", (e) => {
      e.target.textContent = "确认删除";
      e.target.onclick = () => templateAction("template_remove", { id: t.id });
    });
  }
}
async function templateAction(op, value) {
  try {
    await invoke("catalog", { op, value });
    await reloadTemplates();
  } catch (e) {
    el("templateNotice").textContent = String(e);
  }
}
el("restoreTemplates").onclick = (e) => {
  if (e.target.textContent.includes("确认"))
    return templateAction("template_restore", {});
  e.target.textContent = "确认替换整个模板库（含自定义模板）";
};
el("library").onclick = async () => {
  el("templates").showModal();
  try {
    await reloadTemplates();
  } catch (e) {
    el("templateNotice").textContent = String(e);
  }
};
el("closeTemplates").onclick = () => el("templates").close();
el("exportTemplates").onclick = () => {
  const ids = new Set(
    [...el("templateList").querySelectorAll(":checked")].map((x) => x.value),
  );
  if (!ids.size) {
    el("templateNotice").textContent = "请先选择模板";
    return;
  }
  el("templateNotice").textContent =
    "复制下方 JSON 即可导出。请先检查脚本中的私密信息。";
  el("templateFile").hidden = false;
  el("templatePreview").replaceChildren();
  el("confirmTemplates").hidden = true;
  el("templateText").readOnly = true;
  el("templateText").value = JSON.stringify(
    {
      format: "site-runner-templates",
      version: 1,
      templates: templates
        .filter((t) => ids.has(t.id))
        .map(({ id, ...t }) => t),
    },
    null,
    2,
  );
  el("templateText").select();
};
el("importTemplates").onclick = () => {
  el("templateNotice").textContent =
    "粘贴模板文件内容，勾选要导入的条目。重名将自动编号。";
  el("templateFile").hidden = false;
  el("templateText").readOnly = false;
  el("templateText").value = "";
  el("templatePreview").replaceChildren();
  el("confirmTemplates").hidden = true;
  el("templateText").focus();
};
el("templateText").oninput = () => {
  const preview = el("templatePreview");
  preview.replaceChildren();
  el("confirmTemplates").hidden = true;
  try {
    const raw = el("templateText").value;
    if (new TextEncoder().encode(raw).length > 10000000) throw Error();
    const file = JSON.parse(raw);
    if (
      file.format !== "site-runner-templates" ||
      file.version !== 1 ||
      !Array.isArray(file.templates) ||
      !file.templates.length ||
      file.templates.length > 500
    )
      throw Error();
    for (const [i, t] of file.templates.entries()) {
      for (const k of Object.keys(fields))
        for (const lang of ["zh-CN", "en"])
          if (
            typeof t[k]?.[lang] !== "string" ||
            (k === "name" && !t[k][lang].trim())
          )
            throw Error();
      if (t.script !== null && typeof t.script !== "string") throw Error();
      const label = make(preview, "label", t.name["zh-CN"] + " · " + t.name.en);
      const check = make(label, "input", "");
      check.type = "checkbox";
      check.checked = true;
      check.value = i;
    }
    importFile = file;
    el("confirmTemplates").hidden = false;
  } catch {
    preview.textContent = "请检查文件大小、版本、双语字段及脚本。";
  }
};
el("confirmTemplates").onclick = () =>
  templateAction("template_import", {
    format: importFile.format,
    version: 1,
    templates: [...el("templatePreview").querySelectorAll(":checked")].map(
      (x) => importFile.templates[Number(x.value)],
    ),
  });

let recordEpoch = 0;
let recording = false,
  recorded = "";
function resetRecording() {
  recordEpoch++;
  if (recording) invoke("record_lab", { cancel: true }).catch(() => {});
  recorded = "";
  el("useRecording").hidden = true;
  el("recordStatus").textContent =
    "仅在模拟页操作，关闭录制浏览器结束。请勿输入个人信息。";
}
el("templateEditor").onclose = resetRecording;
el("recordLab").onclick = async () => {
  if (recording) {
    resetRecording();
    return;
  }
  recording = true;
  const epoch = ++recordEpoch;
  el("recordLab").textContent = "取消录制";
  el("useRecording").hidden = true;
  el("recordStatus").textContent =
    "正在录制模拟页。关闭 Edge 录制窗口后可预览，原脚本将保留。";
  try {
    const script = await invoke("record_lab", { cancel: false });
    if (epoch === recordEpoch && el("templateEditor").open) {
      recorded = script;
      el("recordStatus").textContent = script;
      el("useRecording").hidden = false;
    }
  } catch (error) {
    if (epoch === recordEpoch && el("templateEditor").open)
      el("recordStatus").textContent = String(error);
  } finally {
    recording = false;
    el("recordLab").textContent = "录制 Edge 模拟页";
  }
};
el("useRecording").onclick = () => {
  if (!recorded || recording) return;
  el("source").value = recorded;
  el("source").oninput();
  resetRecording();
};
