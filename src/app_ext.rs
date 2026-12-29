//! Управление расширениями и вызовы chrome.* (для среды на WebKit).

use crate::{
    app::{next_id, App, Ev, From_, ReadyExt, TabSpec, Win},
    ext::{self, Extension, Source},
    plat, store,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event_loop::EventLoopWindowTarget,
};
use wry::{Rect, WebView};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { position: LogicalPosition::new(x, y).into(), size: LogicalSize::new(w, h).into() }
}

impl App {
    fn ext_root(&self) -> std::path::PathBuf {
        self.store.get().dir.join("extensions")
    }

    pub fn load_exts(&mut self) {
        let root = self.ext_root();
        let _ = std::fs::create_dir_all(&root);
        let list: Vec<Extension> = std::fs::read(root.join("list.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        self.exts = list
            .into_iter()
            .filter_map(|e| {
                let mut n = Extension::load(&e.dir, &e.id).map_err(|err| eprintln!("quadro: {}: {err}", e.name)).ok()?;
                n.enabled = e.enabled;
                Some(n)
            })
            .collect();
        // Недоустановленное и старые версии.
        for d in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            if d.path().is_dir() && !self.exts.iter().any(|e| e.dir == d.path()) {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
        self.ext_changed();
    }

    fn ext_changed(&mut self) {
        store::save_json(&self.ext_root().join("list.json"), &self.exts);
        *self.shared.ext_icons.borrow_mut() = self.exts.iter().filter_map(|e| Some((e.id.clone(), e.icon()?))).collect();
        plat::ext_sync(&self.exts);
        if !plat::NATIVE_EXT {
            for w in self.wins.iter().filter(|w| !w.private) {
                for t in w.tabs.iter().filter(|t| t.ext.is_none()) {
                    if let Some(v) = &t.view {
                        plat::ext_attach(v, t.id, &self.exts, &self.factory.proxy);
                    }
                }
            }
            self.bgs.retain(|b| self.exts.iter().any(|e| e.enabled && e.id == b.0));
            for e in self.exts.iter().filter(|e| e.enabled && plat::has_background(e)) {
                if self.bgs.iter().any(|b| b.0 == e.id) {
                    continue;
                }
                let id = next_id();
                let url = plat::ext_url(&e.id, "_background.html");
                match plat::ext_page(&self.factory.ctx, &self.svc_host, e, &url, From_::Page(id), rect(0.0, 0.0, 10.0, 10.0), false, None, &self.factory.proxy) {
                    Ok(v) => self.bgs.push((e.id.clone(), id, v)),
                    Err(err) => eprintln!("quadro: {}: {err}", e.name),
                }
            }
        }
        self.mark_all();
        self.refresh_page("extensions");
    }

    pub fn ext_cmd(&mut self, _t: &EventLoopWindowTarget<Ev>, w: usize, a: &str, m: &Value) {
        let id = m["id"].as_str().unwrap_or("").to_string();
        match a {
            "store" => {
                if !ext::valid_id(&id) || self.ext_busy.is_some() {
                    return;
                }
                self.ext_busy = Some(id.clone());
                let (kind, root, p) = (m["store"].as_str().unwrap_or("chrome").to_string(), self.ext_root(), self.factory.proxy.clone());
                std::thread::spawn(move || {
                    let r = ext::fetch(&kind, &id).and_then(|b| ext::prepare(&Source::Bytes(b, Some(id)), &root)).map(ReadyExt);
                    let _ = p.send_event(Ev::ExtReady(r));
                });
            }
            "file" | "folder" => {
                let src = if a == "file" {
                    plat::pick_open("Выбери .crx или .zip", &["crx", "zip"])
                } else {
                    plat::pick_folder("Папка расширения с manifest.json")
                };
                let Some(p) = src else { return };
                let s = if a == "folder" { Ok(Source::Folder(p)) } else { std::fs::read(&p).map(|b| Source::Bytes(b, None)).map_err(|_| "Файл не открывается. Выбери другой".to_string()) };
                let r = s.and_then(|s| ext::prepare(&s, &self.ext_root())).map(ReadyExt);
                self.ext_ready(r);
            }
            "confirm" => {
                let Some(p) = self.pending_ext.take() else { return };
                self.commit_ext(p.ext);
                self.toast(w, "Расширение добавлено", false);
            }
            "cancel" => self.cancel_ext(),
            "toggle" => {
                let on = m["on"] == true;
                if let Some(e) = self.exts.iter_mut().find(|e| e.id == id) {
                    e.enabled = on;
                    if plat::NATIVE_EXT {
                        self.with_svc(|v| plat::ext_enable(v, &id, on));
                    }
                    self.ext_changed();
                }
            }
            "remove" => {
                if let Some(i) = self.exts.iter().position(|e| e.id == id) {
                    let e = self.exts.remove(i);
                    if plat::NATIVE_EXT {
                        self.with_svc(|v| plat::ext_remove(v, &id));
                    }
                    self.ext_changed();
                    self.ext_data.remove(&id);
                    let _ = std::fs::remove_file(self.ext_root().join(format!("{id}.data.json")));
                    let _ = std::fs::remove_dir_all(&e.dir);
                    self.toast(w, "Расширение удалено", false);
                }
            }
            "options" => {
                if let Some(o) = self.exts.iter().find(|e| e.id == id).and_then(|e| e.options()) {
                    self.new_tab(w, Some(&plat::ext_url(&id, &o)), true, None);
                }
            }
            "click" => {
                let Some(e) = self.exts.iter().find(|e| e.id == id && e.enabled) else { return };
                if self.wins[w].ext_popup.as_ref().is_some_and(|p| p.0 == id) {
                    return self.close_ext_popup(w);
                }
                if let Some(p) = e.popup() {
                    self.open_ext_popup(w, &id, &p, m["x"].as_f64().unwrap_or(0.0), m["y"].as_f64().unwrap_or(0.0));
                } else if plat::NATIVE_EXT {
                    self.toast(w, "У этого расширения нет своего окна. Оно работает само", false);
                } else {
                    let tab = self.tab_json(w, self.wins[w].active, true);
                    self.ext_broadcast(&id, None, "action", &tab);
                }
            }
            _ => {}
        }
    }

    pub fn ext_ready(&mut self, r: Result<ReadyExt, String>) {
        self.ext_busy = None;
        self.mark_all();
        let w = self.wins.iter().rposition(|w| !w.private).unwrap_or(0);
        if self.wins.is_empty() {
            return;
        }
        match r {
            Ok(ReadyExt(p)) => {
                self.cancel_ext();
                let d = json!({"name": p.ext.name, "version": p.ext.version, "description": p.ext.description, "warnings": p.warnings, "update": self.exts.iter().any(|e| e.id == p.ext.id)});
                self.pending_ext = Some(p);
                self.open_popup(w, "extinstall", 0.0, 0.0, 440.0, "center", d);
            }
            Err(e) => self.toast(w, &e, true),
        }
    }

    pub fn cancel_ext(&mut self) {
        if let Some(p) = self.pending_ext.take() {
            let _ = std::fs::remove_dir_all(p.ext.dir);
        }
    }

    fn commit_ext(&mut self, e: Extension) {
        let dir = self.ext_root().join(format!("{}-{}", e.id, store::now()));
        if std::fs::rename(&e.dir, &dir).is_err() {
            return;
        }
        let Ok(e) = Extension::load(&dir, &e.id) else { return };
        // Новая версия заменяет старую, данные остаются.
        self.bgs.retain(|b| b.0 != e.id);
        self.exts.retain(|x| {
            if x.id == e.id {
                let _ = std::fs::remove_dir_all(&x.dir);
            }
            x.id != e.id
        });
        self.exts.push(e.clone());
        if plat::NATIVE_EXT {
            let p = self.factory.proxy.clone();
            self.with_svc(|v| plat::ext_install(v, &e, &p));
        }
        self.ext_changed();
        self.ext_broadcast(&e.id, None, "installed", &json!({"reason": "install"}));
    }

    /// WebView2 ответил на установку: берём настоящий ID.
    pub fn ext_native_result(&mut self, old: &str, new: Result<String, String>) {
        let Some(i) = self.exts.iter().position(|e| e.id == old) else { return };
        match new {
            Ok(id) => self.exts[i].id = id,
            Err(e) => {
                let x = self.exts.remove(i);
                let _ = std::fs::remove_dir_all(&x.dir);
                let w = self.wins.len() - 1;
                self.toast(w, &format!("«{}» не установилось: {e}", x.name), true);
            }
        }
        self.ext_changed();
    }

    pub fn build_ext_tab(&mut self, w: usize, id: &str, url: &str, tab: u64, bounds: Rect) -> Result<WebView, String> {
        if plat::NATIVE_EXT {
            let spec = TabSpec { id: tab, win: self.wins[w].id, private: false, url: Some(url), bounds, focus: false };
            return self.factory.build_tab(&self.wins[w].host, spec, None).map_err(|e| e.to_string());
        }
        let e = self.exts.iter().find(|e| e.id == id && e.enabled).filter(|_| !self.wins[w].private).ok_or("расширение выключено")?;
        plat::ext_page(&self.factory.ctx, &self.wins[w].host, e, url, From_::Tab(tab), bounds, false, Some(tab), &self.factory.proxy).map_err(|e| e.to_string())
    }

    fn open_ext_popup(&mut self, w: usize, id: &str, page: &str, x: f64, y: f64) {
        self.close_ext_popup(w);
        let (url, pid, win) = (plat::ext_url(id, page), next_id(), self.wins[w].id);
        let r = rect(x, y, 320.0, 120.0);
        let v = if plat::NATIVE_EXT {
            let spec = TabSpec { id: pid, win, private: false, url: Some(&url), bounds: r, focus: true };
            self.factory.build_tab(&self.wins[w].host, spec, None).map_err(|e| e.to_string())
        } else {
            let Some(e) = self.exts.iter().find(|e| e.id == id) else { return };
            plat::ext_page(&self.factory.ctx, &self.wins[w].host, e, &url, From_::Page(pid), r, true, None, &self.factory.proxy).map_err(|e| e.to_string())
        };
        match v {
            Ok(v) => {
                plat::set_visible(&v, true);
                plat::raise(&v);
                let _ = v.focus();
                plat::on_blur(&v, win, &self.factory.proxy);
                self.wins[w].ext_popup_at((x, y));
                self.wins[w].ext_popup = Some((id.into(), v, pid));
                self.measure_ext_popup(w);
            }
            Err(e) => {
                eprintln!("quadro: {e}");
                self.toast(w, "Окно расширения не открылось. Попробуй ещё раз", true);
            }
        }
    }

    /// Окно расширения подстраивается под своё содержимое.
    pub fn measure_ext_popup(&self, w: usize) {
        let (win, p) = (self.wins[w].id, self.factory.proxy.clone());
        if let Some((_, v, _)) = &self.wins[w].ext_popup {
            let js = "(()=>{const b=document.body,d=document.documentElement;if(!b)return [0,0,0];const o=d.style.width;d.style.width='max-content';const w=Math.max(b.scrollWidth,b.offsetWidth);d.style.width=o;return [w,Math.max(b.offsetHeight+(parseFloat(getComputedStyle(b).marginTop)||0)*2,d.offsetHeight),document.readyState==='complete'?1:0]})()";
            let _ = v.evaluate_script_with_callback(js, move |r| {
                let _ = p.send_event(Ev::ExtSize { win, size: r });
            });
        }
    }

    pub fn ext_popup_size(&mut self, win: u64, size: &str) {
        let Some(w) = self.wins.iter().position(|w| w.id == win) else { return };
        if let Ok(s) = serde_json::from_str::<Vec<f64>>(size) {
            self.wins[w].place_ext_popup(s[0], s[1]);
        }
    }

    pub fn close_ext_popup(&mut self, w: usize) {
        if let Some((_, v, pid)) = self.wins[w].ext_popup.take() {
            self.drop_ports(&From_::Page(pid));
            drop(v);
            self.mark_all();
        }
    }

    pub fn mark_all(&mut self) {
        for w in &mut self.wins {
            w.touch();
        }
    }

    // ───────────────────────── chrome.* ─────────────────────────

    fn ends(&self, ext: &str) -> Vec<From_> {
        let mut v: Vec<From_> = self.bgs.iter().filter(|b| b.0 == ext).map(|b| From_::Page(b.1)).collect();
        for w in &self.wins {
            v.extend(w.ext_popup.iter().filter(|p| p.0 == ext).map(|p| From_::Page(p.2)));
            v.extend(w.tabs.iter().filter(|t| t.ext.as_deref() == Some(ext)).map(|t| From_::Tab(t.id)));
        }
        v
    }

    fn ext_send(&self, ext: &str, to: &From_, kind: &str, data: &Value) {
        match to {
            From_::Page(id) => {
                let v = self.bgs.iter().find(|b| b.1 == *id).map(|b| &b.2).or_else(|| self.wins.iter().filter_map(|w| w.ext_popup.as_ref()).find(|p| p.2 == *id).map(|p| &p.1));
                if let Some(v) = v {
                    plat::ext_push(v, ext, true, kind, data);
                }
            }
            From_::Tab(id) => {
                if let Some(t) = self.find_tab(*id).map(|(w, i)| &self.wins[w].tabs[i]) {
                    if let Some(v) = &t.view {
                        plat::ext_push(v, ext, t.ext.is_some(), kind, data);
                    }
                }
            }
        }
    }

    fn ext_broadcast(&self, ext: &str, skip: Option<&From_>, kind: &str, data: &Value) {
        for e in self.ends(ext) {
            if Some(&e) != skip {
                self.ext_send(ext, &e, kind, data);
            }
        }
    }

    fn tab_json(&self, w: usize, i: usize, urls: bool) -> Value {
        let t = &self.wins[w].tabs[i];
        let mut v = json!({"id": t.id, "index": i, "windowId": self.wins[w].id, "active": i == self.wins[w].active, "highlighted": i == self.wins[w].active, "pinned": t.pinned, "incognito": false, "status": if t.is_loading() { "loading" } else { "complete" }});
        if urls {
            v["url"] = json!(t.shown_url());
            v["title"] = json!(t.title);
        }
        v
    }

    pub fn ext_tab_event(&self, w: usize, i: usize, status: &str) {
        if plat::NATIVE_EXT || self.wins[w].private {
            return;
        }
        let t = self.tab_json(w, i, true);
        for e in self.exts.iter().filter(|e| e.enabled && sees_urls(e)) {
            self.ext_broadcast(&e.id, None, "tabUpdated", &json!({"id": t["id"], "change": {"status": status, "url": t["url"]}, "tab": t}));
        }
    }

    fn drop_ports(&mut self, end: &From_) {
        let dead: Vec<String> = self.ports.iter().filter(|(_, (a, b))| a == end || b.contains(end)).map(|(k, _)| k.clone()).collect();
        for k in dead {
            if let Some((a, b)) = self.ports.remove(&k) {
                let ext = k.split(':').next().unwrap_or("").to_string();
                for e in std::iter::once(&a).chain(&b).filter(|e| *e != end) {
                    self.ext_send(&ext, e, "portClose", &json!({"pid": k}));
                }
            }
        }
    }

    fn data_of(&mut self, ext: &str) -> &mut Value {
        let f = self.ext_root().join(format!("{ext}.data.json"));
        self.ext_data.entry(ext.into()).or_insert_with(|| std::fs::read(f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({})))
    }

    pub fn ext_call(&mut self, ext: &str, from: From_, method: &str, a: Value, reply: u64) {
        let Some(e) = self.exts.iter().find(|e| e.id == ext && e.enabled).cloned() else { return plat::ext_reply(reply, &json!({"e": "Расширение выключено"})) };
        // Какую вкладку расширение видит, если не назвало её само.
        let current = |s: &Self| s.wins.iter().rposition(|w| !w.private).map(|w| (w, s.wins[w].active));
        let pick = |s: &Self, v: &Value| match v.as_u64() {
            Some(id) => s.find_tab(id).filter(|(w, _)| !s.wins[*w].private),
            None => current(s),
        };
        let urls = sees_urls(&e);
        let from_content = matches!(&from, From_::Tab(t) if self.find_tab(*t).is_some_and(|(w, i)| self.wins[w].tabs[i].ext.is_none()));
        // Скрипт на странице сайта может меньше, чем страницы самого расширения.
        if from_content && !(method.starts_with("storage.") || method.starts_with('_') || method.starts_with("runtime.")) {
            return plat::ext_reply(reply, &json!({"e": "Недоступно из скрипта страницы"}));
        }
        let ok = |v: Value| json!({"v": v});
        let r = match method {
            "storage.get" | "storage.set" | "storage.remove" | "storage.clear" => {
                let area = a[0].as_str().unwrap_or("local").to_string();
                let d = self.data_of(ext);
                if !d[&area].is_object() {
                    d[&area] = json!({});
                }
                let o = d[&area].as_object_mut().unwrap();
                let mut diff = serde_json::Map::new();
                let out = match method {
                    "storage.get" => match &a[1] {
                        Value::Null => json!(o),
                        Value::String(k) => json!(o.get(k).map(|v| HashMap::from([(k, v)])).unwrap_or_default()),
                        Value::Array(l) => json!(l.iter().filter_map(|k| Some((k.as_str()?, o.get(k.as_str()?)?))).collect::<HashMap<_, _>>()),
                        Value::Object(d) => json!(d.iter().map(|(k, v)| (k, o.get(k).unwrap_or(v))).collect::<HashMap<_, _>>()),
                        _ => json!({}),
                    },
                    "storage.set" => {
                        for (k, v) in a[1].as_object().into_iter().flatten() {
                            let old = o.insert(k.clone(), v.clone());
                            if old.as_ref() != Some(v) {
                                let mut c = json!({"newValue": v});
                                if let Some(x) = old {
                                    c["oldValue"] = x;
                                }
                                diff.insert(k.clone(), c);
                            }
                        }
                        Value::Null
                    }
                    "storage.remove" => {
                        let ks: Vec<&str> = a[1].as_str().into_iter().chain(a[1].as_array().into_iter().flatten().filter_map(|k| k.as_str())).collect();
                        for k in ks {
                            if let Some(x) = o.remove(k) {
                                diff.insert(k.into(), json!({"oldValue": x}));
                            }
                        }
                        Value::Null
                    }
                    _ => {
                        for (k, x) in std::mem::take(o) {
                            diff.insert(k, json!({"oldValue": x}));
                        }
                        Value::Null
                    }
                };
                if !diff.is_empty() {
                    let mut disk = self.data_of(ext).clone();
                    // session живёт только до закрытия браузера.
                    disk.as_object_mut().unwrap().remove("session");
                    store::save_json(&self.ext_root().join(format!("{ext}.data.json")), &disk);
                    let ev = json!({"area": area, "changes": diff});
                    self.ext_broadcast(ext, None, "storage", &ev);
                    for w in self.wins.iter().filter(|w| !w.private) {
                        for t in w.tabs.iter().filter(|t| t.ext.is_none() && t.view.is_some()) {
                            self.ext_send(ext, &From_::Tab(t.id), "storage", &ev);
                        }
                    }
                }
                ok(out)
            }
            "runtime.sendMessage" => {
                let to: Vec<From_> = self.ends(ext).into_iter().filter(|e| *e != from).collect();
                if to.is_empty() {
                    json!({"e": "Could not establish connection. Receiving end does not exist."})
                } else {
                    self.calls.insert(reply, to.len());
                    let d = json!({"mid": reply, "msg": a[0], "sender": self.sender(ext, &from, &a[1])});
                    for e in to {
                        self.ext_send(ext, &e, "msg", &d);
                    }
                    return;
                }
            }
            "tabs.sendMessage" => match pick(self, &a[0]) {
                Some((w, i)) if self.wins[w].tabs[i].view.is_some() => {
                    self.calls.insert(reply, 1);
                    let d = json!({"mid": reply, "msg": a[1], "sender": self.sender(ext, &from, &Value::Null)});
                    self.ext_send(ext, &From_::Tab(self.wins[w].tabs[i].id), "msg", &d);
                    return;
                }
                _ => json!({"e": "Could not establish connection. Receiving end does not exist."}),
            },
            "_reply" => {
                let mid = a[0].as_u64().unwrap_or(0);
                if a[1] == true {
                    if self.calls.remove(&mid).is_some() {
                        plat::ext_reply(mid, &ok(a[2].clone()));
                    }
                } else if let Some(n) = self.calls.get_mut(&mid) {
                    *n -= 1;
                    if *n == 0 {
                        self.calls.remove(&mid);
                        plat::ext_reply(mid, &json!({"v": null}));
                    }
                }
                ok(Value::Null)
            }
            "_connect" => {
                let pid = format!("{ext}:{}", a[0].as_str().unwrap_or(""));
                let to = match a[2].as_u64() {
                    Some(t) => vec![From_::Tab(t)],
                    None => self.ends(ext).into_iter().filter(|e| *e != from).collect(),
                };
                let d = json!({"pid": pid, "name": a[1], "sender": self.sender(ext, &from, &a[3])});
                for e in &to {
                    self.ext_send(ext, e, "connect", &d);
                }
                self.ports.insert(pid, (from, to));
                ok(Value::Null)
            }
            "_port" | "_portClose" => {
                let pid = a[0].as_str().unwrap_or("").to_string();
                if let Some((x, y)) = self.ports.get(&pid).filter(|_| pid.starts_with(ext)).cloned() {
                    let to = if x == from { y } else { vec![x] };
                    for e in to {
                        self.ext_send(ext, &e, if method == "_port" { "port" } else { "portClose" }, &json!({"pid": pid, "msg": a[1]}));
                    }
                    if method == "_portClose" {
                        self.ports.remove(&pid);
                    }
                }
                ok(Value::Null)
            }
            "_sized" => {
                if let Some(w) = self.wins.iter().position(|w| w.ext_popup.as_ref().is_some_and(|p| From_::Page(p.2) == from)) {
                    self.measure_ext_popup(w);
                }
                ok(Value::Null)
            }
            "_close" => {
                if let Some(w) = self.wins.iter().position(|w| w.ext_popup.as_ref().is_some_and(|p| From_::Page(p.2) == from)) {
                    self.close_ext_popup(w);
                }
                ok(Value::Null)
            }
            "runtime.openOptionsPage" => {
                if let (Some(o), Some((w, _))) = (e.options(), current(self)) {
                    self.new_tab(w, Some(&plat::ext_url(ext, &o)), true, None);
                }
                ok(Value::Null)
            }
            "tabs.query" => {
                let q = &a[0];
                let cur = current(self).map(|c| c.0);
                let mut out = vec![];
                for (w, win) in self.wins.iter().enumerate().filter(|(_, w)| !w.private) {
                    for i in 0..win.tabs.len() {
                        let t = self.tab_json(w, i, urls);
                        let same = |k: &str| q[k].is_null() || q[k] == t[k];
                        let here = (q["currentWindow"] != true && q["lastFocusedWindow"] != true) || cur == Some(w);
                        if here && same("active") && same("pinned") && same("windowId") && same("index") && same("status") {
                            out.push(t);
                        }
                    }
                }
                // Фильтр по url проверяет сама среда: там уже есть разбор шаблонов.
                ok(json!(out))
            }
            "tabs.get" | "tabs.getCurrent" => {
                let at = if method == "tabs.getCurrent" {
                    match &from {
                        From_::Tab(t) => self.find_tab(*t),
                        _ => None,
                    }
                } else {
                    pick(self, &a[0])
                };
                ok(at.map(|(w, i)| self.tab_json(w, i, urls)).unwrap_or(Value::Null))
            }
            "tabs.create" => match current(self) {
                Some((w, _)) => {
                    let u = a[0]["url"].as_str().map(|u| if u.contains("://") { u.to_string() } else { plat::ext_url(ext, u.trim_start_matches('/')) });
                    if u.as_ref().is_some_and(|u| !(u.starts_with("http") || u.starts_with(&plat::ext_url(ext, "")))) {
                        json!({"e": "Этот адрес открыть нельзя"})
                    } else {
                        let id = self.new_tab(w, u.as_deref(), a[0]["active"] != false, None);
                        let (w, i) = self.find_tab(id).unwrap();
                        ok(self.tab_json(w, i, true))
                    }
                }
                None => json!({"e": "Нет открытых окон"}),
            },
            "tabs.update" => match pick(self, &a[0]) {
                Some((w, i)) => {
                    if let Some(u) = a[1]["url"].as_str().filter(|u| u.starts_with("http")) {
                        self.go(w, i, u);
                    }
                    if a[1]["active"] == true {
                        self.select(w, i);
                    }
                    ok(self.tab_json(w, i, urls))
                }
                None => json!({"e": "No tab with id"}),
            },
            "tabs.remove" => {
                let ids: Vec<u64> = a[0].as_u64().into_iter().chain(a[0].as_array().into_iter().flatten().filter_map(|x| x.as_u64())).collect();
                for id in ids {
                    if let Some((w, i)) = self.find_tab(id).filter(|(w, _)| !self.wins[*w].private) {
                        self.close_tab(w, i);
                    }
                }
                ok(Value::Null)
            }
            "tabs.reload" => {
                if let Some(v) = pick(self, &a[0]).and_then(|(w, i)| self.wins[w].tabs[i].view.as_ref()) {
                    plat::reload(v, false);
                }
                ok(Value::Null)
            }
            "exec" | "css" => match pick(self, &a[0]).map(|(w, i)| &self.wins[w].tabs[i]) {
                Some(t) if t.view.is_some() && t.ext.is_none() && allowed(&e, &t.url) => {
                    let mut src = String::new();
                    for f in a[1]["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str()) {
                        src += &e.file(f).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
                        src += "\n;\n";
                    }
                    let js = if method == "css" {
                        src += a[1]["css"].as_str().unwrap_or("");
                        format!("__quadro_rt.css({})", json!(src))
                    } else if let Some(c) = a[1]["code"].as_str() {
                        c.to_string()
                    } else if let Some(f) = a[1]["func"].as_str() {
                        format!("({f})(...{})", if a[1]["args"].is_array() { a[1]["args"].clone() } else { json!([]) })
                    } else {
                        src
                    };
                    plat::ext_exec(t.view.as_ref().unwrap(), ext, a[1]["world"] == "MAIN", &js, move |v| plat::ext_reply(reply, &json!({"v": [{"frameId": 0, "result": v}]})));
                    return;
                }
                _ => json!({"e": "Cannot access contents of the page"}),
            },
            "action.badge" => {
                if let Some(x) = self.exts.iter_mut().find(|x| x.id == ext) {
                    x.badge = a[0].as_str().unwrap_or("").chars().take(4).collect();
                }
                self.mark_all();
                ok(Value::Null)
            }
            _ => json!({"e": format!("{method} пока не поддерживается")}),
        };
        plat::ext_reply(reply, &r);
    }

    fn sender(&self, ext: &str, from: &From_, page: &Value) -> Value {
        let mut s = json!({"id": ext, "url": page["url"], "origin": page["origin"], "frameId": if page["top"] == false { 1 } else { 0 }});
        if let From_::Tab(t) = from {
            if let Some((w, i)) = self.find_tab(*t) {
                s["tab"] = self.tab_json(w, i, true);
            }
        }
        s
    }
}

fn sees_urls(e: &Extension) -> bool {
    e.manifest["permissions"].as_array().is_some_and(|p| p.iter().any(|x| x == "tabs" || x == "activeTab")) || !e.host_patterns().is_empty()
}

/// Есть ли у расширения доступ к этому адресу.
fn allowed(e: &Extension, url: &str) -> bool {
    if !url.starts_with("http") {
        return false;
    }
    if e.manifest["permissions"].as_array().is_some_and(|p| p.iter().any(|x| x == "activeTab")) {
        return true;
    }
    let Ok(u) = url::Url::parse(url) else { return false };
    let h = u.host_str().unwrap_or("");
    e.host_patterns().iter().any(|p| {
        if p == "<all_urls>" {
            return true;
        }
        let Some((s, rest)) = p.split_once("://") else { return false };
        let ph = rest.split('/').next().unwrap_or("");
        (s == "*" || s == u.scheme()) && (ph == "*" || ph == h || ph.strip_prefix("*.").is_some_and(|d| h == d || h.ends_with(&format!(".{d}"))))
    })
}

impl Win {
    pub fn touch(&mut self) {
        self.set_dirty();
    }
}
