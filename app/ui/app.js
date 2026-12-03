const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

let state = null;
let otpVisible = false;
let pendingTarget = null;
let toastTimer = null;

function toast(msg, isError = false, ms = 4000) {
  const el = $("toast");
  el.textContent = msg;
  el.classList.toggle("error", isError);
  el.hidden = false;
  clearTimeout(toastTimer);
  if (ms) toastTimer = setTimeout(() => (el.hidden = true), ms);
}

function errorText(code, extra = {}) {
  const key = `error.${code}`;
  const s = t(key, extra);
  return s === key ? t("error.generic", { code }) : s;
}

async function refresh() {
  state = await invoke("get_state");
  window.rfLang = state.language;
  applyI18n();
  render();
}

function render() {
  const s = state;
  $("status-dot").className = "dot " + s.status;
  $("status-text").textContent = t(`status.${s.status}`);
  $("status-text").title = s.status_detail || "";
  $("my-id").textContent = s.id || "— — —";
  $("otp").textContent = otpVisible ? s.one_time_password : "••••••••";
  $("toggle-otp").textContent = t(otpVisible ? "device.hide" : "device.show");

  // People connected to this device.
  const box = $("sessions");
  box.innerHTML = "";
  for (const h of s.host_sessions) {
    const div = document.createElement("div");
    div.className = "banner";
    const span = document.createElement("span");
    span.textContent = t(h.unattended ? "session.controlled_unattended" : "session.controlled", { id: h.from });
    const btn = document.createElement("button");
    btn.className = "btn small";
    btn.textContent = t("session.disconnect");
    btn.onclick = () => invoke("close_session", { session: h.session });
    div.append(span, btn);
    box.append(div);
  }

  // Settings.
  $("lang-select").value = s.language;
  $("unattended-toggle").checked = s.unattended;
  $("perm-change").hidden = !s.unattended;
  $("autostart-toggle").checked = s.autostart;
  $("server-url").placeholder = s.default_server_url;
  if (document.activeElement !== $("server-url")) $("server-url").value = s.server_url;
  $("version").textContent = t("settings.version", { v: s.version });
  $("perm-card").hidden = s.os !== "macos";
  for (const [id, ok] of [["perm-screen", s.permissions.screen_recording], ["perm-input", s.permissions.accessibility]]) {
    const el = $(id);
    el.innerHTML = "";
    if (ok) {
      el.className = "perm-ok";
      el.textContent = t("settings.perm_ok");
    } else {
      el.className = "";
      const b = document.createElement("button");
      b.className = "btn small";
      b.textContent = t("settings.perm_grant");
      b.onclick = () => invoke("request_permissions");
      el.append(b);
    }
  }

  // First run.
  if (s.first_run) $("welcome").hidden = false;
}

// ---- first run ----
document.querySelectorAll("[data-lang]").forEach((b) =>
  b.addEventListener("click", async () => {
    await invoke("set_language", { language: b.dataset.lang });
    await refresh();
    renderBook();
    renderNotices();
    const needPerms = state.os === "macos" && !(state.permissions.screen_recording && state.permissions.accessibility);
    if (needPerms) {
      $("welcome-lang").hidden = true;
      $("welcome-perm").hidden = false;
    } else {
      $("welcome").hidden = true;
    }
  })
);
$("welcome-grant").onclick = () => {
  invoke("request_permissions");
  $("welcome").hidden = true;
};
$("welcome-later").onclick = () => ($("welcome").hidden = true);

// ---- this device ----
$("toggle-otp").onclick = () => {
  otpVisible = !otpVisible;
  render();
};
$("new-otp").onclick = async () => {
  await invoke("regenerate_password");
  otpVisible = true;
  refresh();
};
$("copy-id").onclick = async () => {
  if (!state.id) return;
  await navigator.clipboard.writeText(state.id.replaceAll(" ", ""));
  toast(t("device.copied"), false, 1500);
};

// ---- connect ----
$("remote-id").addEventListener("input", (e) => {
  const digits = e.target.value.replace(/\D/g, "").slice(0, 9);
  e.target.value = digits.replace(/(\d{3})(?=\d)/g, "$1 ");
});
function formatId(v) {
  return String(v).replace(/\D/g, "").slice(0, 9).replace(/(\d{3})(?=\d)/g, "$1 ");
}
/** Ask for the password of `id` and connect. */
function askPassword(id) {
  id = formatId(id);
  if (id.replace(/\D/g, "").length !== 9) return toast(errorText("invalid_id"), true);
  if (state.status !== "online") return toast(errorText("not_connected"), true);
  pendingTarget = id;
  const name = book.contacts.find((c) => c.id === id)?.name;
  $("pw-title").textContent = t("remote.password_title", { id: name ? `${name} (${id})` : id });
  $("pw-input").value = "";
  $("pw-modal").hidden = false;
  $("pw-input").focus();
}
$("connect-form").addEventListener("submit", (e) => {
  e.preventDefault();
  askPassword($("remote-id").value);
});
$("pw-cancel").onclick = () => ($("pw-modal").hidden = true);
$("pw-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const password = $("pw-input").value;
  if (!password) return toast(errorText("password_required"), true);
  $("pw-modal").hidden = true;
  try {
    await invoke("connect", { id: pendingTarget, password });
    toast(t("remote.connecting", { id: pendingTarget }), false, 0);
  } catch (err) {
    toast(errorText(err), true);
  }
});

// ---- settings ----
$("open-settings").onclick = () => {
  $("settings").hidden = false;
  refresh();
};
$("close-settings").onclick = () => ($("settings").hidden = true);
$("lang-select").onchange = async (e) => {
  await invoke("set_language", { language: e.target.value });
  await refresh();
  renderBook();
  renderNotices();
};
$("autostart-toggle").onchange = async (e) => {
  try {
    await invoke("set_autostart", { enabled: e.target.checked });
  } catch (err) {
    toast(String(err), true);
  }
  refresh();
};

function showPermForm(show) {
  $("unattended-form").hidden = !show;
  $("unattended-form").style.display = show ? "flex" : "none";
  $("perm-pw").value = "";
  $("perm-pw2").value = "";
  if (show) $("perm-pw").focus();
}
$("unattended-toggle").onchange = async (e) => {
  if (e.target.checked) {
    if (state.has_permanent_password) {
      await invoke("set_unattended", { enabled: true, password: null }).catch((err) => toast(errorText(err), true));
      refresh();
    } else {
      showPermForm(true);
    }
  } else {
    showPermForm(false);
    await invoke("set_unattended", { enabled: false, password: null });
    refresh();
  }
};
$("perm-change").onclick = () => showPermForm(true);
$("perm-cancel").onclick = () => {
  showPermForm(false);
  refresh();
};
$("perm-save").onclick = async () => {
  const a = $("perm-pw").value;
  const b = $("perm-pw2").value;
  if (a.length < 10) return toast(errorText("password_too_short"), true);
  if (new Set(a).size < 5 || /^\d+$/.test(a)) return toast(errorText("password_too_weak"), true);
  if (a !== b) return toast(errorText("password_mismatch"), true);
  $("perm-save").disabled = true;
  try {
    await invoke("set_unattended", { enabled: true, password: a });
    showPermForm(false);
    toast(t("settings.unattended_saved"));
  } catch (err) {
    toast(errorText(err), true);
  } finally {
    $("perm-save").disabled = false;
    refresh();
  }
};
$("server-save").onclick = async () => {
  try {
    await invoke("set_server", { url: $("server-url").value });
  } catch (err) {
    toast(errorText(err), true);
  }
};
$("quit").onclick = () => invoke("quit");

// ---- recent connections & address book ----
let book = { contacts: [], recent: [] };
let bookTab = localStorage.getItem("rf-book-tab") === "contacts" ? "contacts" : "recent";
let editingId = null;

const ICON = {
  star: '<path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z"/>',
  pencil: '<path d="M4 20h4L19 9l-4-4L4 16v4z"/><path d="M13.5 6.5l4 4"/>',
  x: '<path d="M6 6l12 12M18 6L6 18"/>',
};
function iconButton(name, title, onClick, extra = "") {
  const b = document.createElement("button");
  b.type = "button";
  b.title = title;
  b.setAttribute("aria-label", title);
  if (extra) b.className = extra;
  b.innerHTML = `<svg width="16" height="16" viewBox="0 0 24 24" fill="${extra === "starred" && name === "star" ? "currentColor" : "none"}" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${ICON[name]}</svg>`;
  b.onclick = (e) => {
    e.stopPropagation();
    onClick();
  };
  return b;
}
function initials(name, id) {
  const words = String(name || "").trim().split(/\s+/).filter(Boolean);
  if (!words.length) return id.slice(0, 2);
  return (words[0][0] + (words[1]?.[0] || "")).toUpperCase();
}
function ago(ts) {
  const s = Date.now() / 1000 - ts;
  if (s < 60) return t("book.just_now");
  if (s < 3600) return t("book.minutes_ago", { n: Math.floor(s / 60) });
  if (s < 86400) return t("book.hours_ago", { n: Math.floor(s / 3600) });
  if (s < 86400 * 7) return t("book.days_ago", { n: Math.floor(s / 86400) });
  return new Date(ts * 1000).toLocaleDateString(window.rfLang === "it" ? "it-IT" : "en-US");
}

async function loadBook() {
  try {
    book = await invoke("get_book");
  } catch {}
  renderBook();
}

function renderBook() {
  document.querySelectorAll(".tab").forEach((b) => b.classList.toggle("active", b.dataset.tab === bookTab));
  const total = book.contacts.length + book.recent.length;
  $("book-search").hidden = total < 6;
  const q = $("book-search").hidden ? "" : $("book-search").value.trim().toLowerCase();
  const qDigits = q.replace(/\D/g, "");
  const contacts = new Map(book.contacts.map((c) => [c.id, c]));
  const items = (bookTab === "recent" ? book.recent : book.contacts).filter((x) => {
    if (!q) return true;
    const name = (contacts.get(x.id)?.name || x.name || x.host_name || "").toLowerCase();
    return name.includes(q) || (qDigits && x.id.replace(/\D/g, "").includes(qDigits));
  });

  const list = $("book-list");
  list.innerHTML = "";
  if (!items.length) {
    const p = document.createElement("div");
    p.className = "empty";
    p.textContent = q ? t("book.no_results") : t(bookTab === "recent" ? "book.empty_recent" : "book.empty_contacts");
    list.append(p);
  }
  for (const x of items) {
    const contact = contacts.get(x.id);
    const name = contact?.name || (bookTab === "recent" ? x.host_name : "") || "";
    const row = document.createElement("div");
    row.className = "entry";
    row.tabIndex = 0;
    row.title = t("book.connect");
    row.onclick = () => askPassword(x.id);
    row.onkeydown = (e) => e.key === "Enter" && askPassword(x.id);

    const av = document.createElement("div");
    av.className = "avatar";
    av.textContent = initials(name, x.id);

    const who = document.createElement("div");
    who.className = "who";
    const b = document.createElement("b");
    b.textContent = name || x.id;
    const small = document.createElement("small");
    const mono = document.createElement("span");
    mono.className = "mono";
    mono.textContent = x.id;
    if (name) small.append(mono);
    else b.classList.add("mono");
    const extra =
      bookTab === "recent"
        ? [ago(x.last), x.count > 1 ? t("book.times", { n: x.count }) : ""].filter(Boolean).join(" · ")
        : contact?.note || "";
    if (extra) small.append(name ? ` · ${extra}` : extra);
    who.append(b, small);

    const tools = document.createElement("div");
    tools.className = "tools";
    if (bookTab === "recent") {
      tools.append(
        iconButton("star", contact ? t("book.edit") : t("book.save_contact"), () => openEditor(x.id, contact?.name ?? x.host_name, contact?.note ?? ""), contact ? "starred" : ""),
        iconButton("x", t("book.forget"), async () => {
          await invoke("forget_recent", { id: x.id });
        })
      );
    } else {
      tools.append(iconButton("pencil", t("book.edit"), () => openEditor(x.id, contact.name, contact.note)));
    }
    row.append(av, who, tools);
    list.append(row);
  }
  if (bookTab === "recent" && book.recent.length && !q) {
    const foot = document.createElement("div");
    foot.className = "book-foot";
    const clear = document.createElement("button");
    clear.className = "link-btn";
    clear.textContent = t("book.clear_recent");
    clear.onclick = () => invoke("forget_recent", { id: null });
    foot.append(clear);
    list.append(foot);
  }
}

document.querySelectorAll(".tab").forEach((b) =>
  b.addEventListener("click", () => {
    bookTab = b.dataset.tab;
    localStorage.setItem("rf-book-tab", bookTab);
    renderBook();
  })
);
$("book-search").addEventListener("input", renderBook);

function openEditor(id = "", name = "", note = "") {
  const existing = id && book.contacts.some((c) => c.id === formatId(id));
  editingId = existing ? formatId(id) : null;
  $("contact-title").textContent = t(existing ? "book.edit_contact" : "book.new_contact");
  $("contact-id").value = formatId(id);
  $("contact-id").readOnly = existing;
  $("contact-name").value = name || "";
  $("contact-note").value = note || "";
  $("contact-delete").hidden = !existing;
  $("contact-modal").hidden = false;
  (id ? $("contact-name") : $("contact-id")).focus();
}
$("add-contact").onclick = () => openEditor($("remote-id").value);
$("contact-id").addEventListener("input", (e) => (e.target.value = formatId(e.target.value)));
$("contact-cancel").onclick = () => ($("contact-modal").hidden = true);
$("contact-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const id = $("contact-id").value;
  if (id.replace(/\D/g, "").length !== 9) return toast(errorText("invalid_id"), true);
  const name = $("contact-name").value.trim() || id;
  try {
    await invoke("save_contact", { id, name, note: $("contact-note").value });
    $("contact-modal").hidden = true;
    if (!editingId) {
      bookTab = "contacts";
      localStorage.setItem("rf-book-tab", bookTab);
    }
    toast(t("book.saved"), false, 1800);
  } catch (err) {
    toast(errorText(err), true);
  }
});
$("contact-delete").onclick = async () => {
  const c = book.contacts.find((x) => x.id === editingId);
  if (!c || !confirm(t("book.confirm_delete", { name: c.name }))) return;
  await invoke("delete_contact", { id: c.id });
  $("contact-modal").hidden = true;
  toast(t("book.deleted"), false, 1800);
};
listen("book", loadBook);

// ---- notifications: server notices and new versions ----
const RELEASES_API = "https://api.github.com/repos/pnatale/remoteferry/releases/latest";
const READ_KEY = "rf-read-notices";
let notices = [];
let update = null;
let lastNoticeFetch = 0;
let lastUpdateCheck = 0;

function readSet() {
  try {
    return new Set(JSON.parse(localStorage.getItem(READ_KEY) || "[]"));
  } catch {
    return new Set();
  }
}
function newerVersion(a, b) {
  const pa = String(a).split(".").map((x) => parseInt(x, 10) || 0);
  const pb = String(b).split(".").map((x) => parseInt(x, 10) || 0);
  for (let i = 0; i < 3; i++) if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) > (pb[i] || 0);
  return false;
}
function noticeItems() {
  const items = [];
  if (update) items.push({ key: `u-${update.version}`, update: true });
  for (const n of notices) items.push({ key: `n-${n.id}`, n });
  return items;
}
async function fetchNotices(force = false) {
  if (!state) return;
  const now = Date.now();
  if (!force && now - lastNoticeFetch < 60_000) return;
  lastNoticeFetch = now;
  if (state.notices_url) {
    try {
      const r = await fetch(state.notices_url, { cache: "no-store" });
      if (r.ok) notices = (await r.json()).notices || [];
    } catch {}
  }
  // GitHub allows 60 anonymous requests an hour: check for updates every 6 hours.
  if (now - lastUpdateCheck > 6 * 3600_000) {
    try {
      const r = await fetch(RELEASES_API, { headers: { Accept: "application/vnd.github+json" } });
      if (r.ok) {
        lastUpdateCheck = now;
        const rel = await r.json();
        const v = String(rel.tag_name || "").replace(/^v/, "");
        update = v && newerVersion(v, state.version) ? { version: v, url: rel.html_url } : null;
      }
    } catch {}
  }
  renderNotices();
}

function renderNotices() {
  const read = readSet();
  const items = noticeItems();
  const unread = items.filter((i) => !read.has(i.key)).length;
  $("bell-badge").hidden = unread === 0;
  $("bell-badge").textContent = unread > 9 ? "9+" : String(unread);

  const list = $("notice-list");
  list.innerHTML = "";
  if (!items.length) {
    const p = document.createElement("div");
    p.className = "empty";
    p.textContent = t("notices.empty");
    list.append(p);
    return;
  }
  for (const it of items) {
    const card = document.createElement("section");
    const h = document.createElement("h4");
    const p = document.createElement("p");
    const meta = document.createElement("div");
    meta.className = "meta";
    if (it.update) {
      card.className = "notice update";
      h.textContent = t("notices.update_title", { v: it.key.slice(2) });
      p.textContent = t("notices.update_text", { current: state.version });
      const row = document.createElement("div");
      row.className = "row";
      const dl = document.createElement("button");
      dl.className = "btn small";
      dl.textContent = t("notices.download");
      dl.onclick = () => invoke("open_external", { url: "https://remoteferry.com/" });
      const notes = document.createElement("button");
      notes.className = "btn secondary small";
      notes.textContent = t("notices.whats_new");
      notes.onclick = () => invoke("open_external", { url: update.url });
      row.append(dl, notes);
      card.append(h, p, row);
    } else {
      const n = it.n;
      const en = window.rfLang === "en" && n.title_en;
      card.className = `notice ${["info", "warning", "critical"].includes(n.level) ? n.level : "info"}`;
      const lvl = document.createElement("span");
      lvl.textContent = `${t(`notices.level_${n.level}`)} · ${t("notices.from_server")}`;
      const when = document.createElement("span");
      when.textContent = ago(n.created);
      meta.append(lvl, when);
      h.textContent = en ? n.title_en : n.title;
      p.textContent = en ? n.body_en || n.body : n.body;
      card.append(meta, h);
      if (p.textContent) card.append(p);
    }
    if (!read.has(it.key)) card.classList.add("unread");
    list.append(card);
  }
}

$("open-notices").onclick = () => {
  renderNotices();
  $("notices").hidden = false;
  fetchNotices();
  // Opening the panel marks everything as read (the dots stay until it is closed).
  const read = readSet();
  for (const it of noticeItems()) read.add(it.key);
  localStorage.setItem(READ_KEY, JSON.stringify([...read].slice(-200)));
  $("bell-badge").hidden = true;
};
$("close-notices").onclick = () => {
  $("notices").hidden = true;
  renderNotices();
};
setInterval(() => fetchNotices(true), 15 * 60_000);
window.addEventListener("focus", () => fetchNotices());

// ---- engine events ----
listen("core", ({ payload: ev }) => {
  switch (ev.type) {
    case "viewer_failed":
      toast(errorText(ev.reason, { s: ev.retry_after_secs }), true, 6000);
      break;
    case "viewer_offer":
      $("toast").hidden = true;
      break;
    case "notices_changed":
      // Spread the requests of all the apps over a few seconds.
      setTimeout(() => fetchNotices(true), Math.random() * 5000);
      return;
  }
  refresh();
});

document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  refresh();
  fetchNotices();
});
setInterval(refresh, 5000);
refresh().then(() => {
  loadBook();
  fetchNotices(true);
});
