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
