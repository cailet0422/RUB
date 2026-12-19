//! Each channel has a disjoint set of tags and asset names. Never rely on
//! release order, free-form titles, or a download URL supplied in release notes.
use semver::Version;
use serde_json::Value;

use super::{REPO, VERSION, current};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Channel {
    Stable,
    Beta,
}

impl Channel {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }

    pub(super) fn installed() -> Self {
        if VERSION.contains("-beta.") {
            Self::Beta
        } else {
            Self::Stable
        }
    }

    pub(super) fn setting(name: &str) -> Self {
        if name == "beta" {
            Self::Beta
        } else {
            Self::Stable
        }
    }

    pub(super) fn asset(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Self::Stable, true) => "rub.exe",
            (Self::Stable, false) => "rub-linux-x64",
            (Self::Beta, true) => "rub-beta.exe",
            (Self::Beta, false) => "rub-beta-linux-x64",
        }
    }

    fn parse(self, tag: &str) -> Option<Version> {
        let version = Version::parse(tag.strip_prefix('v')?).ok()?;
        if !version.build.is_empty() {
            return None;
        }
        match self {
            Self::Stable if !version.pre.is_empty() => return None,
            Self::Beta => {
                version
                    .pre
                    .as_str()
                    .strip_prefix("beta.")?
                    .parse::<u64>()
                    .ok()?;
            }
            _ => {}
        }
        Some(version)
    }

    // A rollback is allowed only when the user explicitly chose stable in
    // a beta installation. Never install a legacy build with no channel UI.
    fn eligible(self, remote: &Version, local: &Version) -> bool {
        if self == Self::Stable && !local.pre.is_empty() {
            return *remote >= Version::new(0, 4, 7);
        }
        remote > local
    }
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub page: String,
    pub notes: String,
    pub(super) channel: Channel,
    pub(super) digest: String,
    pub(super) size: Option<u64>,
}

impl Release {
    pub(super) fn url(&self) -> String {
        format!(
            "https://github.com/{REPO}/releases/download/v{}/{}",
            self.version,
            self.channel.asset()
        )
    }
}

pub(super) fn sha256(input: &str) -> Option<String> {
    (input.len() == 64 && input.as_bytes().iter().all(u8::is_ascii_hexdigit))
        .then(|| input.to_ascii_lowercase())
}

pub(super) fn parse_sha256sums(body: &str, asset: &str) -> Option<String> {
    body.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let digest = sha256(parts.next()?)?;
        (parts.next()?.trim_start_matches('*') == asset && parts.next().is_none()).then_some(digest)
    })
}

fn metadata(url: &str, accept: &str, limit: u64) -> Result<Vec<u8>, String> {
    super::agent()
        .get(url)
        .header("Accept", accept)
        .header("User-Agent", "RUB-updater")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

fn sums(version: &Version, channel: Channel) -> Result<String, String> {
    let platform = if cfg!(windows) {
        "SHA256SUMS-windows.txt"
    } else {
        "SHA256SUMS-linux.txt"
    };
    for file in [platform, "SHA256SUMS.txt"] {
        let url = format!("https://github.com/{REPO}/releases/download/v{version}/{file}");
        if let Ok(bytes) = metadata(&url, "text/plain", 256 * 1024)
            && let Some(hash) = parse_sha256sums(&String::from_utf8_lossy(&bytes), channel.asset())
        {
            return Ok(hash);
        }
    }
    Err(format!("SHA-256 unavailable for {}", channel.asset()))
}

fn choose<'a>(items: &'a [Value], channel: Channel) -> Option<(Version, &'a Value)> {
    items
        .iter()
        .filter_map(|item| {
            if item.get("draft")?.as_bool()?
                || item.get("prerelease")?.as_bool()? != (channel == Channel::Beta)
            {
                return None;
            }
            let version = channel.parse(item.get("tag_name")?.as_str()?)?;
            Some((version, item))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
}

fn release(item: &Value, version: Version, channel: Channel) -> Result<Release, String> {
    let name = channel.asset();
    let asset = item["assets"]
        .as_array()
        .and_then(|list| list.iter().find(|a| a["name"] == name))
        .ok_or_else(|| format!("v{version} does not contain {name}"))?;
    let expected = format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
    if asset["browser_download_url"].as_str() != Some(&expected) || asset["state"] != "uploaded" {
        return Err(format!("Invalid release asset {name}"));
    }
    let digest = match asset["digest"].as_str() {
        Some(digest) => digest
            .strip_prefix("sha256:")
            .and_then(sha256)
            .ok_or_else(|| format!("Invalid SHA-256 for {name}"))?,
        None => sums(&version, channel)?,
    };
    Ok(Release {
        page: format!("https://github.com/{REPO}/releases/tag/v{version}"),
        version: version.to_string(),
        channel,
        digest,
        size: asset["size"].as_u64(),
        notes: item["body"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(4000)
            .collect(),
    })
}

// The stable release also has a public JSON endpoint without API rate limits.
// Keep that fallback restricted to stable and require a published checksum.
fn stable_fallback(local: &Version) -> Result<Option<Release>, String> {
    let url = format!("https://github.com/{REPO}/releases/latest");
    let body = metadata(&url, "application/json", 512 * 1024)?;
    let item: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let version = item["tag_name"]
        .as_str()
        .and_then(|tag| Channel::Stable.parse(tag))
        .ok_or("Invalid stable tag")?;
    if !Channel::Stable.eligible(&version, local) {
        return Ok(None);
    }
    Ok(Some(Release {
        version: version.to_string(),
        channel: Channel::Stable,
        page: format!("https://github.com/{REPO}/releases/tag/v{version}"),
        digest: sums(&version, Channel::Stable)?,
        size: None,
        notes: String::new(),
    }))
}

pub(super) fn check(channel: Channel) -> Result<Option<Release>, String> {
    let local = Version::parse(&current()).map_err(|e| e.to_string())?;
    let endpoint = match channel {
        Channel::Stable => "releases/latest",
        Channel::Beta => "releases?per_page=100",
    };
    let api = format!("https://api.github.com/repos/{REPO}/{endpoint}");
    let data = match metadata(&api, "application/vnd.github+json", 8 * 1024 * 1024) {
        Ok(body) => body,
        Err(e) if channel == Channel::Stable => return stable_fallback(&local).map_err(|_| e),
        Err(e) => return Err(e),
    };
    let items: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    let list = match channel {
        Channel::Stable => std::slice::from_ref(&items),
        Channel::Beta => items.as_array().ok_or("Invalid release feed")?.as_slice(),
    };
    let Some((version, item)) = choose(list, channel) else {
        if channel == Channel::Stable {
            return Err("Invalid stable release metadata".into());
        }
        return Ok(None);
    };
    if !channel.eligible(&version, &local) {
        return Ok(None);
    }
    release(item, version, channel).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separates_drafts_prereleases_and_stable_even_when_mislabelled() {
        let row = |tag: &str, pre: bool, draft: bool| json!({"tag_name":tag,"prerelease":pre,"draft":draft});
        let items = [
            row("v0.4.7", false, false),
            row("v0.5.0-beta.9", true, false),
            row("v0.5.0-beta.10", true, false),
            row("v0.5.0-beta.11", true, true),
            row("v0.6.0-beta.1", false, false),
            row("v8.0.0", true, false),
            row("v9.0.0-rc.1", true, false),
            row("v0.5.0-beta.20+dev", true, false),
            row("v9.0.0-beta.1/../../main", true, false),
        ];
        assert_eq!(
            choose(&items, Channel::Stable).unwrap().0.to_string(),
            "0.4.7"
        );
        assert_eq!(
            choose(&items, Channel::Beta).unwrap().0.to_string(),
            "0.5.0-beta.10"
        );
        assert!(choose(&items[..1], Channel::Beta).is_none());
    }

    #[test]
    fn stable_rollback_is_explicit_and_preserves_channel_support() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(Channel::Stable.eligible(&v("0.4.7"), &v("0.5.0-beta.2")));
        assert!(!Channel::Stable.eligible(&v("0.4.6"), &v("0.5.0-beta.2")));
        assert!(!Channel::Stable.eligible(&v("0.4.7"), &v("0.4.8")));
        assert!(!Channel::Beta.eligible(&v("0.5.0-beta.2"), &v("0.5.0-beta.2")));
        assert!(!Channel::Beta.eligible(&v("0.5.0-beta.1"), &v("0.5.0")));
        assert!(Channel::Beta.eligible(&v("0.5.0-beta.10"), &v("0.5.0-beta.2")));
    }

    #[test]
    fn pins_tag_repository_name_and_hash() {
        let c = Channel::Beta;
        let v = Version::parse("0.5.0-beta.1").unwrap();
        let mut data = json!({"assets":[{"name":c.asset(),"digest":format!("sha256:{}","A".repeat(64)),
            "browser_download_url":format!("https://github.com/{REPO}/releases/download/v{v}/{}",c.asset()),
            "state":"uploaded","size":42}]});
        let good = release(&data, v.clone(), c).unwrap();
        assert_eq!(good.digest, "a".repeat(64));
        assert_eq!(good.url(), data["assets"][0]["browser_download_url"]);
        assert!(release(&data, v.clone(), Channel::Stable).is_err());
        data["assets"][0]["browser_download_url"] =
            json!("https://github.com/example/other/release");
        assert!(release(&data, v, c).is_err());
        assert_eq!(
            parse_sha256sums(&format!("{}  *rub.exe", "F".repeat(64)), "rub.exe"),
            Some("f".repeat(64))
        );
        assert!(parse_sha256sums(&format!("{}  other", "A".repeat(64)), "rub.exe").is_none());
    }
}
