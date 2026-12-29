//! Search completions shared by the address bar and the built-in new tab page.
use std::time::Duration;

use serde_json::Value;

use crate::{store::Settings, util};

pub fn endpoint(settings: &Settings, query: &str, private: bool) -> Option<String> {
    if private
        || !settings.search_suggest
        || query.is_empty()
        || query.chars().count() >= 80
        || query.contains("://")
        || query.contains(['@', '\\'])
        || query.starts_with('/')
    {
        return None;
    }
    let (lang, locale) = match settings.language.as_str() {
        "ko" => ("ko", "ko-KR"),
        "ja" => ("ja", "ja-JP"),
        _ => ("en", "en-US"),
    };
    let q = util::url_encode(query);
    Some(match settings.search_engine.as_str() {
        "google" => format!(
            "https://suggestqueries.google.com/complete/search?client=firefox&hl={lang}&q={q}"
        ),
        "naver" => format!(
            "https://ac.search.naver.com/nx/ac?q={q}&con=0&frm=nv&ans=2&r_format=json&r_enc=UTF-8&r_unicode=0&t_koreng=1&run=2&rev=4&q_enc=UTF-8&st=100"
        ),
        "duckduckgo" => format!("https://duckduckgo.com/ac/?q={q}&type=list"),
        "bing" => format!("https://api.bing.com/osjson.aspx?query={q}&language={locale}"),
        "daum" => format!("https://suggest.search.daum.net/sushi/pc/get?q={q}&htype=position"),
        "brave" => format!("https://search.brave.com/api/suggest?q={q}"),
        "ecosia" => format!("https://ac.ecosia.org/autocomplete?q={q}"),
        "yahoojp" => {
            format!("https://ff.search.yahoo.com/gossip?output=fxjson&site=jp&command={q}")
        }
        // A custom search URL does not specify an autocomplete service.
        _ => return None,
    })
}

pub fn fetch(url: &str, query: &str) -> Vec<String> {
    let request = util::agent()
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(3)))
        .build();
    let Ok(mut response) = request.call() else {
        return vec![];
    };
    let Ok(bytes) = response
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_to_vec()
    else {
        return vec![];
    };
    let Ok(data) = serde_json::from_str(&crate::docview::decode_text(&bytes)) else {
        return vec![];
    };
    parse(&data, query)
}

/// Is `now` the same input being edited further? Hangul composition can change the last letter.
pub fn continues(before: &str, now: &str) -> bool {
    let same = before.chars().zip(now.chars()).take_while(|(a, b)| a == b).count();
    let (a, b) = (before.chars().count(), now.chars().count());
    a > 0 && same + 1 >= a.min(b) && (same > 0 || a.max(b) == 1)
}

fn parse(data: &Value, query: &str) -> Vec<String> {
    let entries = data
        .get(1)
        .or_else(|| data.pointer("/items/0")) // NAVER
        .or_else(|| data.get("subkeys")) // Daum
        .or_else(|| data.get("suggestions")); // Ecosia
    let Some(items) = entries.and_then(Value::as_array) else {
        return vec![];
    };
    let mut seen = std::collections::HashSet::from([query.to_lowercase()]);
    items
        .iter()
        .filter_map(|v| {
            v.as_str()
                .or_else(|| v.get(0)?.as_str())
                .or_else(|| v.get("phrase")?.as_str())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(char::is_control) && seen.insert(s.to_lowercase()))
        .take(6)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn completions_stay_only_while_the_same_input_is_edited() {
        for (before, now) in [("seoul", "seoul w"), ("seoul w", "seoul"), ("ㅅ", "서"), ("서", "성"), ("서우", "서울"), ("서울", "서울ㄴ")] {
            assert!(continues(before, now), "{before} -> {now}");
        }
        for (before, now) in [("", "서울"), ("서울", "부산"), ("seoul", "weather")] {
            assert!(!continues(before, now), "{before} -> {now}");
        }
    }

    /// Needs the network: cargo test live_engines -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_engines() {
        for host in ["api.bing.com", "www.bing.com"] {
            for tail in ["&language=ko-KR", "", "&mkt=ko-KR"] {
                for (name, value) in [("Accept", "*/*"), ("Accept-Language", "ko-KR,ko;q=0.9"), ("User-Agent", "Mozilla/5.0")] {
                    let r = util::agent().get(format!("https://{host}/osjson.aspx?query=weather{tail}")).header(name, value).call();
                    println!("LIVE bing {host} {tail} {name} {:?}", r.map(|mut r| (r.status().as_u16(), r.body_mut().read_to_vec().map(|b| b.len()))));
                }
            }
        }
        for engine in ["google", "naver", "duckduckgo", "bing", "daum", "brave", "ecosia", "yahoojp"] {
            let settings = Settings { search_engine: engine.into(), ..Default::default() };
            for query in ["서울", "weather"] {
                let url = endpoint(&settings, query, false).unwrap();
                let raw = util::agent().get(&url).call().map(|mut r| (r.status(), r.body_mut().read_to_vec().map(|b| String::from_utf8_lossy(&b).chars().take(160).collect::<String>())));
                println!("LIVE {engine} {query} {:?} raw={raw:?}", fetch(&url, query));
            }
        }
    }

    #[test]
    fn engine_formats_preserve_order_without_echoes_or_duplicates() {
        let expected = ["서울 날씨", "서울역"];
        for data in [
            json!(["서울", ["서울", " 서울 날씨 ", "서울역", "서울역"]]),
            json!({"items": [[["서울 날씨", "1"], ["서울역", "0"]]]}),
            json!({"subkeys": ["서울 날씨", "서울역"]}),
            json!({"suggestions": ["서울 날씨", "서울역"]}),
            json!(["서울", [{"phrase": "서울 날씨"}, {"phrase": "서울역"}]]),
        ] {
            assert_eq!(parse(&data, "서울"), expected);
        }
    }

    #[test]
    fn ignores_malformed_and_excess_results() {
        assert!(parse(&json!({"items": []}), "foo").is_empty());
        let data = json!([
            "foo",
            [
                "FOO", "", null, 3, "a\nb", "A", "a", "b", "c", "d", "e", "f", "g"
            ]
        ]);
        assert_eq!(parse(&data, "foo"), ["A", "b", "c", "d", "e", "f"]);
    }

    #[test]
    fn uses_the_selected_provider_only_for_eligible_queries() {
        let mut settings = Settings::default();
        assert!(
            endpoint(&settings, "서울 & 부산", false)
                .unwrap()
                .contains("%20%26%20")
        );
        assert!(endpoint(&settings, "서울", true).is_none());
        for q in [
            "",
            "https://example.com/private",
            "user@host",
            r"C:\private",
            &"한".repeat(80),
        ] {
            assert!(endpoint(&settings, q, false).is_none());
        }
        settings.search_suggest = false;
        assert!(endpoint(&settings, "서울", false).is_none());
        settings.search_suggest = true;
        settings.search_engine = "custom".into();
        assert!(endpoint(&settings, "서울", false).is_none());
    }
}
