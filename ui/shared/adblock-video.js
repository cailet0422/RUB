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

    const YT_AD_RE = /"adPlacements"|"playerAds"|"adSlots"|"enforcementMessageViewModel"|"adSlotRenderer"|"inFeedAdLayoutRenderer"|"engagement-panel-ads"|"adsEngagementPanelContentRenderer"|"promotedSparkles|"companionAdRenderer"/;
    const YT_SHORTS_AD_RE = /"adPlacements"|"playerAds"|"adSlots"|"enforcementMessageViewModel"/;
    function hasAdMarker(text) {
      if (typeof text !== "string" || text.length < 256) return false;
      return (location.pathname.startsWith("/shorts/") ? YT_SHORTS_AD_RE : YT_AD_RE).test(text);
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
    const YT_SKIP_KEYS = new Set([
      "streamingData",
      "videoDetails",
      "microformat",
      "captions",
      "storyboards",
      "playbackTracking",
      "frameworkUpdates",
      "responseContext",
      "commentThreadRenderer",
      "commentViewModel",
      "commentEntityPayload",
      "reelPlayerOverlayRenderer",
      "commentsEntryPointHeaderRenderer",
    ]);

    function pruneYt(obj, depth) {
      if (!obj || typeof obj !== "object" || depth > 10) return obj;
      if (Array.isArray(obj)) {
        for (let i = obj.length - 1; i >= 0; i--) {
          const it = obj[i];
          if (!it || typeof it !== "object") continue;
          if ("commentThreadRenderer" in it || "commentViewModel" in it) continue;
          if (hasAdRenderer(it)) obj.splice(i, 1);
          else pruneYt(it, depth + 1);
        }
        return obj;
      }
      for (let i = 0; i < YT_AD_KEYS.length; i++) {
        const key = YT_AD_KEYS[i];
        if (key in obj) delete obj[key];
      }
      if (obj.auxiliaryUi && obj.auxiliaryUi.messageRenderers && obj.auxiliaryUi.messageRenderers.enforcementMessageViewModel) {
        delete obj.auxiliaryUi.messageRenderers.enforcementMessageViewModel;
      }
      for (let i = 0; i < YT_WALK_KEYS.length; i++) {
        const k = YT_WALK_KEYS[i];
        if (YT_SKIP_KEYS.has(k)) continue;
        const v = obj[k];
        if (v && typeof v === "object") pruneYt(v, depth + 1);
      }
      return obj;
    }

    const origParse = JSON.parse;
    const origFetch = window.fetch;

    // 1b. Speculative Shorts prefetch engine: preloads upcoming Shorts overlays
    //     (/reel_item_watch), comments (/browse), and channel avatars before the user scrolls.
    const pf = {
      ctx: null,
      hdrs: null,
      seq: [],
      riw: new Map(),
      browse: new Map(),
      imgs: new Set(),
      pendingCommentTokens: [],
    };
    const PF_TTL = 90000;
    const PF_MAX = 8;

    function pfPruneMap(map) {
      const now = Date.now();
      for (const [k, v] of map) {
        if (now - v.ts > PF_TTL) map.delete(k);
      }
      while (map.size > PF_MAX) {
        const first = map.keys().next().value;
        map.delete(first);
      }
    }

    function pfPreloadAvatars(text, limit) {
      if (typeof text !== "string" || !text.includes("yt3.ggpht.com/")) return;
      const re = /https:\/\/yt3\.ggpht\.com\/[^"\\]+/g;
      let m;
      let count = 0;
      while (count < limit && (m = re.exec(text)) !== null) {
        const u = m[0];
        if (!pf.imgs.has(u)) {
          pf.imgs.add(u);
          if (pf.imgs.size > 64) {
            pf.imgs.delete(pf.imgs.values().next().value);
          }
          try { const img = new Image(); img.decoding = "async"; img.src = u; } catch {}
          count++;
        }
      }
    }

    function pfExtractCommentToken(obj) {
      const panels = obj && obj.engagementPanels;
      if (!Array.isArray(panels)) return "";
      for (let i = 0; i < panels.length; i++) {
        const ep = panels[i] && panels[i].engagementPanelSectionListRenderer;
        if (!ep) continue;
        const tid = ep.targetId || ep.panelIdentifier || "";
        if (!tid.includes("comment")) continue;
        const sections = ep.content && ep.content.sectionListRenderer && ep.content.sectionListRenderer.contents;
        if (Array.isArray(sections)) {
          for (let j = 0; j < sections.length; j++) {
            const items = sections[j] && sections[j].itemSectionRenderer && sections[j].itemSectionRenderer.contents;
            if (!Array.isArray(items)) continue;
            for (let k = 0; k < items.length; k++) {
              const tok = items[k] && items[k].continuationItemRenderer
                && items[k].continuationItemRenderer.continuationEndpoint
                && items[k].continuationItemRenderer.continuationEndpoint.continuationCommand
                && items[k].continuationItemRenderer.continuationEndpoint.continuationCommand.token;
              if (typeof tok === "string" && tok.length > 20) return tok;
            }
          }
        }
        const sub = ep.header && ep.header.engagementPanelTitleHeaderRenderer
          && ep.header.engagementPanelTitleHeaderRenderer.menu
          && ep.header.engagementPanelTitleHeaderRenderer.menu.sortFilterSubMenuRenderer
          && ep.header.engagementPanelTitleHeaderRenderer.menu.sortFilterSubMenuRenderer.subMenuItems;
        if (Array.isArray(sub) && sub[0]) {
          const tok = sub[0].serviceEndpoint && sub[0].serviceEndpoint.continuationCommand
            && sub[0].serviceEndpoint.continuationCommand.token;
          if (typeof tok === "string" && tok.length > 20) return tok;
        }
      }
      return "";
    }

    function pfExtractCommentTokenFromText(text) {
      if (typeof text !== "string" || !text.includes("shorts-engagement-panel-comments")) return "";
      try {
        return pfExtractCommentToken(origParse(text));
      } catch {
        return "";
      }
    }

    async function pfDecodeReq(input, init) {
      try {
        const hdrs = {};
        let buf = null;
        if (input instanceof Request) {
          input.headers.forEach((v, k) => { hdrs[k.toLowerCase()] = v; });
          buf = await input.clone().arrayBuffer();
        } else {
          if (init && init.headers) {
            new Headers(init.headers).forEach((v, k) => { hdrs[k.toLowerCase()] = v; });
          }
          const b = init && init.body;
          if (typeof b === "string") {
            return { json: origParse(b), hdrs };
          }
          if (b instanceof Uint8Array) buf = b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength);
          else if (b instanceof ArrayBuffer) buf = b;
          else if (b instanceof Blob) buf = await b.arrayBuffer();
        }
        if (!buf || buf.byteLength < 2) return null;
        const u8 = new Uint8Array(buf);
        let txt;
        if (u8[0] === 0x1f && u8[1] === 0x8b && typeof DecompressionStream === "function") {
          txt = await new Response(new Blob([u8]).stream().pipeThrough(new DecompressionStream("gzip"))).text();
        } else {
          txt = new TextDecoder().decode(u8);
        }
        return { json: origParse(txt), hdrs };
      } catch {
        return null;
      }
    }

    function pfCaptureAuth(decoded) {
      if (!decoded || !decoded.json || !decoded.json.context) return;
      pf.ctx = decoded.json.context;
      const keep = [
        "authorization",
        "x-goog-visitor-id",
        "x-goog-authuser",
        "x-goog-pageid",
        "x-youtube-client-name",
        "x-youtube-client-version",
        "x-youtube-bootstrap-logged-in",
        "x-origin",
      ];
      const out = { "content-type": "application/json" };
      for (const k of keep) {
        if (decoded.hdrs && decoded.hdrs[k]) out[k] = decoded.hdrs[k];
      }
      pf.hdrs = out;
      if (pf.pendingCommentTokens.length) {
        const toks = pf.pendingCommentTokens.splice(0, 2);
        for (const t of toks) pfPrefetchBrowse(t);
      }
    }

    function pfPrefetchBrowse(token) {
      if (!token || typeof origFetch !== "function") return;
      if (!pf.ctx || !pf.hdrs) {
        if (!pf.pendingCommentTokens.includes(token)) pf.pendingCommentTokens.push(token);
        return;
      }
      const existing = pf.browse.get(token);
      if (existing && Date.now() - existing.ts < PF_TTL) return;
      pfPruneMap(pf.browse);
      const promise = origFetch("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false", {
        method: "POST",
        credentials: "include",
        headers: pf.hdrs,
        body: JSON.stringify({ context: pf.ctx, continuation: token }),
      }).then(async (resp) => {
        if (!resp || !resp.ok) {
          pf.browse.delete(token);
          return null;
        }
        const text = await resp.text();
        pfPreloadAvatars(text, 6);
        return { status: resp.status, text };
      }).catch(() => {
        pf.browse.delete(token);
        return null;
      });
      pf.browse.set(token, { ts: Date.now(), promise });
    }

    function pfPrefetchRiw(entry) {
      if (!entry || !entry.videoId || !pf.ctx || !pf.hdrs || typeof origFetch !== "function") return;
      const vid = entry.videoId;
      const existing = pf.riw.get(vid);
      if (existing && Date.now() - existing.ts < PF_TTL) return;
      pfPruneMap(pf.riw);
      const reqBody = {
        context: pf.ctx,
        playerRequest: { videoId: vid },
        disablePlayerResponse: true,
      };
      if (entry.playerParams) reqBody.playerRequest.params = entry.playerParams;
      if (entry.params) reqBody.params = entry.params;
      const promise = origFetch("https://www.youtube.com/youtubei/v1/reel/reel_item_watch?prettyPrint=false", {
        method: "POST",
        credentials: "include",
        headers: pf.hdrs,
        body: JSON.stringify(reqBody),
      }).then(async (resp) => {
        if (!resp || !resp.ok) {
          pf.riw.delete(vid);
          return null;
        }
        const text = await resp.text();
        pfPreloadAvatars(text, 2);
        const tok = pfExtractCommentTokenFromText(text);
        if (tok) pfPrefetchBrowse(tok);
        return { status: resp.status, text };
      }).catch(() => {
        pf.riw.delete(vid);
        return null;
      });
      pf.riw.set(vid, { ts: Date.now(), promise });
    }

    function pfPrefetchAhead(currentVid) {
      if (!pf.ctx || !pf.hdrs || !pf.seq.length) return;
      const cur = currentVid || (location.pathname.match(/^\/shorts\/([^/?#]+)/) || [])[1] || "";
      let idx = cur ? pf.seq.findIndex((e) => e.videoId === cur) : -1;
      const start = idx >= 0 ? idx + 1 : 0;
      for (let i = start; i < Math.min(start + 3, pf.seq.length); i++) {
        pfPrefetchRiw(pf.seq[i]);
      }
    }

    function pfIngestSeq(data) {
      const entries = data && data.entries;
      if (!Array.isArray(entries)) return;
      for (let i = 0; i < entries.length; i++) {
        const ep = entries[i] && entries[i].command && entries[i].command.reelWatchEndpoint;
        if (!ep || !ep.videoId) continue;
        if (!pf.seq.some((x) => x.videoId === ep.videoId)) {
          pf.seq.push({
            videoId: ep.videoId,
            playerParams: ep.playerParams || "",
            params: ep.params || "",
          });
        }
      }
      if (pf.seq.length > 40) pf.seq.splice(0, pf.seq.length - 40);
      pfPrefetchAhead();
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
            if (name === "ytInitialData" && current && location.pathname.startsWith("/shorts/")) {
              const tok = pfExtractCommentToken(current);
              if (tok) pfPrefetchBrowse(tok);
            }
          },
        });
      } catch {}
    }
    trapGlobal("ytInitialPlayerResponse");
    trapGlobal("ytInitialData");

    // 2. Prune ad keys in JSON.parse fast-path (only when an ad marker substring is present).
    JSON.parse = function (text, reviver) {
      const res = origParse.call(this, text, reviver);
      if (hasAdMarker(text)) {
        try { pruneYt(res, 0); } catch {}
      }
      return res;
    };

    // 3. Zero-copy fetch() wrapper: avoids resp.clone() and JSON.stringify() roundtrips
    //    so Shorts overlays (/reel_item_watch), comments (/next), and video startup (/player) don't stall.
    if (typeof origFetch === "function") {
      window.fetch = function (input) {
        const url = typeof input === "string" ? input : (input && input.url) || "";
        if (url.includes("doubleclick.net/pagead/id") || url.includes("doubleclick.net/measurement/follow_on")) {
          return Promise.resolve(new Response(')]}\'\n{"id":""}', {
            status: 200,
            headers: { "Content-Type": "application/json" },
          }));
        }
        if (
          url.includes("/youtubei/v1/ad_break")
          || url.includes("/api/stats/ads")
          || url.includes("/get_midroll_info")
          || url.includes("/ptracking")
          || url.includes("/pcs/activeview")
        ) {
          return Promise.resolve(new Response("{}", {
            status: 200,
            headers: { "Content-Type": "application/json" },
          }));
        }
        const onShorts = location.pathname.startsWith("/shorts/");
        if (onShorts && url.includes("/youtubei/v1/reel/reel_watch_sequence")) {
          const reqArgs = arguments;
          pfDecodeReq(input, reqArgs[1]).then((dec) => {
            if (dec) { pfCaptureAuth(dec); pfPrefetchAhead(); }
          });
          return origFetch.apply(this, reqArgs).then((resp) => {
            try {
              if (resp && resp.ok) resp.clone().json().then(pfIngestSeq).catch(() => {});
            } catch {}
            return resp;
          });
        }
        if (onShorts && url.includes("/youtubei/v1/reel/reel_item_watch")) {
          const reqArgs = arguments;
          if (pf.riw.size > 0) {
            return (async () => {
              const dec = await pfDecodeReq(input, reqArgs[1]);
              if (dec) pfCaptureAuth(dec);
              const vid = dec && dec.json && dec.json.playerRequest && dec.json.playerRequest.videoId;
              if (vid) {
                pfPrefetchAhead(vid);
                const hit = pf.riw.get(vid);
                if (hit && Date.now() - hit.ts < PF_TTL) {
                  const res = await hit.promise;
                  if (res && res.text) {
                    return new Response(res.text, {
                      status: res.status,
                      headers: { "Content-Type": "application/json; charset=UTF-8" },
                    });
                  }
                }
              }
              const resp = await origFetch.apply(this, reqArgs);
              try {
                if (resp && resp.ok) {
                  resp.clone().text().then((txt) => {
                    pfPreloadAvatars(txt, 2);
                    const tok = pfExtractCommentTokenFromText(txt);
                    if (tok) pfPrefetchBrowse(tok);
                  }).catch(() => {});
                }
              } catch {}
              return resp;
            })();
          }
          pfDecodeReq(input, reqArgs[1]).then((dec) => {
            if (dec) {
              pfCaptureAuth(dec);
              const vid = dec.json && dec.json.playerRequest && dec.json.playerRequest.videoId;
              pfPrefetchAhead(vid);
            }
          });
          return origFetch.apply(this, reqArgs).then((resp) => {
            try {
              if (resp && resp.ok) {
                resp.clone().text().then((txt) => {
                  pfPreloadAvatars(txt, 2);
                  const tok = pfExtractCommentTokenFromText(txt);
                  if (tok) pfPrefetchBrowse(tok);
                }).catch(() => {});
              }
            } catch {}
            return resp;
          });
        }
        if (onShorts && url.includes("/youtubei/v1/browse") && pf.browse.size > 0) {
          const reqArgs = arguments;
          return (async () => {
            const dec = await pfDecodeReq(input, reqArgs[1]);
            if (dec) pfCaptureAuth(dec);
            const tok = dec && dec.json && dec.json.continuation;
            if (tok) {
              const hit = pf.browse.get(tok);
              if (hit && Date.now() - hit.ts < PF_TTL) {
                const res = await hit.promise;
                if (res && res.text) {
                  return new Response(res.text, {
                    status: res.status,
                    headers: { "Content-Type": "application/json; charset=UTF-8" },
                  });
                }
              }
            }
            return origFetch.apply(this, reqArgs);
          })();
        }
        const shouldPrune = url.includes("/youtubei/v1/player")
          || (!onShorts && (
            url.includes("/youtubei/v1/next")
            || url.includes("/youtubei/v1/browse")
            || url.includes("/youtubei/v1/search")
          ));
        if (!shouldPrune) return origFetch.apply(this, arguments);
        return origFetch.apply(this, arguments).then((resp) => {
          try {
            if (!resp || !resp.ok) return resp;
            const ct = resp.headers.get("content-type") || "";
            if (!ct.includes("json")) return resp;
            const origJson = resp.json.bind(resp);
            resp.json = () => origJson().then((data) => {
              try { pruneYt(data, 0); } catch {}
              return data;
            });
          } catch {}
          return resp;
        });
      };
    }

    // 4. Intercept XHR for player/next/browse/midroll endpoints (with per-XHR cache & fast marker check).
    const isYtJsonUrl = (u) => {
      if (u.includes("/youtubei/v1/player") || u.includes("/get_midroll_info")) return true;
      if (location.pathname.startsWith("/shorts/")) return false;
      return u.includes("/youtubei/v1/next")
        || u.includes("/youtubei/v1/browse")
        || u.includes("/youtubei/v1/search");
    };
    const origOpen = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (method, url) {
      this.__rubUrl = typeof url === "string" ? url : String(url || "");
      this.__rubPrunedRaw = null;
      this.__rubPrunedStr = null;
      return origOpen.apply(this, arguments);
    };
    const origRespText = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, "responseText");
    if (origRespText && origRespText.get) {
      Object.defineProperty(XMLHttpRequest.prototype, "responseText", {
        configurable: true,
        get() {
          const raw = origRespText.get.call(this);
          const u = this.__rubUrl || "";
          if (raw && isYtJsonUrl(u) && hasAdMarker(raw)) {
            if (this.__rubPrunedRaw === raw) return this.__rubPrunedStr;
            try {
              const data = origParse(raw);
              pruneYt(data, 0);
              const out = JSON.stringify(data);
              this.__rubPrunedRaw = raw;
              this.__rubPrunedStr = out;
              return out;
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
              if (!raw.__rubPruned) {
                try { pruneYt(raw, 0); raw.__rubPruned = true; } catch {}
              }
              return raw;
            }
            if (typeof raw === "string" && hasAdMarker(raw)) {
              if (this.__rubPrunedRaw === raw) return this.__rubPrunedStr;
              try {
                const data = origParse(raw);
                pruneYt(data, 0);
                const out = JSON.stringify(data);
                this.__rubPrunedRaw = raw;
                this.__rubPrunedStr = out;
                return out;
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
      ytd-rich-item-renderer:has(> #content > ytd-ad-slot-renderer),
      ytd-rich-item-renderer:has(> #content > ytd-in-feed-ad-layout-renderer),
      ytd-rich-section-renderer:has(> #content > ytd-statement-banner-renderer),
      ytd-enforcement-message-view-model,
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

    // 6. Lightweight active ad skipper: observes ONLY the video player element's class attribute
    //    (never documentElement subtree) so Shorts scrolling and comment drawers stay 60fps.
    let savedMute = null;
    let savedRate = null;
    let watchedPlayer = null;
    let playerObs = null;

    function sweepPlayerAd() {
      const player = (watchedPlayer && watchedPlayer.isConnected)
        ? watchedPlayer
        : document.querySelector(".html5-video-player");
      if (!player) return;
      if (player !== watchedPlayer) {
        watchedPlayer = player;
        if (playerObs) playerObs.disconnect();
        try {
          playerObs = new MutationObserver(sweepPlayerAd);
          playerObs.observe(player, { attributes: true, attributeFilter: ["class"] });
        } catch {}
      }
      const adShowing = player.classList.contains("ad-showing") || player.classList.contains("ad-interrupting");
      const video = player.querySelector("video.html5-main-video");
      if (adShowing && video) {
        if (savedMute === null) savedMute = video.muted;
        if (savedRate === null) savedRate = video.playbackRate || 1;
        video.muted = true;
        if (Number.isFinite(video.duration) && video.duration > 0 && video.currentTime < video.duration - 0.1) {
          try { video.currentTime = video.duration; } catch {}
        } else {
          try { video.playbackRate = 16; } catch {}
        }
        player.querySelectorAll(
          ".ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-ad-overlay-close-button"
        ).forEach((b) => { try { b.click(); } catch {} });
      } else if (!adShowing && video && (savedMute !== null || savedRate !== null)) {
        if (savedMute !== null) video.muted = savedMute;
        if (savedRate !== null) video.playbackRate = savedRate;
        savedMute = null;
        savedRate = null;
      }
    }

    function sweepDialogs() {
      const enforcement = document.querySelector("ytd-enforcement-message-view-model");
      if (enforcement) {
        const dlg = enforcement.closest("tp-yt-paper-dialog");
        if (dlg) dlg.remove();
        document.querySelectorAll("tp-yt-iron-overlay-backdrop").forEach((b) => b.remove());
        const video = document.querySelector("video.html5-main-video");
        if (video && video.paused) {
          try { video.play(); } catch {}
        }
      }
    }

    const startWatcher = () => {
      sweepPlayerAd();
      window.addEventListener("yt-navigate-finish", () => {
        watchedPlayer = null;
        sweepPlayerAd();
      });
      setInterval(() => {
        sweepPlayerAd();
        sweepDialogs();
      }, 900);
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", startWatcher, { once: true });
    else startWatcher();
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
