const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const appWindow = window.__TAURI__.window.getCurrentWindow();
const $ = (id) => document.getElementById(id);

const session = new URLSearchParams(location.search).get("session");
const video = $("video");
const isMacViewer = /Mac/i.test(navigator.platform);
let pc = null;
let dc = null;
let hostOs = "";
let ended = false;
const pressed = new Set();

function notice(text, spinning = false) {
  $("notice").hidden = !text;
  $("notice-text").textContent = text || "";
  $("notice").querySelector(".spinner").style.display = spinning ? "" : "none";
}

const warnings = new Set();
function warn(text) {
  if (text) warnings.add(text);
  $("warn").hidden = warnings.size === 0;
  $("warn").textContent = [...warnings].join("  ·  ");
}

function send(obj) {
  if (dc && dc.readyState === "open") dc.send(JSON.stringify(obj));
}

function end(key) {
  if (ended) return;
  ended = true;
  releaseAll();
  video.srcObject = null;
  notice(t(key));
  if (pc) pc.close();
}

async function getOffer() {
  for (let i = 0; i < 20; i++) {
    const offer = await invoke("viewer_offer", { session });
    if (offer) return offer;
    await new Promise((r) => setTimeout(r, 100));
  }
  return null;
}

function waitIce(pc, ms) {
  if (pc.iceGatheringState === "complete") return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => pc.iceGatheringState === "complete" && resolve();
    pc.addEventListener("icegatheringstatechange", done);
    setTimeout(resolve, ms);
  });
}

async function start() {
  const st = await invoke("get_state");
  window.rfLang = st.language;
  applyI18n();
  notice(t("viewer.connecting"), true);

  const offer = await getOffer();
  if (!offer) return end("viewer.lost");
  hostOs = offer.host_os;
  $("title").textContent = `${offer.target} · ${offer.host_name}`;
  $("swap-wrap").hidden = !(isMacViewer && hostOs === "windows");

  pc = new RTCPeerConnection({
    iceServers: (offer.ice.servers || []).map((s) => ({ urls: s.urls, username: s.username, credential: s.credential })),
  });
  pc.ontrack = (e) => {
    video.srcObject = e.streams[0] || new MediaStream([e.track]);
    video.play().catch(() => {});
  };
  video.addEventListener("playing", () => {
    notice(null);
    video.focus();
  });
  pc.ondatachannel = (e) => {
    dc = e.channel;
    dc.onopen = () => {
      send({ t: "hello" });
      send({ t: "quality", m: $("quality").value });
      send({ t: "kf" });
    };
    dc.onmessage = (m) => onControl(JSON.parse(m.data));
    dc.onclose = () => ($("chat-open").hidden = true);
  };
  pc.onconnectionstatechange = () => {
    if (pc.connectionState === "failed") end("viewer.lost");
  };

  await pc.setRemoteDescription({ type: "offer", sdp: offer.sdp });
  await pc.setLocalDescription(await pc.createAnswer());
  await waitIce(pc, 3000);
  await invoke("viewer_answer", { session, sdp: pc.localDescription.sdp });
}

function onControl(msg) {
  if (msg.t === "caps") {
    $("chat-open").hidden = !msg.chat;
    clipCaps(!!msg.clip);
  } else if (msg.t === "clip") {
    clipFromHost(String(msg.text || ""));
  } else if (msg.t === "chat") {
    chatAdd(String(msg.text || ""), false);
  } else if (msg.t === "ping") {
    send({ t: "pong", n: msg.n });
  } else if (msg.t === "stats") {
    const mbps = (msg.kbps / 1000).toFixed(msg.kbps < 10000 ? 1 : 0);
    $("stats").textContent = `${msg.fps} fps · ${mbps} Mbit/s` + (msg.rtt != null ? ` · ${msg.rtt} ms` : "");
  } else if (msg.t === "monitors") {
    const box = $("monitors");
    box.innerHTML = "";
    if (msg.list.length > 1) {
      msg.list.forEach((m, i) => {
        const b = document.createElement("button");
        b.className = "btn secondary" + (i === msg.active ? " active" : "");
        b.textContent = t("viewer.monitor", { n: i + 1 });
        b.title = `${m.name} – ${m.width}×${m.height}`;
        b.onclick = () => send({ t: "mon", i });
        box.append(b);
      });
    }
  } else if (msg.t === "error") {
    warn(t(`viewer.err_${msg.code}`));
  }
}

// ---- input ----

/** Map a mouse event to 0..1 coordinates inside the displayed video frame. */
function normalized(e) {
  const r = video.getBoundingClientRect();
  const vw = video.videoWidth, vh = video.videoHeight;
  if (!vw || !vh) return null;
  const scale = Math.min(r.width / vw, r.height / vh);
  const w = vw * scale, h = vh * scale;
  const x = (e.clientX - r.left - (r.width - w) / 2) / w;
  const y = (e.clientY - r.top - (r.height - h) / 2) / h;
  if (x < 0 || x > 1 || y < 0 || y > 1) return null;
  return { x, y };
}

let pendingMove = null;
video.addEventListener("mousemove", (e) => {
  const p = normalized(e);
  if (!p) return;
  if (!pendingMove) requestAnimationFrame(() => {
    send({ t: "mm", ...pendingMove });
    pendingMove = null;
  });
  pendingMove = p;
});
video.addEventListener("mousedown", (e) => {
  e.preventDefault();
  video.focus();
  const p = normalized(e);
  if (p) send({ t: "mm", ...p });
  send({ t: "mb", b: e.button, d: true });
});
window.addEventListener("mouseup", (e) => send({ t: "mb", b: e.button, d: false }));
video.addEventListener("contextmenu", (e) => e.preventDefault());

let wheelX = 0, wheelY = 0;
video.addEventListener("wheel", (e) => {
  e.preventDefault();
  const unit = e.deltaMode === 1 ? 33 : e.deltaMode === 2 ? 400 : 1;
  wheelX += e.deltaX * unit;
  wheelY += e.deltaY * unit;
  const dx = Math.trunc(wheelX / 50), dy = Math.trunc(wheelY / 50);
  if (dx || dy) {
    wheelX -= dx * 50;
    wheelY -= dy * 50;
    send({ t: "wh", dx, dy });
  }
}, { passive: false });

function mapCode(code) {
  if (isMacViewer && hostOs === "windows" && $("swap").checked) {
    if (code === "MetaLeft") return "ControlLeft";
    if (code === "MetaRight") return "ControlRight";
  }
  return code;
}

// ---- chat (hosts from 0.1.6 announce it with {t:"caps", chat:true}) ----
let chatUnread = 0;
function chatAdd(text, mine) {
  const log = $("chat-log");
  const m = document.createElement("div");
  m.className = "chat-msg" + (mine ? " mine" : "");
  m.textContent = text;
  const time = document.createElement("small");
  time.textContent = new Date().toLocaleTimeString(window.rfLang === "it" ? "it-IT" : "en-US", { hour: "2-digit", minute: "2-digit" });
  m.append(time);
  log.append(m);
  log.scrollTop = log.scrollHeight;
  if (!mine && $("chat").hidden) {
    chatUnread++;
    $("chat-badge").textContent = String(Math.min(chatUnread, 9));
    $("chat-badge").hidden = false;
    $("chat-open").hidden = false;
  }
}
function chatShow(show) {
  $("chat").hidden = !show;
  if (show) {
    releaseAll();
    chatUnread = 0;
    $("chat-badge").hidden = true;
    $("chat-input").focus();
  } else {
    video.focus();
  }
}
$("chat-open").onclick = () => chatShow($("chat").hidden);
$("chat-close").onclick = () => chatShow(false);
$("chat-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const text = $("chat-input").value.trim();
  if (!text || !dc || dc.readyState !== "open") return;
  send({ t: "chat", text });
  chatAdd(text, true);
  $("chat-input").value = "";
});
/** Keys typed in the chat stay in the chat. */
const inChat = (e) => e.target instanceof Element && e.target.closest("#chat");

window.addEventListener("keydown", (e) => {
  if (inChat(e)) return;
  if (ended || !video.srcObject) return;
  e.preventDefault();
  const c = mapCode(e.code);
  pressed.add(c);
  send({ t: "k", c, d: true });
});
window.addEventListener("keyup", (e) => {
  if (inChat(e)) return;
  if (ended || !video.srcObject) return;
  e.preventDefault();
  const c = mapCode(e.code);
  pressed.delete(c);
  send({ t: "k", c, d: false });
});

function releaseAll() {
  for (const c of pressed) send({ t: "k", c, d: false });
  pressed.clear();
}
window.addEventListener("blur", releaseAll);

// ---- toolbar ----
$("fullscreen").onclick = async () => appWindow.setFullscreen(!(await appWindow.isFullscreen()));
$("disconnect").onclick = async () => {
  releaseAll();
  await invoke("close_session", { session });
  appWindow.close();
};

listen("core", ({ payload: ev }) => {
  if (ev.type === "viewer_closed" && ev.session === session) {
    end(ev.reason === "connection_lost" ? "viewer.lost" : "viewer.closed");
  }
});

start().catch((err) => {
  console.error(err);
  end("viewer.lost");
});

// ---- clipboard sync (hosts from 0.1.7 announce it with caps.clip) ----
const CLIP_KEY = "rf-clipsync";
const CLIP_MAX_BYTES = 48 * 1024;
const clip = { on: localStorage.getItem(CLIP_KEY) !== "off", host: false, last: null };
function clipButton() {
  $("clip-btn").hidden = !clip.host;
  $("clip-btn").classList.toggle("active", clip.on);
  $("clip-btn").setAttribute("aria-pressed", String(clip.on));
}
function clipCaps(supported) {
  clip.host = supported;
  clipButton();
  if (supported && clip.on) {
    send({ t: "clipsync", on: true });
    clipPush();
  }
}
/** Send this computer's clipboard text if it changed since the last sync. */
async function clipPush() {
  if (!clip.on || !clip.host) return;
  try {
    const text = await invoke("clipboard_read");
    if (!text || text === clip.last || new Blob([text]).size > CLIP_MAX_BYTES) return;
    clip.last = text;
    send({ t: "clip", text });
  } catch {}
}
function clipFromHost(text) {
  if (!clip.on || !text) return;
  clip.last = text;
  invoke("clipboard_write", { text }).catch(() => {});
}
$("clip-btn").onclick = () => {
  clip.on = !clip.on;
  localStorage.setItem(CLIP_KEY, clip.on ? "on" : "off");
  send({ t: "clipsync", on: clip.on });
  clipButton();
  if (clip.on) clipPush();
  video.focus();
};
// Text copied in another app shows up when you come back to this window.
window.addEventListener("focus", clipPush);
setInterval(() => document.hasFocus() && clipPush(), 1000);

// ---- quality ----
const QUALITY_KEY = "rf-quality";
$("quality").value = ["auto", "speed", "smooth"].includes(localStorage.getItem(QUALITY_KEY))
  ? localStorage.getItem(QUALITY_KEY)
  : "auto";
$("quality").addEventListener("change", (e) => {
  localStorage.setItem(QUALITY_KEY, e.target.value);
  send({ t: "quality", m: e.target.value });
  video.focus();
});
