//! Video detection (from network responses) and downloading: direct files, HLS, yt-dlp.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};

use crate::app::App;
use crate::hooks::{Proxy, run};
use crate::store::DlItem;
use crate::util;

#[derive(Clone, Serialize, Default)]
pub struct Variant {
    pub url: String,
    pub bandwidth: u64,
    pub resolution: String,
    pub audio: String,
}

#[derive(Clone, Serialize, Default)]
pub struct MediaItem {
    pub id: u64,
    pub url: String,
    #[serde(skip)]
    pub key: String,
    pub kind: String,
    pub mime: String,
    pub size: i64,
    pub hidden: bool,
    #[serde(skip)]
    metadata_requested: bool,
    pub master: bool,
    pub variants: Vec<Variant>,
    pub duration: f64,
    pub segments: usize,
    pub encrypted: String,
    pub title: String,
    pub page: String,
}

static MEDIA_ID: AtomicU64 = AtomicU64::new(1);

pub fn visible_count(items: &[MediaItem]) -> usize {
    items.iter().filter(|m| !m.hidden).count()
}

pub fn tab_media_count(items: &[MediaItem], url: &str, title: &str) -> usize {
    visible_count(items) + usize::from(page_video_item(url, title).is_some())
}

fn path_lower(uri: &str) -> String {
    uri.split(['?', '#']).next().unwrap_or(uri).to_ascii_lowercase()
}

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn is_ui_sound_asset(uri: &str) -> bool {
    let host = util::host_of(uri);
    if [
        "youtube.com",
        "youtu.be",
        "ytimg.com",
        "gstatic.com",
        "googleapis.com",
        "google.com",
    ]
    .iter()
    .any(|d| host_matches(&host, d))
    {
        return true;
    }
    let p = path_lower(uri);
    const SFX_DIRS: [&str; 12] = [
        "/s/search/audio/",
        "/sfx/",
        "/sounds/",
        "/sound/",
        "/sound_effects/",
        "/soundeffects/",
        "/ui/audio/",
        "/ui/sound/",
        "/notifications/",
        "/assets/audio/",
        "/assets/sounds/",
        "/static/audio/",
    ];
    if SFX_DIRS.iter().any(|d| p.contains(d)) {
        return true;
    }
    let fname = p.rsplit('/').next().unwrap_or("");
    let stem = fname.split('.').next().unwrap_or("");
    matches!(
        stem,
        "failure"
            | "success"
            | "no_input"
            | "no-input"
            | "open"
            | "close"
            | "click"
            | "tap"
            | "tick"
            | "beep"
            | "ding"
            | "ping"
            | "pop"
            | "chime"
            | "bell"
            | "alert"
            | "notify"
            | "notification"
            | "error"
            | "warning"
            | "hover"
            | "swoosh"
            | "whoosh"
            | "mute"
            | "unmute"
            | "ring"
            | "tone"
            | "shutter"
            | "send"
            | "receive"
            | "typing"
            | "keypress"
            | "button"
    )
}

pub fn streaming_site(url: &str) -> Option<&'static str> {
    let u = url::Url::parse(url).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let segs: Vec<&str> = u.path_segments().map(|s| s.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    if host == "youtu.be" && !segs.is_empty() {
        return Some("YouTube");
    }
    if host_matches(&host, "youtube.com") {
        let first = segs.first().copied().unwrap_or("");
        if first == "watch" && u.query_pairs().any(|(k, v)| k == "v" && !v.trim().is_empty()) {
            return Some(if host == "music.youtube.com" { "YouTube Music" } else { "YouTube" });
        }
        if first == "shorts" && segs.len() >= 2 {
            return Some("YouTube Shorts");
        }
        if first == "live" && segs.len() >= 2 {
            return Some("YouTube Live");
        }
        if first == "embed" && segs.len() >= 2 {
            return Some("YouTube");
        }
        return None;
    }
    if host == "clips.twitch.tv" && !segs.is_empty() {
        return Some("Twitch");
    }
    if host_matches(&host, "twitch.tv")
        && (segs.first().copied() == Some("videos") && segs.len() >= 2 || segs.get(1).copied() == Some("clip") && segs.len() >= 3)
    {
        return Some("Twitch");
    }
    if host_matches(&host, "tiktok.com") && segs.iter().any(|s| *s == "video") {
        return Some("TikTok");
    }
    if host_matches(&host, "vimeo.com") && segs.first().is_some_and(|s| s.len() >= 4 && s.chars().all(|c| c.is_ascii_digit())) {
        return Some("Vimeo");
    }
    if host_matches(&host, "bilibili.com") && segs.first().copied() == Some("video") && segs.len() >= 2 {
        return Some("Bilibili");
    }
    if host == "tv.naver.com" && segs.first().copied() == Some("v") && segs.len() >= 2 {
        return Some("NAVER TV");
    }
    if host == "chzzk.naver.com" && matches!(segs.first().copied(), Some("video" | "clips")) && segs.len() >= 2 {
        return Some("CHZZK");
    }
    if host_matches(&host, "dailymotion.com") && segs.first().copied() == Some("video") && segs.len() >= 2 {
        return Some("Dailymotion");
    }
    if (host == "soundcloud.com" || host == "m.soundcloud.com") && segs.len() == 2 {
        let reserved = ["discover", "stream", "search", "you", "charts", "upload", "settings", "people", "pages", "terms-of-use"];
        if !reserved.contains(&segs[0]) {
            return Some("SoundCloud");
        }
    }
    None
}

fn clean_page_title(title: &str, site: &str) -> String {
    let mut s = title.trim();
    // Strip leading unread count like "(3) Video Title - YouTube"
    if let Some(rest) = s.strip_prefix('(') {
        if let Some((num, after)) = rest.split_once(')') {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit() || c == '+') {
                s = after.trim_start();
            }
        }
    }
    for suf in [
        " - YouTube Music",
        " - YouTube",
        " - Twitch",
        " | TikTok",
        " on Vimeo",
        " - NAVER TV",
        " - CHZZK",
        "_哔哩哔哩_bilibili",
        " - Dailymotion",
    ] {
        if let Some(stripped) = s.strip_suffix(suf) {
            s = stripped.trim_end();
            break;
        }
    }
    if s.is_empty() { site.to_string() } else { s.to_string() }
}

pub fn page_video_item(url: &str, title: &str) -> Option<MediaItem> {
    let site = streaming_site(url)?;
    Some(MediaItem {
        id: 0,
        url: url.to_string(),
        key: canonical(url),
        kind: "page".into(),
        mime: site.to_string(),
        size: -1,
        title: clean_page_title(title, site),
        page: url.to_string(),
        ..Default::default()
    })
}

const VIDEO_EXT: [&str; 8] = [".mp4", ".webm", ".mov", ".m4v", ".mkv", ".flv", ".ogv", ".avi"];
const AUDIO_EXT: [&str; 8] = [".mp3", ".m4a", ".ogg", ".oga", ".wav", ".flac", ".opus", ".aac"];

/// Fast pre-filter for media discovery on noisy streaming origins.
pub fn skip_response_uri(uri: &str) -> bool {
    let rest = uri.strip_prefix("https://").or_else(|| uri.strip_prefix("http://")).unwrap_or("");
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("").to_ascii_lowercase();
    host == "googlevideo.com"
        || host.ends_with(".googlevideo.com")
        || host == "ytimg.com"
        || host.ends_with(".ytimg.com")
        || host == "yt3.ggpht.com"
        || host == "yt3.googleusercontent.com"
        || host == "gstatic.com"
        || host.ends_with(".gstatic.com")
        || host == "googleapis.com"
        || host.ends_with(".googleapis.com")
        || host == "youtube.com"
        || host.ends_with(".youtube.com")
}

/// Cheap pre-filter evaluated for every network response.
pub fn might_be_media(uri: &str, ctype: &str) -> bool {
    let c = ctype.as_bytes();
    if c.starts_with(b"video/") || c.starts_with(b"audio/") {
        return true;
    }
    let ct = ctype.to_ascii_lowercase();
    if ct.contains("mpegurl") || ct.contains("dash+xml") {
        return true;
    }
    let p = path_lower(uri);
    p.ends_with(".m3u8") || p.ends_with(".mpd") || VIDEO_EXT.iter().any(|e| p.ends_with(e)) || AUDIO_EXT.iter().any(|e| p.ends_with(e))
}

pub fn classify(uri: &str, ctype: &str, total: i64) -> Option<&'static str> {
    let host = util::host_of(uri);
    if host.ends_with("googlevideo.com") {
        return None;
    }
    let p = path_lower(uri);
    let ct = ctype.to_ascii_lowercase();
    if p.ends_with(".m3u8") || ct.contains("mpegurl") {
        return Some("hls");
    }
    if p.ends_with(".mpd") || ct.contains("dash+xml") {
        return Some("dash");
    }
    if ct.contains("mp2t") || [".ts", ".m4s", ".m4f", ".cmfv", ".cmfa", ".aac"].iter().any(|e| p.ends_with(e)) && !ct.starts_with("audio/mpeg") {
        return None;
    }
    if is_ui_sound_asset(uri) {
        return None;
    }
    let small = total >= 0 && total < 400 * 1024;
    if ct.starts_with("video/") || VIDEO_EXT.iter().any(|e| p.ends_with(e)) {
        return (!small).then_some("video");
    }
    if ct.starts_with("audio/") || AUDIO_EXT.iter().any(|e| p.ends_with(e)) {
        if total < 0 && p.ends_with(".wav") {
            return None;
        }
        return (!small).then_some("audio");
    }
    None
}

fn canonical(uri: &str) -> String {
    match url::Url::parse(uri) {
        Ok(mut u) => {
            let pairs: Vec<(String, String)> = u
                .query_pairs()
                .filter(|(k, _)| !matches!(k.as_ref(), "range" | "rn" | "rbuf" | "bytes" | "start" | "end"))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            if pairs.is_empty() {
                u.set_query(None);
            } else {
                u.query_pairs_mut().clear().extend_pairs(pairs);
            }
            u.set_fragment(None);
            u.to_string()
        }
        Err(_) => uri.to_string(),
    }
}

// ------------------------------------------------------------------ m3u8

#[derive(Clone, Default)]
struct KeyInfo {
    method: String,
    uri: String,
    iv: Option<[u8; 16]>,
}

#[derive(Clone, Default)]
struct Seg {
    url: String,
    seq: u64,
    key: Option<KeyInfo>,
    range: Option<(u64, u64)>,
}

#[derive(Default)]
struct Playlist {
    master: bool,
    variants: Vec<Variant>,
    audio_groups: HashMap<String, String>,
    segments: Vec<Seg>,
    duration: f64,
    map: Option<(String, Option<(u64, u64)>)>,
    encrypted: String,
}

fn attrs(s: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let mut key = String::new();
    let mut val = String::new();
    let (mut in_key, mut quoted) = (true, false);
    for c in s.chars() {
        if in_key {
            if c == '=' {
                in_key = false;
            } else if c != ',' {
                key.push(c);
            }
        } else if c == '"' {
            quoted = !quoted;
        } else if c == ',' && !quoted {
            m.insert(std::mem::take(&mut key).trim().to_string(), std::mem::take(&mut val));
            in_key = true;
        } else {
            val.push(c);
        }
    }
    if !key.is_empty() {
        m.insert(key.trim().to_string(), val);
    }
    m
}

fn join(base: &str, rel: &str) -> String {
    url::Url::parse(base).and_then(|b| b.join(rel)).map(|u| u.to_string()).unwrap_or_else(|_| rel.to_string())
}

fn byterange(s: &str, last_end: u64) -> (u64, u64) {
    let (len, off) = match s.split_once('@') {
        Some((l, o)) => (l.trim().parse().unwrap_or(0), o.trim().parse().unwrap_or(last_end)),
        None => (s.trim().parse().unwrap_or(0), last_end),
    };
    (len, off)
}

fn parse_m3u8(text: &str, base: &str) -> Playlist {
    let mut pl = Playlist::default();
    let mut seq = 0u64;
    let mut key: Option<KeyInfo> = None;
    let mut pending_inf: Option<Variant> = None;
    let mut pending_range: Option<(u64, u64)> = None;
    let mut last_end = 0u64;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(r) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pl.master = true;
            let a = attrs(r);
            pending_inf = Some(Variant {
                url: String::new(),
                bandwidth: a.get("BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0),
                resolution: a.get("RESOLUTION").cloned().unwrap_or_default(),
                audio: a.get("AUDIO").cloned().unwrap_or_default(),
            });
        } else if let Some(r) = line.strip_prefix("#EXT-X-MEDIA:") {
            let a = attrs(r);
            if a.get("TYPE").map(|t| t == "AUDIO").unwrap_or(false) {
                if let (Some(g), Some(u)) = (a.get("GROUP-ID"), a.get("URI")) {
                    let default = a.get("DEFAULT").map(|d| d == "YES").unwrap_or(false);
                    if default || !pl.audio_groups.contains_key(g) {
                        pl.audio_groups.insert(g.clone(), join(base, u));
                    }
                }
            }
        } else if let Some(r) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = r.trim().parse().unwrap_or(0);
        } else if let Some(r) = line.strip_prefix("#EXT-X-KEY:") {
            let a = attrs(r);
            let method = a.get("METHOD").cloned().unwrap_or_default();
            if method == "NONE" {
                key = None;
            } else {
                let iv = a.get("IV").and_then(|s| {
                    let h = s.trim_start_matches("0x").trim_start_matches("0X");
                    let mut out = [0u8; 16];
                    if h.len() != 32 {
                        return None;
                    }
                    for i in 0..16 {
                        out[i] = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()?;
                    }
                    Some(out)
                });
                if pl.encrypted.is_empty() {
                    pl.encrypted = method.clone();
                }
                key = Some(KeyInfo { method, uri: a.get("URI").map(|u| join(base, u)).unwrap_or_default(), iv });
            }
        } else if let Some(r) = line.strip_prefix("#EXT-X-MAP:") {
            let a = attrs(r);
            if let Some(u) = a.get("URI") {
                let br = a.get("BYTERANGE").map(|b| byterange(b, 0));
                pl.map = Some((join(base, u), br));
            }
        } else if let Some(r) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            let (len, off) = byterange(r, last_end);
            pending_range = Some((len, off));
            last_end = off + len;
        } else if let Some(r) = line.strip_prefix("#EXTINF:") {
            pl.duration += r.split(',').next().and_then(|d| d.trim().parse::<f64>().ok()).unwrap_or(0.0);
        } else if line.starts_with('#') {
            continue;
        } else if let Some(mut v) = pending_inf.take() {
            v.url = join(base, line);
            pl.variants.push(v);
        } else {
            pl.segments.push(Seg { url: join(base, line), seq, key: key.clone(), range: pending_range.take() });
            seq += 1;
        }
    }
    pl.variants.sort_by(|a, b| b.bandwidth.cmp(&a.bandwidth));
    pl
}

// ------------------------------------------------------------------ HTTP helpers

#[derive(Default)]
pub(crate) struct Req {
    origin: Option<url::Origin>,
    // The cookie path and name=value pair. Keep these off the UI and job records.
    cookies: Vec<(String, String)>,
    pub(crate) cancel: Arc<AtomicBool>,
}

fn media_url(input: &str) -> Option<url::Url> {
    let mut url = url::Url::parse(input).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty()
        || url.password().is_some() || crate::protocol::is_reserved(&url)
    {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

impl Req {
    fn cookie_for(&self, target: &url::Url) -> Option<http::HeaderValue> {
        if self.origin.as_ref() != Some(&target.origin()) {
            return None;
        }
        // RFC 6265 §5.1.4. A cookie for /movie must not follow a playlist
        // to /movies, even if the two resources have the same origin.
        let mut pairs = Vec::new();
        for (path, pair) in &self.cookies {
            if let Some(tail) = target.path().strip_prefix(path)
                && (tail.is_empty() || path.ends_with('/') || tail.starts_with('/'))
            {
                pairs.push(pair.as_str());
            }
        }
        if pairs.is_empty() {
            return None;
        }
        let mut header = http::HeaderValue::from_str(&pairs.join("; ")).ok()?;
        header.set_sensitive(true);
        Some(header)
    }

    pub(crate) fn get(&self, agent: &ureq::Agent, url: &str, range: Option<(u64, u64)>) -> Result<(http::Response<ureq::Body>, url::Url), String> {
        let mut target = media_url(url).ok_or("잘못된 미디어 주소입니다.")?;
        // Check the initial URL and every redirect. Never restore credentials
        // after leaving the source origin, even if a later hop comes back.
        let mut same_origin = true;
        for _ in 0..=10 {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("canceled".into());
            }
            let mut request = agent.get(target.as_str()).config().max_redirects(0).build();
            same_origin &= self.origin.as_ref() == Some(&target.origin());
            if same_origin {
                let origin = target.origin().ascii_serialization();
                request = request.header("Referer", format!("{origin}/")).header("Origin", origin);
                if let Some(header) = self.cookie_for(&target) {
                    request = request.header(http::header::COOKIE, header);
                }
            }
            if let Some((len, off)) = range {
                let end = len.checked_sub(1).and_then(|n| off.checked_add(n)).ok_or("잘못된 범위입니다.")?;
                request = request.header("Range", format!("bytes={off}-{end}"));
            }
            let response = request.call().map_err(|e| e.to_string())?;
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                if !response.status().is_success() {
                    return Err(response.status().to_string());
                }
                return Ok((response, target));
            }
            target = response.headers().get(http::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|location| target.join(location).ok())
                .and_then(|url| media_url(url.as_str()))
                .ok_or("잘못된 미디어 리디렉션입니다.")?;
        }
        Err("미디어 리디렉션이 너무 많습니다.".into())
    }
}

fn get_data(agent: &ureq::Agent, url: &str, req: &Req, range: Option<(u64, u64)>, limit: u64) -> Result<(Vec<u8>, url::Url), String> {
    let mut last = String::new();
    for _ in 0..3 {
        if req.cancel.load(Ordering::Relaxed) {
            return Err("canceled".into());
        }
        match req.get(agent, url, range) {
            Ok((mut resp, effective_url)) => match resp.body_mut().with_config().limit(limit).read_to_vec() {
                Ok(b) => return Ok((b, effective_url)),
                Err(e) => last = e.to_string(),
            },
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn get_bytes(agent: &ureq::Agent, url: &str, req: &Req, range: Option<(u64, u64)>, limit: u64) -> Result<Vec<u8>, String> {
    get_data(agent, url, req, range, limit).map(|(bytes, _)| bytes)
}

fn get_playlist(agent: &ureq::Agent, url: &str, req: &Req) -> Result<Playlist, String> {
    let (bytes, effective_url) = get_data(agent, url, req, None, 8 * 1024 * 1024)?;
    // A redirect to a CDN changes the base for relative segments and keys.
    Ok(parse_m3u8(&String::from_utf8_lossy(&bytes), effective_url.as_str()))
}

pub enum Progress {
    Bytes(i64, i64),
}

type ProgressFn<'a> = &'a (dyn Fn(Progress) + Sync);

fn download_segments(agent: &ureq::Agent, pl: &Playlist, out: &Path, req: &Req, progress: ProgressFn) -> Result<(), String> {
    if pl.encrypted == "SAMPLE-AES" || pl.encrypted.starts_with("SAMPLE-AES") {
        return Err("DRM(SAMPLE-AES)으로 보호된 스트림은 저장할 수 없습니다.".into());
    }
    let mut file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    if let Some((u, br)) = &pl.map {
        let b = get_bytes(agent, u, req, *br, 64 * 1024 * 1024)?;
        file.write_all(&b).map_err(|e| e.to_string())?;
    }
    let total = pl.segments.len();
    if total == 0 {
        return Err("세그먼트가 없습니다.".into());
    }
    let keys: Mutex<HashMap<String, Vec<u8>>> = Mutex::new(HashMap::new());
    let next = AtomicUsize::new(0);
    let written = AtomicUsize::new(0);
    let results: Mutex<BTreeMap<usize, Result<Vec<u8>, String>>> = Mutex::new(BTreeMap::new());
    let cv = Condvar::new();
    let bytes = AtomicU64::new(0);
    let failed = AtomicBool::new(false);
    let workers = 6.min(total);
    let mut err: Option<String> = None;
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                if failed.load(Ordering::Relaxed) || req.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= total {
                    break;
                }
                // Keep memory bounded: don't run too far ahead of the writer.
                {
                    let mut g = results.lock().unwrap();
                    while i > written.load(Ordering::SeqCst) + 32 && !failed.load(Ordering::Relaxed) {
                        g = cv.wait_timeout(g, std::time::Duration::from_millis(200)).unwrap().0;
                    }
                }
                let seg = &pl.segments[i];
                let mut r = get_bytes(agent, &seg.url, req, seg.range, 256 * 1024 * 1024);
                if let (Ok(data), Some(k)) = (&mut r, &seg.key) {
                    if k.method == "AES-128" {
                        let key = {
                            let cached = keys.lock().unwrap().get(&k.uri).cloned();
                            match cached {
                                Some(k) => Ok(k),
                                None => get_bytes(agent, &k.uri, req, None, 1024).inspect(|kb| {
                                    keys.lock().unwrap().insert(k.uri.clone(), kb.clone());
                                }),
                            }
                        };
                        match key {
                            Ok(kb) if kb.len() == 16 => {
                                let iv = k.iv.unwrap_or_else(|| {
                                    let mut iv = [0u8; 16];
                                    iv[8..].copy_from_slice(&seg.seq.to_be_bytes());
                                    iv
                                });
                                use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
                                let kk: [u8; 16] = kb[..16].try_into().unwrap();
                                let dec = cbc::Decryptor::<aes::Aes128>::new(&kk.into(), &iv.into());
                                match dec.decrypt_padded::<Pkcs7>(data) {
                                    Ok(pt) => {
                                        let n = pt.len();
                                        data.truncate(n);
                                    }
                                    Err(_) => r = Err("복호화 실패".into()),
                                }
                            }
                            Ok(_) => r = Err("잘못된 키".into()),
                            Err(e) => r = Err(e),
                        }
                    }
                }
                if let Ok(d) = &r {
                    bytes.fetch_add(d.len() as u64, Ordering::Relaxed);
                } else {
                    failed.store(true, Ordering::Relaxed);
                }
                results.lock().unwrap().insert(i, r);
                cv.notify_all();
            });
        }
        // Writer
        let mut last = Instant::now();
        let mut idx = 0usize;
        while idx < total {
            let item = {
                let mut g = results.lock().unwrap();
                loop {
                    if let Some(r) = g.remove(&idx) {
                        break Some(r);
                    }
                    if req.cancel.load(Ordering::Relaxed) {
                        break None;
                    }
                    if failed.load(Ordering::Relaxed) && !g.contains_key(&idx) && next.load(Ordering::SeqCst) > idx + workers * 2 {
                        break None;
                    }
                    g = cv.wait_timeout(g, std::time::Duration::from_millis(200)).unwrap().0;
                }
            };
            match item {
                Some(Ok(d)) => {
                    if let Err(e) = file.write_all(&d) {
                        err = Some(e.to_string());
                        failed.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                Some(Err(e)) => {
                    err = Some(e);
                    failed.store(true, Ordering::Relaxed);
                    break;
                }
                None => {
                    err = Some(if req.cancel.load(Ordering::Relaxed) { "canceled".into() } else { "다운로드 실패".into() });
                    failed.store(true, Ordering::Relaxed);
                    break;
                }
            }
            idx += 1;
            written.store(idx, Ordering::SeqCst);
            cv.notify_all();
            if last.elapsed().as_millis() > 300 {
                last = Instant::now();
                progress(Progress::Bytes((idx * 1000 / total) as i64, 1000));
            }
        }
        failed.store(true, Ordering::Relaxed);
        cv.notify_all();
    });
    if let Some(e) = err {
        return Err(e);
    }
    let _ = bytes;
    Ok(())
}

fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

fn ffmpeg_run(ffmpeg: &Path, args: &[&std::ffi::OsStr]) -> bool {
    let mut c = std::process::Command::new(ffmpeg);
    c.args(args);
    hide_console(&mut c);
    c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c.status().map(|s| s.success()).unwrap_or(false)
}

/// Download an HLS stream. Returns the final file.
fn run_hls(url: &str, variant: Option<&str>, base: &Path, req: &Req, ffmpeg: Option<&Path>, progress: ProgressFn) -> Result<PathBuf, String> {
    let agent = util::agent();
    let mut pl = get_playlist(&agent, url, req)?;
    let mut audio_url: Option<String> = None;
    if pl.master {
        let v = variant
            .and_then(|vu| pl.variants.iter().find(|v| v.url == vu))
            .or_else(|| pl.variants.first())
            .cloned()
            .ok_or("재생 목록에 화질 정보가 없습니다.")?;
        if !v.audio.is_empty() {
            audio_url = pl.audio_groups.get(&v.audio).cloned();
        }
        let media_url = v.url.clone();
        pl = get_playlist(&agent, &media_url, req)?;
    }
    let fmp4 = pl.map.is_some();
    let vext = if fmp4 { "mp4" } else { "ts" };
    let vpath = util::unique_path(base.with_extension(format!("video.{vext}")));
    let has_audio = audio_url.is_some();
    let vprog = |p: Progress| {
        let Progress::Bytes(a, b) = p;
        progress(Progress::Bytes(if has_audio { a * 8 / 10 } else { a }, b));
    };
    download_segments(&agent, &pl, &vpath, req, &vprog)?;
    let mut apath = None;
    if let Some(au) = audio_url {
        let apl = get_playlist(&agent, &au, req)?;
        let aext = if apl.map.is_some() { "m4a" } else { "ts" };
        let ap = util::unique_path(base.with_extension(format!("audio.{aext}")));
        let aprog = |p: Progress| {
            let Progress::Bytes(a, b) = p;
            progress(Progress::Bytes(800 + a * 2 / 10, b));
        };
        download_segments(&agent, &apl, &ap, req, &aprog)?;
        apath = Some(ap);
    }
    let out = util::unique_path(base.with_extension("mp4"));
    if let Some(ff) = ffmpeg {
        let ok = match &apath {
            Some(a) => ffmpeg_run(ff, &["-y".as_ref(), "-i".as_ref(), vpath.as_os_str(), "-i".as_ref(), a.as_os_str(), "-c".as_ref(), "copy".as_ref(), out.as_os_str()]),
            None => ffmpeg_run(ff, &["-y".as_ref(), "-i".as_ref(), vpath.as_os_str(), "-c".as_ref(), "copy".as_ref(), out.as_os_str()]),
        };
        if ok && out.is_file() {
            let _ = std::fs::remove_file(&vpath);
            if let Some(a) = &apath {
                let _ = std::fs::remove_file(a);
            }
            return Ok(out);
        }
    }
    // Without ffmpeg: keep the stream file (plays in most players).
    let final_v = util::unique_path(base.with_extension(vext));
    let _ = std::fs::rename(&vpath, &final_v);
    Ok(final_v)
}

fn run_direct(url: &str, out: &Path, req: &Req, progress: ProgressFn) -> Result<PathBuf, String> {
    let agent = util::agent();
    let (resp, _) = req.get(&agent, url, None)?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(-1);
    let mut reader = resp.into_body().into_reader();
    let mut f = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0i64;
    let mut last = Instant::now();
    loop {
        if req.cancel.load(Ordering::Relaxed) {
            drop(f);
            let _ = std::fs::remove_file(out);
            return Err("canceled".into());
        }
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as i64;
        if last.elapsed().as_millis() > 300 {
            last = Instant::now();
            progress(Progress::Bytes(got, total));
        }
    }
    Ok(out.to_path_buf())
}

static YTDLP_INSTALL_LOCK: Mutex<()> = Mutex::new(());

fn ytdlp_download_url() -> (&'static str, &'static str) {
    #[cfg(windows)]
    {
        ("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe", "yt-dlp.exe")
    }
    #[cfg(all(not(windows), target_arch = "aarch64"))]
    {
        ("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux_aarch64", "yt-dlp")
    }
    #[cfg(all(not(windows), not(target_arch = "aarch64")))]
    {
        ("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux", "yt-dlp")
    }
}

fn ensure_ytdlp(existing: Option<PathBuf>, req: &Req, progress: ProgressFn) -> Result<(PathBuf, bool), String> {
    if let Some(p) = existing.filter(|p| p.is_file()) {
        return Ok((p, false));
    }
    let _guard = YTDLP_INSTALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = util::which("yt-dlp") {
        return Ok((p, false));
    }
    let (dl_url, fname) = ytdlp_download_url();
    let tools_dir = util::data_dir().join("tools");
    std::fs::create_dir_all(&tools_dir).map_err(|e| format!("tools 폴더 생성 실패: {e}"))?;
    let dest = tools_dir.join(fname);
    if dest.is_file() {
        return Ok((dest, false));
    }
    let tmp = tools_dir.join(format!("{fname}.tmp~"));
    let agent = util::agent();
    let resp = agent.get(dl_url).call().map_err(|e| format!("yt-dlp 자동 다운로드 실패: {e}"))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(-1);
    let mut reader = resp.into_body().into_reader();
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 128 * 1024];
    let mut got = 0i64;
    let mut last = Instant::now();
    loop {
        if req.cancel.load(Ordering::Relaxed) {
            drop(f);
            let _ = std::fs::remove_file(&tmp);
            return Err("canceled".into());
        }
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("yt-dlp 자동 다운로드 실패: {e}")
        })?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as i64;
        if last.elapsed().as_millis() > 250 {
            last = Instant::now();
            let pct = if total > 0 { (got * 150 / total).min(150) } else { 50 };
            progress(Progress::Bytes(pct, 1000));
        }
    }
    drop(f);
    if got < 1_000_000 {
        let _ = std::fs::remove_file(&tmp);
        return Err("yt-dlp 다운로드 파일이 올바르지 않습니다.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&tmp, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("yt-dlp 설치 실패: {e}")
    })?;
    progress(Progress::Bytes(150, 1000));
    Ok((dest, true))
}

fn decode_console_bytes(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
        if !bytes.is_empty() {
            unsafe {
                let len = MultiByteToWideChar(CP_ACP, Default::default(), bytes, None);
                if len > 0 {
                    let mut wide = vec![0u16; len as usize];
                    let written = MultiByteToWideChar(CP_ACP, Default::default(), bytes, Some(&mut wide));
                    if written > 0 {
                        return String::from_utf16_lossy(&wide[..written as usize]);
                    }
                }
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn read_lossy_lines<R: Read>(r: R, mut on_line: impl FnMut(&str) -> bool) {
    let mut br = BufReader::new(r);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match br.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let s = decode_console_bytes(&buf);
                if !on_line(s.trim()) {
                    break;
                }
            }
        }
    }
}

fn detect_js_runtime() -> Option<String> {
    for name in ["deno", "node", "bun"] {
        if let Some(path) = util::which(name) {
            return Some(format!("{name}:{}", path.display()));
        }
    }
    None
}

fn run_ytdlp(exe: &Path, page: &str, dir: &Path, ffmpeg: Option<&Path>, quality: Option<&str>, req: &Req, progress: ProgressFn) -> Result<PathBuf, String> {
    static PRINT_SEQ: AtomicU64 = AtomicU64::new(1);
    let print_file = std::env::temp_dir().join(format!(
        "rub-ytdlp-out-{}-{}.txt",
        std::process::id(),
        PRINT_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&print_file);

    let mut c = std::process::Command::new(exe);
    c.env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
    c.arg("--newline").arg("--no-playlist").arg("--no-mtime").arg("--no-colors");
    if let Some(js_rt) = detect_js_runtime() {
        c.arg("--js-runtimes").arg(js_rt);
    }
    c.arg("-P").arg(dir);
    c.arg("-o").arg("%(title).120B [%(id)s].%(ext)s");
    // `--print-to-file` always writes UTF-8 (avoids Windows CP949/ANSI stdout garbling for Korean/emoji titles).
    c.arg("--print-to-file").arg("after_move:filepath").arg(&print_file);
    c.arg("--no-simulate").arg("--progress");
    if let Some(ff) = ffmpeg {
        c.arg("--ffmpeg-location").arg(ff);
    }
    match quality.unwrap_or("") {
        "audio" => {
            if ffmpeg.is_some() {
                c.arg("-f").arg("ba/b").arg("-x").arg("--audio-format").arg("mp3").arg("--audio-quality").arg("0");
            } else {
                c.arg("-f").arg("ba[ext=m4a]/ba/b");
            }
        }
        q @ ("1080" | "720" | "480") => {
            if ffmpeg.is_some() {
                c.arg("-f")
                    .arg(format!("bv*[height<={q}]+ba/b[height<={q}]/bv*+ba/b"))
                    .arg("--merge-output-format")
                    .arg("mp4");
            } else {
                c.arg("-f").arg(format!("b[height<={q}]/b"));
            }
        }
        _ => {
            if ffmpeg.is_some() {
                c.arg("-f").arg("bv*+ba/b").arg("--merge-output-format").arg("mp4");
            } else {
                c.arg("-f").arg("b");
            }
        }
    }
    c.arg(page);
    hide_console(&mut c);
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("yt-dlp 실행 실패: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err_buf = Arc::new(Mutex::new(String::new()));
    let eb = err_buf.clone();
    let eh = std::thread::spawn(move || {
        read_lossy_lines(stderr, |line| {
            let mut e = eb.lock().unwrap();
            if e.len() < 4000 {
                e.push_str(line);
                e.push('\n');
            }
            true
        });
    });
    let mut final_path = None;
    let mut canceled = false;
    read_lossy_lines(stdout, |l| {
        if req.cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            canceled = true;
            return false;
        }
        if l.starts_with("[download]") {
            if let Some(pct) = l.split_whitespace().find(|w| w.ends_with('%')).and_then(|w| w.trim_end_matches('%').parse::<f64>().ok()) {
                progress(Progress::Bytes((pct * 10.0) as i64, 1000));
            }
        } else if !l.is_empty() && !l.starts_with('[') && Path::new(l).is_file() {
            final_path = Some(PathBuf::from(l));
        }
        true
    });
    if canceled {
        let _ = child.wait();
        let _ = eh.join();
        let _ = std::fs::remove_file(&print_file);
        return Err("canceled".into());
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let _ = eh.join();
    if let Ok(raw) = std::fs::read_to_string(&print_file) {
        for line in raw.lines().rev() {
            let trimmed = line.trim().trim_start_matches('\u{feff}');
            if !trimmed.is_empty() && Path::new(trimmed).is_file() {
                final_path = Some(PathBuf::from(trimmed));
                break;
            }
        }
    }
    let _ = std::fs::remove_file(&print_file);
    match final_path {
        Some(p) if status.success() => Ok(p),
        _ => {
            let e = err_buf.lock().unwrap().clone();
            let msg = e
                .lines()
                .filter(|l| l.contains("ERROR"))
                .last()
                .map(|l| l.trim().strip_prefix("ERROR:").unwrap_or(l).trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("yt-dlp 오류")
                .to_string();
            Err(msg)
        }
    }
}

// ------------------------------------------------------------------ App integration

impl App {
    pub fn on_media_found(&mut self, tab: u64, url: String, kind: &'static str, mime: String, size: i64) {
        if media_url(&url).is_none() {
            return;
        }
        let key = canonical(&url);
        let Some(t) = self.tab_mut(tab) else { return };
        if let Some(m) = t.media.iter_mut().find(|m| m.key == key) {
            if size > m.size {
                m.size = size;
            }
            return;
        }
        if t.media.len() >= 60 {
            return;
        }
        let id = MEDIA_ID.fetch_add(1, Ordering::Relaxed);
        t.media.push(MediaItem {
            id,
            url,
            key,
            kind: kind.into(),
            mime,
            size,
            title: t.title.clone(),
            page: t.url.clone(),
            ..Default::default()
        });
        self.push_tab(tab);
        self.refresh_media_popup();
    }

    // Servo reports requests before receiving a response. Do not issue extra
    // HTTP requests or read cookies just because a page mentioned an HLS URL.
    fn inspect_playlists(&mut self, tab: u64) {
        let Some(t) = self.tab_mut(tab) else { return };
        let mut pending = Vec::new();
        for item in &mut t.media {
            if item.kind == "hls" && !item.hidden && !item.metadata_requested {
                item.metadata_requested = true;
                pending.push((item.id, item.url.clone()));
            }
        }
        if pending.is_empty() {
            return;
        }
        let jobs: Vec<_> = pending.into_iter().map(|(id, url)| {
            let req = self.media_request(tab, &url);
            (id, url, req)
        }).collect();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let agent = util::agent();
            for (id, url, req) in jobs {
                if let Ok(pl) = get_playlist(&agent, &url, &req) {
                    let info = (pl.master, pl.variants, pl.duration, pl.segments.len(), pl.encrypted);
                    run(&proxy, move |app| app.on_media_info(tab, id, info));
                }
            }
        });
    }

    fn on_media_info(&mut self, tab: u64, id: u64, info: (bool, Vec<Variant>, f64, usize, String)) {
        let Some(t) = self.tab_mut(tab) else { return };
        let (master, variants, duration, segments, enc) = info;
        let child_urls: Vec<String> = variants.iter().map(|v| canonical(&v.url)).collect();
        if let Some(m) = t.media.iter_mut().find(|m| m.id == id) {
            m.master = master;
            m.variants = variants;
            m.duration = duration;
            m.segments = segments;
            m.encrypted = enc;
        }
        // Hide variant playlists that belong to a detected master.
        if master {
            for m in t.media.iter_mut() {
                if m.id != id && child_urls.contains(&m.key) {
                    m.hidden = true;
                }
            }
        } else {
            let key = t.media.iter().find(|m| m.id == id).map(|m| m.key.clone()).unwrap_or_default();
            let belongs = t.media.iter().any(|m| m.master && m.variants.iter().any(|v| canonical(&v.url) == key));
            if belongs {
                if let Some(m) = t.media.iter_mut().find(|m| m.id == id) {
                    m.hidden = true;
                }
            }
        }
        self.push_tab(tab);
        self.refresh_media_popup();
    }

    pub fn media_popup_data(&mut self) -> Value {
        self.inspect_playlists(self.active());
        let t = self.tab(self.active());
        let page = t.map(|t| t.url.clone()).unwrap_or_default();
        let title = t.map(|t| t.title.clone()).unwrap_or_default();
        let mut items: Vec<MediaItem> = Vec::new();
        if let Some(pv) = page_video_item(&page, &title) {
            items.push(pv);
        }
        if let Some(t) = t {
            items.extend(t.media.iter().filter(|m| !m.hidden).cloned());
        }
        json!({
            "tab": self.active(),
            "items": items,
            "page": page,
            "web": crate::app::is_web(&page),
            "ytdlp": self.tools.ytdlp.is_some(),
            "ffmpeg": self.tools.ffmpeg.is_some(),
        })
    }

    pub fn on_ytdlp_installed(&mut self, path: PathBuf) {
        self.tools.ytdlp = Some(path);
        self.refresh_media_popup();
    }

    pub fn refresh_media_popup(&mut self) {
        if self.popup.visible && self.popup.kind == "media" {
            let d = self.media_popup_data();
            self.update_popup("media", d);
        }
    }

    pub(crate) fn media_request(&self, tab: u64, url: &str) -> Req {
        // Servo 0.9 SiteDataManager exposes only the public cookie jar.
        // An incognito request must never fall back to that jar.
        if self.env.private || self.kind_of_tab(tab) == crate::hooks::WinKind::Incognito {
            return Req::default();
        }
        let Some(page) = self.tab(tab).and_then(|t| t.wv.as_ref()?.inner().url()) else {
            return Req::default();
        };
        let Some(target) = media_url(url).filter(|u| u.origin() == page.origin()) else {
            return Req::default();
        };
        let cookies = self.env.servo.site_data_manager()
            .cookies_for_url(target, servo::CookieSource::HTTP)
            .into_iter()
            .filter_map(|cookie| {
                let path = cookie.path()?.to_owned();
                Some((path, format!("{}={}", cookie.name(), cookie.value())))
            })
            .collect();
        Req { origin: Some(page.origin()), cookies, ..Req::default() }
    }

    /// Start a media download job from the media popup.
    pub fn media_download(&mut self, tab: u64, id: u64, variant: Option<String>) {
        if id == 0 {
            self.ytdlp_download(tab, variant);
            return;
        }
        let Some(t) = self.tab(tab) else { return };
        let Some(item) = t.media.iter().find(|m| m.id == id).cloned() else { return };
        let title = if t.title.trim().is_empty() { util::file_name_of(&item.url) } else { t.title.clone() };
        let page = t.url.clone();
        if item.kind == "dash" {
            self.ytdlp_download(tab, variant);
            return;
        }
        let req = self.media_request(tab, &item.url);
        let mut stem = util::sanitize_filename(&title);
        if stem.chars().count() > 90 {
            stem = stem.chars().take(90).collect();
        }
        let lang = self.store.settings.language.clone();
        let mut dir = self.store.settings.download_dir();
        if self.store.settings.auto_sort_downloads {
            dir = dir.join(util::category_folder("video", &lang));
        }
        let _ = std::fs::create_dir_all(&dir);
        let ffmpeg = self.tools.ffmpeg.clone();
        let (source, path) = if item.kind == "hls" {
            ("hls", dir.join(&stem))
        } else {
            let mut ext = util::url_ext(&item.url);
            if ext.is_empty() || ext.len() > 4 {
                ext = match item.mime.as_str() {
                    m if m.contains("webm") => "webm".into(),
                    m if m.contains("mpeg") && item.kind == "audio" => "mp3".into(),
                    m if m.contains("ogg") => "ogg".into(),
                    _ => if item.kind == "audio" { "m4a".into() } else { "mp4".into() },
                };
            }
            ("video", util::unique_path(dir.join(format!("{stem}.{ext}"))))
        };
        let fname = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let dl_id = self.store.downloads.add(DlItem {
            url: item.url.clone(),
            path: path.to_string_lossy().to_string(),
            filename: if source == "hls" { format!("{fname}.mp4") } else { fname },
            mime: item.mime.clone(),
            total: item.size,
            received: 0,
            state: "progress".into(),
            category: if item.kind == "audio" { "audio".into() } else { "video".into() },
            source: source.into(),
            page: page.clone(),
            ..Default::default()
        });
        self.dl_cancel.insert(dl_id, req.cancel.clone());
        self.dl_stats.insert(dl_id, crate::downloads::DlStat::new());
        self.store.downloads_dirty = true;
        self.hide_popup();
        self.toast("dl_start", json!({ "name": title }));
        self.push_downloads(true);
        let proxy = self.proxy.clone();
        let url = item.url.clone();
        std::thread::spawn(move || {
            let prog = make_progress(&proxy, dl_id);
            let res = if source == "hls" {
                run_hls(&url, variant.as_deref(), &path, &req, ffmpeg.as_deref(), &prog)
            } else {
                run_direct(&url, &path, &req, &prog)
            };
            run(&proxy, move |app| app.on_job_done(dl_id, res));
        });
    }

    pub fn ytdlp_download(&mut self, tab: u64, quality: Option<String>) {
        let Some(t) = self.tab(tab) else { return };
        let page = t.url.clone();
        let raw_title = t.title.clone();
        let title = page_video_item(&page, &raw_title).map(|m| m.title).unwrap_or(raw_title);
        let is_audio = quality.as_deref() == Some("audio");
        let lang = self.store.settings.language.clone();
        let mut dir = self.store.settings.download_dir();
        if self.store.settings.auto_sort_downloads {
            dir = dir.join(util::category_folder(if is_audio { "audio" } else { "video" }, &lang));
        }
        let _ = std::fs::create_dir_all(&dir);
        let req = Req::default();
        let dl_id = self.store.downloads.add(DlItem {
            url: page.clone(),
            path: dir.to_string_lossy().to_string(),
            filename: if title.is_empty() { page.clone() } else { title.clone() },
            total: 1000,
            state: "progress".into(),
            category: if is_audio { "audio".into() } else { "video".into() },
            source: "ytdlp".into(),
            page: page.clone(),
            ..Default::default()
        });
        self.dl_cancel.insert(dl_id, req.cancel.clone());
        self.hide_popup();
        let existing = self.tools.ytdlp.clone();
        if existing.is_none() {
            self.toast("info", json!({ "text": "ytdlp_installing" }));
        } else {
            self.toast("dl_start", json!({ "name": title }));
        }
        self.push_downloads(true);
        let proxy = self.proxy.clone();
        let ffmpeg = self.tools.ffmpeg.clone();
        std::thread::spawn(move || {
            let prog = make_progress(&proxy, dl_id);
            let res = match ensure_ytdlp(existing, &req, &prog) {
                Ok((exe, installed)) => {
                    if installed {
                        let p2 = exe.clone();
                        run(&proxy, move |app| app.on_ytdlp_installed(p2));
                    }
                    let scaled = |p: Progress| {
                        let Progress::Bytes(a, b) = p;
                        if installed {
                            prog(Progress::Bytes(150 + a * 850 / b.max(1), 1000));
                        } else {
                            prog(Progress::Bytes(a, b));
                        }
                    };
                    run_ytdlp(&exe, &page, &dir, ffmpeg.as_deref(), quality.as_deref(), &req, &scaled)
                }
                Err(e) => Err(e),
            };
            run(&proxy, move |app| app.on_job_done(dl_id, res));
        });
    }

    pub fn on_job_progress(&mut self, id: u64, got: i64, total: i64) {
        let mut track_bytes = false;
        if let Some(it) = self.store.downloads.get_mut(id) {
            if it.state != "progress" {
                return;
            }
            it.received = got;
            if total > 0 {
                it.total = total;
            }
            track_bytes = it.source != "hls" && it.source != "ytdlp";
        }
        if track_bytes {
            self.record_dl_sample(id, got);
        }
        self.push_downloads(false);
    }

    pub fn on_job_done(&mut self, id: u64, res: Result<PathBuf, String>) {
        self.dl_cancel.remove(&id);
        self.dl_stats.remove(&id);
        let mut toast = None;
        if let Some(it) = self.store.downloads.get_mut(id) {
            it.finished = util::now_ms();
            match res {
                Ok(p) => {
                    let size = std::fs::metadata(&p).map(|m| m.len() as i64).unwrap_or(0);
                    it.path = p.to_string_lossy().to_string();
                    it.filename = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    it.total = size;
                    it.received = size;
                    it.state = "done".into();
                    it.category = util::category_for(&util::ext_of(&it.filename)).to_string();
                    toast = Some(("dl_done", json!({ "name": it.filename, "path": it.path, "id": id })));
                }
                Err(e) => {
                    if e == "canceled" || it.state == "canceled" {
                        it.state = "canceled".into();
                    } else {
                        it.state = "failed".into();
                        toast = Some(("dl_failed", json!({ "name": it.filename, "error": e })));
                    }
                    it.error = e;
                }
            }
        }
        self.publish_download_state(id);
        if let Some((k, d)) = toast {
            self.toast(k, d);
        }
    }
}

fn make_progress(proxy: &Proxy, id: u64) -> impl Fn(Progress) + Sync {
    let p = Mutex::new(proxy.clone());
    move |pr: Progress| {
        let Progress::Bytes(a, b) = pr;
        if let Ok(p) = p.lock() {
            run(&p, move |app| app.on_job_progress(id, a, b));
        }
    }
}

#[cfg(test)]
#[path = "../tests/media/downloads.rs"]
mod download_tests;

#[cfg(test)]
mod tests {
    use super::{classify, page_video_item};

    #[test]
    fn filters_youtube_and_ui_sound_effects() {
        for name in ["failure.mp3", "no_input.mp3", "open.mp3", "success.mp3"] {
            let url = format!("https://www.youtube.com/s/search/audio/{name}");
            assert_eq!(classify(&url, "audio/mpeg", -1), None);
            assert_eq!(classify(&url, "audio/mpeg", 12_000), None);
        }
        assert_eq!(classify("https://example.com/static/audio/click.mp3", "audio/mpeg", -1), None);
        assert_eq!(classify("https://example.com/sfx/notify.ogg", "audio/ogg", -1), None);
        assert_eq!(classify("https://example.com/beep.wav", "audio/wav", -1), None);
        assert_eq!(classify("https://cdn.example.com/movies/episode1.mp4", "video/mp4", 20_000_000), Some("video"));
        assert_eq!(classify("https://cdn.example.com/music/track01.mp3", "audio/mpeg", 5_000_000), Some("audio"));
        assert_eq!(classify("https://cdn.example.com/stream/master.m3u8", "application/vnd.apple.mpegurl", -1), Some("hls"));
    }

    #[test]
    fn detects_streaming_video_pages_and_cleans_title() {
        let yt = page_video_item("https://www.youtube.com/watch?v=dQw4w9WgXcQ", "(2) Test Video - YouTube").unwrap();
        assert_eq!(yt.kind, "page");
        assert_eq!(yt.mime, "YouTube");
        assert_eq!(yt.title, "Test Video");

        let shorts = page_video_item("https://www.youtube.com/shorts/abc123", "Cool Short - YouTube").unwrap();
        assert_eq!(shorts.mime, "YouTube Shorts");
        assert_eq!(shorts.title, "Cool Short");

        assert!(page_video_item("https://www.youtube.com/", "YouTube").is_none());
        assert!(page_video_item("https://www.youtube.com/results?search_query=rust", "rust - YouTube").is_none());
        assert!(super::skip_response_uri("https://rr1---sn.googlevideo.com/videoplayback?itag=251"));
        assert!(super::skip_response_uri("https://www.youtube.com/youtubei/v1/reel/reel_item_watch"));
        assert!(super::skip_response_uri("https://yt3.ggpht.com/ytc/avatar=s88"));
        assert!(!super::skip_response_uri("https://cdn.example.com/movies/episode1.mp4"));
        assert_eq!(super::decode_console_bytes("위대한 에너지.mp4".as_bytes()), "위대한 에너지.mp4");
    }
}
