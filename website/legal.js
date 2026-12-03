// Shared by the legal pages: language toggle (same preference as the home
// page) and company details from company.js.
(function () {
  const L = {
    en: { toggle: "Italiano", home: "Home", privacy: "Privacy policy", cookie: "Cookie policy", legal: "Legal notice and terms", vat: "VAT" },
    it: { toggle: "English", home: "Home", privacy: "Privacy policy", cookie: "Cookie policy", legal: "Note legali e termini", vat: "P.IVA" },
  };
  const saved = localStorage.getItem("rf-lang");
  let lang = saved || ((navigator.language || "en").toLowerCase().startsWith("it") ? "it" : "en");
  const co = window.RF_COMPANY || {};

  function apply() {
    document.documentElement.lang = lang;
    const d = L[lang];
    document.getElementById("lang-toggle").textContent = d.toggle;
    document.querySelectorAll("[data-l]").forEach((el) => (el.textContent = d[el.dataset.l]));
    const title = document.querySelector("h1[data-title-en]");
    if (title) title.textContent = title.dataset["title" + (lang === "it" ? "It" : "En")];
    document.title = `${title ? title.textContent : ""} – RemoteFerry`;
    document.getElementById("foot-co").textContent = `© ${new Date().getFullYear()} ${co.name} · ${d.vat} ${co.vat}`;
  }

  document.querySelectorAll("[data-co]").forEach((el) => {
    const v = co[el.dataset.co] || "";
    if (el.tagName === "A" && el.dataset.co === "email") el.href = `mailto:${v}`;
    if (el.tagName === "A" && el.dataset.co === "pec") el.href = `mailto:${v}`;
    el.textContent = v;
  });
  document.querySelectorAll("[data-opt]").forEach((el) => {
    if (!co[el.dataset.opt]) el.remove();
  });
  document.getElementById("lang-toggle").onclick = () => {
    lang = lang === "it" ? "en" : "it";
    localStorage.setItem("rf-lang", lang);
    apply();
  };
  apply();
})();
