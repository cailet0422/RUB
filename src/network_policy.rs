//! Resolve one proxy policy before Servo and the download clients start.
//! A malformed route must never become Servo's empty URI (direct access).
use crate::store::Settings;
use servo::Preferences;

const BLOCKED: &str = "rub-blocked";

#[derive(Default, Debug, PartialEq)]
struct Routes {
    http: String,
    https: String,
    bypass: String,
    pac: Option<String>,
}

impl Routes {
    fn both(uri: &str, bypass: String) -> Self {
        Self {
            http: uri.into(),
            https: uri.into(),
            bypass,
            pac: None,
        }
    }

    fn apply(self, prefs: &mut Preferences) {
        prefs.network_http_proxy_uri = self.http;
        prefs.network_https_proxy_uri = self.https;
        prefs.network_http_no_proxy = self.bypass;
    }
}

pub(crate) fn configure(settings: &Settings, prefs: &mut Preferences) {
    let routes = match settings.proxy_mode.as_str() {
        "system" => system(),
        "direct" => Some(Routes::default()),
        "manual" => manual(settings),
        #[cfg(windows)]
        "pac" => manual_bypass(settings).and_then(|bypass| pac(&settings.proxy_pac_url, bypass)),
        _ => None,
    };
    #[cfg(windows)]
    let routes = routes.filter(|routes| routes.pac.as_deref().is_none_or(win::install));
    routes
        .unwrap_or_else(|| Routes::both(BLOCKED, String::new()))
        .apply(prefs);
}

fn manual(settings: &Settings) -> Option<Routes> {
    let uri = endpoint(&settings.proxy_url()?, "http")?;
    Some(Routes::both(&uri, manual_bypass(settings)?))
}

fn manual_bypass(settings: &Settings) -> Option<String> {
    // Reject invalid user entries even if the profile sanitizer dropped them.
    bypass(&settings.proxy_bypass)?;
    bypass(&settings.proxy_exceptions())
}

fn host(raw: &str) -> Option<String> {
    if raw.contains('%') {
        return None;
    }
    let host = url::Host::parse(raw).ok()?;
    if let url::Host::Domain(domain) = &host
        && domain
            .strip_suffix('.')
            .unwrap_or(domain)
            .split('.')
            .any(|label| {
                label.is_empty()
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
    {
        return None;
    }
    Some(host.to_string())
}

// Parse the authority explicitly. A URL parser alone can normalize away
// credentials, extra slashes, dot segments or an empty port.
fn endpoint(value: &str, default: &str) -> Option<String> {
    let value = value.trim();
    let (scheme, authority) = value.split_once("://").unwrap_or((default, value));
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        "socks4" | "socks4a" | "socks5" | "socks5h" => 1080,
        _ => return None,
    };
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    if authority.contains(['/', '\\', '@', '#', '?']) || authority.chars().any(char::is_control) {
        return None;
    }
    let (name, port) = if authority.ends_with(']') || !authority.contains(':') {
        (authority, default_port)
    } else {
        let (name, port) = authority.rsplit_once(':')?;
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (name, port.parse::<u16>().ok()?)
    };
    if port == 0 {
        return None;
    }
    Some(format!("{scheme}://{}:{port}", host(name)?))
}

fn bypass(raw: &str) -> Option<String> {
    use std::net::IpAddr;
    let mut rules = vec![];
    for rule in raw
        .split([';', ',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let normalized = if rule == "*" {
            "*".to_string()
        } else if rule.eq_ignore_ascii_case("<local>") {
            "<local>".to_string()
        } else if let Some((address, bits)) = rule.split_once('/') {
            let address = address.parse::<IpAddr>().ok()?;
            let bits = bits.parse::<u8>().ok()?;
            if bits > if address.is_ipv4() { 32 } else { 128 } {
                return None;
            }
            format!("{address}/{bits}")
        } else if let Some(subnet) = rule.strip_suffix(".*") {
            // Windows commonly writes local IPv4 networks as 10.* or 192.168.*.
            let mut fields = subnet
                .split('.')
                .map(str::parse::<u8>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            if !(1..=3).contains(&fields.len()) {
                return None;
            }
            let prefix = 8 * fields.len();
            fields.resize(4, 0);
            format!(
                "{}.{}.{}.{}/{prefix}",
                fields[0], fields[1], fields[2], fields[3]
            )
        } else if let Ok(ip) = rule.parse::<IpAddr>() {
            ip.to_string()
        } else if let Some(ip) = rule.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            ip.parse::<std::net::Ipv6Addr>().ok()?.to_string()
        } else {
            let prefix = if rule.starts_with("*.") {
                "*."
            } else if rule.starts_with('.') {
                "."
            } else {
                ""
            };
            let value = host(&rule[prefix.len()..])?;
            format!("{prefix}{value}")
        };
        rules.push(normalized);
    }
    Some(rules.join(","))
}

#[cfg(not(windows))]
fn system() -> Option<Routes> {
    from_env(|key| std::env::var_os(key))
}

// Prefer lowercase like Servo, then uppercase, then the catch-all proxy.
// Non-Unicode configured values are errors, distinct from absent values.
#[cfg(any(not(windows), test))]
fn from_env(get: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<Routes> {
    let variable = |key: &str| {
        get(key)
            .filter(|s| !s.is_empty())
            .or_else(|| get(&key.to_ascii_uppercase()))
            .unwrap_or_default()
            .into_string()
            .ok()
    };
    let all = variable("all_proxy")?;
    let pick = |key: &str| {
        let explicit = variable(key)?;
        let raw = if explicit.is_empty() { &all } else { &explicit };
        if raw.is_empty() {
            Some(String::new())
        } else {
            endpoint(raw, "http")
        }
    };
    Some(Routes {
        http: pick("http_proxy")?,
        https: pick("https_proxy")?,
        bypass: bypass(&variable("no_proxy")?)?,
        pac: None,
    })
}

pub(crate) fn validated_pac(raw: &str) -> Option<String> {
    let value = raw.trim();
    let (_, rest) = value.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty()
        || authority.contains('@')
        || authority.ends_with(':')
        || value.contains('\\')
        || value.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let parsed = url::Url::parse(value).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.has_host()
        || parsed.fragment().is_some()
        || parsed.port() == Some(0)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    Some(parsed.into())
}

#[cfg(any(windows, test))]
fn pac(value: &str, bypass: String) -> Option<Routes> {
    Some(Routes {
        pac: Some(validated_pac(value)?),
        ..Routes::both("rub-pac", bypass)
    })
}

#[cfg(any(windows, test))]
fn windows_routes(script: Option<&str>, server: Option<&str>, exceptions: &str) -> Option<Routes> {
    if let Some(value) = script {
        // The static bypass list belongs to the static proxy, not to PAC.
        return pac(value, String::new());
    }
    let Some(server) = server else {
        return Some(Routes::default());
    };
    let bypass = bypass(exceptions)?;
    if !server.contains('=') {
        return Some(Routes::both(&endpoint(server, "http")?, bypass));
    }
    let (mut http, mut https, mut socks, mut ftp) = (None, None, None, None);
    for pair in server
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let (key, value) = pair.split_once('=')?;
        // The key is the *target* protocol. https=host:port is usually
        // an HTTP proxy that tunnels HTTPS requests using CONNECT.
        let (slot, default) = match key.trim().to_ascii_lowercase().as_str() {
            "http" => (&mut http, "http"),
            "https" => (&mut https, "http"),
            "socks" => (&mut socks, "socks4a"),
            "ftp" => (&mut ftp, "http"),
            _ => return None,
        };
        if slot.replace(endpoint(value, default)?).is_some() {
            return None;
        }
    }
    Some(Routes {
        http: http.or_else(|| socks.clone()).unwrap_or_default(),
        https: https.or(socks).unwrap_or_default(),
        bypass,
        pac: None,
    })
}

#[cfg(any(windows, test))]
fn target_origin(target: &str) -> Option<String> {
    let url = url::Url::parse(target).ok()?;
    let scheme = match url.scheme() {
        "ws" | "http" => "http",
        "wss" | "https" => "https",
        _ => return None,
    };
    let port = url.port().map(|n| format!(":{n}")).unwrap_or_default();
    Some(format!("{scheme}://{}{port}/", url.host()?))
}

#[cfg(any(windows, test))]
fn named_proxy(value: &str) -> Option<String> {
    // Use the first PAC choice only. Never retry directly on proxy failure.
    let first = value.split(';').next()?.trim();
    if first.eq_ignore_ascii_case("direct") {
        return None;
    }
    if let Some((kind, address)) = first.split_once(' ') {
        let scheme = match kind.to_ascii_lowercase().as_str() {
            "proxy" | "http" => "http",
            "https" => "https",
            "socks" | "socks4" => "socks4a",
            "socks5" => "socks5h",
            _ => return None,
        };
        if address.contains("://") {
            return None;
        }
        endpoint(address, scheme)
    } else {
        endpoint(first, "http")
    }
}

#[cfg(windows)]
use win::system;

#[cfg(windows)]
mod win {
    use super::{Routes, named_proxy, target_origin, windows_routes};
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, GlobalFree, HGLOBAL};
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HRESULT, HSTRING, PCWSTR, PWSTR, w};

    // Only the WinHTTP-allocated strings in the two result structures are
    // passed to this type. Own all of them before any fallible conversion.
    struct Text(PWSTR);
    impl Text {
        fn read(&self) -> Option<Option<String>> {
            if self.0.is_null() {
                return Some(None);
            }
            // SAFETY: WinHTTP returns a NUL-terminated UTF-16 string here.
            unsafe { self.0.to_string().ok().map(Some) }
        }
    }
    impl Drop for Text {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: this allocation is owned by exactly one Text.
                unsafe {
                    let _ = GlobalFree(Some(HGLOBAL(self.0.0.cast())));
                }
            }
        }
    }

    pub(super) fn system() -> Option<Routes> {
        let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        // SAFETY: config is writable for the duration of this synchronous call.
        if let Err(err) = unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut config) } {
            // New profiles may not have a user proxy configuration yet.
            return (err.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0))
                .then(Routes::default);
        }
        let script = Text(config.lpszAutoConfigUrl);
        let server = Text(config.lpszProxy);
        let exceptions = Text(config.lpszProxyBypass);
        // Deliberately never initiate implicit WPAD discovery (DHCP/DNS).
        windows_routes(
            script.read()?.as_deref(),
            server.read()?.as_deref(),
            exceptions.read()?.as_deref().unwrap_or(""),
        )
    }

    static SCRIPT: OnceLock<String> = OnceLock::new();

    pub(super) fn install(url: &str) -> bool {
        SCRIPT.get_or_init(|| {
            net::connector::set_proxy_resolver(resolve);
            url.to_owned()
        }) == url
    }

    struct Session(*mut std::ffi::c_void);
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: the handle is from a successful WinHttpOpen.
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }

    fn resolve(target: &str) -> Result<Option<String>, String> {
        resolve_with(SCRIPT.get().ok_or("Missing PAC configuration")?, target)
    }

    fn resolve_with(url: &str, target: &str) -> Result<Option<String>, String> {
        let origin = HSTRING::from(target_origin(target).ok_or("Invalid proxy destination")?);
        let script = HSTRING::from(url);
        let mut options = WINHTTP_AUTOPROXY_OPTIONS {
            dwFlags: WINHTTP_AUTOPROXY_CONFIG_URL | WINHTTP_AUTOPROXY_RUN_OUTPROCESS_ONLY,
            lpszAutoConfigUrl: PCWSTR(script.as_ptr()),
            fAutoLogonIfChallenged: false.into(),
            ..Default::default()
        };
        let mut info = WINHTTP_PROXY_INFO::default();
        // SAFETY: origin, script, options and info outlive both synchronous
        // calls. Neither an implicit proxy nor integrated logon is requested.
        unsafe {
            let handle = WinHttpOpen(
                w!("RUB"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if handle.is_null() {
                return Err("Could not initialize PAC session".into());
            }
            let session = Session(handle);
            WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000)
                .map_err(|_| "Cannot set PAC timeouts")?;
            WinHttpGetProxyForUrl(session.0, &origin, &mut options, &mut info)
                .map_err(|_| "PAC resolution failed")?;
        }
        let proxy = Text(info.lpszProxy);
        let _bypass = Text(info.lpszProxyBypass);
        let server = proxy
            .read()
            .ok_or("Invalid PAC response")?
            .unwrap_or_default();
        match info.dwAccessType {
            WINHTTP_ACCESS_TYPE_NO_PROXY if server.is_empty() => Ok(None),
            WINHTTP_ACCESS_TYPE_NAMED_PROXY => named_proxy(&server)
                .map(Some)
                .ok_or_else(|| "Invalid PAC proxy".into()),
            _ => Err("Unsupported PAC result".into()),
        }
    }

    #[test]
    #[ignore = "requires the Windows AutoProxy service and a loopback HTTP listener"]
    fn loopback_pac_resolves_explicit_routes() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::mpsc;
        use std::thread;
        use std::time::{Duration, Instant};

        // Use an explicit host comparison only. The PAC script performs no
        // DNS lookups or remote requests, and never sees a target path.
        const SCRIPT_BODY: &str = r#"
            function FindProxyForURL(url, host) {
                if (host == "direct.invalid") return "DIRECT";
                if (host == "proxy.invalid" && url.indexOf("private") < 0)
                    return "PROXY 127.0.0.1:57239";
                return "PROXY 127.0.0.1:9";
            }"#;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/loopback.pac", listener.local_addr().unwrap());
        let (done, stopping) = mpsc::channel();
        let worker = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(45);
            let mut served = false;
            while Instant::now() < deadline && stopping.try_recv().is_err() {
                let (mut stream, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(e) => panic!("{e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = BufReader::new(&stream).lines().map(Result::unwrap);
                let path = request.next().unwrap();
                for header in request.take_while(|h| !h.is_empty()) {
                    let header = header.to_ascii_lowercase();
                    assert!(
                        !header.starts_with("authorization:")
                            && !header.starts_with("proxy-authorization:")
                    );
                }
                if path.starts_with("GET /loopback.pac ") {
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{SCRIPT_BODY}", SCRIPT_BODY.len()).unwrap();
                    served = true;
                } else {
                    stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                }
            }
            served
        });
        let named = resolve_with(&url, "https://proxy.invalid/private?q=secret");
        let direct = resolve_with(&url, "http://direct.invalid/");
        let missing = resolve_with(&format!("{url}.missing"), "http://direct.invalid/");
        let _ = done.send(());
        let served = worker.join().unwrap();
        assert_eq!(named.unwrap().as_deref(), Some("http://127.0.0.1:57239"));
        assert_eq!(direct.unwrap(), None);
        assert!(
            missing.is_err(),
            "PAC download failure must not select DIRECT"
        );
        assert!(served);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Option<Routes> {
        from_env(|key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).into())
        })
    }

    #[test]
    fn manual_keeps_both_protocols_and_explicit_exceptions() {
        let settings = Settings {
            proxy_mode: "manual".into(),
            proxy_scheme: "socks5".into(),
            proxy_host: "::1".into(),
            proxy_port: "1080".into(),
            proxy_bypass: "<local>;*.example.test;10.42.0.0/16".into(),
            ..Settings::default()
        };
        let routes = manual(&settings).unwrap();
        assert_eq!(routes.http, "socks5://[::1]:1080");
        assert_eq!(routes.https, routes.http);
        assert_eq!(
            routes.bypass,
            "rub.invalid,localhost,127.0.0.1,::1,<local>,*.example.test,10.42.0.0/16"
        );
    }

    #[test]
    fn invalid_config_overwrites_inherited_routes_and_bypass() {
        let mut prefs = Preferences::default();
        let mut settings = Settings {
            proxy_mode: "manual".into(),
            proxy_scheme: "http".into(),
            proxy_port: "0".into(),
            proxy_host: "proxy.test".into(),
            proxy_bypass: "*".into(),
            ..Settings::default()
        };
        for mode in ["manual", "missing", "pac"] {
            settings.proxy_mode = mode.into();
            prefs.network_http_proxy_uri = "http://inherited".into();
            prefs.network_http_no_proxy = "*".into();
            configure(&settings, &mut prefs);
            assert_eq!(prefs.network_http_proxy_uri, BLOCKED);
            assert_eq!(prefs.network_https_proxy_uri, BLOCKED);
            assert!(prefs.network_http_no_proxy.is_empty());
        }
        settings.proxy_mode = "direct".into();
        configure(&settings, &mut prefs);
        assert!(prefs.network_http_proxy_uri.is_empty());
        assert!(prefs.network_https_proxy_uri.is_empty());
        assert!(prefs.network_http_no_proxy.is_empty());
    }

    #[test]
    fn environment_respects_specific_routes_before_catch_all() {
        let routes = env(&[
            ("HTTP_PROXY", "ignored:88"),
            ("http_proxy", "PROXY.test:81"),
            ("ALL_PROXY", "socks5h://[2001:db8::2]"),
            ("no_proxy", ".local,192.0.2.0/24"),
        ])
        .unwrap();
        assert_eq!(routes.http, "http://proxy.test:81");
        assert_eq!(routes.https, "socks5h://[2001:db8::2]:1080");
        assert_eq!(routes.bypass, ".local,192.0.2.0/24");
        assert_eq!(env(&[]), Some(Routes::default()));
        assert_eq!(
            env(&[("HTTPS_PROXY", "https://proxy")]).unwrap().https,
            "https://proxy:443"
        );
        assert!(env(&[("http_proxy", "http://"), ("ALL_PROXY", "other:8080")]).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn invalid_environment_encoding_is_not_direct() {
        use std::os::unix::ffi::OsStringExt;
        let invalid = std::ffi::OsString::from_vec(vec![0xff]);
        assert!(from_env(|k| (k == "http_proxy").then(|| invalid.clone())).is_none());
    }

    #[test]
    fn invalid_authorities_and_ambiguous_routes_are_rejected() {
        for raw in [
            "",
            "http://",
            "https://user:secret@proxy:8080",
            "https://@proxy",
            "proxy:",
            "proxy:0",
            "host:65536",
            "ftp://unsupported",
            "proxy/path/..",
            "proxy/%0A",
            "proxy#anchor",
            "proxy?x",
            "proxy;DIRECT",
            "proxy.test\nsplit",
            "bad proxy",
            "https:///host",
        ] {
            assert!(endpoint(raw, "http").is_none(), "{raw}");
        }
        assert!(windows_routes(None, Some("http=a;http=b"), "").is_none());
        assert!(windows_routes(None, Some("http=ok;https="), "").is_none());
        assert!(windows_routes(None, Some("unknown=host"), "").is_none());
    }

    #[test]
    fn windows_static_separates_connection_protocol_from_destination() {
        let routes = windows_routes(
            None,
            Some("http=a:81;https=b:8080;ftp=old:99"),
            "192.168.*;<local>",
        )
        .unwrap();
        assert_eq!(routes.http, "http://a:81");
        assert_eq!(routes.https, "http://b:8080");
        assert_eq!(routes.bypass, "192.168.0.0/16,<local>");
        let routes = windows_routes(None, Some("https=https://secure; socks=s:1080"), "").unwrap();
        assert_eq!(routes.http, "socks4a://s:1080");
        assert_eq!(routes.https, "https://secure:443");
        assert_eq!(windows_routes(None, None, ""), Some(Routes::default()));
    }

    #[test]
    fn bypass_rules_are_bounded_to_supported_syntax() {
        assert_eq!(
            bypass("10.*;[::1];*.example.org;.org;<LOCAL>;2001:DB8::/64").as_deref(),
            Some("10.0.0.0/8,::1,*.example.org,.org,<local>,2001:db8::/64")
        );
        assert_eq!(bypass("*").as_deref(), Some("*"));
        for rule in [
            "example*.test",
            "host:8080",
            "192.168.0.0/33",
            "256.*",
            "bad host",
            "http://host",
            "::/129",
        ] {
            assert!(bypass(rule).is_none(), "{rule}");
        }
    }

    #[test]
    fn pac_requires_explicit_http_url_and_never_falls_back_to_static_settings() {
        for value in [
            "",
            "file:///config.pac",
            "https://a@proxy/path",
            "https:///a",
            "http://a:0/p",
            "http://host/#data",
            "https://a\tb",
            "http://user:pass@host/path",
            "http://a:/proxy",
        ] {
            assert!(
                windows_routes(Some(value), Some("valid:80"), "*").is_none(),
                "{value}"
            );
        }
        let routes =
            windows_routes(Some("https://proxy/config.pac"), Some("other:80"), "*").unwrap();
        assert_eq!(routes.http, "rub-pac");
        assert_eq!(routes.https, "rub-pac");
        assert!(routes.bypass.is_empty());
        assert_eq!(routes.pac.as_deref(), Some("https://proxy/config.pac"));
    }

    #[test]
    fn pac_uses_origin_only_and_first_named_choice() {
        assert_eq!(
            target_origin("wss://u:pass@a.test:9443/secret?q=abc#f").as_deref(),
            Some("https://a.test:9443/")
        );
        assert_eq!(
            target_origin("http://[::1]/path").as_deref(),
            Some("http://[::1]/")
        );
        assert!(target_origin("file:///tmp/private").is_none());
        assert_eq!(
            named_proxy("PROXY gateway:80; DIRECT").as_deref(),
            Some("http://gateway:80")
        );
        assert_eq!(
            named_proxy("SOCKS5 host:1080").as_deref(),
            Some("socks5h://host:1080")
        );
        assert_eq!(
            named_proxy("host:82; backup:90").as_deref(),
            Some("http://host:82")
        );
        for raw in [
            "DIRECT",
            "unsupported route; DIRECT",
            "host:0; backup:90",
            "HTTPS http://p",
        ] {
            assert!(named_proxy(raw).is_none());
        }
    }
}
