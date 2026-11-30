(function () {
  if (window.__rubStoreBridgeLoaded) return;
  window.__rubStoreBridgeLoaded = true;
  const host = (location.hostname || "").toLowerCase();
  const isCws = host === "chromewebstore.google.com" || host === "chrome.google.com";
  const isAmo = host === "addons.mozilla.org";
  if (!isCws && !isAmo) return;

  const CWS_RE = /^(Chrome에 추가|Add to Chrome|Chromeに追加|Edge에 추가|Add to Edge|확장 프로그램 추가|Add extension|RUB에 추가)$/i;
  const AMO_RE = /^(Firefox에 추가|Add to Firefox|Firefox へ追加)$/i;
  const labels = /^ko/i.test(navigator.language || "")
    ? { installing: "RUB에 설치 중…", installed: "RUB에 설치됨" }
    : /^ja/i.test(navigator.language || "")
      ? { installing: "RUB にインストール中…", installed: "RUB に追加済み" }
      : { installing: "Installing in RUB…", installed: "Added to RUB" };

  let activeBtn = null;
  let origLabel = "";

  function isStoreDetailPage() {
    const p = location.pathname || "";
    if (isCws) return p.includes("/detail/");
    if (isAmo) return p.includes("/addon/");
    return false;
  }

  function findInstallBtn() {
    if (activeBtn && activeBtn.isConnected) return activeBtn;
    const re = isCws ? CWS_RE : AMO_RE;
    const candidates = document.querySelectorAll("button, a.InstallButtonWrapper-download-link, a.AMInstallButton-button");
    for (const el of candidates) {
      const txt = (el.textContent || "").replace(/\s+/g, " ").trim();
      if (re.test(txt)) return el;
    }
    return null;
  }

  function setBtnLabel(btn, text, disabled) {
    if (!btn || !btn.isConnected) return;
    if (!origLabel) {
      origLabel = (btn.textContent || "").replace(/\s+/g, " ").trim();
    }
    const spans = [...btn.querySelectorAll("span")].filter((s) => s.childElementCount === 0 && (s.textContent || "").trim());
    if (spans.length > 0) spans[spans.length - 1].textContent = text;
    else btn.textContent = text;
    if ("disabled" in btn) btn.disabled = !!disabled;
    btn.setAttribute("aria-busy", disabled ? "true" : "false");
  }

  window.__rubStoreState = function (state) {
    const btn = findInstallBtn();
    if (!btn) return;
    if (state === "installing") {
      activeBtn = btn;
      setBtnLabel(btn, labels.installing, true);
    } else if (state === "installed") {
      activeBtn = btn;
      setBtnLabel(btn, labels.installed, true);
    } else if (state === "error") {
      if (origLabel) setBtnLabel(btn, origLabel, false);
      activeBtn = null;
      origLabel = "";
    }
  };

  document.addEventListener("click", (e) => {
    if (!e.isTrusted || !isStoreDetailPage()) return;
    const btn = e.target && e.target.closest ? e.target.closest("button, a.InstallButtonWrapper-download-link, a.AMInstallButton-button") : null;
    if (!btn) return;
    const txt = (btn.textContent || "").replace(/\s+/g, " ").trim();
    const re = isCws ? CWS_RE : AMO_RE;
    if (!re.test(txt)) return;
    if (!window.chrome || !window.chrome.webview || typeof window.chrome.webview.postMessage !== "function") return;
    e.preventDefault();
    e.stopImmediatePropagation();
    activeBtn = btn;
    origLabel = txt;
    setBtnLabel(btn, labels.installing, true);
    window.chrome.webview.postMessage(JSON.stringify({ cmd: "store_install" }));
  }, true);
})();
