//! Multi-engine page translation: Google, Bing (Edge), DeepL, and Papago.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::app::{App, is_web, zoom_site};
use crate::hooks::run;
use crate::util;

const MAX_CACHE_ENTRIES: usize = 4000;

// Single documents normally submit two translation batches at a time. Keep
// network work off Servo and bound both queued text and the number of threads.
// Page scripts can see their own token, so a token alone is not a rate limit.
type TranslationJob = Box<dyn FnOnce() + Send + 'static>;

fn enqueue_translation(job: TranslationJob) -> bool {
    use std::sync::{Arc, mpsc};
    static QUEUE: OnceLock<mpsc::SyncSender<TranslationJob>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel::<TranslationJob>(16);
        let receiver = Arc::new(Mutex::new(receiver));
        for _ in 0..3 {
            let worker = receiver.clone();
            let _ = std::thread::Builder::new().name("rub-translate".into()).spawn(move || loop {
                let request = worker.lock().unwrap().recv();
                let Ok(request) = request else { break };
                request();
            });
        }
        sender
    }).try_send(job).is_ok()
}

fn cache() -> &'static Mutex<HashMap<(String, String, String), String>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String, String), String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn bing_token_cache() -> &'static Mutex<Option<(String, Instant)>> {
    static TOK: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
    TOK.get_or_init(|| Mutex::new(None))
}

#[derive(Clone)]
pub struct TranslateConfig {
    pub engine: String,
    pub target: String,
    pub deepl_key: String,
    pub papago_id: String,
    pub papago_secret: String,
}

/// Translate a batch of strings using the selected engine (with caching & fallback for free engines).
pub fn translate_batch(cfg: &TranslateConfig, texts: &[String]) -> Result<Vec<String>, String> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let engine = normalize_engine(&cfg.engine);
    let target = cfg.target.trim();
    let target = if target.is_empty() { "ko" } else { target };

    let mut out = vec![String::new(); texts.len()];
    let mut missing_idx = Vec::new();
    let mut missing_txt = Vec::new();

    {
        let c = cache().lock().unwrap_or_else(|e| e.into_inner());
        for (i, txt) in texts.iter().enumerate() {
            if let Some(hit) = c.get(&(engine.to_string(), target.to_string(), txt.clone())) {
                out[i] = hit.clone();
            } else {
                missing_idx.push(i);
                missing_txt.push(txt.clone());
            }
        }
    }

    if missing_txt.is_empty() {
        return Ok(out);
    }

    let translated = match engine {
        "google" => translate_google(&missing_txt, target).or_else(|e| {
            translate_bing(&missing_txt, target).map_err(|_| e)
        })?,
        "bing" => translate_bing(&missing_txt, target).or_else(|e| {
            translate_google(&missing_txt, target).map_err(|_| e)
        })?,
        "deepl" => translate_deepl(&missing_txt, target, &cfg.deepl_key)?,
        "papago" => translate_papago(&missing_txt, target, &cfg.papago_id, &cfg.papago_secret)?,
        _ => translate_google(&missing_txt, target)?,
    };

    if translated.len() != missing_txt.len() {
        return Err("번역 결과 개수가 일치하지 않습니다.".into());
    }

    {
        let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
        if c.len() + missing_txt.len() > MAX_CACHE_ENTRIES {
            c.clear();
        }
        for ((idx, src), dst) in missing_idx.into_iter().zip(missing_txt.into_iter()).zip(translated.into_iter()) {
            c.insert((engine.to_string(), target.to_string(), src), dst.clone());
            out[idx] = dst;
        }
    }

    Ok(out)
}

pub fn normalize_engine(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "bing" | "edge" | "microsoft" => "bing",
        "deepl" => "deepl",
        "papago" | "naver" => "papago",
        _ => "google",
    }
}

// ------------------------------------------------------------------ Google Translate

fn google_lang(code: &str) -> &str {
    match code {
        "zh" => "zh-CN",
        other => other,
    }
}

fn parse_google_batch(v: &Value, expected: usize) -> Option<Vec<String>> {
    let arr = v.as_array()?;
    if expected == 1 && arr.len() == 2 && arr[0].is_string() && arr[1].is_string() {
        // Single-item shape with sl=auto: ["translated", "detected_lang"]
        return Some(vec![arr[0].as_str()?.to_string()]);
    }
    if arr.len() == expected {
        let mut out = Vec::with_capacity(expected);
        for item in arr {
            if let Some(s) = item.as_str() {
                out.push(s.to_string());
            } else if let Some(inner) = item.as_array().and_then(|a| a.first()).and_then(Value::as_str) {
                out.push(inner.to_string());
            } else {
                return None;
            }
        }
        return Some(out);
    }
    None
}

fn translate_google(texts: &[String], target: &str) -> Result<Vec<String>, String> {
    let agent = util::agent();
    let tl = google_lang(target);
    let url = format!(
        "https://translate.googleapis.com/translate_a/t?client=gtx&sl=auto&tl={}&dt=t",
        util::url_encode(tl)
    );
    let mut body = String::new();
    for (i, t) in texts.iter().enumerate() {
        if i > 0 {
            body.push('&');
        }
        body.push_str("q=");
        body.push_str(&util::url_encode(t));
    }
    let mut resp = agent
        .post(&url)
        .header("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8")
        .send(body.as_bytes())
        .map_err(|e| format!("Google 번역 오류: {e}"))?;
    let raw = resp
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Google 번역 응답 읽기 실패: {e}"))?;
    let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("Google 번역 파싱 실패: {e}"))?;
    if let Some(res) = parse_google_batch(&v, texts.len()) {
        return Ok(res);
    }
    // Fallback: translate_a/single per-item if batch format changed
    let mut out = Vec::with_capacity(texts.len());
    for t in texts {
        let su = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
            util::url_encode(tl),
            util::url_encode(t)
        );
        let mut r = agent.get(&su).call().map_err(|e| format!("Google 번역 오류: {e}"))?;
        let b = r.body_mut().with_config().limit(2 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
        let sv: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        let mut joined = String::new();
        if let Some(segs) = sv.get(0).and_then(Value::as_array) {
            for seg in segs {
                if let Some(part) = seg.get(0).and_then(Value::as_str) {
                    joined.push_str(part);
                }
            }
        }
        out.push(if joined.is_empty() { t.clone() } else { joined });
    }
    Ok(out)
}

// ------------------------------------------------------------------ Bing / Microsoft Edge Translator

fn bing_lang(code: &str) -> &str {
    match code {
        "zh-CN" | "zh" => "zh-Hans",
        "zh-TW" => "zh-Hant",
        other => other,
    }
}

fn fetch_bing_token(force_refresh: bool) -> Result<String, String> {
    if !force_refresh {
        let g = bing_token_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((tok, at)) = g.as_ref() {
            if at.elapsed() < Duration::from_secs(480) {
                return Ok(tok.clone());
            }
        }
    }
    let agent = util::agent();
    let mut resp = agent
        .get("https://edge.microsoft.com/translate/auth")
        .call()
        .map_err(|e| format!("Bing 번역 토큰 발급 실패: {e}"))?;
    let raw = resp
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Bing 토큰 읽기 실패: {e}"))?;
    let tok = String::from_utf8_lossy(&raw).trim().to_string();
    if tok.len() < 20 {
        return Err("Bing 번역 토큰이 올바르지 않습니다.".into());
    }
    let mut g = bing_token_cache().lock().unwrap_or_else(|e| e.into_inner());
    *g = Some((tok.clone(), Instant::now()));
    Ok(tok)
}

fn translate_bing(texts: &[String], target: &str) -> Result<Vec<String>, String> {
    let agent = util::agent();
    let to = bing_lang(target);
    let url = format!(
        "https://api-edge.cognitive.microsofttranslator.com/translate?api-version=3.0&to={}&includeSentenceLength=false",
        util::url_encode(to)
    );
    let payload: Vec<Value> = texts.iter().map(|t| json!({ "Text": t })).collect();
    let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;

    let mut last_err = String::new();
    for attempt in 0..2 {
        let tok = fetch_bing_token(attempt > 0)?;
        let res = agent
            .post(&url)
            .header("Authorization", &format!("Bearer {tok}"))
            .header("Content-Type", "application/json")
            .send(&body[..]);
        match res {
            Ok(mut resp) => {
                let raw = resp
                    .body_mut()
                    .with_config()
                    .limit(4 * 1024 * 1024)
                    .read_to_vec()
                    .map_err(|e| format!("Bing 번역 응답 읽기 실패: {e}"))?;
                let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("Bing 번역 파싱 실패: {e}"))?;
                let arr = v.as_array().ok_or("Bing 번역 응답 형식 오류")?;
                if arr.len() != texts.len() {
                    return Err("Bing 번역 결과 개수 불일치".into());
                }
                let mut out = Vec::with_capacity(texts.len());
                for (i, item) in arr.iter().enumerate() {
                    let s = item
                        .get("translations")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(|o| o.get("text"))
                        .and_then(Value::as_str)
                        .map(String::from)
                        .unwrap_or_else(|| texts[i].clone());
                    out.push(s);
                }
                return Ok(out);
            }
            Err(e) => {
                last_err = format!("Bing 번역 오류: {e}");
            }
        }
    }
    Err(last_err)
}

// ------------------------------------------------------------------ DeepL API

fn deepl_lang(code: &str) -> String {
    match code {
        "zh-CN" | "zh" => "ZH-HANS".into(),
        "zh-TW" => "ZH-HANT".into(),
        "pt" => "PT-BR".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn translate_deepl(texts: &[String], target: &str, api_key: &str) -> Result<Vec<String>, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("DeepL API 키가 필요합니다 (설정 › 번역)".into());
    }
    let endpoint = if key.ends_with(":fx") {
        "https://api-free.deepl.com/v2/translate"
    } else {
        "https://api.deepl.com/v2/translate"
    };
    let body = serde_json::to_vec(&json!({
        "text": texts,
        "target_lang": deepl_lang(target),
    }))
    .map_err(|e| e.to_string())?;
    let agent = util::agent();
    let mut resp = agent
        .post(endpoint)
        .header("Authorization", &format!("DeepL-Auth-Key {key}"))
        .header("Content-Type", "application/json")
        .send(&body[..])
        .map_err(|e| format!("DeepL 번역 오류: {e}"))?;
    let raw = resp
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("DeepL 응답 읽기 실패: {e}"))?;
    let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("DeepL 응답 파싱 실패: {e}"))?;
    let arr = v
        .get("translations")
        .and_then(Value::as_array)
        .ok_or("DeepL 번역 응답 형식 오류")?;
    if arr.len() != texts.len() {
        return Err("DeepL 번역 결과 개수 불일치".into());
    }
    Ok(arr
        .iter()
        .enumerate()
        .map(|(i, o)| o.get("text").and_then(Value::as_str).map(String::from).unwrap_or_else(|| texts[i].clone()))
        .collect())
}

// ------------------------------------------------------------------ Papago (Naver Cloud Platform NMT)

fn papago_lang(code: &str) -> &str {
    match code {
        "zh" => "zh-CN",
        other => other,
    }
}

fn papago_single(agent: &ureq::Agent, text: &str, target: &str, id: &str, secret: &str) -> Result<String, String> {
    let body = serde_json::to_vec(&json!({
        "source": "auto",
        "target": papago_lang(target),
        "text": text,
    }))
    .map_err(|e| e.to_string())?;
    let mut resp = agent
        .post("https://papago.apigw.ntruss.com/nmt/v1/translation")
        .header("X-NCP-APIGW-API-KEY-ID", id)
        .header("X-NCP-APIGW-API-KEY", secret)
        .header("Content-Type", "application/json")
        .send(&body[..])
        .map_err(|e| format!("Papago 번역 오류: {e}"))?;
    let raw = resp
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Papago 응답 읽기 실패: {e}"))?;
    let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("Papago 응답 파싱 실패: {e}"))?;
    v.pointer("/message/result/translatedText")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| "Papago 번역 응답 형식 오류".into())
}

fn translate_papago(texts: &[String], target: &str, client_id: &str, client_secret: &str) -> Result<Vec<String>, String> {
    let id = client_id.trim();
    let secret = client_secret.trim();
    if id.is_empty() || secret.is_empty() {
        return Err("Papago API 키(Client ID/Secret)가 필요합니다 (설정 › 번역)".into());
    }
    let agent = util::agent();
    if texts.len() == 1 {
        return Ok(vec![papago_single(&agent, &texts[0], target, id, secret)?]);
    }
    // Try joining small chunks with an explicit separator line to reduce API calls.
    const SEP: &str = "\n<<<RUB_TR_SEP>>>\n";
    let joined = texts.join(SEP);
    if joined.chars().count() <= 4500 && texts.iter().all(|t| !t.contains("RUB_TR_SEP")) {
        if let Ok(tr) = papago_single(&agent, &joined, target, id, secret) {
            let parts: Vec<String> = tr
                .split("<<<RUB_TR_SEP>>>")
                .map(|s| s.trim_matches('\n').to_string())
                .collect();
            if parts.len() == texts.len() {
                return Ok(parts);
            }
        }
    }
    let mut out = Vec::with_capacity(texts.len());
    for t in texts {
        out.push(papago_single(&agent, t, target, id, secret)?);
    }
    Ok(out)
}

// ------------------------------------------------------------------ App integration

impl App {
    pub fn translate_config(&self, override_engine: Option<&str>, override_target: Option<&str>) -> TranslateConfig {
        let s = &self.store.settings;
        let engine = override_engine
            .filter(|x| !x.trim().is_empty())
            .unwrap_or(&s.translate_engine);
        let target = override_target
            .filter(|x| !x.trim().is_empty())
            .unwrap_or_else(|| {
                if !s.translate_target.trim().is_empty() {
                    s.translate_target.as_str()
                } else {
                    s.language.as_str()
                }
            });
        TranslateConfig {
            engine: normalize_engine(engine).into(),
            target: target.to_string(),
            deepl_key: s.deepl_api_key.clone(),
            papago_id: s.papago_client_id.clone(),
            papago_secret: s.papago_client_secret.clone(),
        }
    }

    pub fn is_site_always_translate(&self, url: &str) -> bool {
        let Some(host) = zoom_site(url) else { return false };
        let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
        self.store
            .settings
            .translate_always
            .iter()
            .any(|e| e.trim().trim_end_matches('.').to_ascii_lowercase() == h)
    }

    pub fn toggle_site_always_translate(&mut self, host: &str) {
        let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if h.is_empty() {
            return;
        }
        let mut list = self.store.settings.translate_always.clone();
        let before = list.len();
        list.retain(|e| e.trim().trim_end_matches('.').to_ascii_lowercase() != h);
        let enabled = list.len() == before;
        if enabled {
            list.push(h);
        }
        self.apply_settings(json!({ "translate_always": list }));
        if enabled {
            let tab = self.active();
            self.start_tab_translate(tab, None, None);
        }
        self.refresh_translate_popup();
    }

    pub fn translate_popup_data(&self) -> Value {
        let t = self.tab(self.active());
        let url = t.map(|t| t.url.clone()).unwrap_or_default();
        let host = zoom_site(&url).unwrap_or_default();
        let s = &self.store.settings;
        let def_target = if !s.translate_target.trim().is_empty() {
            s.translate_target.clone()
        } else {
            s.language.clone()
        };
        json!({
            "tab": self.active(),
            "web": is_web(&url),
            "host": host,
            "state": t.map(|t| t.tr_state.as_str()).unwrap_or(""),
            "error": t.map(|t| t.tr_error.as_str()).unwrap_or(""),
            "engine": t.and_then(|t| (!t.tr_engine.is_empty()).then(|| t.tr_engine.as_str())).unwrap_or(normalize_engine(&s.translate_engine)),
            "target": t.and_then(|t| (!t.tr_target.is_empty()).then(|| t.tr_target.as_str())).unwrap_or(&def_target),
            "always": self.is_site_always_translate(&url),
            "hasDeepl": !s.deepl_api_key.trim().is_empty(),
            "hasPapago": !s.papago_client_id.trim().is_empty() && !s.papago_client_secret.trim().is_empty(),
        })
    }

    pub fn refresh_translate_popup(&mut self) {
        if self.popup.visible && self.popup.kind == "translate" {
            let d = self.translate_popup_data();
            self.update_popup("translate", d);
        }
    }

    pub fn start_tab_translate(&mut self, tab: u64, engine: Option<String>, target: Option<String>) {
        let Some(url) = self.tab(tab).map(|t| t.url.clone()) else { return };
        if !is_web(&url) {
            return;
        }
        let cfg = self.translate_config(engine.as_deref(), target.as_deref());
        // Pre-validate required API keys so we give instant feedback.
        if cfg.engine == "deepl" && cfg.deepl_key.trim().is_empty() {
            if let Some(t) = self.tab_mut(tab) {
                t.tr_state = "error".into();
                t.tr_error = "DeepL API 키가 필요합니다 (설정 › 번역)".into();
                t.tr_engine = cfg.engine;
                t.tr_target = cfg.target;
            }
            self.push_tab(tab);
            self.refresh_translate_popup();
            return;
        }
        if cfg.engine == "papago" && (cfg.papago_id.trim().is_empty() || cfg.papago_secret.trim().is_empty()) {
            if let Some(t) = self.tab_mut(tab) {
                t.tr_state = "error".into();
                t.tr_error = "Papago API 키(Client ID/Secret)가 필요합니다 (설정 › 번역)".into();
                t.tr_engine = cfg.engine;
                t.tr_target = cfg.target;
            }
            self.push_tab(tab);
            self.refresh_translate_popup();
            return;
        }
        let token = {
            let Some(t) = self.tab_mut(tab) else { return };
            t.tr_state = "translating".into();
            t.tr_error.clear();
            t.tr_engine = cfg.engine.clone();
            t.tr_target = cfg.target.clone();
            let Ok(value) = getrandom::u64() else {
                t.tr_state = "error".into();
                t.tr_error = "Could not start translation".into();
                return;
            };
            t.tr_token = format!("{value:016x}");
            t.tr_token.clone()
        };
        self.push_tab(tab);
        self.refresh_translate_popup();

        const PAGE_JS: &str = include_str!("../ui/shared/translate-page.js");
        let opts = json!({
            "target": cfg.target,
            "engine": cfg.engine,
            "token": token,
        });
        let script = format!("{PAGE_JS}\nwindow.__rubTranslateStart && window.__rubTranslateStart({opts});");
        if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
            crate::passwords::eval_in_tab(wv, &script);
        }
    }

    pub fn restore_tab_translate(&mut self, tab: u64) {
        if let Some(t) = self.tab_mut(tab) {
            t.tr_token.clear();
            t.tr_state.clear();
            t.tr_error.clear();
        }
        if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
            crate::passwords::eval_in_tab(wv, "window.__rubTranslateRestore && window.__rubTranslateRestore();");
        }
        self.push_tab(tab);
        self.refresh_translate_popup();
    }

    pub fn on_translate_request(&mut self, tab: u64, req_id: u64, texts: Vec<String>, engine: Option<String>, target: Option<String>) {
        let cfg = self.translate_config(engine.as_deref(), target.as_deref());
        let Some(t) = self.tab(tab) else { return };
        let Some(wv) = &t.wv else { return };
        let token = t.tr_token.clone();
        let view = wv.inner().id();
        let epoch = wv.document_epoch();
        if token.is_empty() { return; }
        if texts.iter().map(String::len).sum::<usize>() > 16 * 1024 {
            self.on_translate_reply(tab, req_id, Err("Translation batch too large".into()));
            return;
        }
        let proxy = self.proxy.clone();
        if !enqueue_translation(Box::new(move || {
            let res = translate_batch(&cfg, &texts);
            run(&proxy, move |app| {
                if let Some(t) = app.tab(tab)
                    && t.tr_token == token
                    && t.wv.as_ref().is_some_and(|wv| wv.matches_document(view, epoch)) {
                    app.on_translate_reply(tab, req_id, res);
                }
            });
        })) {
            self.on_translate_reply(tab, req_id, Err("Translation queue full".into()));
        }
    }

    fn on_translate_reply(&mut self, tab: u64, req_id: u64, res: Result<Vec<String>, String>) {
        let payload = match &res {
            Ok(list) => json!({ "ok": true, "texts": list }),
            Err(err) => json!({ "ok": false, "error": err }),
        };
        if let Err(err) = res {
            if let Some(t) = self.tab_mut(tab) {
                t.tr_state = "error".into();
                t.tr_error = err;
            }
            self.push_tab(tab);
            self.refresh_translate_popup();
        }
        if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
            let expr = format!("window.__rubTranslateReply && window.__rubTranslateReply({req_id}, {payload});");
            crate::passwords::eval_in_tab(wv, &expr);
        }
    }

    pub fn on_translate_state(&mut self, tab: u64, state: &str, error: &str) {
        if let Some(t) = self.tab_mut(tab) {
            match state {
                "original" | "" => {
                    t.tr_state.clear();
                    t.tr_error.clear();
                }
                "done" => {
                    t.tr_state = "done".into();
                    t.tr_error.clear();
                }
                "translating" => {
                    t.tr_state = "translating".into();
                    t.tr_error.clear();
                }
                "error" => {
                    t.tr_state = "error".into();
                    t.tr_error = error.to_string();
                }
                _ => {}
            }
        }
        self.push_tab(tab);
        self.refresh_translate_popup();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use super::{bing_lang, deepl_lang, normalize_engine, parse_google_batch};

    #[test]
    fn parses_google_batch_and_single_responses() {
        let single = json!(["안녕하세요", "en"]);
        assert_eq!(parse_google_batch(&single, 1), Some(vec!["안녕하세요".to_string()]));

        let batch = json!([["안녕", "en"], ["세상", "en"]]);
        assert_eq!(parse_google_batch(&batch, 2), Some(vec!["안녕".to_string(), "세상".to_string()]));

        let flat = json!(["안녕", "세상"]);
        assert_eq!(parse_google_batch(&flat, 2), Some(vec!["안녕".to_string(), "세상".to_string()]));
    }

    #[test]
    fn normalizes_engines_and_language_codes() {
        assert_eq!(normalize_engine("Google"), "google");
        assert_eq!(normalize_engine("edge"), "bing");
        assert_eq!(normalize_engine("DeepL"), "deepl");
        assert_eq!(normalize_engine("naver"), "papago");
        assert_eq!(bing_lang("zh-CN"), "zh-Hans");
        assert_eq!(bing_lang("zh-TW"), "zh-Hant");
        assert_eq!(deepl_lang("ko"), "KO");
        assert_eq!(deepl_lang("zh-CN"), "ZH-HANS");
    }
}
