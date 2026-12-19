//! Keep Servo's session history projection for the back / forward popup.
//! Keep native traversal (including pushState) as long as the view survives.
//! A role change or a discard can only retain safe addresses and titles.
//! No WebViews, request bodies, scripts or form state survive in this list.

use std::sync::atomic::{AtomicI64, Ordering};

use serde_json::json;
use url::Url;

use super::{STATE, WebView};
use crate::app::App;
use crate::hooks::{Proxy, run};
use crate::protocol;

const MENU_SIZE: usize = 18;
const MAX_URL: usize = 4096;
static NEXT_ENTRY: AtomicI64 = AtomicI64::new(1);

#[derive(Clone, Default)]
struct Entry {
    url: String,
    title: String,
}

impl Entry {
    fn from_url(url: &Url) -> Self {
        // Do not truncate a URL into a *different*, still loadable address.
        let text = if url.as_str().len() > MAX_URL
            || !url.username().is_empty()
            || url.password().is_some()
            || matches!(url.scheme(), "data" | "blob")
        {
            format!("{}:…", url.scheme())
        } else {
            url.to_string()
        };
        Self { url: text, title: String::new() }
    }

    fn safe(&self, trusted: bool) -> bool {
        let Ok(url) = Url::parse(&self.url) else { return false };
        if !matches!(url.scheme(), "http" | "https")
            || self.url.len() > MAX_URL
            || url.as_str() != self.url
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return false;
        }
        if !protocol::is_reserved(&url) {
            return url.host().is_some();
        }
        // Only a host-created internal view can contribute a trusted page.
        // Viewers, privileged endpoints and transient inspector sessions cannot
        // be reconstructed from a URL.
        trusted
            && protocol::is_internal(&self.url)
            && protocol::is_page(url.path())
            && url.path() != "/inspect"
            && url.query().is_none()
    }
}

#[derive(Default)]
pub(crate) struct Retained {
    back: Vec<Entry>,
    forward: Vec<Entry>,
}

#[derive(Default)]
pub(super) struct History {
    entries: Vec<Entry>,
    current: usize,
    first_id: i64,
    offset: usize,
    retained: Retained,
    menu_owner: Option<(u64, u64)>,
}

impl History {
    fn update(&mut self, urls: Vec<Url>, current: usize) {
        if current >= urls.len() {
            *self = Self::default();
            return;
        }

        // A freshly restored view has exactly one native entry. A new
        // navigation in it branches off the restored chain, like pushState.
        if urls.len() > 1 {
            self.retained.forward.clear();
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
                    && (urls.get(absolute + 1) == Some(url) || (absolute > 0 && urls[absolute - 1] == *url))
                    && let Some(entry) = previous.as_deref_mut()
                    && entry.url != url.as_str()
                    && Url::parse(&entry.url).is_ok_and(|old| {
                        old.origin() == url.origin()
                            || old[..url::Position::AfterQuery] == url[..url::Position::AfterQuery]
                    })
                {
                    // A popstate handler can change the document title before
                    // Servo moves the cursor. Don't label an older address
                    // with the title of the page we just traversed to.
                    entry.title.clear();
                    return std::mem::take(entry);
                }
                let mut entry = Entry::from_url(url);
                if let Some(previous) = previous.filter(|previous| previous.url == entry.url) {
                    entry.title = std::mem::take(&mut previous.title);
                }
                entry
            })
            .collect();
        self.current = current - start;
        self.offset = start;
        self.rekey();
    }

    fn cursor(&self) -> usize {
        self.retained.back.len() + self.current
    }

    fn len(&self) -> usize {
        self.retained.back.len() + self.entries.len() + self.retained.forward.len()
    }

    fn rekey(&mut self) {
        self.menu_owner = None;
        self.first_id = NEXT_ENTRY.fetch_add(self.len().max(1) as i64, Ordering::Relaxed);
    }

    fn entry(&self, index: usize) -> Option<(&Entry, bool)> {
        if let Some(entry) = self.retained.back.get(index) {
            return Some((entry, false));
        }
        let local = index.checked_sub(self.retained.back.len())?;
        if let Some(entry) = self.entries.get(local) {
            return Some((entry, true));
        }
        self.retained.forward.get(local - self.entries.len()).map(|entry| (entry, false))
    }

    // Both sides are chronological. Only entries that are safe to load as
    // fresh top-level GETs can cross the boundary. Existing retained entries
    // were checked when leaving the view they originally belonged to.
    fn retain(&self, pivot: usize, forward: bool, trusted: bool) -> Retained {
        let copy = |i| {
            let (entry, native) = self.entry(i)?;
            entry.safe(!native || trusted).then(|| entry.clone())
        };
        let mut back: Vec<_> = (0..pivot).rev().filter_map(copy).take(MENU_SIZE).collect();
        back.reverse();
        let forward = if forward { (pivot + 1..self.len()).filter_map(copy).take(MENU_SIZE).collect() } else { vec![] };
        Retained { back, forward }
    }

    fn attach(&mut self, url: &str, retained: Retained) {
        // Provide a current row until Servo's initial history notification.
        if self.entries.is_empty()
            && let Ok(current) = Url::parse(url)
        {
            self.update(vec![current], 0);
        }
        self.retained = retained;
        self.rekey();
    }

    fn set_title(&mut self, title: &str) {
        if let Some(entry) = self.entries.get_mut(self.current) {
            entry.title = title.chars().take(512).collect();
        }
    }

    fn open_menu(&mut self, binding: (u64, u64)) -> String {
        self.rekey();
        self.menu_owner = Some(binding);
        self.menu()
    }

    fn choose(&mut self, binding: (u64, u64), id: i64) -> Option<i64> {
        // Late clicks from a previous popup must neither navigate nor consume
        // the selection for the currently visible one.
        if self.menu_owner != Some(binding) || self.traversal(id).is_none() {
            return None;
        }
        self.menu_owner = None;
        Some(id)
    }

    fn menu(&self) -> String {
        let current = self.cursor();
        let start = current.saturating_sub(MENU_SIZE);
        let end = self.len().min(current + MENU_SIZE + 1);
        let entries: Vec<_> = (start..end)
            .filter_map(|i| {
                let (entry, _) = self.entry(i)?;
                Some(json!({ "id": self.first_id + i as i64, "url": entry.url, "title": entry.title }))
            })
            .collect();
        json!({ "currentIndex": current - start, "entries": entries }).to_string()
    }

    fn traversal(&self, id: i64) -> Option<(bool, usize)> {
        let target = usize::try_from(id.checked_sub(self.first_id)?).ok()?;
        let current = self.cursor();
        if target >= self.len() || target == current || target.abs_diff(current) > MENU_SIZE {
            return None;
        }
        Some((target < current, target.abs_diff(current)))
    }

    fn destination(&self, id: i64, trusted: bool) -> Option<Destination> {
        let (back, steps) = self.traversal(id)?;
        let index = if back { self.cursor() - steps } else { self.cursor() + steps };
        let (entry, native) = self.entry(index)?;
        if native {
            return Some(Destination::Native(back, steps));
        }
        entry.safe(true).then(|| Destination::Reopen(entry.url.clone(), self.retain(index, true, trusted)))
    }
}

enum Destination {
    Native(bool, usize),
    Reopen(String, Retained),
}

/// Move the cursor onto a new URL, or keep both sides when only replacing
/// (e.g. discarding) the current view. Never persist this in profile storage.
pub(crate) fn retain_history(wv: &WebView, new_url: bool) -> Retained {
    STATE.with_borrow(|state| {
        let Some(s) = state.get(&wv.inner().id()) else { return Retained::default() };
        let h = &s.history;
        h.retain(h.cursor() + usize::from(new_url), !new_url, wv.privileged())
    })
}

pub(crate) fn attach_history(wv: &WebView, url: &str, retained: Retained) {
    STATE.with_borrow_mut(|views| {
        views.entry(wv.inner().id()).or_default().history.attach(url, retained);
    });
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
    let view = wv.inner();
    STATE.with_borrow(|views| {
        let retained = views.get(&view.id()).map(|s| &s.history.retained);
        (
            view.can_go_back() || retained.is_some_and(|r| !r.back.is_empty()),
            view.can_go_forward() || retained.is_some_and(|r| !r.forward.is_empty()),
        )
    })
}

fn owner(wv: &WebView) -> (u64, u64) {
    (wv.document_epoch(), wv.layer.visibility_epoch())
}

pub(crate) fn get_nav_history(
    wv: &WebView,
    proxy: &Proxy,
    f: impl FnOnce(&mut App, Result<String, String>) + Send + 'static,
) {
    let id = wv.inner().id();
    let binding = owner(wv);
    run(proxy, move |app| {
        if app.wins.is_empty() || !app.active_wv().is_some_and(|wv| wv.inner().id() == id && owner(wv) == binding) {
            return;
        }
        let menu = STATE.with_borrow_mut(|state| state.get_mut(&id).map(|s| s.history.open_menu(binding)));
        f(app, menu.ok_or_else(|| "Navigation history is unavailable".into()));
    });
}

pub(crate) fn history_step(wv: &WebView, back: bool, proxy: &Proxy) {
    if back && wv.inner().can_go_back() {
        wv.inner().go_back(1);
    } else if !back && wv.inner().can_go_forward() {
        wv.inner().go_forward(1);
    } else {
        navigate_entry(wv, proxy, |h| {
            let current = h.first_id + h.cursor() as i64;
            Some(current + if back { -1 } else { 1 })
        });
    }
}

pub(crate) fn nav_to_history_entry(wv: &WebView, entry_id: i64, proxy: &Proxy) {
    navigate_entry(wv, proxy, |h| h.choose(owner(wv), entry_id));
}

fn navigate_entry(wv: &WebView, proxy: &Proxy, request: impl FnOnce(&mut History) -> Option<i64>) {
    let id = wv.inner().id();
    let binding = owner(wv);
    let Some((revision, destination)) = STATE.with_borrow_mut(|state| {
        let h = &mut state.get_mut(&id)?.history;
        let entry_id = request(h)?;
        Some((h.first_id, h.destination(entry_id, wv.privileged())?))
    }) else {
        return;
    };
    match destination {
        Destination::Native(true, steps) => {
            wv.inner().go_back(steps);
        }
        Destination::Native(false, steps) => {
            wv.inner().go_forward(steps);
        }
        Destination::Reopen(url, retained) => run(proxy, move |app| {
            if !app.wins.is_empty()
                && app.active_wv().is_some_and(|wv| wv.inner().id() == id && owner(wv) == binding)
                && STATE.with_borrow(|views| views.get(&id).is_some_and(|s| s.history.first_id == revision))
            {
                app.navigate_with_history(app.active(), &url, Some(retained));
            }
        }),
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
        }
        assert_eq!(h.traversal(h.first_id + 2), Some((false, 1)));
        // The entire pipeline still has one shared URL when it becomes
        // inactive. Preserve its observed rows across a different document.
        h.set_title("Checkout");
        h.update(vec![Url::parse("https://example.org/checkout").unwrap(); 3], 2);
        let mut urls = vec![Url::parse("https://example.org/checkout").unwrap(); 3];
        urls.push(Url::parse("https://example.net/").unwrap());
        h.update(urls, 3);
        assert!(h.entries[1].title.is_empty());
        let copy = h.retain(h.cursor(), true, false);
        for (entry, name) in copy.back.iter().zip(steps) {
            assert!(entry.url.ends_with(name));
        }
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

    fn replaced(old: &History, trusted: bool, url: &str) -> History {
        let mut next = History::default();
        next.attach(url, old.retain(old.cursor() + 1, false, trusted));
        next
    }

    fn jump(old: &History, index: usize, trusted: bool) -> History {
        let Destination::Reopen(url, other) = old.destination(old.first_id + index as i64, trusted).unwrap() else {
            panic!("Expected a retained entry")
        };
        let mut next = History::default();
        next.attach(&url, other);
        next
    }

    #[test]
    fn across_roles_each_direction_uses_the_correct_current_row() {
        let mut h = History::default();
        h.attach("https://rub.invalid/newtab", Retained::default());
        h.set_title("New tab");
        h = replaced(&h, true, "https://example.org/");
        h.set_title("Example");
        h = replaced(&h, false, "https://rub.invalid/settings");
        assert_eq!(h.cursor(), 2);
        assert_eq!(h.retained.back[0].title, "New tab");
        assert_eq!(h.retained.back[1].title, "Example");
        let stale_id = h.first_id;
        h = jump(&h, 1, true);
        assert!(h.destination(stale_id, false).is_none());
        assert_eq!(h.entries[0].url, "https://example.org/");
        h = jump(&h, 0, false);
        assert_eq!(h.entries[0].url, "https://rub.invalid/newtab");
        assert_eq!(h.retained.forward.len(), 2);
        h = jump(&h, 2, true);
        assert_eq!(h.entries[0].url, "https://rub.invalid/settings");
        assert_eq!(h.retained.back.len(), 2);
    }

    #[test]
    fn discard_keeps_both_sides_and_a_fresh_navigation_clears_forward() {
        let h = history(7, 3);
        assert!(matches!(h.destination(h.first_id, false), Some(Destination::Native(true, 3))));
        let mut restored = History::default();
        restored.attach(&h.entries[3].url, h.retain(h.cursor(), true, false));
        assert_eq!(restored.cursor(), 3);
        assert_eq!(restored.retained.forward.len(), 3);
        assert_eq!(jump(&restored, 5, false).entries[0].url, h.entries[5].url);
        restored.update(vec![Url::parse(&h.entries[3].url).unwrap(), Url::parse("https://new.example/").unwrap()], 1);
        assert!(restored.retained.forward.is_empty());
        assert_eq!(restored.cursor(), 4);
        assert!(matches!(restored.destination(restored.first_id + 3, false), Some(Destination::Native(true, 1))));
    }

    #[test]
    fn retained_entries_cannot_load_untrusted_schemes_or_internal_endpoints() {
        for url in [
            "data:text/plain,secret",
            "javascript:alert(1)",
            "file:///tmp/x",
            "about:blank",
            "blob:https://example.org/x",
            "https://user:pass@example.org/",
            "https://rub.invalid./newtab",
            "http://rub.invalid/newtab",
            "https://rub.invalid:1234/settings",
            "https://rub.invalid/chrome",
            "https://rub.invalid/viewer?path=x",
            "https://rub.invalid/api/capture",
            "https://rub.invalid/inspect",
            "https://id.rub-extension.invalid/x",
        ] {
            let entry = Entry::from_url(&Url::parse(url).unwrap());
            assert!(!entry.safe(true), "{url}");
        }
        let internal = Entry::from_url(&Url::parse("https://rub.invalid/bookmarks").unwrap());
        assert!(!internal.safe(false));
        assert!(internal.safe(true));
        let long = Url::parse(&format!("https://example.org/{}", "a".repeat(MAX_URL))).unwrap();
        assert!(!Entry::from_url(&long).safe(true));
    }

    #[test]
    fn retained_history_is_bounded_across_replacements() {
        let mut h = history(70, 69);
        for i in 0..100 {
            h = replaced(&h, false, &format!("https://example.net/{i}"));
        }
        assert_eq!(h.cursor(), MENU_SIZE);
        assert_eq!(h.retained.back[0].url, "https://example.net/81");
        let oldest = jump(&h, 0, false);
        assert_eq!(oldest.retained.forward.len(), MENU_SIZE);
        assert_eq!(oldest.retained.forward.last().unwrap().url, "https://example.net/99");
    }

    #[test]
    fn menu_selection_is_single_use_and_bound_to_document_visibility_and_popup() {
        let mut h = history(5, 1);
        let binding = (10, 5);
        h.open_menu(binding);
        let stale_id = h.first_id;
        h.open_menu(binding);
        let id = h.first_id;
        assert_eq!(h.choose(binding, stale_id), None);
        assert_eq!(h.choose((10, 7), id), None);
        assert_eq!(h.choose((11, 5), id), None);
        assert_eq!(h.choose(binding, id), Some(id));
        assert_eq!(h.choose(binding, id), None);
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
