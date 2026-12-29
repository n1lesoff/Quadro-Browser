//! Данные профиля: настройки, история, закладки, загрузки, сессия.
//! Всё лежит в JSON, запись атомарная (временный файл + переименование).

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub theme: String,   // auto | dark | light
    /// Цветовая тема, см. theme.rs
    pub palette: String,
    pub engine: String,  // google | yandex | duckduckgo | bing
    pub startup: String, // newtab | restore
    pub download_dir: String,
    pub ask_download: bool,
    pub shield: bool,
    pub shield_off: Vec<String>,
    pub custom_block: Vec<String>,
    pub bookmarks_bar: bool,
    pub passwords: bool,
    /// Скачивать новые версии и ставить их при закрытии браузера.
    pub auto_update: bool,
    pub zoom: BTreeMap<String, f64>,
    /// origin -> вид -> разрешено
    pub perms: BTreeMap<String, BTreeMap<String, bool>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            palette: "quadro".into(),
            engine: "google".into(),
            startup: "newtab".into(),
            download_dir: dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            ask_download: false,
            shield: true,
            shield_off: vec![],
            custom_block: vec![],
            bookmarks_bar: false,
            passwords: true,
            auto_update: true,
            zoom: BTreeMap::new(),
            perms: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub time: u64,
    #[serde(default = "one")]
    pub count: u32,
}
fn one() -> u32 {
    1
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Bookmark {
    pub id: u64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub folder: String,
    pub time: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Download {
    pub id: u64,
    pub url: String,
    pub path: String,
    pub received: u64,
    pub total: u64,
    pub state: String, // active | paused | done | failed | canceled
    pub time: u64,
    #[serde(skip)]
    pub speed: f64,
    #[serde(skip)]
    pub mark: (u64, u64),
    #[serde(skip)]
    pub private: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
}
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SavedWindow {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    #[serde(default)]
    pub size: (f64, f64),
    #[serde(default)]
    pub max: bool,
}

const HISTORY_CAP: usize = 20_000;

pub struct Store {
    pub dir: PathBuf,
    pub settings: Settings,
    /// Новые записи в конце.
    pub history: Vec<Visit>,
    pub bookmarks: Vec<Bookmark>,
    pub downloads: Vec<Download>,
    pub session: Vec<SavedWindow>,
    pub favicons: HashMap<String, Vec<u8>>,
    dirty: [bool; 5],
}

#[derive(Clone, Copy)]
pub enum Part {
    Settings,
    History,
    Bookmarks,
    Downloads,
    Session,
}

fn load<T: DeserializeOwned + Default>(p: &Path) -> T {
    match fs::read(p) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
            // Не затираем повреждённый файл молча: откладываем копию.
            eprintln!("quadro: {} повреждён: {e}", p.display());
            let _ = fs::rename(p, p.with_extension("broken.json"));
            T::default()
        }),
        Err(_) => T::default(),
    }
}

pub fn save_json<T: Serialize + ?Sized>(p: &Path, v: &T) {
    let tmp = p.with_extension("tmp");
    let r = serde_json::to_vec(v)
        .map_err(std::io::Error::other)
        .and_then(|b| fs::write(&tmp, b))
        .and_then(|_| fs::rename(&tmp, p));
    if let Err(e) = r {
        eprintln!("quadro: не удалось сохранить {}: {e}", p.display());
    }
}

impl Store {
    pub fn open(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(dir.join("favicons"));
        let mut downloads: Vec<Download> = load(&dir.join("downloads.json"));
        for d in &mut downloads {
            if d.state == "active" || d.state == "paused" {
                d.state = "failed".into();
            }
        }
        Self {
            settings: load(&dir.join("settings.json")),
            history: load(&dir.join("history.json")),
            bookmarks: load(&dir.join("bookmarks.json")),
            session: load(&dir.join("session.json")),
            favicons: HashMap::new(),
            downloads,
            dirty: [false; 5],
            dir,
        }
    }

    pub fn touch(&mut self, p: Part) {
        self.dirty[p as usize] = true;
    }

    pub fn flush(&mut self) {
        let d = std::mem::take(&mut self.dirty);
        let f = |n: &str| self.dir.join(n);
        if d[0] {
            save_json(&f("settings.json"), &self.settings);
        }
        if d[1] {
            save_json(&f("history.json"), &self.history);
        }
        if d[2] {
            save_json(&f("bookmarks.json"), &self.bookmarks);
        }
        if d[3] {
            let keep: Vec<_> = self.downloads.iter().filter(|d| !d.private).collect();
            save_json(&f("downloads.json"), &keep);
        }
        if d[4] {
            save_json(&f("session.json"), &self.session);
        }
    }

    pub fn visit(&mut self, url: &str, title: &str) {
        if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() > 4096 {
            return;
        }
        let mut count = 1;
        // Перезагрузка той же страницы не плодит записи.
        if let Some(last) = self.history.last_mut() {
            if last.url == url && now() - last.time < 30 * 60_000 {
                last.time = now();
                self.touch(Part::History);
                return;
            }
        }
        if let Some(prev) = self.history.iter().rev().find(|v| v.url == url) {
            count = prev.count + 1;
        }
        self.history.push(Visit { url: url.into(), title: title.into(), time: now(), count });
        if self.history.len() > HISTORY_CAP {
            let cut = self.history.len() - HISTORY_CAP;
            self.history.drain(..cut);
        }
        self.touch(Part::History);
    }

    pub fn retitle(&mut self, url: &str, title: &str) {
        if let Some(v) = self.history.iter_mut().rev().take(50).find(|v| v.url == url) {
            if v.title != title {
                v.title = title.into();
                self.touch(Part::History);
            }
        }
    }

    pub fn search_history(&self, q: &str, limit: usize) -> Vec<&Visit> {
        let q = q.to_lowercase();
        self.history
            .iter()
            .rev()
            .filter(|v| q.is_empty() || v.title.to_lowercase().contains(&q) || v.url.to_lowercase().contains(&q))
            .take(limit)
            .collect()
    }

    /// Частые сайты: по одному адресу на домен.
    pub fn top_sites(&self, n: usize) -> Vec<Visit> {
        let mut by: HashMap<String, (f64, Visit)> = HashMap::new();
        let t = now();
        for v in self.history.iter().rev().take(5000) {
            let Some(h) = crate::net::host(&v.url) else { continue };
            let age = (t.saturating_sub(v.time)) as f64 / 86_400_000.0;
            let score = 1.0 / (1.0 + age / 7.0);
            by.entry(h)
                .and_modify(|e| {
                    e.0 += score;
                    if v.count > e.1.count {
                        e.1 = v.clone();
                    }
                })
                .or_insert((score, v.clone()));
        }
        let mut all: Vec<_> = by.into_values().collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.into_iter().take(n).map(|x| x.1).collect()
    }

    pub fn suggest(&self, q: &str, n: usize) -> Vec<(String, String, &'static str)> {
        let ql = q.trim().to_lowercase();
        if ql.is_empty() {
            return vec![];
        }
        let words: Vec<&str> = ql.split_whitespace().collect();
        let mut out: HashMap<&str, (f64, String, &'static str)> = HashMap::new();
        let consider = |url: &'_ str, title: &str, base: f64, kind: &'static str| -> Option<f64> {
            let bare = url.split("://").nth(1).unwrap_or(url).trim_start_matches("www.").to_lowercase();
            let tl = title.to_lowercase();
            if !words.iter().all(|w| bare.contains(w) || tl.contains(w)) {
                return None;
            }
            let _ = kind;
            Some(base + if bare.starts_with(&ql) { 50.0 } else if tl.starts_with(&ql) { 10.0 } else { 0.0 })
        };
        for b in &self.bookmarks {
            if let Some(s) = consider(&b.url, &b.title, 20.0, "bookmark") {
                out.insert(&b.url, (s, b.title.clone(), "bookmark"));
            }
        }
        for v in self.history.iter().rev().take(8000) {
            if out.contains_key(v.url.as_str()) {
                continue;
            }
            if let Some(s) = consider(&v.url, &v.title, (v.count as f64).min(20.0), "history") {
                // Короткие адреса полезнее глубоких страниц.
                out.insert(&v.url, (s - v.url.len() as f64 / 40.0, v.title.clone(), "history"));
            }
        }
        let mut r: Vec<_> = out.into_iter().collect();
        r.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
        r.into_iter().take(n).map(|(u, (_, t, k))| (u.to_string(), t, k)).collect()
    }

    fn fav_file(&self, host: &str) -> PathBuf {
        let safe: String = host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
        self.dir.join("favicons").join(format!("{safe}.png"))
    }
    pub fn put_favicon(&mut self, host: &str, png: Vec<u8>, private: bool) {
        if !private {
            let _ = fs::write(self.fav_file(host), &png);
        }
        self.favicons.insert(host.into(), png);
    }
    pub fn favicon(&mut self, host: &str) -> Option<Vec<u8>> {
        if let Some(p) = self.favicons.get(host) {
            return Some(p.clone());
        }
        let b = fs::read(self.fav_file(host)).ok()?;
        self.favicons.insert(host.into(), b.clone());
        Some(b)
    }

    /// Экспорт в формат Netscape, его понимают все браузеры.
    pub fn export_bookmarks(&self) -> String {
        let mut s = String::from("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n");
        let mut folders: BTreeMap<&str, Vec<&Bookmark>> = BTreeMap::new();
        for b in &self.bookmarks {
            folders.entry(&b.folder).or_default().push(b);
        }
        for (f, list) in folders {
            if !f.is_empty() {
                s += &format!("  <DT><H3>{}</H3>\n  <DL><p>\n", esc(f));
            }
            for b in list {
                s += &format!("    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n", esc(&b.url), b.time / 1000, esc(&b.title));
            }
            if !f.is_empty() {
                s += "  </DL><p>\n";
            }
        }
        s + "</DL><p>\n"
    }

    pub fn import_bookmarks(&mut self, html: &str) -> usize {
        let mut n = 0;
        let mut stack: Vec<String> = vec![];
        let mut pending: Option<String> = None;
        let low = html.to_ascii_lowercase(); // длина в байтах сохраняется
        let mut i = 0;
        while let Some(p) = low[i..].find('<') {
            i += p;
            let Some(e) = low[i..].find('>') else { break };
            let (tag, end) = (&low[i + 1..i + e], i + e + 1);
            let text_to = |close: &str| low[end..].find(close).map(|x| unesc(&html[end..end + x]));
            if tag.starts_with("h3") {
                pending = text_to("</h3");
            } else if tag.starts_with("dl") {
                stack.push(pending.take().unwrap_or_default());
            } else if tag.starts_with("/dl") {
                stack.pop();
            } else if tag.starts_with("a ") {
                if let (Some(h), Some(title)) = (tag.find("href=\""), text_to("</a")) {
                    let hs = i + 1 + h + 6;
                    if let Some(q) = html[hs..].find('"') {
                        let url = unesc(&html[hs..hs + q]);
                        if (url.starts_with("http://") || url.starts_with("https://"))
                            && !self.bookmarks.iter().any(|b| b.url == url)
                        {
                            let folder = stack.iter().rev().find(|s| !s.is_empty()).cloned().unwrap_or_default();
                            let id = self.next_bookmark_id();
                            self.bookmarks.push(Bookmark { id, url, title, folder, time: now() });
                            n += 1;
                        }
                    }
                }
            }
            i = end;
        }
        if n > 0 {
            self.touch(Part::Bookmarks);
        }
        n
    }

    pub fn next_bookmark_id(&self) -> u64 {
        self.bookmarks.iter().map(|b| b.id).max().unwrap_or(0) + 1
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn unesc(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(n: &str) -> Store {
        let d = std::env::temp_dir().join(format!("quadro-test-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        Store::open(d)
    }

    #[test]
    fn bookmarks_roundtrip() {
        let mut s = tmp("bm");
        s.bookmarks.push(Bookmark { id: 1, url: "https://a.ru/?x=1&y=2".into(), title: "Привет <мир> & \"всё\"".into(), folder: "Работа".into(), time: 5000 });
        s.bookmarks.push(Bookmark { id: 2, url: "https://b.ru/".into(), title: "Б".into(), folder: "".into(), time: 5000 });
        let html = s.export_bookmarks();
        let mut t = tmp("bm2");
        assert_eq!(t.import_bookmarks(&html), 2);
        let a = t.bookmarks.iter().find(|b| b.folder == "Работа").unwrap();
        assert_eq!(a.title, "Привет <мир> & \"всё\"");
        assert_eq!(a.url, "https://a.ru/?x=1&y=2");
        assert_eq!(t.import_bookmarks(&html), 0);
    }

    #[test]
    fn history_and_suggest() {
        let mut s = tmp("h");
        s.visit("https://github.com/", "GitHub");
        s.visit("https://github.com/", "GitHub");
        s.visit("https://habr.com/ru/", "Хабр");
        s.visit("quadro://settings", "нет");
        assert_eq!(s.history.len(), 2);
        assert_eq!(s.suggest("git", 5)[0].0, "https://github.com/");
        assert_eq!(s.suggest("хабр", 5)[0].0, "https://habr.com/ru/");
        assert!(s.suggest("  ", 5).is_empty());
    }
}
