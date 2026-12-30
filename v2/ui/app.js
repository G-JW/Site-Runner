const {
  core: { invoke },
  event: { listen },
} = window.__TAURI__;
const prefs = window.__LAB_SMOKE__ ? { selected: "2000-01-01" } : localStorage;
const el = (id) => document.getElementById(id);
const english = prefs.language === "en";
const locale = english ? "en" : "zh-CN";
const tr = (key) => (english ? (window.englishLabels[key] ?? key) : key);
document.documentElement.lang = locale;
el("language").value = locale;
el("language").onchange = () => {
  prefs.language = el("language").value;
  location.reload();
};
if (english) {
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  let node;
  while ((node = walker.nextNode())) {
    const key = node.nodeValue.trim().replace(/\s+/g, " ");
    if (Object.hasOwn(window.englishLabels, key)) node.nodeValue = tr(key);
  }
  for (const e of document.querySelectorAll(
    "[placeholder],[aria-label],[title]",
  )) {
    for (const key of ["placeholder", "aria-label", "title"])
      if (e.hasAttribute(key)) e.setAttribute(key, tr(e.getAttribute(key)));
  }
}
const pad = (n) => String(n).padStart(2, "0");
const iso = (d) =>
  [d.getFullYear(), pad(d.getMonth() + 1), pad(d.getDate())].join("-");
const time = (t) =>
  new Date(t * 1000).toLocaleString(english ? "en-GB" : "zh-CN", {
    hour12: false,
  });
const names = {
  done: tr("已签示例"),
  ready: tr("可签示例"),
  login: tr("登录示例"),
};
const codes = {
  ALREADY_DONE: tr("今日已签到"),
  VISITED: tr("页面访问成功"),
  CHECKED_IN: tr("签到成功"),
  CONFIRMED_DONE: tr("已核对完成"),
  SUBMISSION_UNKNOWN: tr("可能已提交"),
  LOGIN_REQUIRED: tr("登录失效"),
  OFFLINE: tr("错过计划"),
  CANCELLED: tr("已停止"),
  BROWSER_UNAVAILABLE: tr("浏览器不可用"),
  CHALLENGE_REQUIRED: tr("需要人工验证"),
  ACCOUNT_MISMATCH: tr("账号不符"),
  AUTH_UNKNOWN: tr("登录状态不明"),
  TARGET_MISSING: tr("没有找到操作按钮"),
  TARGET_AMBIGUOUS: tr("存在多个匹配按钮"),
  STATE_UNKNOWN: tr("当天状态不明"),
  STATE_CONFLICT: tr("状态证据冲突"),
  NETWORK_ERROR: tr("网络异常"),
  TIMEOUT: tr("任务超时"),
  SITE_UNAVAILABLE: tr("站点不可用"),
  UNEXPECTED_ORIGIN: tr("跳转超出允许范围"),
  SITE_REJECTED: tr("站点拒绝提交"),
  RATE_LIMITED: tr("站点限流"),
  CONTRACT_INVALID: tr("返回格式异常"),
  SCRIPT_ERROR: tr("脚本异常"),
  PROFILE_BUSY: tr("档案占用"),
  INTERRUPTED: tr("已中断"),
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
el("theme").value = prefs.theme || "system";
function applyTheme() {
  const value = el("theme").value;
  document.documentElement.dataset.theme =
    value === "system" ? (scheme.matches ? "dark" : "light") : value;
}
scheme.onchange = applyTheme;
el("theme").onchange = () => {
  prefs.theme = el("theme").value;
  applyTheme();
};
applyTheme();
let data,
  selected = prefs.selected,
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
  prefs.selected = selected = d;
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
    document.dispatchEvent(new CustomEvent("day-drawn", { detail: selected }));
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
  el("label").textContent = english
    ? start.toLocaleDateString("en", { month: "long", year: "numeric" })
    : start.getFullYear() + " 年 " + (start.getMonth() + 1) + " 月";
  const grid = el("grid");
  grid.replaceChildren();
  for (const w of english
    ? ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    : Array.from("一二三四五六日", (v) => "周" + v))
    make(grid, "small", w);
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
        ? tr(" 完成 ") +
          s.done +
          "/" +
          s.total +
          tr("，失败 ") +
          s.failed +
          tr("，待核对 ") +
          s.unknown +
          tr("，遗漏或停止 ") +
          s.missed +
          tr("，待运行或运行中 ") +
          s.pending
        : tr(" 无计划"));
    if (!s && data.incomplete?.includes(key))
      b.title = key + tr(" 历史记录不全");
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
  make(p, "small", (today ? tr("今天 · ") : "") + selected);
  if (!s) {
    make(
      p,
      "h1",
      data.incomplete?.includes(selected)
        ? tr("历史记录不全")
        : today
          ? tr("今天没有计划")
          : tr("这一天没有计划"),
    );
    if (today) button(p, tr("安排模拟任务"), () => view("plans"), "primary");
    return;
  }
  make(p, "h1", tr("完成 ") + s.done + "/" + s.total);
  if (s.done === s.total)
    make(
      p,
      "p",
      (today ? tr("今天") : tr("当天")) +
        tr("全部完成") +
        (s.recovered ? " · " + s.recovered + tr(" 项已恢复") : ""),
    );
  if (s.next) make(p, "p", tr("下次计划 · ") + time(s.next));
  if (s.pending && !s.next) make(p, "p", tr("正在执行"));
  const jobs = data.jobs.filter(
    (j) => j.day === selected && !["trial", "manual"].includes(j.source),
  );
  if (today && s.pending)
    button(p, tr("停止当前组剩余任务"), () => action("stop"));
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
      (affected > 1 ? affected + tr(" 项") : names[j.name] || j.name) +
        " · " +
        (codes[j.code] || j.code),
      "line row",
    );
    if (today && (j.code === "LOGIN_REQUIRED" || j.state === "unknown"))
      button(
        line,
        j.state === "unknown" ? tr("核对结果") : tr("模拟重新登录"),
        () => action("retry", { id: j.id }),
        "primary",
      );
  }
  if (s.done) {
    const d = make(p, "details", "");
    d.open = !!open;
    make(d, "summary", tr("已完成 ") + s.done + tr(" 项"));
    for (const j of jobs.filter((j) => j.state === "done"))
      make(d, "p", (names[j.name] || j.name) + " · " + codes[j.code]);
  }
  make(p, "hr", "");
  button(p, tr("查看尝试历史"), () => {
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
      (m.channel === "desktop" ? tr("电脑") : tr("手机")) + " · " + m.title,
      "line",
    );
    make(line, "p", m.body);
    const label = {
      accepted: (mock ?? data.simulation) ? tr("模拟接收") : tr("已交给渠道"),
      failed: tr("未送达"),
      pending: tr("等待发送"),
      cancelled: tr("目的地已变更或停用"),
      sending: tr("发送中"),
    };
    make(
      line,
      "p",
      m.channel +
        " · " +
        label[state] +
        tr(" · 尝试 ") +
        tries +
        tr(" 次") +
        (attempted ? tr(" · 最近投递 ") + time(attempted) : "") +
        (response ? " · " + response : "") +
        (uncertain ? tr(" · 可能重复") : "") +
        (state === "pending" && next ? tr(" · 下次 ") + time(next) : ""),
    );
    if (state === "failed")
      button(line, tr("仅重试消息"), () =>
        action("resend", { id: m.id, client: m.channel }),
      );
    button(line, tr("查看 ") + m.day, () => select(m.day));
  }
  const site = el("filterSite");
  const before = site.value;
  site.replaceChildren();
  make(site, "option", tr("全部任务")).value = "";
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
        tr("第 ") +
          a.generation +
          tr(" 次 · ") +
          a.source +
          tr(" · 写入 ") +
          (a.writes ?? tr("未知")),
      );
      if (a.stage) {
        if (a.trace?.length) {
          const details = make(item, "details", "");
          make(details, "summary", tr("执行过程"));
          for (const [stage, ms] of a.trace)
            make(details, "p", "+" + ms + " ms · " + stages[stage]);
        }
        make(
          item,
          "p",
          (stages[a.stage] || a.stage) +
            " · " +
            (a.evidence === "daily-status"
              ? tr("当日状态证据")
              : tr("页面状态")) +
            tr(" · 访问 ") +
            a.opens +
            tr(" 次 · 点击 ") +
            a.clicks +
            tr(" 次"),
        );
      }
      if (a.code === "SUBMISSION_UNKNOWN")
        make(item, "p", tr("可能已提交，请从日历核对当天状态，不要再次点击。"));
      if (a.code === "LOGIN_REQUIRED")
        make(item, "p", tr("请在日历恢复登录后复查。"));
      if (a.image)
        button(item, tr("查看模拟页截图"), async (e) => {
          const b = e.currentTarget;
          b.disabled = true;
          try {
            const png = await invoke("failure_image", {
              id: a.id,
              generation: a.generation,
            });
            const img = make(item, "img", "");
            img.alt = tr("本地模拟页失败截图");
            img.src = "data:image/png;base64," + png;
            b.textContent = tr("收起截图");
            b.disabled = false;
            b.onclick = () => {
              img.hidden = !img.hidden;
              b.textContent = img.hidden
                ? tr("查看模拟页截图")
                : tr("收起截图");
            };
          } catch {
            b.textContent = tr("截图已清理");
          }
        });
    }
    if (!attempts.length) make(el("attempts"), "p", tr("没有匹配的尝试记录"));
    el("pageNo").textContent = tr("第 ") + (pageNo + 1) + tr(" 页");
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
let pendingRetention = null;
el("autoClean").onclick = async () => {
  const policy = data.retention,
    days = el("keep").valueAsNumber;
  if (!policy) {
    if (!el("keep").reportValidity() || !Number.isInteger(days)) return;
    if (pendingRetention !== days) {
      pendingRetention = days;
      el("autoClean").textContent =
        tr("确认每天清理 ") + days + tr(" 天前的明细和截图");
      return;
    }
  }
  pendingRetention = null;
  try {
    await change("retention", { enabled: !policy, days });
  } catch (error) {
    el("cleanInfo").textContent = String(error);
  }
};
el("keep").oninput = () => {
  pendingRetention = null;
  if (!data.retention) el("autoClean").textContent = tr("启用自动清理");
  el("clean").hidden = true;
  el("cleanInfo").textContent = "";
};
el("preview").onclick = async () => {
  try {
    const n = await invoke("cleanup", { days: el("keep").valueAsNumber });
    el("cleanInfo").textContent = tr("可以清理 ") + n + tr(" 条尝试记录");
    el("clean").hidden = n === 0;
  } catch (e) {
    el("cleanInfo").textContent = String(e);
  }
};
el("clean").onclick = async () => {
  el("clean").hidden = true;
  try {
    const count = await invoke("cleanup", { days: null });
    el("cleanInfo").textContent =
      tr("已清理 ") + count + tr(" 条记录及对应截图");
  } catch (e) {
    el("cleanInfo").textContent = String(e);
  }
};
const stages = {
  prepare: tr("准备"),
  open: tr("访问"),
  identify: tr("身份判断"),
  inspect: tr("状态判断"),
  prepareAction: tr("提交前复查"),
  commit: tr("提交"),
  verify: tr("核验"),
  reconcile: tr("只读核对"),
};

let activitySerial = 0;
function renderActivity(state) {
  if (!state || state.serial <= activitySerial) return;
  activitySerial = state.serial;
  const running = state.active ?? [];
  const line = el("activity");
  line.hidden = !running.length;
  line.textContent = running.length
    ? [
        tr("运行中"),
        ...running.map((r) =>
          [names[r.task] || r.task, stages[r.phase]].join(" · "),
        ),
      ].join(" · ")
    : "";
}
async function refresh() {
  data = await invoke("status");
  el("notice").textContent = data.error || "";
  if (!data.today) return;
  el("about").textContent =
    "Site Runner Lab · " + (data.version || tr("本地验证版"));
  if (data.route) {
    selected = prefs.selected = data.route;
    view("home");
  }
  selected ||= data.today;
  const live = data.simulation === false;
  el("noticeHeading").textContent = live ? tr("通知投递") : tr("模拟通知");
  el("routeInfo").textContent = live
    ? tr("已启用渠道 · ") + (data.routes.join("、") || tr("无"))
    : tr("仅记录模拟消息。未连接真实渠道。");
  if (live && data.manualPolicies) {
    const manual = Object.entries(data.manualPolicies)
      .filter(([name, policy]) => policy && data.routes.includes(name))
      .map(([name, policy]) => name + " (" + policy + ")");
    el("routeInfo").textContent +=
      " · " +
      (data.scheduledNotifications
        ? tr("计划通知已启用")
        : tr("计划通知已关闭")) +
      " · " +
      tr("手动批次通知") +
      " " +
      (manual.join("、") || tr("无"));
  }
  el("testRoutes").replaceChildren();
  for (const channel of data.routes || []) {
    button(
      el("testRoutes"),
      (live ? tr("测试 ") : tr("模拟测试 ")) + channel,
      (e) => {
        const b = e.currentTarget;
        const send = () => {
          b.disabled = true;
          action("test_channel", { client: channel });
          view("log");
        };
        if (!live) return send();
        b.textContent = tr("确认向 ") + channel + tr(" 发送真实测试消息");
        b.onclick = send;
      },
    );
  }
  el("foot").textContent = live
    ? tr("本地模拟站点 · 通知按私有配置投递")
    : tr("本地验证 · 仅模拟站点和通知");
  if (!data.error && data.notices.some((n) => n.state === "failed"))
    el("notice").textContent = tr("有通知未送达，请在记录中查看。");
  for (const s of data.sites) names[s.id] = s.name;
  renderActivity(data.activity);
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
        (row.allowed ? tr("通过权限检查") : tr("拒绝")),
    );
  const policy = data.retention;
  if (!pendingRetention)
    el("autoClean").textContent = policy
      ? tr("关闭自动清理")
      : tr("启用自动清理");
  el("retentionStatus").textContent = policy
    ? tr("保留 ") +
      policy.days +
      tr(" 天 · 下次清理不早于 ") +
      time(policy.next) +
      (policy.last ? tr(" · 上次清理 ") + policy.removed + tr(" 条") : "")
    : tr("自动清理已关闭");
  el("permissions").replaceChildren();
  for (const client of [
    "cli",
    ...Object.keys(data.permissions ?? {}).filter((k) =>
      /^mcp-[A-F0-9]{12}$/.test(k),
    ),
  ]) {
    const expires = data.permissions?.[client] || 0;
    const allowed = expires * 1000 > Date.now();
    const row = make(
      el("permissions"),
      "div",
      (client === "cli" ? "CLI" : client) +
        " · " +
        (allowed
          ? tr("可提交草稿至 ") + time(expires)
          : expires < 0
            ? tr("等待配对至 ") + time(-expires)
            : tr("只读")),
      "line row",
    );
    button(row, allowed ? tr("撤销") : tr("授权 24 小时"), () =>
      action("permission", { client, enabled: !allowed }),
    );
  }
  renderSites();
  await drawDay();
  history();
  el("drafts").replaceChildren();
  if (!data.drafts.length) make(el("drafts"), "p", tr("暂无本地草稿"));
  for (const d of data.drafts) {
    if (d.target === "site") {
      const item = make(
        el("drafts"),
        "div",
        d.name + " · v" + d.revision + " · " + tr("已停用"),
        "line",
      );
      make(item, "p", d.site?.url || "");
      make(
        item,
        "small",
        d.missing?.length
          ? tr("待补充") +
              " · " +
              d.missing.map((k) => tr(intakeLabels[k])).join("、")
          : tr("资料已填写，尚未验证"),
      );
      button(item, tr("编辑站点资料"), () => editIntake(d));
      if (d.revision > 1 || (d.cron && d.site?.zone)) {
        const note = make(item, "small", "");
        button(item, tr("查看变更与计划"), async () => {
          try {
            const r = await invoke("preview_agent", { row: d.row });
            const fields = r.changed.map((key) =>
              key === "cron" ? "Cron" : tr(intakeLabels[key]),
            );
            note.textContent = [
              d.revision > 1 &&
                (fields.length
                  ? tr("相较上一版已修改") +
                    " · " +
                    fields.join(english ? ", " : "、")
                  : tr("与上一版相同")),
              tr("仅预览，不会执行"),
              r.zone,
              ...(r.times.length ? r.times : [tr("无自动触发时间")]),
            ]
              .filter(Boolean)
              .join(" · ");
          } catch (err) {
            note.textContent = String(err);
          }
        });
      }
      continue;
    }
    const item = make(
      el("drafts"),
      "div",
      d.name + " · v" + d.revision + " · " + names[d.target] + " · " + d.cron,
      "line",
    );
    make(
      item,
      "p",
      tr(
        "仅本机模拟档案。检查当日状态，最多点击一次签到，按当日完成标记核验。",
      ),
    );
    const [op, text] =
      d.stage === "active"
        ? ["disable", tr("停止模拟计划")]
        : d.stage === "tested"
          ? ["activate", tr("试运行通过，确认启用模拟计划")]
          : [
              "trial",
              d.stage === "failed"
                ? tr("未通过，重新试运行")
                : tr("确认模拟试运行"),
            ];
    const result = make(item, "small", "");
    button(item, tr("预览未来三次计划"), async () => {
      try {
        const r = await invoke("preview_agent", { row: d.row });
        result.textContent = [
          r.paused && tr("自动计划已暂停"),
          r.zone,
          ...(r.times.length ? r.times : [tr("无自动触发时间")]),
        ]
          .filter(Boolean)
          .join(" · ");
      } catch (err) {
        result.textContent = String(err);
      }
    });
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
    ? tr("恢复全部自动计划")
    : tr("暂停全部自动计划");
  el("once").disabled = !!data.paused;
  el("pauseInfo").textContent = data.paused
    ? tr("全部自动计划已暂停。已到期任务继续执行，恢复后跳过暂停期间的任务。")
    : "";
  if (data.paused && !el("notice").textContent)
    el("notice").textContent = tr("自动计划已暂停，可在自动化页恢复。");
  el("planStatus").textContent = data.paused
    ? tr("自动计划已暂停")
    : d.enabled
      ? tr("每天 ") + t + tr(" 运行 · 关闭后按各任务计划运行")
      : tr("未启用");
  await invoke("rendered", { english, done: data.days[data.today]?.done || 0 });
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
    el("mode").textContent = active
      ? tr("登录自启已启用")
      : tr("登录自启未启用");
    el("toggle").textContent = active ? tr("关闭自启") : tr("启用自启");
    el("toggle").disabled = false;
  } catch (e) {
    el("mode").textContent = String(e);
  }
}
el("later").onclick = () => {
  prefs.choice = "later";
  view("home");
};
el("toggle").onclick = () => {
  prefs.choice = "chosen";
  check(!active);
};
view(prefs.choice ? "home" : "settings");
check(null);

const form = el("siteForm");
const scenarios = {
  ready: tr("可签到"),
  done: tr("已签到"),
  login: tr("未登录"),
  wrong: tr("账号不符"),
  challenge: tr("需要验证"),
  late: tr("延迟已签"),
  double: tr("重复按钮"),
  extra: tr("只有补签"),
  conflict: tr("状态冲突"),
  rate: tr("请求限流"),
  flaky: tr("短暂故障"),
  lost: tr("回执丢失"),
  offline: tr("提交断网"),
  rejected: tr("明确拒绝"),
  empty: tr("无业务证据"),
  midnight: tr("跨业务日"),
  redirect: tr("越界跳转"),
};
for (const [key, label] of Object.entries(scenarios))
  make(el("adapter"), "option", label).value = key;
function toggleVisit() {
  el("stayMs").disabled = el("visitOptions").hidden =
    el("taskType").value !== "visit";
}
el("taskType").onchange = toggleVisit;
function siteValue() {
  const value = Object.fromEntries(new FormData(form));
  value.visit =
    el("taskType").value === "visit"
      ? {
          stayMs: el("stayMs").valueAsNumber,
          detectChallenges: el("detectChallenges").checked,
        }
      : null;
  value.enabled = form.elements.enabled.checked;
  if (el("policy").value !== "custom") value.cron = el("policy").value;
  return value;
}
let previewGeneration = 0;
function clearSchedule() {
  previewGeneration++;
  el("scheduleResult").textContent = "";
}
function edit(s) {
  clearSchedule();
  el("taskType").value = s.visit ? "visit" : "checkin";
  el("stayMs").value = s.visit?.stayMs ?? 5000;
  el("detectChallenges").checked = s.visit?.detectChallenges ?? true;
  toggleVisit();
  form.elements.browser.value = s.browser || "msedge";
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
  el("trialResult").textContent = "";
  el("editor").showModal();
}
el("policy").onchange = () =>
  (el("custom").hidden = el("policy").value !== "custom");
form.oninput = () => {
  clearSchedule();
  prefs.draft = JSON.stringify(siteValue());
  el("trialResult").textContent = "";
};
el("previewSchedule").onclick = async () => {
  if (!form.reportValidity()) return;
  const value = siteValue(),
    generation = ++previewGeneration,
    label = el("scheduleResult");
  if (el("policy").value === "custom" && !value.cron.trim()) {
    label.textContent = tr("请填写 Cron");
    return;
  }
  try {
    const r = await invoke("preview_schedule", { value });
    if (generation !== previewGeneration) return;
    const source = {
      daily: tr("全局每日"),
      folder: tr("分组计划"),
      custom: value.cron ? tr("自定义 Cron") : tr("仅手动"),
    }[r.source];
    label.textContent = [
      r.paused && tr("自动计划已暂停"),
      value.enabled ? source : tr("已停用"),
      r.zone,
      ...(r.times.length ? r.times : [tr("无自动触发时间")]),
    ]
      .filter(Boolean)
      .join(" · ");
  } catch (err) {
    if (generation === previewGeneration) label.textContent = String(err);
  }
};
el("tryDraft").onclick = async () => {
  if (!form.reportValidity()) return;
  const value = siteValue(),
    label = el("trialResult");
  if (el("policy").value === "custom" && !value.cron.trim()) {
    label.textContent = tr("请填写 Cron");
    return;
  }
  const controls = [...form.elements].filter((x) => !x.disabled);
  controls.forEach((x) => (x.disabled = true));
  label.textContent = tr("正在执行");
  try {
    const report = await invoke("try_draft", { value });
    label.textContent =
      (codes[report.code] || report.code) +
      tr(" · 写入 ") +
      (report.writes ?? tr("未知")) +
      (report.evidence ? " · " + report.evidence : "");
  } catch (err) {
    label.textContent = String(err);
  } finally {
    controls.forEach((x) => (x.disabled = false));
  }
};
el("discard").onclick = () => {
  delete prefs.draft;
  el("editor").close();
};
el("new").onclick = () =>
  edit({
    id: "",
    name: "",
    adapter: "ready",
    browser: "msedge",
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
    el("editError").textContent = tr("请填写 Cron");
    return;
  }
  try {
    await change("save", value);
    delete prefs.draft;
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
  el("moveSites").textContent = tr("移动 ") + pickedSites.size + tr(" 项");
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
    el("notice").textContent = tr("没有符合条件的任务");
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
for (let n = 1; n <= 10; n++)
  el("concurrency").add(new Option(String(n), String(n)));
el("concurrency").onchange = async (e) => {
  const field = e.target;
  field.disabled = true;
  try {
    await change("concurrency", { limit: Number(field.value) });
  } catch (error) {
    field.value = data.concurrency ?? 3;
    el("notice").textContent = String(error);
  } finally {
    field.disabled = !!data.manual?.pending;
  }
};
el("batchFolder").onchange = () => {
  pickedSites.clear();
  renderSites();
};
function renderBatch() {
  const folder = el("batchFolder"),
    before = folder.value;
  folder.replaceChildren();
  make(folder, "option", tr("全部分组")).value = "";
  for (const name of new Set(data.sites.map((s) => s.group)))
    make(folder, "option", name || tr("未分类")).value = JSON.stringify(name);
  folder.value = before;
  if (folder.selectedIndex < 0) folder.value = "";
  el("concurrency").value = data.concurrency ?? 3;
  el("concurrency").disabled = !!data.manual?.pending;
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
    tr("手动批次 · 成功 ") +
      s.done +
      "/" +
      s.attempted +
      tr(" 次尝试 · 失败 ") +
      s.failed.length +
      tr(" · 待核对 ") +
      s.unknown +
      tr(" · 未开始 ") +
      s.pending +
      tr(" · 已取消 ") +
      s.cancelled,
  );
  if (s.pending)
    button(p, tr("完成已开始的任务后停止"), async (e) => {
      e.currentTarget.disabled = true;
      try {
        await change("stop_batch", {});
      } catch (err) {
        el("notice").textContent = String(err);
      }
    });
  else if (s.failed.length)
    button(p, tr("重试失败项"), () =>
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
  if (prefs.draft)
    button(p, tr("恢复未保存的草稿"), () => edit(JSON.parse(prefs.draft)));
  for (const s of filtered()) {
    const line = make(p, "div", "", "line row");
    const check = make(line, "input", "");
    check.type = "checkbox";
    check.checked = pickedSites.has(s.id);
    check.setAttribute("aria-label", tr("选择 ") + s.name);
    check.onchange = () => {
      if (check.checked) pickedSites.add(s.id);
      else pickedSites.delete(s.id);
      updateMove();
    };
    const info = make(line, "div", s.name, "info");
    make(
      info,
      "small",
      (s.group || tr("未分类")) +
        " · " +
        (s.visit ? tr("只访问") : tr("标准签到")) +
        " · " +
        scenarios[s.adapter] +
        " · " +
        (!s.enabled
          ? tr("已停用")
          : data.daily.enabled
            ? tr("全局每日")
            : s.cron === "inherit"
              ? tr("分组计划")
              : s.cron || tr("仅手动")),
    );
    const op = async (name, value) => {
      try {
        await change(name, value);
      } catch (e) {
        el("notice").textContent = String(e);
      }
    };
    button(line, tr("运行"), async (e) => {
      e.target.disabled = true;
      await op("manual", { id: s.id });
      view("log");
    });
    button(line, s.enabled ? tr("停用") : tr("启用"), () =>
      op("save", { ...s, enabled: !s.enabled }),
    );
    button(line, tr("编辑"), () => edit(s));
    button(line, tr("复制"), () =>
      edit({ ...s, id: "", name: s.name + tr(" 副本"), enabled: false }),
    );
    if (!["ready", "done", "login"].includes(s.id))
      button(line, tr("删除"), (e) => {
        const b = e.target;
        b.textContent = tr("确认删除");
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
Promise.all([
  listen("execution-phase", (e) => renderActivity(e.payload)),
  listen("changed", refresh),
]).then(refresh);

// Legacy templates remain inert. No source is sent to the scheduling worker.
const fields = {
  name: tr("名称"),
  description: tr("简介"),
  instructions: tr("使用说明"),
};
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
function remember(slot, value) {
  return invoke("scratch", { slot, value }).catch(() => {
    el(slot + "Error").textContent = english
      ? "Could not keep unsaved changes in memory."
      : "未能在内存中保留修改，请先保存再关闭窗口。";
  });
}
function keepTemplate() {
  if (!el("templateEditor").open) return;
  remember("template", {
    item: templateValue(),
    flow: el("flowDialog").open ? visual : null,
  });
}
el("templateForm").addEventListener("input", (e) => {
  if (e.target !== el("source")) keepTemplate();
});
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
  keepTemplate();
  const value = el("source").value.trim();
  el("sourceNote").textContent = !value
    ? tr("仅访问不会证明签到成功。")
    : !value.includes("export default")
      ? tr("旧版脚本需要默认导出 run 函数。")
      : tr(
          "旧版按正常返回判定执行成功。请另行检查登录状态、当日状态和提交后的证据。",
        );
};
function templateValue() {
  const form = new FormData(el("templateForm"));
  const item = { id: editingId, script: el("source").value || null };
  for (const key of Object.keys(fields))
    item[key] = { "zh-CN": form.get(key + "zh-CN"), en: form.get(key + "en") };
  return item;
}
el("templateForm").onsubmit = async (e) => {
  e.preventDefault();
  const item = templateValue();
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
  el("restoreTemplates").textContent = tr("恢复六个默认模板");
  templates = await invoke("templates");
  const list = el("templateList");
  list.replaceChildren();
  for (const t of templates) {
    const row = make(list, "div", "", "row line");
    const check = make(row, "input", "");
    check.type = "checkbox";
    check.value = t.id;
    check.setAttribute("aria-label", tr("导出 ") + t.name["zh-CN"]);
    const info = make(row, "div", t.name[locale], "info");
    make(info, "small", t.description[locale]);
    button(row, tr("编辑"), () => openTemplate(t));
    button(row, tr("复制"), () => openTemplate({ ...t, id: "" }));
    button(row, tr("删除"), (e) => {
      e.target.textContent = tr("确认删除");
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
  if (e.target.textContent.includes(tr("确认")))
    return templateAction("template_restore", {});
  e.target.textContent = tr("确认替换整个模板库（含自定义模板）");
};
el("library").onclick = async () => {
  el("templates").showModal();
  try {
    await reloadTemplates();
    const saved = await invoke("scratch", { slot: "template" });
    const state = await invoke("recording_state");
    if (
      (saved?.item || state?.draft) &&
      el("templates").open &&
      !el("templateEditor").open
    ) {
      openTemplate(saved?.item ?? state.draft);
      if (saved?.flow && window.legacyFlow) {
        el("flowMode").click();
        visual = saved.flow;
        el("flowMessage").value = visual.message;
        renderSteps();
      }
      ownsSession = !!state?.draft;
      await syncRecording();
    }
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
    el("templateNotice").textContent = tr("请先选择模板");
    return;
  }
  el("templateNotice").textContent = tr(
    "复制下方 JSON 即可导出。请先检查脚本中的私密信息。",
  );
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
  el("templateNotice").textContent = tr(
    "粘贴模板文件内容，勾选要导入的条目。重名将自动编号。",
  );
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
    preview.textContent = tr("请检查文件大小、版本、双语字段及脚本。");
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

let recordEpoch = 0,
  ownsSession = false,
  recording = false,
  recorded = "";
function resetRecording() {
  recordEpoch++;
  if (ownsSession) invoke("record_lab", { cancel: true }).catch(() => {});
  ownsSession = recording = false;
  recorded = "";
  el("recordLab").textContent = tr("录制 Edge 模拟页");
  el("useRecording").hidden = true;
  el("recordStatus").textContent = tr(
    "仅在模拟页操作，关闭录制浏览器结束。请勿输入个人信息。",
  );
}
async function syncRecording() {
  if (!ownsSession) return;
  const epoch = ++recordEpoch;
  const state = await invoke("recording_state");
  if (epoch !== recordEpoch || !el("templateEditor").open || !state) return;
  recording = state.running;
  recorded = state.script || "";
  el("recordLab").textContent = recording ? tr("取消录制") : tr("放弃本次录制");
  el("useRecording").hidden = !recorded;
  el("recordStatus").textContent = recording
    ? tr("正在录制模拟页。关闭 Edge 录制窗口后可预览，原脚本将保留。")
    : recorded || tr("录制未生成可用操作");
}
listen("recording-changed", () => syncRecording().catch(() => {}));
let codeEditor, editorAssets;
function disposeEditor() {
  codeEditor?.dispose();
  codeEditor = null;
  el("codeBox").hidden = el("formatCode").hidden = true;
  el("source").hidden = false;
  el("codeMode").textContent = tr("打开代码编辑器");
}
el("templateEditor").onclose = () => {
  if (el("templateEditor").open) return;
  remember("template", false);
  resetRecording();
  disposeEditor();
};
el("codeMode").onclick = async () => {
  if (codeEditor) {
    disposeEditor();
    return;
  }
  const toggle = el("codeMode");
  toggle.disabled = true;
  try {
    editorAssets ??= new Promise((resolve, reject) => {
      const css = document.createElement("link");
      css.rel = "stylesheet";
      css.href = "generated/editor.css";
      const script = document.createElement("script");
      script.src = "generated/editor.js";
      script.onload = resolve;
      script.onerror = reject;
      document.head.append(css, script);
    });
    await editorAssets;
    if (!el("templateEditor").open) return;
    el("codeBox").hidden = el("formatCode").hidden = false;
    el("source").hidden = true;
    codeEditor = window.labEditor(el("codeBox"), el("source"));
    toggle.textContent = tr("切换为纯文本");
  } catch {
    disposeEditor();
    editorAssets = null;
    el("templateError").textContent = tr(
      "代码编辑器资源不可用，可继续使用纯文本。",
    );
  } finally {
    toggle.disabled = false;
  }
};
el("formatCode").onclick = async () => {
  el("templateError").textContent = "";
  try {
    await codeEditor.format();
  } catch {
    el("templateError").textContent = tr("格式化失败，请检查语法。");
  }
};
el("recordLab").onclick = async () => {
  if (ownsSession) {
    resetRecording();
    return;
  }
  const epoch = ++recordEpoch;
  el("recordLab").disabled = true;
  try {
    await invoke("record_lab", { cancel: false, draft: templateValue() });
    if (epoch !== recordEpoch) {
      await invoke("record_lab", { cancel: true });
      return;
    }
    ownsSession = true;
    await syncRecording();
  } catch (err) {
    el("recordStatus").textContent = String(err);
  } finally {
    el("recordLab").disabled = false;
  }
};
el("useRecording").onclick = () => {
  if (!recorded || recording) return;
  if (codeEditor) codeEditor.replace(recorded);
  else el("source").value = recorded;
  el("source").oninput();
  resetRecording();
};

el("updates").onclick = async () => {
  const b = el("updates"),
    label = el("updateResult");
  b.disabled = true;
  label.textContent = tr("正在查询 GitHub 发布信息…");
  try {
    const release = await invoke("check_update");
    label.textContent = release.newer
      ? tr("发现正式版 ") + release.version + tr("。请先查看迁移说明。")
      : tr("未发现可升级的 2.x 正式版。");
  } catch (e) {
    label.textContent = String(e);
  } finally {
    b.disabled = false;
  }
};

let confirmInstall = false;
async function inspectBrowsers(install) {
  const check = el("browserCheck"),
    download = el("installBrowser"),
    output = el("browserResult");
  check.disabled = download.disabled = true;
  confirmInstall = false;
  download.textContent = tr("下载托管 Chromium");
  output.textContent = install ? tr("正在下载，请等待完成") : tr("正在检查");
  try {
    const result = await invoke("browsers", { install });
    download.hidden = result.chromium;
    output.textContent = Object.entries({
      msedge: "Edge",
      chrome: "Chrome",
      chromium: "Chromium",
    })
      .map(([k, name]) => name + " · " + tr(result[k] ? "已安装" : "未检测到"))
      .join(" / ");
  } catch (err) {
    output.textContent = String(err);
  } finally {
    check.disabled = download.disabled = false;
  }
}
el("browserCheck").onclick = () => inspectBrowsers(false);
el("installBrowser").onclick = () => {
  if (confirmInstall) return inspectBrowsers(true);
  el("installBrowser").textContent = tr("确认下载到验证版专用缓存");
  confirmInstall = true;
};

let visual, originalSource;
function previewFlow() {
  if (el("flowDialog").open) keepTemplate();
  const { compileFlow, validateFlow } = window.legacyFlow;
  el("flowError").textContent = "";
  try {
    validateFlow(visual);
    el("flowPreview").textContent = compileFlow(visual) || "";
    el("applyFlow").disabled =
      !el("flowWarning").hidden && !el("replaceFlow").checked;
  } catch {
    el("flowPreview").textContent = "";
    el("flowError").textContent = tr("请检查步骤目标和网址");
    el("applyFlow").disabled = true;
  }
}
function renderSteps() {
  const steps = visual.steps,
    root = el("steps");
  root.replaceChildren();
  steps.forEach((step, i) => {
    const row = make(root, "fieldset", "");
    make(row, "legend", String(i + 1));
    function choose(key, options) {
      const select = make(row, "select", "");
      for (const [value, label] of Object.entries(options))
        make(select, "option", tr(label)).value = value;
      select.value = step[key];
      select.onchange = () => {
        if (key === "action") step.value = "";
        step[key] = select.value;
        renderSteps();
      };
    }
    function input(key, label) {
      const field = make(make(row, "label", tr(label)), "input", "");
      field.value = step[key];
      field.oninput = () => {
        step[key] = field.value;
        previewFlow();
      };
    }
    choose("action", {
      click: "点击元素",
      fill: "填写输入框",
      waitFor: "等待可见",
      assertText: "验证文本",
      skipIfText: "存在则跳过",
      navigate: "打开网址",
    });
    if (["click", "fill", "waitFor"].includes(step.action))
      choose("locator", {
        button: "按钮名称",
        text: "精确文本",
        label: "表单标签",
        selector: "选择器",
      });
    input("target", step.action === "navigate" ? "URL" : "目标");
    if (["fill", "skipIfText"].includes(step.action))
      input("value", step.action === "fill" ? "填写内容" : "跳过说明");
    for (const [offset, label] of [
      [-1, "上移一步"],
      [1, "下移一步"],
      [0, "删除步骤"],
    ]) {
      button(row, tr(label), () => {
        steps.splice(i, 1);
        if (offset) steps.splice(i + offset, 0, step);
        renderSteps();
      }).disabled = i + offset < 0 || i + offset >= steps.length;
    }
  });
  el("addStep").disabled = steps.length >= 100;
  previewFlow();
}
el("flowMode").disabled = !window.legacyFlow;
el("flowMode").onclick = () => {
  originalSource = el("source").value;
  visual = window.legacyFlow.readFlow(originalSource);
  el("flowWarning").hidden = !!visual;
  el("replaceFlow").checked = false;
  visual ??= { version: 1, steps: [], message: "" };
  el("flowMessage").value = visual.message;
  renderSteps();
  el("flowDialog").showModal();
};
el("replaceFlow").onchange = previewFlow;
el("flowMessage").oninput = () => {
  visual.message = el("flowMessage").value;
  previewFlow();
};
el("addStep").onclick = () => {
  visual.steps.push({
    action: "click",
    locator: "button",
    target: "",
    value: "",
  });
  renderSteps();
  el("steps").lastElementChild.querySelector("input").focus();
};
el("cancelFlow").onclick = () => el("flowDialog").close();
el("applyFlow").onclick = () => {
  if (originalSource !== el("source").value) {
    el("flowError").textContent = tr("脚本已变更请重新打开");
    return;
  }
  previewFlow();
  if (el("applyFlow").disabled) return;
  const script = el("flowPreview").textContent;
  if (codeEditor) codeEditor.replace(script);
  else el("source").value = script;
  el("source").oninput();
  el("flowDialog").close();
};
el("flowDialog").onclose = () => {
  if (el("flowDialog").open) return;
  originalSource = visual = null;
  keepTemplate();
  el("steps").replaceChildren();
  el("flowPreview").textContent = el("flowMessage").value = "";
};

let guideGeneration = 0;
function resetGuide() {
  guideGeneration++;
  el("guideOutput").replaceChildren();
}
function guideTargets() {
  resetGuide();
  const scope = el("guideScope").value,
    select = el("guideTarget"),
    old = select.value;
  select.replaceChildren();
  select.hidden = !["site", "folder"].includes(scope);
  const sites = data?.sites || [];
  if (scope === "site")
    for (const site of sites) make(select, "option", site.name).value = site.id;
  if (scope === "folder")
    for (const group of new Set(sites.map((s) => s.group).filter(Boolean)))
      make(select, "option", group).value = group;
  if ([...select.options].some((o) => o.value === old)) select.value = old;
}
el("guide").ontoggle = guideTargets;
el("guideScope").onchange = guideTargets;
el("guideTime").oninput = el("guideTarget").onchange = resetGuide;
el("generateGuide").onclick = async () => {
  resetGuide();
  const generation = guideGeneration,
    output = el("guideOutput");
  try {
    const paths = await invoke("automation_paths");
    if (generation !== guideGeneration) return;
    const commands = window.systemGuide.guide({
      ...paths,
      scope: el("guideScope").value,
      time: el("guideTime").value,
      target: el("guideTarget").value,
    });
    make(
      output,
      "h4",
      {
        macos: "macOS · launchd",
        linux: "Linux · systemd",
        windows: "Windows · PowerShell",
      }[paths.platform],
    );
    for (const [key, label] of Object.entries({
      list: "列出任务",
      run: "单次执行",
      install: "注册每日任务",
      inspect: "查看系统状态",
      disable: "停用系统任务",
      remove: "停用后移除",
    })) {
      const box = make(output, "textarea", "");
      box.setAttribute("aria-label", tr(label));
      box.before(make(output, "h4", tr(label)));
      box.readOnly = true;
      box.value = commands[key];
      box.rows = key === "install" ? 8 : 3;
      box.onfocus = () => box.select();
    }
  } catch {
    output.textContent = tr("请检查时间和目标或确认已安装命令行工具");
  }
};

const intakeLabels = {
  url: "公开网址",
  entry: "打开页面",
  zone: "重置时区",
  profile: "档案别名",
  statusPath: "独立核对路径",
  accountCheck: "账号匹配办法",
  loggedIn: "已登录标志",
  loginRequired: "未登录标志",
  challenge: "人工验证标志",
  available: "可签到标志",
  doneToday: "今日已签标志",
  button: "按钮名称",
  success: "提交成功标志",
  rejected: "明确拒绝标志",
};
const intakeForm = el("intakeForm");
for (const [key, label] of Object.entries(intakeLabels)) {
  if (["url", "entry"].includes(key)) continue;
  const field = make(
    make(
      el(
        ["zone", "profile", "statusPath"].includes(key)
          ? "siteBasics"
          : "siteSignals",
      ),
      "label",
      tr(label),
    ),
    "input",
    "",
  );
  field.name = key;
  field.maxLength = 160;
  if (key === "zone") field.placeholder = "Asia/Shanghai";
  if (key === "statusPath") field.placeholder = "/status";
}
let intakeRevision = 0;
intakeForm.oninput = () =>
  remember("intake", {
    name: el("intakeId").value,
    revision: intakeRevision,
    cron: el("intakeCron").value,
    site: Object.fromEntries(new FormData(intakeForm)),
  });
el("intake").onclose = () => {
  if (!el("intake").open) remember("intake", false);
};
async function editIntake(d) {
  const saved = await invoke("scratch", { slot: "intake" });
  if (saved?.site) d = saved;
  intakeForm.reset();
  intakeRevision = d?.revision || 0;
  el("intakeId").value = d?.name ?? "site-" + crypto.randomUUID().slice(0, 8);
  el("intakeId").readOnly = !!intakeRevision;
  el("intakeCron").value = d?.cron || "";
  for (const [key, val] of Object.entries(d?.site || {}))
    if (Object.hasOwn(intakeLabels, key))
      intakeForm.elements.namedItem(key).value = val;
  el("intakeError").textContent = saved?.site
    ? english
      ? "Restored unsaved site details. Save or cancel before editing another site."
      : "已恢复未保存的站点资料。请保存或取消后再编辑其他站点。"
    : "";
  el("intake").showModal();
}
el("newSiteDraft").onclick = () => editIntake();
el("closeIntake").onclick = () => el("intake").close();
intakeForm.onsubmit = async (e) => {
  e.preventDefault();
  const site = Object.fromEntries(
    [...new FormData(intakeForm)]
      .map(([key, val]) => [key, val.trim()])
      .filter(([, val]) => val),
  );
  const submit = intakeForm.querySelector(".primary");
  submit.disabled = true;
  try {
    await change("site_draft", {
      version: "checkin/v2",
      name: "site",
      id: el("intakeId").value,
      expected: intakeRevision,
      request: crypto.randomUUID(),
      cron: el("intakeCron").value.trim(),
      site,
    });
    el("intake").close();
  } catch (error) {
    const message = String(error);
    const hints = {
      "invalid entry URL": "请填写完整的 HTTPS 网址。",
      "invalid time zone": "请使用有效时区，例如 Asia/Shanghai。",
      "use a public HTTPS URL without credentials, query or fragment":
        "请使用不含凭据、查询参数和片段的公开 HTTPS 网址。",
      "status path must be distinct and same origin":
        "状态路径应以单个 / 开头，与入口同源且不同，不能包含查询参数或片段。",
      "invalid contract": "请检查标识和五段式 Cron。",
      "cannot switch draft kind": "该标识已用于模拟任务，请更换标识。",
    };
    el("intakeError").textContent = english
      ? message
      : (hints[message] ??
        (message.includes("revision conflict")
          ? "资料已有新版本，请重新打开后编辑。"
          : message));
  } finally {
    submit.disabled = false;
  }
};
