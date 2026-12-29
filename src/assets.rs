//! Файлы интерфейса вшиты в программу. Отдаются только оболочке, сайтам они недоступны.

use crate::store::Store;
use std::{borrow::Cow, cell::RefCell, rc::Rc};
use wry::http::{Request, Response};

pub const SCHEME: &str = "quadro";
#[cfg(windows)]
pub const ORIGIN: &str = "http://quadro.localhost";
#[cfg(not(windows))]
pub const ORIGIN: &str = "quadro://localhost";

macro_rules! ui {
    ($f:literal) => {
        Cow::Borrowed(include_bytes!(concat!("../ui/", $f)).as_slice())
    };
}

pub struct Shared {
    pub store: RefCell<Store>,
    pub ext_icons: RefCell<std::collections::HashMap<String, std::path::PathBuf>>,
}

thread_local! {
    // Движок вызывает обработчик в главном потоке, но требует Send: данные берём отсюда.
    static SHARED: RefCell<Option<Rc<Shared>>> = const { RefCell::new(None) };
}
pub fn share(s: &Rc<Shared>) {
    SHARED.with(|x| *x.borrow_mut() = Some(s.clone()));
}

pub fn serve(req: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let Some(shared) = SHARED.with(|s| s.borrow().clone()) else { return Response::new(Cow::Borrowed(&[][..])) };
    let path = req.uri().path().trim_start_matches('/').to_string();
    let (body, mime): (Cow<'static, [u8]>, &str) = match path.as_str() {
        "shell.html" => (ui!("shell.html"), "text/html"),
        "popup.html" => (ui!("popup.html"), "text/html"),
        "base.css" => (ui!("base.css"), "text/css"),
        "shell.css" => (ui!("shell.css"), "text/css"),
        "popup.css" => (ui!("popup.css"), "text/css"),
        "lib.js" => (ui!("lib.js"), "text/javascript"),
        "icons.js" => (ui!("icons.js"), "text/javascript"),
        "shell.js" => (ui!("shell.js"), "text/javascript"),
        "pages.js" => (ui!("pages.js"), "text/javascript"),
        "popup.js" => (ui!("popup.js"), "text/javascript"),
        "m500c" => (ui!("fonts/manrope-cyrillic-500-normal.woff2"), "font/woff2"),
        "m700c" => (ui!("fonts/manrope-cyrillic-700-normal.woff2"), "font/woff2"),
        "m800c" => (ui!("fonts/manrope-cyrillic-800-normal.woff2"), "font/woff2"),
        "m500l" => (ui!("fonts/manrope-latin-500-normal.woff2"), "font/woff2"),
        "m700l" => (ui!("fonts/manrope-latin-700-normal.woff2"), "font/woff2"),
        "m800l" => (ui!("fonts/manrope-latin-800-normal.woff2"), "font/woff2"),
        "u500c" => (ui!("fonts/unbounded-cyrillic-500-normal.woff2"), "font/woff2"),
        "u500l" => (ui!("fonts/unbounded-latin-500-normal.woff2"), "font/woff2"),
        p => {
            let hit = if let Some(h) = p.strip_prefix("fav/") {
                shared.store.borrow_mut().favicon(h).map(|b| (Cow::Owned(b), "image/png"))
            } else if let Some(id) = p.strip_prefix("exticon/") {
                let f = shared.ext_icons.borrow().get(id).cloned();
                f.and_then(|f| {
                    let m = if f.extension().is_some_and(|e| e == "svg") { "image/svg+xml" } else { "image/png" };
                    std::fs::read(f).ok().map(|b| (Cow::Owned(b), m))
                })
            } else {
                None
            };
            match hit {
                Some(h) => h,
                None => return Response::builder().status(404).body(Cow::Borrowed(&[][..])).unwrap(),
            }
        }
    };
    Response::builder()
        .header("Content-Type", mime)
        .header("Cache-Control", "no-cache")
        .header("Content-Security-Policy", "default-src 'self' quadro:; style-src 'self' 'unsafe-inline' quadro:; img-src 'self' data: quadro:; object-src 'none'; base-uri 'none'")
        .body(body)
        .unwrap()
}
