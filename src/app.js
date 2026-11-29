// واجهة مراقب البناء. المنطق الثقيل (GitHub) في Rust، والأمور الخاصة بأندرويد
// (الفحص الدوري، الإشعارات، التثبيت) عبر الجسر الأصلي window.AndroidBridge.
"use strict";

const { invoke } = window.__TAURI__.core;
const bridge = window.AndroidBridge || null; // غير موجود خارج أندرويد
const STORAGE_KEY = "bm.config.v1";

/** @type {{token: string, repos: string[]}} */
let cfg = loadConfig();
/** @type {Record<string, {loading?: boolean, error?: string, data?: any, busy?: string}>} */
const state = {};
let lastCheck = null;

// ───────────── التخزين ─────────────

function loadConfig() {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) || "{}");
    return {
      token: typeof raw.token === "string" ? raw.token : "",
      repos: Array.isArray(raw.repos) ? raw.repos.filter((r) => typeof r === "string") : [],
    };
  } catch (_) {
    return { token: "", repos: [] };
  }
}

function saveConfig() {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(cfg));
  } catch (_) {}
  // يُحدّث الإعدادات للعامل الدوري في الخلفية (Kotlin)
  try {
    if (bridge) bridge.saveConfig(JSON.stringify(cfg));
  } catch (e) {
    console.error("bridge.saveConfig", e);
  }
}

// ───────────── أدوات واجهة ─────────────

const $ = (id) => document.getElementById(id);

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") node.className = v;
    else if (k === "text") node.textContent = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else if (v !== false && v != null) node.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children) if (c) node.append(c);
  return node;
}

function fmtTime(iso) {
  const d = new Date(iso);
  return isNaN(d) ? iso : d.toLocaleString("ar", { dateStyle: "medium", timeStyle: "short" });
}

function parseRepo(input) {
  let s = input.trim().replace(/^https?:\/\//, "").replace(/^github\.com\//, "");
  s = s.replace(/^\/+|\/+$/g, "");
  const [owner, repoRaw] = s.split("/");
  const repo = (repoRaw || "").replace(/\.git$/, "");
  const ok = (p) => p && /^[A-Za-z0-9._-]+$/.test(p);
  return ok(owner) && ok(repo) ? `${owner}/${repo}` : null;
}

function badgeFor(data) {
  if (!data || !data.run) return el("span", { class: "badge none", text: "لا بناء" });
  switch (data.run.conclusion) {
    case "success": return el("span", { class: "badge ok", text: "ناجح" });
    case "failure": return el("span", { class: "badge bad", text: "فشل" });
    case "cancelled": return el("span", { class: "badge none", text: "أُلغي" });
    default: return el("span", { class: "badge none", text: data.run.conclusion || "—" });
  }
}

// ───────────── العرض ─────────────

function render() {
  const list = $("list");
  list.replaceChildren();
  $("empty").hidden = cfg.repos.length > 0;

  for (const repo of cfg.repos) {
    const s = state[repo] || {};
    const data = s.data;

    const head = el(
      "div",
      { class: "repo-head" },
      el("span", { class: "repo-name", text: repo }),
      s.loading ? el("span", { class: "badge none", text: "…" }) : badgeFor(data)
    );

    const card = el("article", { class: "card" }, head);

    if (s.error) card.append(el("p", { class: "err", text: s.error }));

    if (data && data.in_progress) {
      card.append(el("p", { class: "meta", text: "⏳ يوجد بناء جارٍ الآن." }));
    }

    if (data && data.run) {
      const r = data.run;
      card.append(
        el("p", { class: "meta", text: `${r.title || "بدون عنوان"} · ${r.branch} · ${r.sha}` }),
        el("p", { class: "meta", text: fmtTime(r.finished_at) })
      );
    }

    if (data && data.run && data.run.conclusion === "success" && !data.apk && data.apk_note) {
      card.append(el("p", { class: "err", text: data.apk_note }));
    }

    const actions = el("div", { class: "actions" });
    if (data && data.apk) {
      actions.append(
        el("button", {
          type: "button",
          text: s.busy || "تنزيل وتثبيت",
          disabled: !!s.busy,
          onclick: () => downloadAndInstall(repo),
        })
      );
    }
    actions.append(
      el("button", { type: "button", class: "ghost", text: "حذف", onclick: () => removeRepo(repo) })
    );
    card.append(actions);
    list.append(card);
  }

  $("last-check").textContent = lastCheck ? `آخر فحص: ${fmtTime(lastCheck)}` : "";
}

// ───────────── العمليات ─────────────

async function refreshOne(repo) {
  state[repo] = { ...(state[repo] || {}), loading: true, error: undefined };
  render();
  try {
    const data = await invoke("check_repo", { repo, token: cfg.token });
    state[repo] = { data };
    // ما يراه المستخدم هنا يُعدّ «مُشاهَداً»: لا نُشعره لاحقاً ببناء أقدم أو مطابق
    try {
      if (bridge && data.run) bridge.markSeen(repo, String(data.run.id));
    } catch (_) {}
  } catch (e) {
    state[repo] = { error: String(e), data: (state[repo] || {}).data };
  }
  render();
}

async function refreshAll() {
  if (!cfg.token) {
    $("settings").open = true;
    $("form-msg").textContent = "أضف رمز GitHub أولاً من الإعدادات.";
  }
  await Promise.all(cfg.repos.map(refreshOne));
  lastCheck = new Date().toISOString();
  render();
}

async function addRepo(input) {
  const repo = parseRepo(input);
  const msg = $("form-msg");
  if (!repo) {
    msg.textContent = "اكتب المستودع بصيغة owner/repo أو الصق رابطه.";
    return;
  }
  if (cfg.repos.includes(repo)) {
    msg.textContent = "هذا المستودع مضاف مسبقاً.";
    return;
  }
  cfg.repos.push(repo);
  saveConfig();
  msg.textContent = "";
  $("repo-input").value = "";
  render();
  await refreshOne(repo);
}

function removeRepo(repo) {
  cfg.repos = cfg.repos.filter((r) => r !== repo);
  delete state[repo];
  saveConfig();
  render();
}

async function downloadAndInstall(repo) {
  const set = (busy, error) => {
    state[repo] = { ...(state[repo] || {}), busy, error };
    render();
  };
  try {
    if (!bridge) throw new Error("التثبيت متاح على أندرويد فقط.");
    // إذن التثبيت أولاً، حتى لا ننزّل ثم نفشل
    if (!bridge.canInstall()) {
      bridge.requestInstallPermission();
      set(undefined, "فعّل «السماح بالتثبيت من هذا المصدر» ثم اضغط التثبيت مرة أخرى.");
      return;
    }
    set("جارٍ التنزيل…");
    const path = await invoke("download_apk", {
      repo,
      token: cfg.token,
      destDir: bridge.cacheDir(),
    });
    set("فتح شاشة التثبيت…");
    const err = bridge.installApk(path);
    set(undefined, err ? String(err) : undefined);
  } catch (e) {
    set(undefined, String(e && e.message ? e.message : e));
  }
}

// ───────────── ربط الأحداث ─────────────

$("add-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  addRepo($("repo-input").value);
});

$("refresh").addEventListener("click", refreshAll);

$("save-token").addEventListener("click", () => {
  cfg.token = $("token").value.trim();
  saveConfig();
  $("token").value = "";
  $("token").placeholder = cfg.token ? "تم الحفظ (مخفي)" : "github_pat_...";
  if (cfg.token) refreshAll();
});

$("enable-notif").addEventListener("click", () => {
  if (bridge) bridge.requestNotifications();
});

$("token").placeholder = cfg.token ? "تم الحفظ (مخفي)" : "github_pat_...";
saveConfig(); // يضمن جدولة العامل الدوري عند كل تشغيل
render();
refreshAll();
