/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Shared HTTP(S), WebSocket and host-side routing. Resolve the final host at
//! the proxy for SOCKS. Never silently retry a failed proxy over a direct link.

use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use http::Uri;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder, MaybeHttpsStream};
use hyper_util::client::legacy::connect::proxy::{SocksV4, SocksV5, Tunnel};
use hyper_util::client::proxy::matcher::{Intercept, Matcher};
use hyper_util::rt::TokioIo;
use servo_config::pref;
use tokio::net::TcpStream;
use tower::Service;

use super::{BoxError, ConnectionError, InstrumentedStream, ServoHttpConnector, TlsConfig};

type Resolver = fn(&str) -> Result<Option<String>, String>;
static RESOLVER: OnceLock<Resolver> = OnceLock::new();

/// Register the host's synchronous, origin-only PAC resolver before networking.
pub fn set_proxy_resolver(resolve: Resolver) {
    assert!(RESOLVER.set(resolve).is_ok(), "duplicate proxy resolver");
}

/// Immutable snapshot. Manual changes require the browser to restart.
pub struct ProxyPolicy {
    http: String,
    https: String,
    filter: Matcher,
    local: bool,
    all: bool,
}

impl ProxyPolicy {
    pub fn new(http: String, https: String, bypass: &str) -> Self {
        let mut local = false;
        let mut all = false;
        let exceptions = bypass
            .split([',', ';'])
            .map(str::trim)
            .map(|pattern| {
                local |= pattern.eq_ignore_ascii_case("<local>");
                all |= pattern == "*";
                pattern
                    .strip_prefix("*.")
                    .map_or_else(|| pattern.to_owned(), |domain| format!(".{domain}"))
            })
            .collect::<Vec<_>>()
            .join(",");
        // Use a fixed marker to match bypasses independently from validating
        // the actual proxy. Matcher alone treats invalid URLs as direct.
        let filter = Matcher::builder()
            .all("http://route.invalid")
            .no(exceptions)
            .build();
        Self {
            http,
            https,
            filter,
            local,
            all,
        }
    }

    fn target(&self, req: &Uri) -> io::Result<&str> {
        let host = req.host().ok_or_else(|| io::Error::other("Missing host"))?;
        let route = match req.scheme_str() {
            Some("http") => &self.http,
            Some("https") => &self.https,
            _ => return Err(io::Error::other("Unsupported proxy destination")),
        };
        if route == "rub-blocked" {
            return Err(io::Error::other("Network disabled by proxy settings"));
        }
        if route.is_empty()
            || self.all
            || (self.local && !host.contains(['.', ':']))
            || self.filter.intercept(req).is_none()
        {
            return Ok("");
        }
        Ok(route)
    }

    /// Call on a blocking worker. The PAC script never receives a path, query,
    /// fragment or userinfo, even on plain HTTP.
    pub fn resolve(&self, req: &Uri) -> io::Result<Option<String>> {
        match self.target(req)? {
            "" => Ok(None),
            "rub-pac" => {
                let authority = req
                    .authority()
                    .ok_or_else(|| io::Error::other("Missing authority"))?;
                let host_port = authority.as_str().rsplit('@').next().unwrap_or("");
                let origin = format!("{}://{host_port}/", req.scheme_str().unwrap_or_default());
                let resolver = RESOLVER
                    .get()
                    .ok_or_else(|| io::Error::other("PAC resolver unavailable"))?;
                resolver(&origin).map_err(io::Error::other)
            }
            raw => Ok(Some(raw.to_owned())),
        }
    }

    async fn intercept(self: &Arc<Self>, req: &Uri) -> io::Result<Option<Intercept>> {
        let raw = match self.target(req)? {
            "" => return Ok(None),
            "rub-pac" => {
                let policy = self.clone();
                let uri = req.clone();
                let Some(proxy) = tokio::task::spawn_blocking(move || policy.resolve(&uri))
                    .await
                    .map_err(io::Error::other)??
                else {
                    return Ok(None);
                };
                proxy
            }
            proxy => proxy.to_owned(),
        };
        let spec = Matcher::builder()
            .all(raw)
            .build()
            .intercept(req)
            .ok_or_else(|| io::Error::other("Invalid proxy configuration"))?;
        Ok(Some(spec))
    }
}

pub(crate) type Gateway = InstrumentedStream<TokioIo<TcpStream>>;

fn gateway(stream: MaybeHttpsStream<TokioIo<TcpStream>>, forward_proxy: bool) -> Gateway {
    // Keep the proxy's TLS session separate from the destination certificate.
    InstrumentedStream {
        inner: stream,
        tls_info: RefCell::new(None),
        forward_proxy,
    }
}

#[derive(Clone)]
pub struct ProxyConnector {
    plain: ServoHttpConnector,
    secure: HttpsConnector<ServoHttpConnector>,
    policy: Arc<ProxyPolicy>,
    timeout: Duration,
}

impl ProxyConnector {
    pub(super) fn new(config: &TlsConfig) -> Self {
        let plain = ServoHttpConnector::new();
        let mut tls = config.clone();
        tls.alpn_protocols.clear();
        let secure = HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(plain.clone());
        let policy = ProxyPolicy::new(
            pref!(network_http_proxy_uri),
            pref!(network_https_proxy_uri),
            &pref!(network_http_no_proxy),
        );
        Self {
            plain,
            secure,
            policy: Arc::new(policy),
            timeout: Duration::from_secs(pref!(network_connection_timeout).max(1)),
        }
    }

    async fn open(mut self, req: Uri, socket: bool) -> Result<Gateway, BoxError> {
        let Some(intercept) = self.policy.intercept(&req).await? else {
            let direct = self.plain.call(req).await?;
            return Ok(gateway(MaybeHttpsStream::Http(direct), false));
        };
        let proxy = intercept.uri().clone();
        let stream = match proxy.scheme_str() {
            Some("socks4" | "socks4a") => {
                if intercept.raw_auth().is_some() {
                    return Err(io::Error::other("SOCKS4 authentication is unsupported").into());
                }
                let mut client = SocksV4::new(proxy, self.plain).local_dns(false);
                MaybeHttpsStream::Http(client.call(req).await?)
            }
            Some("socks5" | "socks5h") => {
                let mut client = SocksV5::new(proxy, self.plain).local_dns(false);
                if let Some((username, password)) = intercept.raw_auth() {
                    client = client.with_auth(username.to_owned(), password.to_owned());
                }
                MaybeHttpsStream::Http(client.call(req).await?)
            }
            Some("http" | "https") => {
                if !socket && req.scheme_str() == Some("http") && intercept.basic_auth().is_none() {
                    // Absolute-form HTTP is accepted even by proxies that
                    // restrict CONNECT to TLS ports.
                    return Ok(gateway(self.secure.call(proxy).await?, true));
                }
                let mut tunnel = Tunnel::new(proxy, self.secure);
                if let Some(auth) = intercept.basic_auth() {
                    tunnel = tunnel.with_auth(auth.clone());
                }
                tunnel.call(req).await?
            }
            _ => return Err(io::Error::other("Unsupported proxy transport").into()),
        };
        Ok(gateway(stream, false))
    }

    async fn connect(self, req: Uri, socket: bool) -> Result<Gateway, ConnectionError> {
        tokio::time::timeout(self.timeout, self.open(req, socket))
            .await
            .map_err(|_| {
                ConnectionError::ProxyError(
                    io::Error::new(io::ErrorKind::TimedOut, "Proxy connection timed out").into(),
                )
            })?
            .map_err(ConnectionError::ProxyError)
    }

    pub(crate) async fn websocket(config: &TlsConfig, req: Uri) -> io::Result<TokioIo<Gateway>> {
        Self::new(config)
            .connect(req, true)
            .await
            .map(TokioIo::new)
            .map_err(io::Error::other)
    }
}

impl Service<Uri> for ProxyConnector {
    type Response = Gateway;
    type Error = ConnectionError;
    type Future = Pin<Box<dyn Future<Output = Result<Gateway, ConnectionError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.plain.poll_ready(cx)
    }

    fn call(&mut self, req: Uri) -> Self::Future {
        Box::pin(self.clone().connect(req, false))
    }
}
