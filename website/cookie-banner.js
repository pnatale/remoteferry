// Informational cookie notice. The site sets no cookies and no trackers, so
// there is nothing to accept or refuse: the notice only says so, links to the
// cookie policy, and remembers that it was closed (localStorage "rf-cookie-ok").
(() => {
  const KEY = "rf-cookie-ok";
  try {
    if (localStorage.getItem(KEY)) return;
  } catch {
    return;
  }
  const T = {
    en: {
      text: "This site uses no cookies and no tracking tools. Your browser only remembers the language you choose.",
      more: "Cookie policy",
      ok: "Got it",
    },
    it: {
      text: "Questo sito non usa cookie né strumenti di tracciamento. Il browser ricorda solo la lingua che scegli.",
      more: "Cookie policy",
      ok: "Ho capito",
    },
  };

  const css = document.createElement("style");
  css.textContent = `
.rf-cookie{position:fixed;left:16px;right:16px;bottom:16px;z-index:1000;max-width:640px;margin:0 auto;
  display:flex;align-items:center;gap:14px;flex-wrap:wrap;padding:14px 16px;border-radius:14px;
  background:#1b2a4a;color:#e8edf6;border:1px solid rgba(255,255,255,.16);font:14px/1.45 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;
  box-shadow:0 10px 30px rgba(10,20,40,.28)}
.rf-cookie p{flex:1 1 260px;margin:0}
.rf-cookie a{color:#f6a77a;text-decoration:underline;text-underline-offset:2px}
.rf-cookie button{border:0;border-radius:10px;padding:9px 16px;background:#ef7f45;color:#fff;font-family:inherit;font-size:14px;font-weight:600;line-height:1;cursor:pointer}
.rf-cookie button:hover{background:#e06d32}
.rf-cookie button:focus-visible,.rf-cookie a:focus-visible{outline:2px solid #fff;outline-offset:2px}
@media print{.rf-cookie{display:none}}`;
  document.head.append(css);

  const box = document.createElement("div");
  box.className = "rf-cookie";
  box.setAttribute("role", "region");
  box.setAttribute("aria-label", "Cookie");
  const p = document.createElement("p");
  const text = document.createElement("span");
  const link = document.createElement("a");
  link.href = "cookie.html";
  const btn = document.createElement("button");
  btn.type = "button";
  p.append(text, " ", link);
  box.append(p, btn);

  const render = () => {
    const d = T[document.documentElement.lang === "it" ? "it" : "en"];
    text.textContent = d.text;
    link.textContent = d.more;
    btn.textContent = d.ok;
  };
  btn.onclick = () => {
    try {
      localStorage.setItem(KEY, "1");
    } catch {}
    box.remove();
    observer.disconnect();
  };
  // The pages switch language by changing <html lang>: follow it.
  const observer = new MutationObserver(render);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["lang"] });
  render();
  document.body.append(box);
})();
