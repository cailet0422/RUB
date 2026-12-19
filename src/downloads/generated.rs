//! Save user-clicked, page-generated files. No content IPC command can supply
//! a payload, choose a directory or bypass the native gesture check.

use net::filemanager_thread::MemoryDownload;
use script::link_download::{LinkDownload, Source};
use serde_json::json;

use super::Transfer;
use crate::hooks::{Proxy, run};
use crate::util;

fn suggested_name(value: &str) -> String {
    let component = value.rsplit(['/', '\\']).next().unwrap_or_default();
    util::sanitize_filename(component)
}

pub(crate) fn register_generated_downloads(proxy: Proxy) {
    script::link_download::set_receiver(
        move |LinkDownload {
                  view,
                  page,
                  name,
                  source,
              }| {
            if !crate::app::is_web(page.as_str()) {
                return;
            }
            // Borrow immutable bytes before the click task ends. Many sites
            // revoke their object URL in the very next task. No bytes are copied
            // on the script or browser thread.
            let payload = match source {
                Source::Blob(url) => MemoryDownload::open(&url).map(Transfer::Blob),
                Source::Data(data) => Some(Transfer::Data(data)),
                Source::Rejected => None,
            };
            run(&proxy, move |app| {
                let Some(tab) = app.tab(app.active()) else {
                    return;
                };
                if tab.url != page.as_str()
                    || !tab
                        .wv
                        .as_ref()
                        .is_some_and(|v| v.accepts_generated_download(view, &tab.url))
                {
                    return;
                }
                let name = suggested_name(&name);
                if let Some(body) = payload.filter(|_| app.dl_pause.len() < 12) {
                    app.start_download("", &name, body);
                } else {
                    app.toast("dl_failed", json!({ "name": name }));
                }
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::suggested_name;

    #[test]
    fn generated_names_are_single_components_on_both_platforms() {
        assert_eq!(suggested_name("../../first/file.txt"), "file.txt");
        assert_eq!(suggested_name(r"C:\Users\someone\CON.txt"), "_CON.txt");
        assert_eq!(suggested_name("a:b.htm"), "a_b.htm");
        assert_eq!(suggested_name(".."), "download");
        assert_eq!(suggested_name(""), "download");
    }
}
