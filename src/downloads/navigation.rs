//! Handle Fetch's original document stream. In particular, a POST attachment
//! must not be reconstructed with a new GET or with another tab's cookies.
use std::io::{self, Read};
use std::sync::atomic::{AtomicUsize, Ordering};

use net::navigation_body::NavigationBody;
use percent_encoding::percent_decode_str;

use crate::app::{App, viewer_url};
use crate::hooks::run;
use crate::util;

pub(crate) struct RemotePdf {
    _directory: tempfile::TempDir,
    viewer: String,
    path: std::path::PathBuf,
    pub source: String,
}

impl RemotePdf {
    pub fn matches(&self, url: &str) -> bool {
        // URLSearchParams normalizes percent escapes between page changes.
        url == self.viewer
            || (url
                .strip_prefix(crate::protocol::ORIGIN)
                .is_some_and(|p| p.starts_with("/viewer?"))
                && url
                    .split_once('?')
                    .and_then(|(_, q)| util::query_param(q, "path"))
                    .is_some_and(|path| std::path::Path::new(&path) == self.path))
    }
}

fn disposition_name(value: &str) -> Option<String> {
    // RFC 6266. An extended UTF-8 filename takes precedence over the ASCII
    // fallback. A quoted semicolon belongs to its value.
    let mut fallback = None;
    let mut quoted = false;
    let mut escape = false;
    for param in value
        .split(|ch| {
            if escape {
                escape = false;
                return false;
            }
            if ch == '\\' && quoted {
                escape = true;
            }
            if ch == '"' {
                quoted = !quoted;
            }
            ch == ';' && !quoted
        })
        .skip(1)
    {
        let Some((name, arg)) = param.trim().split_once('=') else {
            continue;
        };
        let name = name.trim();
        let arg = arg.trim();
        if name.eq_ignore_ascii_case("filename*") {
            let mut parts = arg.splitn(3, '\'');
            if parts
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("utf-8"))
                && parts.next().is_some()
                && let Some(encoded) = parts.next()
                && let Ok(name) = percent_decode_str(encoded).decode_utf8()
                && !name.is_empty()
            {
                return Some(name.into_owned());
            }
        } else if name.eq_ignore_ascii_case("filename") && fallback.is_none() {
            let plain = arg
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(arg);
            if !plain.is_empty() {
                fallback = Some(plain.replace("\\\"", "\""));
            }
        }
    }
    fallback
}

fn suggested_name(header: &str, url: &str) -> String {
    let raw = disposition_name(header).unwrap_or_else(|| {
        let name = util::file_name_of(url);
        percent_decode_str(&name).decode_utf8_lossy().into_owned()
    });
    let component = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    util::sanitize_filename(component)
}

fn load_pdf(mut stream: NavigationBody, name: &str) -> Result<RemotePdf, String> {
    const MAX: u64 = 96 * 1024 * 1024;
    let length = stream.content_length;
    if length.is_some_and(|n| n > MAX) {
        return Err("PDF exceeds 96 MiB".into());
    }
    let directory = tempfile::Builder::new()
        .prefix("rub-pdf-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let name = name
        .strip_suffix(".pdf")
        .or_else(|| name.strip_suffix(".PDF"))
        .unwrap_or(name);
    let path = directory.path().join(format!("{name}.pdf"));
    let mut file = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
    let bytes =
        io::copy(&mut stream.by_ref().take(MAX + 1), &mut file).map_err(|e| e.to_string())?;
    if bytes > MAX || length.is_some_and(|n| n != bytes) {
        return Err("Invalid PDF length".into());
    }
    drop(file);
    super::mark_internet_file(&path);
    Ok(RemotePdf {
        _directory: directory,
        viewer: viewer_url(&path),
        path,
        source: stream.url,
    })
}

impl App {
    pub(crate) fn on_navigation_body(&mut self, stream: NavigationBody) {
        if !crate::app::is_web(&stream.url) {
            return;
        }
        let Some(tab) = self
            .all_tabs()
            .find(|tab| tab.wv.as_ref().is_some_and(|v| v.accepts_body(&stream)))
        else {
            util::log(|| "Document stream declined (no live user navigation)".into());
            return;
        };
        let id = tab.id;
        let epoch = tab.wv.as_ref().unwrap().document_epoch();
        let view = stream.view;
        let name = suggested_name(&stream.disposition, &stream.url);
        if stream.inline_pdf {
            static ACTIVE: AtomicUsize = AtomicUsize::new(0);
            if ACTIVE
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < 3).then_some(n + 1)
                })
                .is_err()
            {
                return;
            }
            let proxy = self.proxy.clone();
            let spawn = std::thread::Builder::new()
                .name("rub-pdf".into())
                .spawn(move || {
                    let result = load_pdf(stream, &name);
                    ACTIVE.fetch_sub(1, Ordering::Relaxed);
                    run(&proxy, move |app| {
                        let Some(tab) = app.tab_mut(id) else { return };
                        if !tab
                            .wv
                            .as_ref()
                            .is_some_and(|v| v.matches_document(view, epoch))
                        {
                            return;
                        }
                        match result {
                            Ok(pdf) => {
                                let url = pdf.viewer.clone();
                                tab.remote_pdf = Some(pdf);
                                app.navigate(id, &url);
                            }
                            Err(error) => {
                                tab.loading = false;
                                tab.title = error;
                                app.push_tab(id);
                            }
                        }
                    });
                });
            if spawn.is_err() {
                ACTIVE.fetch_sub(1, Ordering::Relaxed);
            }
        } else {
            let url = stream.url.clone();
            self.start_download(&url, &name, super::Transfer::Navigation(stream));
            if let Some(tab) = self.tab_mut(id) {
                tab.loading = false;
                if let Some(old) = tab.wv.as_ref().and_then(|wv| wv.inner().url())
                    && old.as_str() != "about:blank"
                    && old.as_str() != url
                {
                    tab.url = old.to_string();
                    self.push_tab(id);
                } else {
                    self.navigate(id, &format!("{}/downloads", crate::protocol::ORIGIN));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefers_encoded_disposition_and_confines_paths() {
        assert_eq!(
            suggested_name(
                "attachment;filename=a; filename*=UTF-8'ko'%ED%95%9C%EA%B8%80.mp4",
                ""
            ),
            "한글.mp4"
        );
        assert_eq!(
            suggested_name("attachment;filename=\"../test;file.zip\"", ""),
            "test;file.zip"
        );
        assert_eq!(
            suggested_name("attachment;filename*=UTF-8''..%2F..%5Cabc.pdf", ""),
            "abc.pdf"
        );
        assert_eq!(
            suggested_name("", "https://example.org/a%20b.txt?q=x"),
            "a b.txt"
        );
    }
}
