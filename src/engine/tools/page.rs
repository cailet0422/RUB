//! Save static HTML and inspect the current DOM as inert source text.

use std::io::Write;
use std::path::Path;

use serde_json::json;

use super::{STATE, WebView};
use crate::app::App;
use crate::hooks::run;
use crate::util;

const MAX_HTML: usize = 16 * 1024 * 1024;

impl App {
    pub(crate) fn save_page(&mut self) {
        if let Some(page) = self.tab(self.active())
            && let Some(query) = page.url.strip_prefix(crate::protocol::ORIGIN).and_then(|p| p.strip_prefix("/viewer?"))
            && let Some(file) = util::query_param(query, "path")
            && util::ext_of(&file) == "pdf" {
            self.save_pdf_original(Path::new(&file));
            return;
        }
        self.read_page(true);
    }

    fn save_pdf_original(&mut self, source: &Path) {
        let name = source.file_name().unwrap_or_default().to_string_lossy();
        let Some(mut path) = rfd::FileDialog::new()
            .set_directory(self.store.settings.download_dir())
            .set_file_name(name.as_ref())
            .add_filter("PDF", &["pdf"])
            .save_file() else { return };
        if path.extension().is_none() { path.set_extension("pdf"); }
        if !Format::Pdf.accepts(&path) { return; }
        let path = util::unique_path(path);
        let Ok(mut input) = std::fs::File::open(source) else { return };
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = (|| -> std::io::Result<()> {
                let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
                std::io::copy(&mut input, &mut file)?;
                file.flush()?;
                crate::downloads::mark_internet_file(file.path());
                file.persist_noclobber(&path)?;
                Ok(())
            })();
            run(&proxy, move |app| {
                if app.wins.is_empty() { return; }
                if result.is_ok() {
                    app.toast("dl_done", json!({"id":0, "name":path.file_name().unwrap_or_default().to_string_lossy(), "path":path}));
                } else {
                    app.toast("info", json!({"text":"save_page_failed"}));
                }
            });
        });
    }

    pub(crate) fn view_source(&mut self) {
        self.read_page(false);
    }

    fn read_page(&mut self, saving: bool) {
        self.hide_popups();
        let tab = self.active();
        let Some(page) = self.tab(tab) else { return };
        let Some(wv) = &page.wv else { return };
        let id = wv.inner().id();
        let epoch = wv.document_epoch();
        let title = page.title.clone();
        let url = page.url.clone();
        let proxy = self.proxy.clone();
        let script = format!("{}({saving}, {MAX_HTML})", include_str!("../page.js"));
        wv.evaluate_script_with_callback(&script, move |data| {
            let html = serde_json::from_str::<String>(&data).ok().filter(|s| !s.is_empty() && s.len() <= MAX_HTML);
            run(&proxy, move |app| {
                if app.wins.is_empty()
                    || app.active() != tab
                    || !app
                        .tab(tab)
                        .is_some_and(|t| t.url == url && t.wv.as_ref().is_some_and(|v| v.matches_document(id, epoch)))
                {
                    return;
                }
                let Some(html) = html else {
                    app.toast("info", json!({ "text": "save_page_failed" }));
                    return;
                };
                if saving {
                    app.save_document(&title, Format::Html, html.as_bytes());
                    return;
                }
                let new = app.new_tab(Some("about:blank"), true, Some(tab));
                let Some(view) = app.tab(new).and_then(|t| t.wv.as_ref()) else {
                    return;
                };
                let script = format!(
                    "{}({}, {})",
                    include_str!("../source.js"),
                    json!(html),
                    json!(format!("view-source: {title}"))
                );
                STATE.with(|state| state.borrow_mut().entry(view.inner().id()).or_default().source = Some(script));
            });
        });
    }

    pub(super) fn save_document(&mut self, title: &str, format: Format, bytes: &[u8]) {
        let name = util::sanitize_filename(if title.trim().is_empty() { "page" } else { title });
        let name = &name[..name.floor_char_boundary(240)];
        let (label, extensions) = format.filter();
        let mut dialog =
            rfd::FileDialog::new().set_file_name(format!("{name}.{}", extensions[0])).add_filter(label, extensions);
        let dir = self.store.settings.download_dir();
        if dir.is_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(mut path) = dialog.save_file() else { return };
        let result = format.save(&mut path, bytes);
        if result.is_ok() {
            let name = path.file_name().map(|s| s.to_string_lossy()).unwrap_or_default();
            self.toast("dl_done", json!({ "name": name, "path": path.to_string_lossy(), "id": 0 }));
        } else {
            self.toast("info", json!({ "text": "save_page_failed" }));
        }
    }
}

/// Called on load completion. Pending text belongs to this view alone and
/// never enters the session snapshot, network, or privileged UI origin.
pub(crate) fn show_pending_source(wv: &WebView) {
    let script = STATE.with(|state| state.borrow_mut().get_mut(&wv.inner().id())?.source.take());
    if let Some(script) = script
        && wv.inner().url().is_some_and(|url| url.as_str() == "about:blank")
    {
        wv.evaluate_script(&script);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Format {
    Html,
    Pdf,
}

impl Format {
    fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Html => ("HTML (*.html)", &["html", "htm"]),
            Self::Pdf => ("PDF (*.pdf)", &["pdf"]),
        }
    }

    fn accepts(self, path: &Path) -> bool {
        path.extension().is_some_and(|ext| self.filter().1.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
    }

    fn save(self, path: &mut std::path::PathBuf, bytes: &[u8]) -> std::io::Result<()> {
        // When the user omits the suffix, the dialog didn't confirm overwriting
        // the final file. A failed write must also leave any old file intact.
        let append_extension = path.extension().is_none();
        if append_extension {
            path.set_extension(self.filter().1[0]);
        }
        if !self.accepts(path) {
            return Err(std::io::Error::other("Unexpected document format"));
        }
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        file.write_all(bytes)?;
        if append_extension {
            file.persist_noclobber(path)?;
        } else {
            file.persist(path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_use_their_real_format() {
        assert!(Format::Html.accepts(Path::new("페이지.HTML")));
        assert!(Format::Html.accepts(Path::new("page.htm")));
        assert!(!Format::Html.accepts(Path::new("page.mhtml")));
        assert!(!Format::Html.accepts(Path::new("page.html.exe")));
        assert!(Format::Pdf.accepts(Path::new("page.PDF")));
        assert!(!Format::Pdf.accepts(Path::new("page.html")));
    }

    #[test]
    fn appending_default_extension_never_overwrites_an_unconfirmed_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.pdf");
        std::fs::write(&path, "old").unwrap();
        assert!(Format::Pdf.save(&mut dir.path().join("report"), b"new").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        Format::Pdf.save(&mut path.clone(), b"new").unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"new");
    }
}
