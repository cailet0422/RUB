//! Network clients used outside Servo (downloads, updater and UI services).
//! Take one snapshot before creating any webviews. SOCKS resolves at the
//! proxy. The embedder uses the same bypass and PAC decisions as the engine.
use std::sync::OnceLock;

use net::connector::ProxyPolicy;
use ureq::{Body, RequestExt, SendBody, middleware::MiddlewareNext};

struct Policy {
    routes: ProxyPolicy,
    restricted: bool,
}

static POLICY: OnceLock<Policy> = OnceLock::new();

impl Policy {
    fn new(http: String, https: String, bypass: &str) -> Self {
        let restricted = !http.is_empty() || !https.is_empty();
        Self {
            routes: ProxyPolicy::new(http, https, bypass),
            restricted,
        }
    }

    fn select(&self, uri: &http::Uri) -> Result<Option<ureq::Proxy>, ureq::Error> {
        let Some(endpoint) = self.routes.resolve(uri)? else {
            return Ok(None);
        };
        let endpoint = match endpoint.split_once("://") {
            Some(("socks4", host)) => format!("socks4a://{host}"),
            Some(("socks5", host)) => format!("socks5h://{host}"),
            _ => endpoint,
        };
        ureq::Proxy::new(&endpoint).map(Some)
    }

    fn apply(
        &self,
        request: http::Request<SendBody>,
        next: MiddlewareNext,
    ) -> Result<http::Response<Body>, ureq::Error> {
        let proxy = self.select(request.uri())?;
        // A bypass applies only to the current origin. Media downloads
        // re-evaluate each redirect separately. Never automatically follow
        // an exception to a non-exempt destination on a direct connection.
        let direct = self.restricted && proxy.is_none();
        let cfg = request
            .middleware_config()
            .ok_or(ureq::Error::InvalidProxyUrl)?
            .proxy(proxy);
        let cfg = if direct { cfg.max_redirects(0) } else { cfg };
        next.handle(cfg.build())
    }
}

pub(crate) fn install(prefs: &servo::Preferences) {
    let policy = Policy::new(
        prefs.network_http_proxy_uri.clone(),
        prefs.network_https_proxy_uri.clone(),
        &prefs.network_http_no_proxy,
    );
    assert!(
        POLICY.set(policy).is_ok(),
        "duplicate browser network policy"
    );
}

pub(crate) fn route(
    request: http::Request<SendBody>,
    next: MiddlewareNext,
) -> Result<http::Response<Body>, ureq::Error> {
    match POLICY.get() {
        Some(policy) => policy.apply(request, next),
        // Standalone tests and command-line helpers outside the browser.
        None => next.handle(request),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    impl ureq::middleware::Middleware for Policy {
        fn handle(
            &self,
            request: http::Request<SendBody>,
            next: MiddlewareNext<'_>,
        ) -> Result<http::Response<Body>, ureq::Error> {
            self.apply(request, next)
        }
    }

    #[test]
    fn host_and_engine_agree_on_bypass_domains_and_address_ranges() {
        let proxy = "socks5://127.0.0.1:1080";
        let p = Policy::new(
            proxy.into(),
            "socks4://127.0.0.1:1081".into(),
            "<local>,*.corp.test,10.8.0.0/16,localhost,::1",
        );
        for safe in [
            "http://internal",
            "https://team.corp.test",
            "http://10.8.3.4",
            "https://[::1]",
        ] {
            assert!(p.select(&safe.parse().unwrap()).unwrap().is_none());
        }
        for outside in [
            "http://badcorp.test",
            "https://corp.test.invalid",
            "http://10.81.1.1",
        ] {
            let via = p.select(&outside.parse().unwrap()).unwrap().unwrap();
            assert!(!via.resolve_target());
            assert_eq!(
                via.port(),
                if outside.starts_with("https:") {
                    1081
                } else {
                    1080
                }
            );
        }
    }

    #[test]
    fn invalid_routes_and_unavailable_resolver_do_not_become_direct() {
        for route in ["rub-blocked", "rub-pac", "broken://test"] {
            let p = Policy::new(route.into(), route.into(), "");
            assert!(
                p.select(&"https://page.rub.test/".parse().unwrap())
                    .is_err()
            );
        }
    }

    #[test]
    fn a_bypassed_download_cannot_automatically_redirect_outside_its_exception() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let task = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut data = [0; 4096];
            let _ = stream.read(&mut data).unwrap();
            stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://elsewhere.rub.test/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let policy = Policy::new("http://127.0.0.1:1".into(), "".into(), "127.0.0.1");
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .middleware(policy)
            .timeout_global(Some(std::time::Duration::from_secs(3)))
            .build()
            .into();
        let reply = agent
            .get(format!("http://127.0.0.1:{port}/start"))
            .call()
            .unwrap();
        assert_eq!(reply.status(), 302);
        task.join().unwrap();
    }
}
