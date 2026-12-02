(function (cfg) {
  if (window.__rubVideoAdblockLoaded) return;
  window.__rubVideoAdblockLoaded = true;
  if (!cfg.enabled) return;
  const proto = location.protocol;
  if (proto !== "http:" && proto !== "https:") return;
  const host = (location.hostname || "").toLowerCase().replace(/\.+$/, "");
  if (!host) return;
  const ancestors = location.ancestorOrigins;
  const topHost = ancestors?.length ? URL.parse(ancestors[ancestors.length - 1])?.hostname : host;
  const allowed = cfg.allowlist.some((entry) => {
    const e = String(entry || "").toLowerCase().replace(/\.+$/, "");
    return e && [host, topHost].some(h => h && (h === e || h.endsWith("." + e)));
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

  const isYouTube = host === "youtube.com" || host.endsWith(".youtube.com") || host === "youtu.be"
    || host === "youtube-nocookie.com" || host.endsWith(".youtube-nocookie.com");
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
      "legacyImportant",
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
      const rwe = item.command && item.command.reelWatchEndpoint;
      if (rwe && rwe.adClientParams && rwe.adClientParams.isAd) return true;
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

    const YT_AD_RE = /\b(?:adPlacements|playerAds|adSlots)\b|"enforcementMessageViewModel"|"adSlotRenderer"|"inFeedAdLayoutRenderer"|"engagement-panel-ads"|"adsEngagementPanelContentRenderer"|"promotedSparkles|"companionAdRenderer"/;
    const YT_SHORTS_AD_RE = /\b(?:adPlacements|playerAds|adSlots)\b|"enforcementMessageViewModel"/;
    function hasAdMarker(text) {
      if (typeof text !== "string") return false;
      return (location.pathname.startsWith("/shorts/") ? YT_SHORTS_AD_RE : YT_AD_RE).test(text);
    }

    const encodedPlayerKeys = new Set(["playerResponse", "player_response", "raw_player_response"]);
    const YT_WALK_KEYS = [
      "data", "endpoint", "watchEndpoint", "unserializedPrefetchData", "player_response", "raw_player_response",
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
    function filterPlayerText(text, depth = 0) {
      if (depth > 10 || !hasAdMarker(text)) return text;
      const prefix = text.startsWith(")]}'\n") ? ")]}'\n" : "";
      try {
        const data = origParse(text.slice(prefix.length));
        return pruneYt(data, depth) ? prefix + JSON.stringify(data) : text;
      } catch {
        return text;
      }
    }

    function pruneYt(obj, depth) {
      if (!obj || typeof obj !== "object" || depth > 10) return false;
      let changed = false;
      if (Array.isArray(obj)) {
        for (let i = obj.length - 1; i >= 0; i--) {
          const item = obj[i];
          if (!item || typeof item !== "object" || "commentThreadRenderer" in item || "commentViewModel" in item) continue;
          if (hasAdRenderer(item)) {
            obj.splice(i, 1);
            changed = true;
          } else if (pruneYt(item, depth + 1)) changed = true;
        }
        return changed;
      }
      for (const key of YT_AD_KEYS) {
        if (Object.hasOwn(obj, key) && Reflect.deleteProperty(obj, key)) changed = true;
      }
      const messages = obj.auxiliaryUi?.messageRenderers;
      if (messages?.enforcementMessageViewModel && Reflect.deleteProperty(messages, "enforcementMessageViewModel")) changed = true;
      for (const key of YT_WALK_KEYS) {
        const entry = obj[key];
        if (entry && typeof entry === "object") {
          if (pruneYt(entry, depth + 1)) changed = true;
        } else if (typeof entry === "string" && encodedPlayerKeys.has(key)) {
          const filtered = filterPlayerText(entry, depth + 1);
          if (filtered !== entry && Reflect.set(obj, key, filtered)) changed = true;
        }
      }
      return changed;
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
      const filterValue = value => {
        if (typeof value === "string") return filterPlayerText(value);
        pruneYt(value, 0);
        return value;
      };
      let current = filterValue(window[name]);
      try {
        Object.defineProperty(window, name, {
          configurable: true,
          enumerable: true,
          get() { return current; },
          set(val) {
            current = filterValue(val);
            if (name === "ytInitialData" && current && location.pathname.startsWith("/shorts/")) {
              const tok = pfExtractCommentToken(current);
              if (tok) pfPrefetchBrowse(tok);
            }
          },
        });
      } catch {}
    }
    trapGlobal("ytInitialPlayerResponse");
    trapGlobal("playerResponse");
    trapGlobal("ytInitialData");

    // Keep response metadata and clones intact. Only read/transform a body once the
    // caller consumes it, and only for same-origin player or feed responses.
    function isPlayerResponse(address) {
      if (!address) return false;
      try {
        const url = new URL(address, location.href);
        if (url.origin !== location.origin) return false;
        if (url.pathname === "/watch") return url.searchParams.has("v");
        if (url.pathname === "/playlist") return url.searchParams.has("list");
        if (/^\/youtubei\/v1\/(?:player|get_watch|playlist|resolve_url)\/?$/.test(url.pathname)) return true;
        return !location.pathname.startsWith("/shorts/") && /^\/youtubei\/v1\/(?:next|browse|search)\/?$/.test(url.pathname);
      } catch {
        return false;
      }
    }

    const readJson = Response.prototype.json;
    Response.prototype.json = function () {
      const result = readJson.call(this);
      if (!isPlayerResponse(this.url)) return result;
      return result.then(value => { pruneYt(value, 0); return value; });
    };
    const readText = Response.prototype.text;
    Response.prototype.text = function () {
      const result = readText.call(this);
      return isPlayerResponse(this.url) ? result.then(text => filterPlayerText(text)) : result;
    };
    const readBuffer = Response.prototype.arrayBuffer;
    Response.prototype.arrayBuffer = function () {
      const result = readBuffer.call(this);
      if (!isPlayerResponse(this.url)) return result;
      return result.then(buffer => {
        const text = new TextDecoder().decode(buffer);
        const filtered = filterPlayerText(text);
        return text === filtered ? buffer : new TextEncoder().encode(filtered).buffer;
      });
    };

    // The watch page can consume a prefetched body as a stream, bypassing all
    // three Response readers above. Filter player JSON before handing it back.
    const cloneResponse = Response.prototype.clone;
    function keepResponseInfo(copy, original) {
      Object.defineProperties(copy, {
        url: { configurable: true, value: original.url },
        type: { configurable: true, value: original.type },
        redirected: { configurable: true, value: original.redirected },
        clone: { configurable: true, value() { return keepResponseInfo(cloneResponse.call(this), original); } },
      });
      return copy;
    }
    async function filterPlayerBody(response) {
      if (!response.ok || !response.headers.get("content-type")?.includes("json") ||
          Number(response.headers.get("content-length")) > 8 * 1024 * 1024) return response;
      try {
        const text = await readText.call(cloneResponse.call(response));
        const filtered = filterPlayerText(text);
        if (text === filtered) return response;
        const headers = new Headers(response.headers);
        for (const key of ["content-length", "content-encoding", "etag"]) headers.delete(key);
        const {url, type, redirected, status, statusText} = response;
        return keepResponseInfo(new Response(filtered, {status, statusText, headers}), {url, type, redirected});
      } catch {
        return response;
      }
    }
    if (typeof origFetch === "function") {
      window.fetch = function (input) {
        const url = typeof input === "string" ? input : input?.url || input?.href || "";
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
        const response = origFetch.apply(this, arguments);
        if (!onShorts && isPlayerResponse(url) &&
            /\/(?:player|get_watch|next|resolve_url|watch|playlist)(?:[/?#]|$)/.test(url)) {
          return response.then(filterPlayerBody);
        }
        return response;
      };
    }

    for (const key of ["response", "responseText"]) {
      const prototype = XMLHttpRequest.prototype;
      const descriptor = Object.getOwnPropertyDescriptor(prototype, key);
      if (!descriptor?.configurable || !descriptor.get) continue;
      const cache = new WeakMap();
      Object.defineProperty(prototype, key, { ...descriptor, get() {
        const original = descriptor.get.call(this);
        if (this.readyState !== 4 || !isPlayerResponse(this.responseURL)) return original;
        const cached = cache.get(this);
        if (cached && cached.original === original) return cached.result;
        let result = original;
        if (typeof original === "string") result = filterPlayerText(original);
        else if (this.responseType === "json") pruneYt(original, 0);
        cache.set(this, { original, result });
        return result;
      } });
    }

    // 4b. Neutralize YouTube's client-side anti-adblock abnormality callback before player boot,
    //     and provide Watch playback auto-recovery (channel/oaeb/eafg reload) on anti-adblock blocks.
    const origStringify = JSON.stringify;
    let fbVid = "";
    let fbQueue = [];
    let fbMode = "";
    let fbStalled = false;
    let fbStallSince = 0;
    let fbLastAttempt = 0;

    function isWatchOrEmbed() {
      const p = location.pathname;
      return p === "/watch" || p.startsWith("/embed/");
    }

    function isPremiumUser() {
      try {
        if (window.ytInitialData?.topbar?.desktopTopbarRenderer?.logo?.topbarLogoRenderer?.iconImage?.iconType === "YOUTUBE_PREMIUM_LOGO") {
          return true;
        }
        const mh = document.getElementById?.("masthead");
        if (mh && mh.getAttribute?.("logo-type") === "YOUTUBE_PREMIUM_LOGO") return true;
      } catch {}
      return false;
    }

    try {
      const origThen = Promise.prototype.then;
      Promise.prototype.then = new Proxy(origThen, {
        apply(target, thisArg, args) {
          const fn = args && args[0];
          if (typeof fn === "function") {
            try {
              if (Function.prototype.toString.call(fn).includes("onAbnormalityDetected")) {
                args[0] = function () {};
              }
            } catch {}
          }
          return Reflect.apply(target, thisArg, args);
        },
      });
    } catch {}

    function markStallSignal() {
      if (fbStalled || !isWatchOrEmbed() || !fbQueue.length) return;
      const p = document.getElementById?.("movie_player");
      if (!p) return;
      try {
        const st = p.getStatsForNerds?.();
        const buf = p.getPlayerStateObject?.();
        if (buf?.isBuffering && st?.buffer_health_seconds === "0.00 s" && st?.resolution === "0x0") {
          fbStalled = true;
        }
      } catch {}
    }

    try {
      Map.prototype.has = new Proxy(Map.prototype.has, {
        apply(target, thisArg, args) {
          if (args && args[0] === "onSnackbarMessage") markStallSignal();
          return Reflect.apply(target, thisArg, args);
        },
      });
      Array.prototype.push = new Proxy(Array.prototype.push, {
        apply(target, thisArg, args) {
          const item = args && args[0];
          if (item && typeof item === "object" && item.constructor?.name === "Uint8Array"
            && item.buffer?.byteLength === item.length
            && (item.length === 104 || item.length === 105)) {
            markStallSignal();
          }
          return Reflect.apply(target, thisArg, args);
        },
      });
    } catch {}

    JSON.stringify = function (val, replacer, space) {
      if (fbMode && val && typeof val === "object" && !Array.isArray(val) && val.videoId && val.videoId === fbVid) {
        const isPlayerReq = !!(val.attestationRequest || val.playbackContext || val.serializedThirdPartyEmbedConfig);
        if (isPlayerReq) {
          const client = val.context?.client;
          const cpc = val.playbackContext?.contentPlaybackContext;
          const hadScreen = client ? Object.hasOwn(client, "clientScreen") : false;
          const prevScreen = client?.clientScreen;
          const hadParams = Object.hasOwn(val, "params");
          const prevParams = val.params;
          const hadRef = cpc ? Object.hasOwn(cpc, "referer") : false;
          const prevRef = cpc?.referer;
          try {
            if (fbMode === "channel" && client && (client.clientName === "WEB" || client.clientName === "WEB_EMBEDDED_PLAYER")) {
              client.clientScreen = "CHANNEL";
            } else if (fbMode === "oaeb") {
              val.params = "oAEBogYBLg";
            } else if (fbMode === "eafg") {
              val.params = "eAFgAQ";
            }
            if (cpc && typeof cpc.referer === "string" && !cpc.referer.endsWith("#reloadxhr")) {
              cpc.referer += "#reloadxhr";
            }
            return origStringify.call(this, val, replacer, space);
          } finally {
            if (client) {
              if (hadScreen) client.clientScreen = prevScreen;
              else delete client.clientScreen;
            }
            if (hadParams) val.params = prevParams;
            else delete val.params;
            if (cpc) {
              if (hadRef) cpc.referer = prevRef;
              else delete cpc.referer;
            }
          }
        }
      }
      return origStringify.call(this, val, replacer, space);
    };

    // 5. Cosmetic hiding of YouTube display ads & modal anti-adblock dialogs.
    //    NOTE: Never hide #player-ads (anti-adblock honeypot) or in-player #error-screen
    //    ytd-enforcement-message-view-model (which would leave a pitch-black box with no controls).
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
      tp-yt-paper-dialog:has(ytd-enforcement-message-view-model),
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

    function visible(element) {
      return element?.getClientRects().length && getComputedStyle(element).visibility === "visible";
    }

    function hasTimeToSkip(current, duration) {
      return Number.isFinite(current) && Number.isFinite(duration) && duration > 0 && duration <= 300 && current < duration - 0.25;
    }

    function skipInStreamAd(player) {
      try {
        // The player exposes a separate progress timeline when its server stream is an ad.
        const info = player.getStatsForNerds?.()?.debug_info;
        if (typeof info !== "string" || !/^SSAP,\s*AD(?:,|\s|$)/.test(info)) return false;
        const progress = player.getProgressState?.();
        if (!progress || !hasTimeToSkip(progress.current, progress.duration) || typeof player.seekTo !== "function") return false;
        player.seekTo(progress.duration);
        return true;
      } catch {
        return false;
      }
    }

    function presentingPlayerType(player) {
      try {
        return player?.getPresentingPlayerType?.();
      } catch {
        return undefined;
      }
    }

    function observePlayerAds() {
      let player;
      let coveredAd;
      let pending = false;
      let nextCheck = 0;
      let retryUntil = 0;
      let retryTimer = 0;
      let watchId;
      let contentStarted = false;
      let handoff;
      let playingAd;
      const adClass = ".ad-showing, .ad-interrupting";
      const findPlayer = () => document.querySelector("ytd-watch-flexy:not([hidden]) #movie_player") ||
        document.querySelector("ytd-reel-video-renderer[is-active] #movie_player") || document.getElementById("movie_player");

      const revealVideo = () => {
        if (!coveredAd) return;
        const { video, visibility, priority, mutedByRub } = coveredAd;
        coveredAd = undefined;
        if (mutedByRub && video.muted) video.muted = false;
        if (video.style.getPropertyValue("visibility") === "hidden" && video.style.getPropertyPriority("visibility") === "important") {
          video.style.setProperty("visibility", visibility, priority);
        }
      };
      const coverAd = video => {
        if (coveredAd?.video === video) return;
        revealVideo();
        coveredAd = { video, mutedByRub: !video.muted, visibility: video.style.getPropertyValue("visibility"),
          priority: video.style.getPropertyPriority("visibility") };
        if (coveredAd.mutedByRub) video.muted = true;
        video.style.setProperty("visibility", "hidden", "important");
      };

      const clearHandoff = () => {
        clearTimeout(handoff?.timer);
        handoff = undefined;
      };
      const currentWatchId = () => {
        if (location.pathname !== "/watch") return null;
        const id = new URLSearchParams(location.search).get("v");
        return /^[A-Za-z0-9_-]{11}$/.test(id ?? "") ? id : null;
      };
      const watchHandoff = video => {
        if (!watchId || contentStarted) return;
        const { currentSrc, duration } = video;
        if (handoff?.video === video && handoff.duration === duration && handoff.currentSrc === currentSrc) return;
        clearHandoff();
        const activePlayer = player;
        const activeWatch = watchId;
        handoff = { video, currentSrc, duration, timer: setTimeout(() => {
          handoff = undefined;
          if (contentStarted || currentWatchId() !== activeWatch || document.visibilityState !== "visible" ||
              findPlayer() !== activePlayer || !activePlayer.matches(adClass) || presentingPlayerType(activePlayer) !== 2 ||
              !video.isConnected || video.currentSrc !== currentSrc || video.duration !== duration ||
              !(video.ended || (video.paused && !video.seeking && video.currentTime >= duration - 0.25))) return;

          // Reload once if the ad has ended but YouTube never hands playback back.
          // A reload keeps the current watch URL, including playlist and timestamp.
          const key = "rub-preroll-recovery";
          try {
            const now = Date.now();
            const previous = JSON.parse(sessionStorage.getItem(key) ?? "null");
            if (previous?.id === activeWatch && now - previous.at < 120000) return;
            sessionStorage.setItem(key, JSON.stringify({ id: activeWatch, at: now }));
          } catch {
            return;
          }
          location.reload();
        }, 3500) };
      };

      const trySkip = () => {
        pending = false;
        const selected = currentWatchId();
        if (selected !== watchId) {
          clearHandoff();
          playingAd = undefined;
          watchId = selected;
          contentStarted = false;
        }
        const adShowing = player?.matches(adClass);
        const video = player?.querySelector("video.html5-main-video") || player?.querySelector("video");
        const type = presentingPlayerType(player);
        const clientAd = adShowing && type === 2;
        if (watchId && !contentStarted && !adShowing && type === 1 && video && !video.paused && video.currentTime > 0 &&
            player.getVideoData?.()?.video_id === watchId) {
          contentStarted = true;
          clearHandoff();
        }
        // Cover only the separately presenting ad clip and reveal the video at handoff.
        if (clientAd && video?.duration <= 300) {
          coverAd(video);
          if (!video.paused) playingAd = { video, src: video.currentSrc, duration: video.duration };
          if (playingAd?.video === video && playingAd.src === video.currentSrc && playingAd.duration === video.duration &&
              (video.ended || (video.paused && video.currentTime >= video.duration - 0.25 && video.currentTime > 0))) {
            watchHandoff(video);
          }
        } else {
          revealVideo();
          if (!clientAd) {
            playingAd = undefined;
            clearHandoff();
          }
        }
        if (!player || performance.now() < nextCheck) return;
        const buttons = adShowing ? player.querySelectorAll(".ytp-skip-ad-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button") : [];
        const button = [...buttons].find(node => visible(node) && !node.disabled && node.getAttribute("aria-disabled") !== "true");
        if (button) {
          button.click();
          nextCheck = performance.now() + 350;
          return;
        }
        if (skipInStreamAd(player)) {
          nextCheck = performance.now() + 350;
          return;
        }
        if (!adShowing) return;
        // Some client ads start before the ad label is visible. The presenting player
        // identifies the ad clip. A leftover CSS class alone cannot skip the main video.
        if (!clientAd) {
          if (type === 1) return;
          const badges = player.querySelectorAll(".ytp-ad-simple-ad-badge, .ytp-ad-preview-text, .ytp-ad-duration-remaining");
          if (![...badges].some(visible)) return;
        }
        if (!video || video.seeking || !hasTimeToSkip(video.currentTime, video.duration)) return;
        const ranges = video.seekable;
        if (ranges.length && ranges.end(ranges.length - 1) >= video.duration - 0.25) {
          // Let the actively playing clip reach its natural end after the seek.
          const tail = clientAd && !video.paused ? 0.15 : 0;
          video.currentTime = video.duration - tail;
          nextCheck = performance.now() + 350;
        }
      };
      const schedule = () => {
        if (pending) return;
        pending = true;
        queueMicrotask(trySkip);
      };
      const observer = new MutationObserver(() => {
        if (coveredAd || player?.matches(adClass)) schedule();
      });
      const connect = () => {
        const current = findPlayer();
        if (current === player) {
          schedule();
          return;
        }
        observer.disconnect();
        revealVideo();
        clearHandoff();
        playingAd = undefined;
        player = current;
        nextCheck = 0;
        if (player) {
          observer.observe(player, { subtree: true, childList: true, attributeFilter: ["class", "disabled", "hidden", "aria-disabled"] });
          playerDiscovery.disconnect();
          schedule();
        } else {
          playerDiscovery.observe(document, { subtree: true, childList: true });
        }
      };
      const playerDiscovery = new MutationObserver(connect);
      const retry = () => {
        retryTimer = 0;
        connect();
        if (performance.now() < retryUntil) retryTimer = setTimeout(retry, 120);
      };
      const watchStartup = () => {
        retryUntil = performance.now() + 10000;
        if (!retryTimer) retry();
      };
      // SPA navigation can report completion while the home preview player is still mounted.
      for (const name of ["yt-navigate-start", "yt-navigate-finish"]) {
        window.addEventListener(name, watchStartup);
      }
      for (const name of ["loadedmetadata", "durationchange", "progress", "canplay", "play", "playing", "timeupdate", "seeked", "ended"]) {
        document.addEventListener(name, event => {
          if (event.target.localName !== "video") return;
          const owner = event.target.closest("#movie_player");
          if (!owner) return;
          if (owner !== player || !player?.isConnected) connect();
          else schedule();
        }, true);
      }
      document.addEventListener("visibilitychange", schedule);
      document.addEventListener("DOMContentLoaded", connect, { once: true });
      if (/^\/(?:watch|embed|shorts)(?:\/|$)/.test(location.pathname)) watchStartup();
      else connect();
    }

    observePlayerAds();

    function checkWatchRecovery() {
      if (!isWatchOrEmbed() || isPremiumUser()) {
        fbMode = "";
        return;
      }
      const player = document.getElementById?.("movie_player")
        || document.querySelector?.("ytd-player")?.getPlayer?.();
      if (!player) return;
      let resp = null, stats = null, prog = null, isBuf = false;
      try { resp = player.getPlayerResponse?.(); } catch {}
      try { stats = player.getStatsForNerds?.(); } catch {}
      try { prog = player.getProgressState?.(); } catch {}
      try { isBuf = !!player.getPlayerStateObject?.()?.isBuffering; } catch {}

      const qs = new URLSearchParams(location.search);
      const vid = qs.get("v")
        || (location.pathname.startsWith("/embed/") ? location.pathname.split("/")[2] : "")
        || resp?.videoDetails?.videoId
        || "";
      if (!vid) return;
      if (vid !== fbVid) {
        fbVid = vid;
        fbQueue = location.pathname.startsWith("/embed/") ? ["channel", "eafg"] : ["channel", "oaeb", "eafg"];
        fbMode = "";
        fbStalled = false;
        fbStallSince = 0;
        fbLastAttempt = 0;
      }

      const ps = resp?.playabilityStatus || window.ytInitialPlayerResponse?.playabilityStatus;
      const video = player.querySelector?.("video.html5-main-video");
      if (ps?.status === "OK" && prog?.current > 0.2 && (!video || video.videoWidth > 0)) {
        fbMode = "";
        fbStalled = false;
        fbStallSince = 0;
        document.querySelector?.("ytd-watch-flexy[player-unavailable]")?.removeAttribute?.("player-unavailable");
        return;
      }

      const startSec = resp?.playerConfig?.playbackStartConfig?.startSeconds
        || parseInt(qs.get("t") || "0", 10)
        || 0;
      const triggerReload = () => {
        if (!fbQueue.length || Date.now() - fbLastAttempt < 2500) return;
        fbMode = fbQueue.shift();
        fbLastAttempt = Date.now();
        fbStalled = false;
        fbStallSince = 0;
        document.querySelector?.("ytd-watch-flexy[player-unavailable]")?.removeAttribute?.("player-unavailable");
        try { player.loadVideoById?.(vid, startSec); } catch {}
      };

      const errScreen = ps?.errorScreen;
      const isCaptcha = !!errScreen?.playerErrorMessageRenderer?.playerCaptchaViewModel;
      if (!isCaptcha) {
        let errJson = "";
        try { errJson = errScreen ? origStringify(errScreen) : ""; } catch {}
        const is3037019 = ps?.status === "UNPLAYABLE" && errJson.includes("https://support.google.com/youtube/answer/3037019");
        const isEnfBlock = errJson.includes("enforcementMessageViewModel")
          || !!document.querySelector?.("#error-screen ytd-enforcement-message-view-model");
        if (is3037019 || isEnfBlock) {
          triggerReload();
          return;
        }
      }

      const zeroBuf = isBuf && stats?.buffer_health_seconds === "0.00 s" && stats?.resolution === "0x0";
      if (zeroBuf) {
        if (!fbStallSince) fbStallSince = Date.now();
        if (fbStalled || Date.now() - fbStallSince > 4500) {
          triggerReload();
        }
      } else {
        fbStallSince = 0;
      }
    }

    function sweepDialogs() {
      const nodes = document.querySelectorAll?.("tp-yt-paper-dialog ytd-enforcement-message-view-model");
      if (!nodes?.length) return;
      nodes.forEach((enforcement) => {
        enforcement.closest("tp-yt-paper-dialog")?.remove();
        document.querySelectorAll?.("tp-yt-iron-overlay-backdrop").forEach((b) => b.remove());
        const video = document.querySelector?.("video.html5-main-video");
        if (video && video.paused) {
          try { video.play(); } catch {}
        }
      });
    }

    window.addEventListener("yt-navigate-finish", () => {
      fbMode = "";
      fbStalled = false;
      fbStallSince = 0;
      checkWatchRecovery();
    });
    setInterval(() => {
      checkWatchRecovery();
      sweepDialogs();
    }, 900);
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
})
