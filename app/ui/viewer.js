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
/** The remote device's ID, for reconnecting. */
let target = null;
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

/** End the session; `reconnect`: it ended unexpectedly, try again by itself. */
function end(key, reconnect = false) {
  if (ended) return;
  ended = true;
  releaseAll();
  video.srcObject = null;
  notice(t(key));
  if (pc) pc.close();
  if (!target) return;
  if (reconnect) {
    invoke("close_session", { session }).catch(() => {});
    reconnectIn(1000);
  } else {
    offerReconnect();
  }
}

// ---- reconnect: same device, same password (kept in memory by the app) ----
// While the remote computer restarts it is offline for a minute or two: try
// every 5 s, then every 15 s, for up to 10 minutes.
const RETRY_FOR_MS = 10 * 60_000;
const RETRY_STOP = new Set(["wrong_password", "too_many_attempts", "rejected", "bad_request", "no_password", "invalid_id"]);
let retry = null;

function noticeButton(label, onclick) {
  const b = $("notice-btn");
  b.hidden = !label;
  if (label) {
    b.textContent = label;
    b.onclick = onclick;
  }
}

function offerReconnect() {
  noticeButton(t("viewer.reconnect"), () => {
    retry = null;
    reconnectIn(0);
  });
}

function reconnectIn(ms) {
  if (!retry) retry = { since: Date.now(), tries: 0, timer: null };
  if (Date.now() - retry.since > RETRY_FOR_MS) {
    retry = null;
    notice(t("viewer.reconnect_gave_up"));
    return offerReconnect();
  }
  notice(retry.tries ? t("viewer.reconnecting_n", { n: retry.tries + 1 }) : t("viewer.reconnecting"), true);
  noticeButton(t("viewer.reconnect_stop"), () => {
    clearTimeout(retry?.timer);
    retry = null;
    notice(t("viewer.lost"));
    offerReconnect();
  });
  retry.timer = setTimeout(async () => {
    if (!retry) return;
    retry.tries++;
    try {
      await invoke("viewer_reconnect", { session, id: target });
    } catch (err) {
      reconnectFailed(String(err), 0);
    }
  }, ms);
}

function reconnectFailed(reason, waitSecs) {
  if (!retry) return;
  if (RETRY_STOP.has(reason)) {
    retry = null;
    notice(t(reason === "wrong_password" ? "viewer.reconnect_password" : "viewer.reconnect_gave_up"));
    return noticeButton(null);
  }
  reconnectIn(Math.max(waitSecs * 1000, retry.tries < 12 ? 5000 : 15000));
}

listen("viewer_reconnect", ({ payload: ev }) => {
  if (ev.old !== session) return;
  if (!ev.session) return reconnectFailed(ev.reason, ev.retry_after_secs || 0);
  if (!retry) {
    // Stopped while the attempt was on its way.
    invoke("close_session", { session: ev.session }).catch(() => {});
    return;
  }
  // A fresh page for the new session: the window stays where it is.
  location.replace(`viewer.html?session=${encodeURIComponent(ev.session)}`);
});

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
  target = offer.target;
  $("title").textContent = `${offer.target} · ${offer.host_name}`;
  $("swap-wrap").hidden = !(isMacViewer && hostOs === "windows");

  pc = new RTCPeerConnection({
    iceServers: (offer.ice.servers || []).map((s) => ({ urls: s.urls, username: s.username, credential: s.credential })),
  });
  // Screen and sound arrive as two tracks: play both from one stream.
  const remote = new MediaStream();
  pc.ontrack = (e) => {
    remote.addTrack(e.track);
    if (video.srcObject !== remote) video.srcObject = remote;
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
    if (pc.connectionState === "failed") end("viewer.lost", true);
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
    filesCaps(!!msg.files);
    soundCaps(!!msg.audio);
    $("privacy-btn").hidden = !msg.privacy;
  } else if (msg.t === "privacy") {
    $("privacy-btn").classList.toggle("active", !!msg.on);
    $("privacy-btn").setAttribute("aria-pressed", String(!!msg.on));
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
    if (msg.code === "audio_failed") soundSet(false, false);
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
  if (show) $("files").hidden = true;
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
const inChat = (e) => e.target instanceof Element && e.target.closest("#chat, #files");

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
    // Closed on purpose by either side: offer a button. Lost: try again.
    const onPurpose = ["closed_by_viewer", "closed_by_host", "closed"].includes(ev.reason);
    end(onPurpose ? "viewer.closed" : "viewer.lost", !onPurpose);
  }
});

start().catch((err) => {
  console.error(err);
  end("viewer.lost");
});

// ---- clipboard sync (hosts from 0.1.7 announce it with caps.clip) ----
const CLIP_KEY = "rf-clipsync";
const CLIP_MAX_BYTES = 30 * 1024;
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

// ---- file transfer (hosts from 0.1.7 announce it with caps.files) ----
const ICON_DIR = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true"><path d="M3 6a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>';
const ICON_FILE = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/></svg>';
let fdc = null;
const xfer = { nextId: 1, upQueue: [], up: null, downQueue: [], down: null, path: "", sep: "/", parent: null, entries: [], roots: [] };

function fmtSize(n) {
  if (n < 1024) return `${n} B`;
  const u = ["KB", "MB", "GB", "TB"];
  let i = -1;
  do { n /= 1024; i++; } while (n >= 1024 && i < u.length - 1);
  return `${n.toFixed(n < 10 ? 1 : 0)} ${u[i]}`;
}
function fsend(obj) {
  if (fdc && fdc.readyState === "open") fdc.send(JSON.stringify(obj));
}
function filesCaps(supported) {
  $("files-open").hidden = !supported;
  if (supported && !fdc && pc) {
    fdc = pc.createDataChannel("files");
    fdc.binaryType = "arraybuffer";
    fdc.bufferedAmountLowThreshold = 256 * 1024;
    fdc.onopen = () => {
      pumpUploads();
      pumpDownloads();
      if (!$("files").hidden) fsList(xfer.path);
    };
    fdc.onmessage = (m) => (typeof m.data === "string" ? onFileMsg(JSON.parse(m.data)) : onFileChunk(m.data));
    fdc.onclose = () => {
      fdc = null;
      for (const x of [xfer.up, xfer.down, ...xfer.upQueue, ...xfer.downQueue]) if (x) rowState(x.id, t("files.failed"), true);
      if (xfer.down?.handle) invoke("dl_abort", { handle: xfer.down.handle }).catch(() => {});
      xfer.up = xfer.down = null;
      xfer.upQueue = [];
      xfer.downQueue = [];
    };
  }
}

// One row per transfer, newest first.
function addRow(id, name, size, dir) {
  const row = document.createElement("div");
  row.className = "xfer";
  row.id = `x${id}`;
  const n = document.createElement("span");
  n.className = "name";
  n.textContent = `${dir === "up" ? "↑" : "↓"} ${name}`;
  n.title = name;
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = t("files.cancel");
  b.onclick = () => cancelTransfer(id);
  const bar = document.createElement("div");
  bar.className = "bar";
  bar.append(document.createElement("i"));
  const st = document.createElement("small");
  st.textContent = `${fmtSize(size)} · ${t("files.queued")}`;
  row.append(n, b, bar, st);
  row.dataset.size = size;
  $("xfers").prepend(row);
}
function rowProgress(id, done) {
  const row = $(`x${id}`);
  if (!row) return;
  const size = Number(row.dataset.size) || 1;
  row.querySelector(".bar i").style.width = `${Math.min(100, (done / size) * 100)}%`;
  row.querySelector("small").textContent = `${fmtSize(done)} / ${fmtSize(size)}`;
}
function rowState(id, text, isError = false, action = null) {
  const row = $(`x${id}`);
  if (!row) return;
  const st = row.querySelector("small");
  st.textContent = text;
  st.classList.toggle("err", isError);
  const b = row.querySelector("button");
  if (action) {
    b.textContent = action.label;
    b.onclick = action.run;
  } else {
    b.remove();
  }
  if (!isError) row.querySelector(".bar i").style.width = "100%";
}
function cancelTransfer(id) {
  xfer.upQueue = xfer.upQueue.filter((u) => u.id !== id);
  xfer.downQueue = xfer.downQueue.filter((d) => d.id !== id);
  if (xfer.up?.id === id) {
    xfer.up.cancelled = true;
    fsend({ t: "cancel", id });
    xfer.up = null;
    pumpUploads();
  }
  if (xfer.down?.id === id) {
    fsend({ t: "cancel", id });
    const d = xfer.down;
    xfer.down = null;
    d.chain.then(() => d.handle && invoke("dl_abort", { handle: d.handle })).catch(() => {});
    pumpDownloads();
  }
  rowState(id, t("files.cancelled"), true);
}

// ---- to the remote computer ----
function queueUploads(files) {
  for (const file of files) {
    const id = xfer.nextId++;
    addRow(id, file.name, file.size, "up");
    xfer.upQueue.push({ id, file, cancelled: false });
  }
  pumpUploads();
}
function pumpUploads() {
  if (xfer.up || !xfer.upQueue.length || !fdc || fdc.readyState !== "open") return;
  xfer.up = xfer.upQueue.shift();
  fsend({ t: "put", id: xfer.up.id, name: xfer.up.file.name, size: xfer.up.file.size });
}
async function sendUpload(u) {
  const PIECE = 16 * 1024;
  const READ = 256 * 1024;
  let off = 0;
  while (off < u.file.size) {
    const buf = new Uint8Array(await u.file.slice(off, off + READ).arrayBuffer());
    for (let i = 0; i < buf.length; i += PIECE) {
      while (fdc && fdc.bufferedAmount > 1024 * 1024) {
        await new Promise((r) => fdc.addEventListener("bufferedamountlow", r, { once: true }));
      }
      if (u.cancelled || !fdc || fdc.readyState !== "open") return;
      fdc.send(buf.subarray(i, i + PIECE));
    }
    off += buf.length;
    rowProgress(u.id, off);
  }
  fsend({ t: "put_end", id: u.id });
}

// ---- from the remote computer ----
function queueDownload(path, name, size) {
  const id = xfer.nextId++;
  addRow(id, name, size, "down");
  xfer.downQueue.push({ id, path, got: 0, handle: null, chain: Promise.resolve() });
  pumpDownloads();
}
function pumpDownloads() {
  if (xfer.down || !xfer.downQueue.length || !fdc || fdc.readyState !== "open") return;
  xfer.down = xfer.downQueue.shift();
  fsend({ t: "get", id: xfer.down.id, path: xfer.down.path });
}
function onFileChunk(buf) {
  const d = xfer.down;
  if (!d) return;
  d.got += buf.byteLength;
  rowProgress(d.id, d.got);
  d.chain = d.chain.then(() => invoke("dl_chunk", new Uint8Array(buf), { headers: { "x-dl": String(d.handle) } }));
}

function onFileMsg(msg) {
  if (msg.t === "put_ready" && xfer.up?.id === msg.id) {
    rowProgress(msg.id, 0);
    sendUpload(xfer.up).catch(() => {});
  } else if (msg.t === "put_ok" || msg.t === "put_err") {
    if (msg.t === "put_ok") rowState(msg.id, t("files.sent", { name: msg.name }));
    else if (msg.code !== "cancelled") rowState(msg.id, t("files.failed"), true);
    if (xfer.up?.id === msg.id) xfer.up = null;
    pumpUploads();
  } else if (msg.t === "get_start" && xfer.down?.id === msg.id) {
    const d = xfer.down;
    $(`x${d.id}`).dataset.size = msg.size;
    d.chain = invoke("dl_begin", { name: msg.name }).then((h) => (d.handle = h));
    rowProgress(d.id, 0);
  } else if (msg.t === "get_end" && xfer.down?.id === msg.id) {
    const d = xfer.down;
    xfer.down = null;
    d.chain
      .then(() => invoke("dl_end", { handle: d.handle }))
      .then((path) => rowState(d.id, t("files.saved"), false, { label: t("files.show"), run: () => invoke("reveal_file", { path }) }))
      .catch(() => rowState(d.id, t("files.failed"), true));
    pumpDownloads();
  } else if (msg.t === "get_err") {
    if (msg.code !== "cancelled") rowState(msg.id, t("files.failed"), true);
    if (xfer.down?.id === msg.id) {
      const d = xfer.down;
      xfer.down = null;
      d.chain.then(() => d.handle && invoke("dl_abort", { handle: d.handle })).catch(() => {});
    }
    pumpDownloads();
  } else if (msg.t === "ls") {
    if (msg.path !== xfer.path || !xfer.loading) xfer.entries = [];
    xfer.loading = msg.more;
    xfer.path = msg.path;
    xfer.parent = msg.parent;
    xfer.sep = msg.sep || "/";
    if (msg.roots) xfer.roots = msg.roots;
    xfer.entries.push(...msg.entries);
    if (!msg.more) drawFs();
  } else if (msg.t === "ls_err") {
    $("fs-list").innerHTML = "";
    const p = document.createElement("div");
    p.className = "fs-empty";
    p.textContent = t(msg.code === "denied" ? "files.denied" : "files.not_found");
    $("fs-list").append(p);
  }
}

function fsList(path) {
  xfer.loading = false;
  fsend({ t: "ls", path: path || "" });
}
function drawFs() {
  const roots = $("fs-roots");
  roots.innerHTML = "";
  for (const r of xfer.roots) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = r.k === "drive" ? r.n : t(`files.root_${r.k}`);
    b.title = r.p;
    b.onclick = () => fsList(r.p);
    roots.append(b);
  }
  $("fs-path").textContent = xfer.path;
  $("fs-path").title = xfer.path;
  $("fs-up").disabled = !xfer.parent;
  const list = $("fs-list");
  list.innerHTML = "";
  if (!xfer.entries.length) {
    const p = document.createElement("div");
    p.className = "fs-empty";
    p.textContent = t("files.empty");
    list.append(p);
  }
  const join = (name) => (xfer.path.endsWith(xfer.sep) ? xfer.path : xfer.path + xfer.sep) + name;
  for (const e of xfer.entries) {
    const row = document.createElement("div");
    row.className = "fs-row";
    row.tabIndex = 0;
    row.innerHTML = e.d ? ICON_DIR : ICON_FILE;
    const n = document.createElement("span");
    n.className = "n";
    n.textContent = e.n;
    row.append(n);
    if (!e.d) {
      const sz = document.createElement("small");
      sz.textContent = fmtSize(e.s);
      row.append(sz);
      row.title = t("files.download_help");
    }
    const open = () => (e.d ? fsList(join(e.n)) : queueDownload(join(e.n), e.n, e.s));
    row.onclick = open;
    row.onkeydown = (ev) => ev.key === "Enter" && open();
    list.append(row);
  }
}

function filesShow(show) {
  $("files").hidden = !show;
  if (show) {
    releaseAll();
    $("chat").hidden = true;
    if (!xfer.roots.length) fsList(xfer.path);
  } else {
    video.focus();
  }
}
$("files-open").onclick = () => filesShow($("files").hidden);
$("files-close").onclick = () => filesShow(false);
$("files-pick").onclick = () => $("files-input").click();
$("files-input").onchange = (e) => {
  queueUploads([...e.target.files]);
  e.target.value = "";
};
$("fs-up").onclick = () => xfer.parent && fsList(xfer.parent);
// Drop files anywhere on the remote screen to send them.
let dragDepth = 0;
$("stage").addEventListener("dragenter", (e) => {
  if (!fdc || !e.dataTransfer?.types.includes("Files")) return;
  e.preventDefault();
  dragDepth++;
  $("drop-hint").hidden = false;
});
$("stage").addEventListener("dragover", (e) => fdc && e.preventDefault());
$("stage").addEventListener("dragleave", () => {
  if (--dragDepth <= 0) {
    dragDepth = 0;
    $("drop-hint").hidden = true;
  }
});
$("stage").addEventListener("drop", (e) => {
  e.preventDefault();
  dragDepth = 0;
  $("drop-hint").hidden = true;
  const files = [...(e.dataTransfer?.files || [])].filter((f) => f.size > 0 || f.type);
  if (!files.length || !fdc) return;
  filesShow(true);
  queueUploads(files);
});

// ---- sound of the remote computer (hosts from 0.1.7: caps.audio) ----
const AUDIO_KEY = "rf-audio";
const sound = { on: localStorage.getItem(AUDIO_KEY) !== "off", host: false };
function soundButton() {
  $("audio-btn").hidden = !sound.host;
  $("audio-btn").classList.toggle("active", sound.on);
  $("audio-btn").setAttribute("aria-pressed", String(sound.on));
}
function soundSet(on, tellHost = true) {
  sound.on = on;
  if (tellHost) send({ t: "audio", on });
  video.muted = !on;
  if (on) video.play().catch(() => (video.muted = true));
  soundButton();
}
function soundCaps(supported) {
  sound.host = supported;
  soundButton();
  if (supported && sound.on) soundSet(true);
}
$("audio-btn").onclick = () => {
  soundSet(!sound.on);
  localStorage.setItem(AUDIO_KEY, sound.on ? "on" : "off");
  video.focus();
};

// ---- privacy mode: black screens on the remote computer ----
$("privacy-btn").onclick = () => {
  send({ t: "privacy", on: !$("privacy-btn").classList.contains("active") });
  video.focus();
};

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
