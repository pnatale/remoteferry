// Cookie consent. Google Tag Manager (and the analytics it carries) is loaded
// only after the visitor accepts; refusing loads nothing. The choice is kept in
// localStorage "rf-consent" ({ v: "granted" | "denied", t: unix ms }) and asked
// again after 6 months. Any element with [data-cookie-prefs] reopens the banner.
(() => {
  const GTM_ID = "GTM-K5MGTKV8";
  const KEY = "rf-consent";
  const MAX_AGE = 182 * 24 * 3600 * 1000;
  const T = {
    en: {
      text: "We use analytics cookies (Google Analytics) to understand how the site is used, only if you agree. You can change your choice at any time.",
      more: "Cookie policy",
      accept: "Accept",
      reject: "Reject",
      prefs: "Cookie preferences",
    },
    it: {
      text: "Usiamo cookie di analisi (Google Analytics) per capire come viene usato il sito, solo se sei d'accordo. Puoi cambiare idea quando vuoi.",
      more: "Cookie policy",
      accept: "Accetta",
      reject: "Rifiuta",
      prefs: "Preferenze cookie",
    },
  };
  const lang = () => (document.documentElement.lang === "it" ? "it" : "en");

  // ---- Google consent mode: everything denied until the visitor accepts.
  window.dataLayer = window.dataLayer || [];
  function gtag() {
    window.dataLayer.push(arguments);
  }
  window.gtag = window.gtag || gtag;
  gtag("consent", "default", {
    ad_storage: "denied",
    ad_user_data: "denied",
    ad_personalization: "denied",
    analytics_storage: "denied",
  });

  let loaded = false;
  function loadGtm() {
    if (loaded) return;
    loaded = true;
    gtag("consent", "update", { analytics_storage: "granted" });
    window.dataLayer.push({ "gtm.start": Date.now(), event: "gtm.js" });
    const s = document.createElement("script");
    s.async = true;
    s.src = `https://www.googletagmanager.com/gtm.js?id=${GTM_ID}`;
    document.head.append(s);
  }

  // Remove the analytics cookies after a withdrawal (they are set on this domain).
  function clearAnalyticsCookies() {
    const host = location.hostname.replace(/^www\./, "");
    for (const c of document.cookie.split(";")) {
      const name = c.split("=")[0].trim();
      if (!/^_ga/.test(name) && name !== "_gid") continue;
      for (const d of ["", `; domain=${host}`, `; domain=.${host}`]) {
        document.cookie = `${name}=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/${d}`;
      }
    }
  }

  function read() {
    try {
      const c = JSON.parse(localStorage.getItem(KEY) || "null");
      if (c && (c.v === "granted" || c.v === "denied") && Date.now() - c.t < MAX_AGE) return c.v;
    } catch {}
    return null;
  }
  function save(v) {
    try {
      localStorage.setItem(KEY, JSON.stringify({ v, t: Date.now() }));
      localStorage.removeItem("rf-cookie-ok"); // the old informational notice
    } catch {}
  }

  // ---- banner
  const css = document.createElement("style");
  css.textContent = `
.rf-cookie{position:fixed;left:16px;right:16px;bottom:16px;z-index:1000;max-width:680px;margin:0 auto;
  display:flex;align-items:center;gap:14px 18px;flex-wrap:wrap;padding:16px 18px;border-radius:14px;
  background:#1b2a4a;color:#e8edf6;border:1px solid rgba(255,255,255,.16);font:14px/1.45 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;
  box-shadow:0 10px 30px rgba(10,20,40,.28)}
.rf-cookie p{flex:1 1 300px;margin:0}
.rf-cookie a{color:#f6a77a;text-decoration:underline;text-underline-offset:2px}
.rf-cookie .b{display:flex;gap:10px;flex:0 0 auto}
.rf-cookie button{border:0;border-radius:10px;padding:10px 18px;min-width:96px;background:#ef7f45;color:#fff;font-family:inherit;font-size:14px;font-weight:600;line-height:1;cursor:pointer}
.rf-cookie button:hover{background:#e06d32}
.rf-cookie button:focus-visible,.rf-cookie a:focus-visible{outline:2px solid #fff;outline-offset:2px}
@media print{.rf-cookie{display:none}}`;
  document.head.append(css);

  let box = null;
  function render() {
    const d = T[lang()];
    document.querySelectorAll("[data-cookie-prefs]").forEach((el) => (el.textContent = d.prefs));
    if (!box) return;
    box.querySelector(".tx").textContent = d.text;
    box.querySelector("a").textContent = d.more;
    box.querySelector(".acc").textContent = d.accept;
    box.querySelector(".rej").textContent = d.reject;
  }
  function choose(v) {
    const before = read();
    save(v);
    box?.remove();
    box = null;
    if (v === "granted") return loadGtm();
    gtag("consent", "update", { analytics_storage: "denied" });
    clearAnalyticsCookies();
    // Tag Manager cannot be unloaded: reload so nothing keeps running.
    if (loaded || before === "granted") location.reload();
  }
  function open() {
    if (box) return;
    box = document.createElement("div");
    box.className = "rf-cookie";
    box.setAttribute("role", "dialog");
    box.setAttribute("aria-label", "Cookie");
    box.innerHTML =
      '<p><span class="tx"></span> <a href="cookie.html"></a></p>' +
      '<div class="b"><button type="button" class="rej"></button><button type="button" class="acc"></button></div>';
    box.querySelector(".acc").onclick = () => choose("granted");
    box.querySelector(".rej").onclick = () => choose("denied");
    render();
    document.body.append(box);
  }

  document.addEventListener("click", (e) => {
    const el = e.target.closest?.("[data-cookie-prefs]");
    if (!el) return;
    e.preventDefault();
    open();
  });
  // The pages switch language by changing <html lang>: follow it.
  new MutationObserver(render).observe(document.documentElement, { attributes: true, attributeFilter: ["lang"] });

  const choice = read();
  if (choice === "granted") loadGtm();
  render();
  if (!choice) open();
})();
