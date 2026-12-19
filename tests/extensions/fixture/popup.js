(async () => {
  const { count } = await browser.storage.local.get({ count: 0 });
  await chrome.storage.local.set({ count: count + 1 });
  document.getElementById("title").textContent = chrome.i18n.getMessage("name");
  document.getElementById("result").textContent = chrome.i18n.getMessage("visits", String(count + 1));
  document.getElementById("settings").onclick = () => browser.runtime.openOptionsPage();
})().catch(e => { document.getElementById("result").textContent = String(e); });
