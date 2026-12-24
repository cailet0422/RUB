// wry's own bridge defines a read-only `window.ipc` in every page and frame, which kills any
// site script that declares a global with that name. Only RUB's built-in pages need the bridge.
if (location.origin === "http://rub.app" && window.chrome?.webview) {
  Object.defineProperty(window, "ipc", {
    value: Object.freeze({ postMessage: s => window.chrome.webview.postMessage(s) }),
  });
}
