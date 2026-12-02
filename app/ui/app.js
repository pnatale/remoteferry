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
$("connect-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const id = $("remote-id").value;
  if (id.replace(/\D/g, "").length !== 9) return toast(errorText("invalid_id"), true);
  if (state.status !== "online") return toast(errorText("not_connected"), true);
  pendingTarget = id;
  $("pw-title").textContent = t("remote.password_title", { id });
  $("pw-input").value = "";
  $("pw-modal").hidden = false;
  $("pw-input").focus();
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
  refresh();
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

// ---- engine events ----
listen("core", ({ payload: ev }) => {
  switch (ev.type) {
    case "viewer_failed":
      toast(errorText(ev.reason, { s: ev.retry_after_secs }), true, 6000);
      break;
    case "viewer_offer":
      $("toast").hidden = true;
      break;
  }
  refresh();
});

document.addEventListener("visibilitychange", () => !document.hidden && refresh());
setInterval(refresh, 5000);
refresh();
