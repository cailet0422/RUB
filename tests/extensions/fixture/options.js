try {
  if (chrome.runtime.getManifest().version !== "1.0" || chrome.runtime.getURL("popup.html") !== location.origin + "/popup.html"
      || window.BRRR || window.ipc || window.__rubDrain || chrome.tabs || chrome.runtime.sendMessage) {
    throw new Error("Unexpected package API");
  }
  const render = () => chrome.storage.local.get("count", ({ count = 0 }) => {
    document.title = document.getElementById("result").textContent = "Saved popup views " + count;
  });
  render();
  chrome.storage.onChanged.addListener(render);
  document.getElementById("reset").onclick = () => chrome.storage.local.remove("count", render);
} catch (e) { document.getElementById("result").textContent = String(e); }
