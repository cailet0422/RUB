(function () {
  if (window.__rubVideoAdblockLoaded) return;
  window.__rubVideoAdblockLoaded = true;
  const cfg = window.__rubAdblockCfg || { enabled: false, allowlist: [] };
  if (!cfg.enabled) return;
  const proto = location.protocol;
  if (proto !== "http:" && proto !== "https:") return;
  const host = (location.hostname || "").toLowerCase().replace(/\.+$/, "");
  if (!host) return;
  const allowed = (cfg.allowlist || []).some((entry) => {
    const e = String(entry || "").toLowerCase().replace(/\.+$/, "");
    return e && (host === e || host.endsWith("." + e));
  });
  if (allowed) return;

  // Apply user-defined manual ad-block CSS rules before first paint.
  const customMap = cfg.customRules || {};
  const customSels = [];
  let curHost = host;
  while (curHost) {
    const arr = customMap[curHost];
    if (Array.isArray(arr)) {
      for (const s of arr) {
        if (typeof s === "string" && s.trim() && !customSels.includes(s)) customSels.push(s);
      }
    }
    const dot = curHost.indexOf(".");
    if (dot < 0) break;
    curHost = curHost.slice(dot + 1);
  }
  if (customSels.length) {
    const addCustom = () => {
      const valid = customSels.filter((s) => {
        try { return CSS.supports("selector(" + s + ")"); } catch { return false; }
      });
      if (!valid.length) return;
      let st = document.getElementById("rub-custom-adblock");
      if (!st) {
        st = document.createElement("style");
        st.id = "rub-custom-adblock";
        (document.head || document.documentElement).appendChild(st);
      }
      st.textContent = valid.join(",\n") + " { display: none !important; }";
    };
    if (document.head || document.documentElement) addCustom();
    else document.addEventListener("DOMContentLoaded", addCustom, { once: true });
  }

  const isYouTube = host === "youtube.com" || host.endsWith(".youtube.com") || host === "youtu.be";
  const isNaver = host === "chzzk.naver.com" || host === "tv.naver.com" || host.endsWith(".naver.com");
  const isSoop = host === "sooplive.co.kr" || host.endsWith(".sooplive.co.kr")
    || host === "sooplive.com" || host.endsWith(".sooplive.com")
    || host === "afreecatv.com" || host.endsWith(".afreecatv.com");

  function injectStyle(css) {
    const add = () => {
      if (document.getElementById("rub-adblock-style")) return;
      const st = document.createElement("style");
      st.id = "rub-adblock-style";
      st.textContent = css;
      (document.head || document.documentElement).appendChild(st);
    };
    if (document.head || document.documentElement) add();
    else document.addEventListener("DOMContentLoaded", add, { once: true });
  }

  // ------------------------------------------------------------------ YouTube
  if (isYouTube) {
    const YT_AD_KEYS = [
      "adPlacements",
      "playerAds",
      "adSlots",
      "adBreakParams",
      "adBreakHeartbeatParams",
      "adSafetyReason",
    ];
    const YT_AD_RENDERERS = new Set([
      "adSlotRenderer",
      "promotedSparklesWebRenderer",
      "promotedSparklesTextSearchRenderer",
      "inFeedAdLayoutRenderer",
      "bannerPromoRenderer",
      "statementBannerRenderer",
      "displayAdRenderer",
      "companionAdRenderer",
      "actionCompanionAdRenderer",
      "compactPromotedItemRenderer",
      "compactPromotedVideoRenderer",
      "promotedVideoRenderer",
      "searchPyvRenderer",
      "primetimePromoRenderer",
      "videoMastheadAdV3Renderer",
      "brandVideoSingletonRenderer",
      "brandVideoShelfRenderer",
      "adsEngagementPanelContentRenderer",
      "instreamAdPlayerOverlayRenderer",
      "adPreviewRenderer",
      "feedAdMetadataViewModel",
      "webStoreAdRenderer",
      "playerLegacyDesktopWatchAdsRenderer",
      "adBreakServiceRenderer",
      "mealbarPromoRenderer",
    ]);

    function hasAdRenderer(item) {
      if (!item || typeof item !== "object") return false;
      const ep = item.engagementPanelSectionListRenderer;
      if (ep && (ep.targetId === "engagement-panel-ads" || ep.panelIdentifier === "engagement-panel-ads")) return true;
      if (ep && ep.content && hasAdRenderer(ep.content)) return true;
      for (const k of Object.keys(item)) {
        if (YT_AD_RENDERERS.has(k)) return true;
        const inner = item[k];
        if (inner && typeof inner === "object" && !Array.isArray(inner)) {
          if (inner.content && hasAdRenderer(inner.content)) return true;
        }
      }
      return false;
    }

    const YT_WALK_KEYS = [
      "playerResponse",
      "response",
      "entries",
      "contents",
      "results",
      "items",
      "tabs",
      "tabRenderer",
      "content",
      "engagementPanels",
      "onResponseReceivedEndpoints",
      "onResponseReceivedActions",
      "onResponseReceivedCommands",
      "appendContinuationItemsAction",
      "reloadContinuationItemsCommand",
      "continuationItems",
      "twoColumnBrowseResultsRenderer",
      "twoColumnWatchNextResults",
      "twoColumnSearchResultsRenderer",
      "primaryResults",
      "secondaryResults",
      "sectionListRenderer",
      "richGridRenderer",
      "itemSectionRenderer",
      "watchNextFeed",
      "playerOverlays",
    ];

    function pruneYt(obj, depth) {
      if (!obj || typeof obj !== "object" || depth > 14) return obj;
      if (Array.isArray(obj)) {
        for (let i = obj.length - 1; i >= 0; i--) {
          if (hasAdRenderer(obj[i])) obj.splice(i, 1);
          else pruneYt(obj[i], depth + 1);
        }
        return obj;
      }
      for (const key of YT_AD_KEYS) {
        if (key in obj) delete obj[key];
      }
      if (obj.auxiliaryUi && obj.auxiliaryUi.messageRenderers && obj.auxiliaryUi.messageRenderers.enforcementMessageViewModel) {
        delete obj.auxiliaryUi.messageRenderers.enforcementMessageViewModel;
      }
      for (const k of YT_WALK_KEYS) {
        const v = obj[k];
        if (v && typeof v === "object") pruneYt(v, depth + 1);
      }
      return obj;
    }

    // 1. Intercept window.ytInitialPlayerResponse / window.ytInitialData before YouTube reads them.
    function trapGlobal(name) {
      let current = window[name];
      if (current && typeof current === "object") pruneYt(current, 0);
      try {
        Object.defineProperty(window, name, {
          configurable: true,
          enumerable: true,
          get() { return current; },
          set(val) {
            current = (val && typeof val === "object") ? pruneYt(val, 0) : val;
          },
        });
      } catch {}
    }
    trapGlobal("ytInitialPlayerResponse");
    trapGlobal("ytInitialData");

    // 2. Prune ad keys in JSON.parse fast-path.
    const origParse = JSON.parse;
    JSON.parse = function (text, reviver) {
      const res = origParse.call(this, text, reviver);
      if (typeof text === "string" && (
        text.includes('"adPlacements"')
        || text.includes('"playerAds"')
        || text.includes('"adSlots"')
        || text.includes('"enforcementMessageViewModel"')
        || text.includes('"adSlotRenderer"')
        || text.includes('"inFeedAdLayoutRenderer"')
        || text.includes('"engagement-panel-ads"')
        || text.includes('"adsEngagementPanelContentRenderer"')
        || text.includes('"promotedSparkles')
        || text.includes('"companionAdRenderer"')
      )) {
        try { pruneYt(res, 0); } catch {}
      }
      return res;
    };

    // 3. Intercept fetch() for YouTube player/next/browse/ad_break calls.
    const origFetch = window.fetch;
    if (typeof origFetch === "function") {
      window.fetch = function (input, init) {
        const url = typeof input === "string" ? input : (input && input.url) || "";
        if (url.includes("/youtubei/v1/ad_break") || url.includes("/api/stats/ads") || url.includes("/get_midroll_info")) {
          return Promise.resolve(new Response("{}", {
            status: 200,
            headers: { "Content-Type": "application/json" },
          }));
        }
        const shouldPrune = url.includes("/youtubei/v1/player")
          || url.includes("/youtubei/v1/next")
          || url.includes("/youtubei/v1/browse")
          || url.includes("/youtubei/v1/search")
          || url.includes("/youtubei/v1/reel/reel_item_watch");
        if (!shouldPrune) return origFetch.apply(this, arguments);
        return origFetch.apply(this, arguments).then(async (resp) => {
          try {
            const ct = resp.headers.get("content-type") || "";
            if (!resp.ok || !ct.includes("json")) return resp;
            const data = await resp.clone().json();
            pruneYt(data, 0);
            const headers = new Headers(resp.headers);
            headers.delete("content-length");
            headers.delete("content-encoding");
            return new Response(JSON.stringify(data), {
              status: resp.status,
              statusText: resp.statusText,
              headers,
            });
          } catch {
            return resp;
          }
        });
      };
    }

    // 4. Intercept XHR for player/next/browse/midroll/ad_break endpoints.
    const isYtJsonUrl = (u) => u.includes("/youtubei/v1/player")
      || u.includes("/youtubei/v1/next")
      || u.includes("/youtubei/v1/browse")
      || u.includes("/youtubei/v1/search")
      || u.includes("/get_midroll_info");
    const origOpen = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (method, url) {
      this.__rubUrl = typeof url === "string" ? url : String(url || "");
      return origOpen.apply(this, arguments);
    };
    const origRespText = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, "responseText");
    if (origRespText && origRespText.get) {
      Object.defineProperty(XMLHttpRequest.prototype, "responseText", {
        configurable: true,
        get() {
          const raw = origRespText.get.call(this);
          const u = this.__rubUrl || "";
          if (raw && isYtJsonUrl(u)) {
            try {
              const data = origParse(raw);
              pruneYt(data, 0);
              return JSON.stringify(data);
            } catch {}
          }
          return raw;
        },
      });
    }
    const origResp = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, "response");
    if (origResp && origResp.get) {
      Object.defineProperty(XMLHttpRequest.prototype, "response", {
        configurable: true,
        get() {
          const raw = origResp.get.call(this);
          const u = this.__rubUrl || "";
          if (raw && isYtJsonUrl(u)) {
            if (typeof raw === "object") {
              try { pruneYt(raw, 0); } catch {}
              return raw;
            }
            if (typeof raw === "string") {
              try {
                const data = origParse(raw);
                pruneYt(data, 0);
                return JSON.stringify(data);
              } catch {}
            }
          }
          return raw;
        },
      });
    }

    // 5. Cosmetic hiding of YouTube display ads & anti-adblock dialogs.
    injectStyle(`
      ytd-ad-slot-renderer,
      ytd-in-feed-ad-layout-renderer,
      ytd-banner-promo-renderer,
      ytd-statement-banner-renderer,
      ytd-promoted-sparkles-web-renderer,
      ytd-promoted-sparkles-text-search-renderer,
      ytd-promoted-video-renderer,
      ytd-compact-promoted-video-renderer,
      ytd-display-ad-renderer,
      ytd-companion-slot-renderer,
      ytd-action-companion-ad-renderer,
      ytd-player-legacy-desktop-watch-ads-renderer,
      ytd-engagement-panel-section-list-renderer[target-id="engagement-panel-ads"],
      ytd-ads-engagement-panel-content-renderer,
      ytd-video-masthead-ad-v3-renderer,
      ytd-primetime-promo-renderer,
      ytd-brand-video-shelf-renderer,
      ytd-brand-video-singleton-renderer,
      ytd-merch-shelf-renderer,
      ytd-rich-item-renderer:has(ytd-ad-slot-renderer),
      ytd-rich-item-renderer:has(ytd-in-feed-ad-layout-renderer),
      ytd-rich-item-renderer:has(ad-badge-view-model),
      ytd-rich-item-renderer:has(.yt-badge-shape--ad),
      yt-lockup-view-model:has(ad-badge-view-model),
      yt-lockup-view-model:has(.yt-badge-shape--ad),
      ytd-rich-section-renderer:has(ytd-statement-banner-renderer),
      ytd-rich-section-renderer:has(ytd-ad-slot-renderer),
      ytd-enforcement-message-view-model,
      tp-yt-paper-dialog:has(ytd-enforcement-message-view-model),
      #player-ads,
      #masthead-ad,
      #offer-module,
      .ytp-ad-module,
      .ytp-ad-player-overlay,
      .ytp-ad-player-overlay-layout,
      .ytp-ad-action-interstitial,
      .ytp-ad-overlay-container,
      .ytp-ad-message-container,
      .ytp-ad-progress-list {
        display: none !important;
      }
    `);

    // 6. Fallback active ad skipper (handles server-stitched / SSAI ads if any slip through).
    let savedMute = null;
    let savedRate = null;
    function sweepYtAds() {
      const player = document.querySelector(".html5-video-player");
      const video = player && player.querySelector("video.html5-main-video");
      const adShowing = !!(player && (player.classList.contains("ad-showing") || player.classList.contains("ad-interrupting")));
      if (adShowing && video) {
        if (savedMute === null) savedMute = video.muted;
        if (savedRate === null) savedRate = video.playbackRate || 1;
        video.muted = true;
        if (Number.isFinite(video.duration) && video.duration > 0 && video.currentTime < video.duration - 0.1) {
          try { video.currentTime = video.duration; } catch {}
        } else {
          try { video.playbackRate = 16; } catch {}
        }
        const skipBtns = document.querySelectorAll(
          ".ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-ad-overlay-close-button"
        );
        skipBtns.forEach((b) => { try { b.click(); } catch {} });
      } else if (!adShowing && video && (savedMute !== null || savedRate !== null)) {
        if (savedMute !== null) video.muted = savedMute;
        if (savedRate !== null) video.playbackRate = savedRate;
        savedMute = null;
        savedRate = null;
      }
      // Hide YouTube engagement-panel ads and sponsored sidebar/feed cards if rendered dynamically.
      document.querySelectorAll('ytd-engagement-panel-section-list-renderer[target-id="engagement-panel-ads"]').forEach((p) => {
        if (p.getAttribute("visibility") !== "ENGAGEMENT_PANEL_VISIBILITY_HIDDEN") {
          p.setAttribute("visibility", "ENGAGEMENT_PANEL_VISIBILITY_HIDDEN");
        }
        p.style.display = "none";
      });
      document.querySelectorAll("ad-badge-view-model, .yt-badge-shape--ad").forEach((badge) => {
        const card = badge.closest("ytd-ad-slot-renderer, ytd-rich-item-renderer, yt-lockup-view-model, ytd-compact-video-renderer");
        if (card && card.style.display !== "none") card.style.display = "none";
      });
      // Dismiss anti-adblock backdrop if YouTube injected one.
      const enforcement = document.querySelector("ytd-enforcement-message-view-model");
      if (enforcement) {
        const dlg = enforcement.closest("tp-yt-paper-dialog");
        if (dlg) dlg.remove();
        document.querySelectorAll("tp-yt-iron-overlay-backdrop").forEach((b) => b.remove());
        if (video && video.paused) {
          try { video.play(); } catch {}
        }
      }
    }
    const startObserver = () => {
      sweepYtAds();
      try {
        new MutationObserver(sweepYtAds).observe(document.documentElement, {
          childList: true,
          subtree: true,
          attributes: true,
          attributeFilter: ["class"],
        });
      } catch {}
      setInterval(sweepYtAds, 250);
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", startObserver, { once: true });
    else startObserver();
  }

  // ------------------------------------------------------------------ Naver / Chzzk
  if (isNaver) {
    const origFetch = window.fetch;
    if (typeof origFetch === "function") {
      window.fetch = function (input) {
        const url = typeof input === "string" ? input : (input && input.url) || "";
        if (/veta\.naver\.com|glad\.naver\.com|tivan\.naver\.com|\/ad\/vast|imasdk\.googleapis\.com/i.test(url)) {
          return Promise.resolve(new Response('<VAST version="3.0"/>', {
            status: 200,
            headers: { "Content-Type": "application/xml" },
          }));
        }
        return origFetch.apply(this, arguments).then(async (resp) => {
          try {
            if (!resp.ok || !/playback|live-detail|vod|video/i.test(url)) return resp;
            const ct = resp.headers.get("content-type") || "";
            if (!ct.includes("json")) return resp;
            const data = await resp.clone().json();
            let touched = false;
            const strip = (o, d) => {
              if (!o || typeof o !== "object" || d > 6) return;
              for (const k of ["adParameter", "adInfo", "ads", "preroll", "midroll", "postroll", "adUrl", "adTagUrl"]) {
                if (k in o && o[k]) {
                  o[k] = Array.isArray(o[k]) ? [] : null;
                  touched = true;
                }
              }
              if (o.content && typeof o.content === "object") strip(o.content, d + 1);
            };
            strip(data, 0);
            if (!touched) return resp;
            const headers = new Headers(resp.headers);
            headers.delete("content-length");
            headers.delete("content-encoding");
            return new Response(JSON.stringify(data), { status: resp.status, statusText: resp.statusText, headers });
          } catch {
            return resp;
          }
        });
      };
    }
    injectStyle(`
      .pzp-ui-ad-overlay,
      .pzp-ad-container,
      [class*="ad_banner"],
      [class*="live_ad_"],
      [class*="vod_ad_"],
      [id^="veta_"],
      .gfp_ad {
        display: none !important;
      }
    `);
    const sweepNaver = () => {
      document.querySelectorAll('.pzp-ad-skip-button, [class*="ad_skip"], [class*="skip_btn"]').forEach((b) => {
        try { b.click(); } catch {}
      });
      const adPlayer = document.querySelector(".pzp-ad-playing video, [class*='ad_playing'] video");
      if (adPlayer && Number.isFinite(adPlayer.duration) && adPlayer.duration > 0) {
        adPlayer.muted = true;
        try { adPlayer.currentTime = adPlayer.duration; } catch {}
      }
    };
    setInterval(sweepNaver, 300);
  }

  // ------------------------------------------------------------------ SOOP / AfreecaTV
  if (isSoop) {
    injectStyle(`
      #da_area,
      .ad_banner,
      .ad_layer,
      .video_ad_area,
      [id*="ad_area"] {
        display: none !important;
      }
    `);
    setInterval(() => {
      document.querySelectorAll('[class*="skip_ad"], [class*="ad_skip"], .btn_skip').forEach((b) => {
        try { b.click(); } catch {}
      });
    }, 300);
  }
})();
