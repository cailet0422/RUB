//! Keep Servo's session history projection for the back / forward popup.
//! Navigation always traverses the real session, including same-document entries.

use std::sync::atomic::{AtomicI64, Ordering};

use serde_json::json;
use url::Url;

use super::{STATE, WebView};
use crate::app::App;
use crate::hooks::{Proxy, run};

const MENU_SIZE: usize = 18;
static NEXT_ENTRY: AtomicI64 = AtomicI64::new(1);

#[derive(Default)]
struct Entry {
    url: String,
    title: String,
}

#[derive(Default)]
pub(super) struct History {
    entries: Vec<Entry>,
    current: usize,
    first_id: i64,
    offset: usize,
}

impl History {
    fn update(&mut self, urls: Vec<Url>, current: usize) {
        if current >= urls.len() {
            *self = Self::default();
            return;
        }

        // Keep just the neighboring metadata the popup can show. Servo
        // retains the full list and is the sole authority for navigation.
        let start = current.saturating_sub(MENU_SIZE);
        let end = urls.len().min(current + MENU_SIZE + 1);
        let mut old = std::mem::take(&mut self.entries);
        self.entries = urls[start..end]
            .iter()
            .enumerate()
            .map(|(index, url)| {
                let absolute = start + index;
                let mut previous = absolute.checked_sub(self.offset).and_then(|i| old.get_mut(i));
                // Servo 0.9 represents all pushState entries of a pipeline
                // using the document's current URL. Keep an already observed
                // address for the other steps, without guessing cross-origin
                // entries or using menu text for the traversal itself.
                if absolute != current
                    && url == &urls[current]
                    && let Some(entry) = previous.as_deref_mut()
                    && entry.url != url.as_str()
                    && Url::parse(&entry.url).is_ok_and(|old| {
                        old.origin() == url.origin()
                            || old[..url::Position::AfterQuery] == url[..url::Position::AfterQuery]
                    })
                {
                    return std::mem::take(entry);
                }
                let url = if url.scheme() == "data" {
                    "data:…".to_owned()
                } else {
                    url.as_str().chars().take(4096).collect()
                };
                let title = previous
                    .filter(|previous| previous.url == url)
                    .map(|previous| std::mem::take(&mut previous.title))
                    .unwrap_or_default();
                Entry { url, title }
            })
            .collect();
        self.current = current - start;
        self.offset = start;
        // Give each revision a new range of IDs. A stale popup can never
        // target a different tab, or a new entry that reused the same index.
        self.first_id = NEXT_ENTRY.fetch_add(self.entries.len() as i64, Ordering::Relaxed);
    }

    fn set_title(&mut self, title: &str) {
        if let Some(entry) = self.entries.get_mut(self.current) {
            entry.title = title.chars().take(512).collect();
        }
    }

    fn menu(&self) -> String {
        let entries: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .map(|(offset, entry)| {
                json!({
                    "id": self.first_id + offset as i64,
                    "url": entry.url,
                    "title": entry.title,
                })
            })
            .collect();
        json!({ "currentIndex": self.current, "entries": entries }).to_string()
    }

    fn traversal(&self, id: i64) -> Option<(bool, usize)> {
        let target = usize::try_from(id.checked_sub(self.first_id)?).ok()?;
        if target >= self.entries.len() || target == self.current {
            return None;
        }
        Some((target < self.current, target.abs_diff(self.current)))
    }
}

pub(crate) fn history_changed(view: &servo::WebView, entries: Vec<Url>, current: usize) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let history = &mut state.entry(view.id()).or_default().history;
        history.update(entries, current);
    });
}

pub(crate) fn title_changed(view: &servo::WebView, title: &str) {
    STATE.with(|state| {
        state.borrow_mut().entry(view.id()).or_default().history.set_title(title);
    });
}

pub(crate) fn can_nav(wv: &WebView) -> (bool, bool) {
    (wv.inner().can_go_back(), wv.inner().can_go_forward())
}

pub(crate) fn get_nav_history(
    wv: &WebView,
    proxy: &Proxy,
    f: impl FnOnce(&mut App, Result<String, String>) + Send + 'static,
) {
    let id = wv.inner().id();
    run(proxy, move |app| {
        if app.wins.is_empty() || !app.active_wv().is_some_and(|wv| wv.inner().id() == id) {
            return;
        }
        let menu = STATE.with(|state| state.borrow().get(&id).map(|s| s.history.menu()));
        f(app, menu.ok_or_else(|| "Navigation history is unavailable".into()));
    });
}

pub(crate) fn nav_to_history_entry(wv: &WebView, entry_id: i64, _proxy: &Proxy) {
    let target = STATE.with(|state| state.borrow().get(&wv.inner().id())?.history.traversal(entry_id));
    match target {
        Some((true, steps)) => {
            wv.inner().go_back(steps);
        }
        Some((false, steps)) => {
            wv.inner().go_forward(steps);
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(size: usize, current: usize) -> History {
        let mut history = History::default();
        history.update((0..size).map(|i| Url::parse(&format!("https://example.org/#{i}")).unwrap()).collect(), current);
        history
    }

    #[test]
    fn long_menu_uses_absolute_ids_and_relative_current_index() {
        let h = history(60, 38);
        let menu: serde_json::Value = serde_json::from_str(&h.menu()).unwrap();
        assert_eq!(menu["currentIndex"], MENU_SIZE);
        let rows = menu["entries"].as_array().unwrap();
        assert_eq!(rows.len(), 2 * MENU_SIZE + 1);
        assert_eq!(rows[0]["url"], "https://example.org/#20");
        assert_eq!(h.traversal(rows[0]["id"].as_i64().unwrap()), Some((true, MENU_SIZE)));
        assert_eq!(h.traversal(rows[MENU_SIZE]["id"].as_i64().unwrap()), None);
        assert_eq!(h.traversal(rows.last().unwrap()["id"].as_i64().unwrap()), Some((false, MENU_SIZE)));
    }

    #[test]
    fn same_document_entries_keep_their_original_addresses_after_pushstate() {
        let mut h = History::default();
        let steps = ["start", "detail", "checkout"];
        for (i, path) in steps.iter().enumerate() {
            let url = Url::parse(&format!("https://example.org/{path}")).unwrap();
            h.update(vec![url; i + 1], i);
            h.set_title(path);
        }
        h.update(vec![Url::parse("https://example.org/detail").unwrap(); 3], 1);
        for (entry, name) in h.entries.iter().zip(steps) {
            assert!(entry.url.ends_with(name));
            assert_eq!(entry.title, name);
        }
        assert_eq!(h.traversal(h.first_id + 2), Some((false, 1)));
    }

    #[test]
    fn projection_is_bounded_and_keeps_titles_while_moving() {
        let mut h = history(200, 100);
        assert_eq!(h.entries.len(), 2 * MENU_SIZE + 1);
        h.set_title("Page 100");
        let mut urls: Vec<_> = (0..200).map(|i| Url::parse(&format!("https://example.org/#{i}")).unwrap()).collect();
        urls[101] = Url::parse("data:text/plain,private").unwrap();
        h.update(urls, 101);
        assert_eq!(h.entries[h.current - 1].title, "Page 100");
        assert_eq!(h.entries[h.current].url, "data:…");
        assert!(!h.menu().contains("private"));
    }

    #[test]
    fn stale_entries_cannot_traverse_after_navigation_or_tab_switch() {
        let mut h = history(4, 1);
        h.set_title("Original");
        let old = h.first_id;
        assert!(old > 0);
        assert_eq!(history(4, 1).traversal(old), None);
        let mut urls = h.entries.iter().map(|entry| Url::parse(&entry.url).unwrap()).collect::<Vec<_>>();
        urls[2] = Url::parse("https://example.org/new").unwrap();
        h.update(urls, 2);
        assert_eq!(h.entries[1].title, "Original");
        assert_eq!(h.traversal(old), None);
        assert_eq!(h.traversal(i64::MIN), None);
        assert_eq!(h.traversal(i64::MAX), None);
        assert_eq!(h.traversal(0), None);
    }
}
