//! Only a one-shot, currently visible browser popup can authorize a package.
//! The requester and the prepared installation are both bound to the review.
use std::path::PathBuf;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::{ExtInfo, package_id, prepare, runtime, seal::Inventory};
use crate::app::App;
use crate::hooks::{Src, run};

struct Owner {
    win: u64,
    tab: u64,
    view: servo::WebViewId,
    document: u64,
    reply: Option<(Src, u64)>,
}

impl Owner {
    fn capture(app: &App, reply: Option<(Src, u64)>) -> Option<Self> {
        if app.env.private || app.wins.is_empty() {
            return None;
        }
        let wv = app.active_wv()?;
        Some(Self { win: app.cur_id(), tab: app.active(), view: wv.inner().id(), document: wv.document_epoch(), reply })
    }

    fn current(&self, app: &App) -> bool {
        !app.env.private
            && !app.wins.is_empty()
            && app.cur_id() == self.win
            && app.active() == self.tab
            && app.active_wv().is_some_and(|v| v.matches_document(self.view, self.document))
    }

    fn respond(self, app: &App, result: Value) {
        if let Some((src, rid)) = self.reply
            && app.src_wv(src).is_some_and(|v| v.matches_document(self.view, self.document))
        {
            app.respond(src, rid, result);
        }
    }
}

pub(crate) struct Review {
    owner: Owner,
    nonce: String,
    item: ExtInfo,
    inventory: Inventory,
    summary: Value,
    // A failed, rejected or superseded installation drops its staging folder.
    staging: Option<TempDir>,
}

impl Review {
    fn prepare(owner: Owner, mut item: ExtInfo, staging: Option<TempDir>, lang: &str) -> Result<Self, (Owner, String)> {
        let prepare = || -> Result<_, String> {
            if staging.is_some() {
                // The random package directory gives each install a fresh storage
                // origin, independent of unverified publisher IDs or keys.
                item.id = package_id(&item.dir);
            }
            let root: PathBuf = runtime::directory(&item).ok_or("Invalid package directory")?;
            let inventory = Inventory::scan(&root).ok_or("Invalid extension contents")?;
            let summary = runtime::review(&root, &mut item, &inventory, lang).ok_or("unsupported")?;
            let nonce = format!("{:016x}", getrandom::u64().map_err(|e| e.to_string())?);
            Ok((item, inventory, summary, nonce))
        };
        match prepare() {
            Ok((item, inventory, summary, nonce)) => Ok(Self { owner, item, inventory, summary, nonce, staging }),
            Err(err) => Err((owner, err)),
        }
    }

    fn conflicts(&self, app: &App) -> bool {
        let item = &self.item;
        let current = &app.store.exts.items;
        if self.staging.is_some() {
            current.iter().any(|old| {
                old.id == item.id
                    || old.dir == item.dir
                    || (!item.store_id.is_empty()
                        && old.source == item.source
                        && old.store_id.eq_ignore_ascii_case(&item.store_id))
            })
        } else {
            !current.iter().any(|old| old.id == item.id && old.dir == item.dir && old.installed == item.installed)
        }
    }

    fn cancel(self, app: &mut App) {
        self.owner.respond(app, json!({"ok": false, "error": "cancel"}));
        app.notify_store_tabs(&self.item.store_id, "error");
        app.push_extensions();
    }
}

impl App {
    pub(super) fn prepare_extension(&mut self, source: &str, value: &str, reply: Option<(Src, u64)>, store_id: String) {
        let Some(owner) = Owner::capture(self, reply) else { return };
        let language = self.store.settings.language.clone();
        let proxy = self.proxy.clone();
        let (source, value) = (source.to_string(), value.to_string());
        self.toast("info", json!({ "text": "ext_installing" }));
        self.notify_store_tabs(&store_id, "installing");
        std::thread::spawn(move || {
            let result = match prepare(&source, &value) {
                Ok((folder, info)) => Review::prepare(owner, info, Some(folder), &language),
                Err(e) => Err((owner, e)),
            };
            run(&proxy, move |app| app.offer_review(result, &store_id));
        });
    }

    pub(super) fn prepare_enable(&mut self, item: ExtInfo, reply: Option<(Src, u64)>) {
        let Some(owner) = Owner::capture(self, reply) else { return };
        let language = self.store.settings.language.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = Review::prepare(owner, item, None, &language);
            run(&proxy, move |app| app.offer_review(result, ""));
        });
    }

    fn offer_review(&mut self, result: Result<Review, (Owner, String)>, store_id: &str) {
        let review = match result {
            Ok(review) => review,
            Err((owner, err)) => {
                if owner.current(self) {
                    self.toast("info", json!({ "text": "ext_failed", "error": err }));
                }
                owner.respond(self, json!({ "ok": false, "error": err }));
                self.notify_store_tabs(store_id, "error");
                self.push_extensions();
                return;
            }
        };
        if !review.owner.current(self) || review.conflicts(self) || self.popup.review.is_some() {
            review.cancel(self);
            return;
        }
        self.hide_popups();
        let info = &review.item;
        let data = json!({
            "nonce": review.nonce, "id": info.id, "name": info.name, "version": info.version,
            "source": info.source, "storeId": info.store_id, "features": review.summary,
        });
        let (width, _) = self.size();
        let y = self.top_h() + 8.0;
        self.open_popup("ext_review", data, [0.0, y, width, y], "center", false);
        if self.popup.kind != "ext_review" || self.popup.wv.is_none() {
            review.cancel(self);
            return;
        }
        self.popup.review = Some(review);
    }

    pub(crate) fn cancel_extension_review(&mut self) {
        if let Some(review) = self.popup.review.take() {
            review.cancel(self);
        }
    }

    pub(crate) fn answer_extension_review(&mut self, m: &Value) {
        if !self.popup.visible
            || self.popup.kind != "ext_review"
            || m["seq"].as_u64() != Some(self.popup.seq)
            || !self.popup.review.as_ref().is_some_and(|review| m["nonce"].as_str() == Some(review.nonce.as_str()))
        {
            return;
        }
        // Keyboard activation is emitted only for a trusted keypress on the
        // focused confirmation button inside the immutable browser UI.
        let clicked = self.popup.wv.as_ref().and_then(|v| v.take_activation()) == Some(winit::event::MouseButton::Left);
        let Some(mut review) = self.popup.review.take() else { return };
        self.hide_popup();
        if m["accept"] != true
            || (!clicked && m["keyboard"] != true)
            || !review.owner.current(self)
            || review.conflicts(self)
            || review.inventory.save(&review.item.id).is_none()
        {
            review.cancel(self);
            return;
        }

        let installed = review.staging.is_some();
        let mut item = review.item;
        item.enabled = true;
        item.servo_approved = true;
        if let Some(folder) = review.staging.take() {
            let _ = folder.keep();
            self.store.exts.items.push(item.clone());
        } else if let Some(old) = self.store.exts.items.iter_mut().find(|e| e.id == item.id) {
            *old = item.clone();
        }
        self.store.save_exts();
        self.refresh_extensions(None);
        let active = self.ext_cache.iter().any(|e| e.id == item.id && e.enabled);
        review.owner.respond(self, json!({"ok": active, "name": item.name, "id": item.id}));
        if installed && active {
            self.toast("info", json!({ "text": "ext_installed", "name": item.name }));
            self.notify_store_tabs(&item.store_id, "installed");
        }
    }
}
