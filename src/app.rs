//! Окна, вкладки и команды интерфейса.

use crate::{
    assets::{self, Shared},
    ext::{Extension, Pending},
    net::{self, Blocker},
    plat,
    store::{now, Bookmark, Download, Part, SavedTab, SavedWindow, Store},
};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::WindowEvent,
    event_loop::{EventLoop, EventLoopProxy, EventLoopWindowTarget},
    window::{Fullscreen, ResizeDirection, Window, WindowBuilder, WindowId},
};
use wry::{NewWindowFeatures, NewWindowResponse, Rect, WebView};

#[derive(Debug)]
pub enum Ev {
    Tick,
    Open { urls: Vec<String>, private: bool },
    /// Команда из оболочки (popup = из всплывающего окна).
    Ui { win: u64, popup: bool, msg: String },
    Key(u64, &'static str),
    Tab(u64, TabEv),
    /// Сайт открыл окно: готовый вид лежит в ADOPT.
    Adopt { opener: u64, id: u64 },
    OpenTab { opener: u64, url: String },
    Dl(DlEv),
    /// Загрузка ждёт, пока человек выберет место (Windows).
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    AskDl(u64),
    Found(u64, String),
    Vpn(crate::vpn::VpnEv),
    Update(crate::update::UpdEv),
    ExtReady(Result<ReadyExt, String>),
    ExtSize { win: u64, size: String },
    ExtBlur(u64),
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    ExtId { old: String, new: Result<String, String> },
    #[cfg_attr(windows, allow(dead_code))]
    ExtCall { ext: String, from: From_, method: String, args: Value, reply: u64 },
}
/// Обёртка, чтобы результат установки можно было передать из потока.
pub struct ReadyExt(pub Pending);
impl std::fmt::Debug for ReadyExt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ReadyExt({})", self.0.ext.id)
    }
}
/// Откуда пришёл вызов chrome.*
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(windows, allow(dead_code))]
pub enum From_ {
    Tab(u64),
    Page(u64),
}

#[derive(Debug)]
pub enum TabEv {
    Title(String),
    /// Адрес после фиксации перехода или внутри одностраничного сайта.
    Url(String),
    Start(String),
    Committed,
    Finished,
    Progress(f64),
    Favicon(Vec<u8>),
    Audio(bool),
    Fullscreen(bool),
    Perm { id: u64, origin: String, kind: &'static str },
    Fail { url: String, kind: &'static str },
    Close,
    /// Первый переход вкладки превратился в загрузку: показывать нечего.
    Aborted,
    Crash,
}
#[derive(Debug)]
pub enum DlEv {
    Start { id: u64, url: String, path: String, total: u64, private: bool },
    Progress { id: u64, received: u64, total: u64 },
    State { id: u64, state: &'static str },
}

thread_local! {
    static ADOPT: RefCell<HashMap<u64, WebView>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(1) };
}
pub fn next_id() -> u64 {
    NEXT.with(|n| {
        let v = n.get();
        n.set(v + 1);
        v
    })
}

pub const TABS_H: f64 = 48.0;
pub const BAR_H: f64 = 56.0;
pub const BOOK_H: f64 = 40.0;
pub const EDGE: f64 = 8.0;

/// Где показана внутренняя страница относительно сайта в той же вкладке.
#[derive(PartialEq, Clone, Copy)]
enum Pos {
    Before,
    After,
}

pub struct Tab {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub view: Option<WebView>,
    /// Вид открыт под расширение и ходит только по его страницам.
    pub ext: Option<String>,
    page: Option<String>,
    pos: Pos,
    under: Option<String>,
    error: Option<Value>,
    loading: bool,
    progress: f64,
    audio: bool,
    muted: bool,
    pub pinned: bool,
    fav: u64,
    fav_host: String,
    opener: Option<u64>,
    /// Вкладка из прошлой сессии: сайт загрузится при первом показе.
    lazy: Option<String>,
}

impl Tab {
    fn new(id: u64) -> Self {
        Self {
            id,
            url: "quadro://newtab".into(),
            title: String::new(),
            view: None,
            ext: None,
            page: Some("newtab".into()),
            pos: Pos::Before,
            under: Some("newtab".into()),
            error: None,
            loading: false,
            progress: 0.0,
            audio: false,
            muted: false,
            pinned: false,
            fav: 0,
            fav_host: String::new(),
            opener: None,
            lazy: None,
        }
    }
    fn site_shown(&self) -> bool {
        self.page.is_none() && self.error.is_none()
    }
    pub fn shown_url(&self) -> String {
        match (&self.page, &self.lazy) {
            (_, Some(u)) => u.clone(),
            (Some(p), _) => format!("quadro://{p}"),
            _ => self.url.clone(),
        }
    }
    fn shown_title(&self) -> String {
        if let (Some(p), None) = (&self.page, &self.lazy) {
            return match p.split('/').next().unwrap_or("") {
                "history" => "История",
                "bookmarks" => "Закладки",
                "downloads" => "Загрузки",
                "extensions" => "Расширения",
                "settings" => "Настройки",
                "vpn" => "VPN и прокси",
                _ => "Новая вкладка",
            }
            .into();
        }
        if self.title.is_empty() {
            net::host(&self.shown_url()).unwrap_or_else(|| self.shown_url())
        } else {
            self.title.clone()
        }
    }
}

impl Tab {
    pub fn is_loading(&self) -> bool {
        self.loading
    }
}

impl Win {
    pub fn set_dirty(&mut self) {
        self.dirty = true;
    }
    pub fn ext_popup_at(&mut self, at: (f64, f64)) {
        self.ext_at = at;
    }
    pub fn place_ext_popup(&self, w: f64, h: f64) {
        let Some((_, v, _)) = &self.ext_popup else { return };
        let s = self.window.inner_size().to_logical::<f64>(self.window.scale_factor());
        // Пределы те же, что в Chrome: 800 на 600.
        let (w, h) = (w.clamp(120.0, 800.0).min(s.width - 16.0), h.clamp(40.0, 600.0).min(s.height - self.ext_at.1 - 8.0));
        plat::set_bounds(v, rect((self.ext_at.0 - w).clamp(8.0, (s.width - w - 8.0).max(8.0)), self.ext_at.1, w, h));
        plat::frame_popup(v, &self.window);
    }
}

struct PermAsk {
    id: u64,
    tab: u64,
    origin: String,
    kind: &'static str,
}

pub struct Win {
    pub id: u64,
    window: Rc<Window>,
    pub host: plat::Host,
    shell: WebView,
    popup: WebView,
    popup_kind: Option<String>,
    popup_at: (f64, f64, f64, String),
    popup_closed: (String, u64),
    pub ext_popup: Option<(String, WebView, u64)>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub private: bool,
    ready: bool,
    html_full: bool,
    ext_at: (f64, f64),
    closed: Vec<(usize, SavedTab)>,
    perms: Vec<PermAsk>,
    find: String,
    dirty: bool,
}

/// Всё, что нужно для создания видов с сайтами. Доступно и из обработчиков движка.
pub struct Factory {
    pub proxy: EventLoopProxy<Ev>,
    pub ctx: plat::Ctx,
}

pub struct TabSpec<'a> {
    pub id: u64,
    pub win: u64,
    pub private: bool,
    pub url: Option<&'a str>,
    pub bounds: Rect,
    pub focus: bool,
}

impl Factory {
    pub fn build_tab(self: &Rc<Self>, host: &plat::Host, spec: TabSpec, opener: Option<&NewWindowFeatures>) -> wry::Result<WebView> {
        let (me, h, id, win, private, bounds) = (self.clone(), host.clone(), spec.id, spec.win, spec.private, spec.bounds);
        let (focus, url) = (spec.focus, spec.url);
        let v = self.ctx.build(host, bounds, false, private, opener, move |b| {
            let b = b
            .with_focused(focus)
            .with_devtools(true)
            .with_hotkeys_zoom(false)
            .with_back_forward_navigation_gestures(true)
            .with_autoplay(false)
            .with_background_color((255, 255, 255, 255))
            .with_download_started_handler(move |_, path| plat::choose_download_path(path))
            .with_new_window_req_handler(move |url, features| {
                if !plat::allow_new_window(&url) {
                    return NewWindowResponse::Deny;
                }
                let new = next_id();
                let spec = TabSpec { id: new, win, private, url: None, bounds, focus: false };
                match me.build_tab(&h, spec, Some(&features)) {
                    Ok(view) => {
                        let r = plat::created(&view);
                        ADOPT.with(|a| a.borrow_mut().insert(new, view));
                        let _ = me.proxy.send_event(Ev::Adopt { opener: id, id: new });
                        r
                    }
                    Err(_) => {
                        let _ = me.proxy.send_event(Ev::OpenTab { opener: id, url });
                        NewWindowResponse::Deny
                    }
                }
            });
            match url {
                Some(u) => b.with_url(u),
                None => b,
            }
        })?;
        plat::hook_tab(&v, id, win, private, &self.proxy);
        Ok(v)
    }
}

pub struct App {
    pub shared: Rc<Shared>,
    pub store: StoreRef,
    pub factory: Rc<Factory>,
    pub wins: Vec<Win>,
    pub vpn: crate::vpn::Vpn,
    update: crate::update::Updater,
    /// Установщик уже запущен, второй раз при выходе не нужен.
    updating: bool,
    pub exts: Vec<Extension>,
    pub ext_data: HashMap<String, Value>,
    pub pending_ext: Option<Pending>,
    pub ext_busy: Option<String>,
    pub quit: bool,
    /// Сообщения расширений, которые ждут ответа: id → сколько получателей ещё молчит.
    pub calls: HashMap<u64, usize>,
    pub ports: HashMap<String, (From_, Vec<From_>)>,
    pub bgs: Vec<(String, u64, WebView)>,
    svc_window: Rc<Window>,
    pub svc_host: plat::Host,
    svc_view: Option<WebView>,
    dark: bool,
    frozen: bool,
}

/// Короткий доступ к данным: `app.store.borrow()`.
#[derive(Clone)]
pub struct StoreRef(Rc<Shared>);
impl StoreRef {
    pub fn get(&self) -> std::cell::Ref<'_, Store> {
        self.0.store.borrow()
    }
    pub fn put(&self) -> std::cell::RefMut<'_, Store> {
        self.0.store.borrow_mut()
    }
    pub fn flush(&self) {
        self.put().flush()
    }
}

type Target = EventLoopWindowTarget<Ev>;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { position: LogicalPosition::new(x, y).into(), size: LogicalSize::new(w.max(1.0), h.max(1.0)).into() }
}

impl App {
    pub fn new(dir: PathBuf, proxy: EventLoopProxy<Ev>, el: &EventLoop<Ev>) -> Self {
        let shared = Rc::new(Shared { store: RefCell::new(Store::open(dir.clone())), ext_icons: RefCell::default() });
        assets::share(&shared);
        let svc_window = Rc::new(WindowBuilder::new().with_visible(false).with_title("Quadro").build(el).expect("служебное окно"));
        let svc_host = plat::make_host(&svc_window);
        let vpn = crate::vpn::Vpn::new(&dir, proxy.clone());
        let ctx = plat::Ctx::new(&dir, proxy.clone());
        ctx.set_proxy(vpn.gate_port());
        let mut app = Self {
            vpn,
            update: crate::update::Updater::new(&dir, proxy.clone()),
            updating: false,
            store: StoreRef(shared.clone()),
            shared,
            factory: Rc::new(Factory { ctx, proxy }),
            wins: vec![],
            exts: vec![],
            ext_data: HashMap::new(),
            pending_ext: None,
            ext_busy: None,
            quit: false,
            calls: HashMap::new(),
            ports: HashMap::new(),
            bgs: vec![],
            svc_window,
            svc_host,
            svc_view: None,
            dark: true,
            frozen: false,
        };
        app.apply_settings();
        app.load_exts();
        app
    }

    pub fn start(&mut self, t: &Target, urls: Vec<String>, private: bool, again: bool) {
        self.vpn.autostart();
        let restore = (again || self.store.get().settings.startup == "restore") && !private && urls.is_empty();
        let saved = self.store.get().session.clone();
        if restore && !saved.is_empty() {
            for w in saved {
                self.open_window(t, false, Some(w));
            }
        } else {
            self.open_window(t, private, saved.first().map(|w| SavedWindow { tabs: vec![], ..w.clone() }));
        }
        self.open_urls(urls);
    }

    fn open_urls(&mut self, urls: Vec<String>) {
        let w = self.wins.len() - 1;
        for u in urls {
            let engine = self.store.get().settings.engine.clone();
            let u = net::resolve(&u, &engine);
            // Пустая новая вкладка при запуске занимается первой ссылкой.
            if self.wins[w].tabs.len() == 1 && self.wins[w].tabs[0].page.as_deref() == Some("newtab") {
                self.go(w, 0, &u);
            } else {
                self.new_tab(w, Some(&u), true, None);
            }
        }
    }

    pub fn apply_settings(&mut self) {
        let s = self.store.get().settings.clone();
        self.dark = match s.theme.as_str() {
            "light" => false,
            "auto" => self.svc_window.theme() != tao::window::Theme::Light,
            _ => true,
        };
        plat::set_dark(self.dark);
        plat::set_palette(crate::theme::get(&s.palette));
        plat::set_downloads(&s.download_dir, s.ask_download);
        plat::set_blocker(Blocker::new(s.shield, &s.shield_off, &s.custom_block), &self.store.get().dir);
        for v in self.wins.iter().flat_map(|w| &w.tabs).filter_map(|t| t.view.as_ref()) {
            plat::tune_view(v, self.dark, s.passwords);
        }
        for w in 0..self.wins.len() {
            self.layout(w);
            self.wins[w].dirty = true;
        }
    }

    // ───────────────────────── окна ─────────────────────────

    fn open_window(&mut self, t: &Target, private: bool, saved: Option<SavedWindow>) -> usize {
        let id = next_id();
        let saved = saved.unwrap_or_default();
        let (w, h) = if saved.size.0 > 300.0 { saved.size } else { (1240.0, 800.0) };
        let window = Rc::new(
            plat::window_builder(
                WindowBuilder::new()
                    .with_title("Quadro")
                    .with_decorations(false)
                    .with_inner_size(LogicalSize::new(w, h))
                    .with_min_inner_size(LogicalSize::new(420.0, 360.0))
                    .with_maximized(saved.max)
                    .with_background_color((7, 10, 28, 255)),
            )
            .build(t)
            .expect("окно"),
        );
        let host = plat::make_host(&window);
        plat::hook_window_keys(&host, id, &self.factory.proxy);
        let make = |popup: bool| {
            let proxy = self.factory.proxy.clone();
            let page = if popup { "popup.html" } else { "shell.html" };
            let v = self
                .factory
                .ctx
                
                .build_ui(&host, rect(0.0, 0.0, if popup { 320.0 } else { w }, if popup { 200.0 } else { h }), !popup, assets::serve, move |b| {
                    let b = b
                        .with_focused(!popup)
                        .with_devtools(cfg!(debug_assertions))
                        .with_hotkeys_zoom(false)
                        // Оболочка никогда не уходит со своих страниц.
                        .with_navigation_handler(|u| u.starts_with(assets::ORIGIN))
                        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                        .with_ipc_handler(move |r| {
                            if r.uri().to_string().starts_with(assets::ORIGIN) {
                                let _ = proxy.send_event(Ev::Ui { win: id, popup, msg: r.into_body() });
                            }
                        })
                        .with_url(format!("{}/{page}", assets::ORIGIN));
                    if popup {
                        b.with_transparent(true)
                    } else {
                        b.with_background_color((7, 10, 28, 255))
                    }
                })
                .unwrap_or_else(|e| plat::fatal(&e.to_string()));
            plat::hook_keys(&v, id, &self.factory.proxy);
            v
        };
        let shell = make(false);
        let popup = make(true);
        let mut win = Win {
            id,
            window,
            host,
            shell,
            popup,
            popup_kind: None,
            popup_at: (0.0, 0.0, 0.0, String::new()),
            popup_closed: (String::new(), 0),
            ext_popup: None,
            tabs: vec![],
            active: 0,
            private,
            ready: false,
            html_full: false,
            ext_at: (0.0, 0.0),
            closed: vec![],
            perms: vec![],
            find: String::new(),
            dirty: true,
        };
        for s in &saved.tabs {
            let mut tab = Tab::new(next_id());
            if let Some(p) = s.url.strip_prefix("quadro://") {
                tab.page = Some(p.trim_end_matches('/').into());
            } else {
                tab.title = s.title.clone();
                tab.fav_host = net::host(&s.url).unwrap_or_default();
                tab.lazy = Some(s.url.clone());
            }
            tab.pinned = s.pinned;
            win.tabs.push(tab);
        }
        if win.tabs.is_empty() {
            win.tabs.push(Tab::new(next_id()));
        }
        win.active = saved.active.min(win.tabs.len() - 1);
        self.wins.push(win);
        let i = self.wins.len() - 1;
        self.select(i, self.wins[i].active);
        i
    }

    fn close_window(&mut self, w: usize) {
        self.save_session();
        let last_private = self.wins[w].private && self.wins.iter().filter(|x| x.private).count() == 1;
        if self.wins.iter().filter(|x| !x.private).count() == 1 && !self.wins[w].private {
            // Последнее обычное окно: запоминаем его таким, какое оно есть.
            self.frozen = true;
        }
        for p in std::mem::take(&mut self.wins[w].perms) {
            plat::perm_respond(p.id, false);
        }
        self.wins.remove(w);
        if last_private {
            self.factory.ctx.end_private();
            let mut s = self.store.put();
            s.downloads.retain(|d| !d.private || d.state == "active");
        }
        if self.wins.is_empty() {
            self.quit = true;
        }
    }

    pub fn on_window(&mut self, id: WindowId, e: WindowEvent) {
        let Some(w) = self.wins.iter().position(|w| w.window.id() == id) else { return };
        match e {
            WindowEvent::CloseRequested => self.close_window(w),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.close_popup(w, false);
                self.layout(w);
                self.wins[w].dirty = true;
            }
            WindowEvent::ThemeChanged(_) if self.store.get().settings.theme == "auto" => self.apply_settings(),
            _ => {}
        }
        self.push_all();
    }

    fn size(&self, w: usize) -> (f64, f64) {
        let win = &self.wins[w].window;
        let s = win.inner_size().to_logical::<f64>(win.scale_factor());
        (s.width, s.height)
    }

    fn view_rect(&self, w: usize) -> Rect {
        let (ww, wh) = self.size(w);
        if self.wins[w].html_full || self.wins[w].window.fullscreen().is_some() {
            return rect(0.0, 0.0, ww, wh);
        }
        let top = TABS_H + BAR_H + if self.store.get().settings.bookmarks_bar { BOOK_H } else { 0.0 };
        rect(EDGE, top, ww - EDGE * 2.0, wh - top - EDGE)
    }

    pub fn layout(&self, w: usize) {
        let (ww, wh) = self.size(w);
        let win = &self.wins[w];
        let full = win.html_full || win.window.fullscreen().is_some();
        plat::set_bounds(&win.shell, rect(0.0, 0.0, ww, wh));
        if let Some(v) = win.tabs.get(win.active).and_then(|t| t.view.as_ref()) {
            let r = self.view_rect(w);
            plat::set_bounds(v, r);
            plat::round(v, &win.window, if full { 0.0 } else { 14.0 }, win.private || self.dark, win.private);
        }
    }

    // ───────────────────────── вкладки ─────────────────────────

    pub fn find_tab(&self, id: u64) -> Option<(usize, usize)> {
        self.wins.iter().enumerate().find_map(|(w, x)| Some((w, x.tabs.iter().position(|t| t.id == id)?)))
    }
    fn win(&self, id: u64) -> Option<usize> {
        self.wins.iter().position(|w| w.id == id)
    }

    pub fn new_tab(&mut self, w: usize, url: Option<&str>, focus: bool, opener: Option<u64>) -> u64 {
        let id = next_id();
        let mut tab = Tab::new(id);
        tab.opener = opener;
        let at = self.insert_at(w, opener);
        self.wins[w].tabs.insert(at, tab);
        if at <= self.wins[w].active && self.wins[w].tabs.len() > 1 {
            self.wins[w].active += 1;
        }
        if let Some(u) = url {
            self.go(w, at, u);
        }
        if focus {
            self.select(w, at);
        }
        self.wins[w].dirty = true;
        id
    }

    /// Вкладка от ссылки встаёт рядом с той, где на ссылку нажали.
    fn insert_at(&self, w: usize, opener: Option<u64>) -> usize {
        let tabs = &self.wins[w].tabs;
        let Some(i) = opener.and_then(|o| tabs.iter().position(|t| t.id == o)) else { return tabs.len() };
        let mut j = i + 1;
        while j < tabs.len() && (tabs[j].opener == opener || tabs[j].pinned) {
            j += 1;
        }
        j
    }

    pub fn select(&mut self, w: usize, i: usize) {
        if self.wins[w].tabs.is_empty() {
            return;
        }
        let i = i.min(self.wins[w].tabs.len() - 1);
        if self.wins[w].active != i {
            self.close_popup(w, false);
            self.wins[w].html_full = false;
        }
        self.wins[w].active = i;
        if let Some(u) = self.wins[w].tabs[i].lazy.take() {
            self.go(w, i, &u);
        }
        self.show(w);
        self.next_perm(w);
    }

    /// Приводит видимость видов в соответствие с состоянием.
    fn show(&mut self, w: usize) {
        self.layout(w);
        let win = &mut self.wins[w];
        win.dirty = true;
        let a = win.active;
        let site = win.tabs[a].site_shown();
        if let (true, Some(v)) = (site, &win.tabs[a].view) {
            plat::set_visible(v, true);
        }
        for (i, t) in win.tabs.iter().enumerate() {
            if let (Some(v), true) = (&t.view, i != a || !site) {
                plat::set_visible(v, false);
            }
        }
        let title = win.tabs[a].shown_title();
        win.window.set_title(&if win.private { format!("{title} — Quadro, инкогнито") } else { format!("{title} — Quadro") });
        if win.popup_kind.is_none() {
            if site {
                if let Some(v) = &win.tabs[a].view {
                    let _ = v.focus();
                }
            } else {
                let _ = win.shell.focus();
            }
        }
    }

    pub fn go(&mut self, w: usize, i: usize, url: &str) {
        let private = self.wins[w].private;
        if let Some(p) = url.strip_prefix("quadro://") {
            let p = p.trim_end_matches('/').to_string();
            let t = &mut self.wins[w].tabs[i];
            if t.page.is_none() && t.view.is_some() {
                t.pos = Pos::After;
            }
            t.page = Some(p);
            t.error = None;
            if i == self.wins[w].active {
                self.show(w);
            }
            return;
        }
        let ext = ["qext://", "chrome-extension://"].iter().find_map(|s| url.strip_prefix(s)).and_then(|r| r.split('/').next()).map(String::from);
        let bounds = self.view_rect(w);
        let t = &mut self.wins[w].tabs[i];
        t.lazy = None;
        t.error = None;
        if t.view.is_none() || t.pos == Pos::Before && t.page.is_some() {
            t.under = t.page.clone().or(t.under.take());
        }
        t.page = None;
        t.loading = true;
        t.url = url.into();
        t.title = String::new();
        // Страницы расширений и сайты не делят один вид.
        if t.ext != ext {
            t.view = None;
        }
        t.ext = ext.clone();
        if let Some(v) = &t.view {
            let _ = v.load_url(url);
        } else {
            let id = t.id;
            let built = if let Some(e) = ext {
                self.build_ext_tab(w, &e, url, id, bounds)
            } else {
                let spec = TabSpec { id, win: self.wins[w].id, private, url: Some(url), bounds, focus: false };
                self.factory.build_tab(&self.wins[w].host, spec, None).map_err(|e| e.to_string())
            };
            match built {
                Ok(v) => self.attach(w, i, v),
                Err(e) => {
                    eprintln!("quadro: {e}");
                    let t = &mut self.wins[w].tabs[i];
                    t.loading = false;
                    t.error = Some(json!({"url": url, "kind": "engine"}));
                }
            }
        }
        if i == self.wins[w].active {
            self.show(w);
        }
        self.wins[w].dirty = true;
    }

    fn attach(&mut self, w: usize, i: usize, v: WebView) {
        plat::hook_keys(&v, self.wins[w].id, &self.factory.proxy);
        plat::tune_view(&v, self.dark, self.store.get().settings.passwords);
        if !self.wins[w].private {
            plat::ext_attach(&v, self.wins[w].tabs[i].id, &self.exts, &self.factory.proxy);
        }
        let win = &mut self.wins[w];
        if win.tabs[i].muted {
            plat::set_muted(&v, true);
        }
        win.tabs[i].view = Some(v);
        plat::raise(&win.popup);
        if let Some((_, p, _)) = &win.ext_popup {
            plat::raise(p);
        }
    }

    pub fn close_tab(&mut self, w: usize, i: usize) {
        if i >= self.wins[w].tabs.len() {
            return;
        }
        // Последняя вкладка не закрывает браузер: на её месте появляется новая.
        if self.wins[w].tabs.len() == 1 {
            let t = &self.wins[w].tabs[0];
            if t.page.as_deref() == Some("newtab") && t.view.is_none() {
                return;
            }
            self.wins[w].tabs.push(Tab::new(next_id()));
            self.to_shell(w, "focus", &json!("address"));
        }
        let tab = self.wins[w].tabs.remove(i);
        let win = &mut self.wins[w];
        win.dirty = true;
        win.perms.retain(|p| {
            if p.tab == tab.id {
                plat::perm_respond(p.id, false);
            }
            p.tab != tab.id
        });
        let url = tab.shown_url();
        if url != "quadro://newtab" {
            win.closed.push((i, SavedTab { title: tab.shown_title(), url, pinned: tab.pinned }));
            if win.closed.len() > 25 {
                win.closed.remove(0);
            }
        }
        // После закрытия активной возвращаемся к той, что её открыла.
        let next = if i < win.active {
            win.active - 1
        } else if i > win.active {
            win.active
        } else {
            tab.opener.and_then(|o| win.tabs.iter().position(|t| t.id == o)).unwrap_or(i.min(win.tabs.len() - 1))
        };
        let changed = i == win.active;
        win.active = next.min(win.tabs.len() - 1);
        if changed {
            win.html_full = false;
            if win.window.fullscreen().is_some() {
                win.window.set_fullscreen(None);
            }
            self.close_popup(w, false);
            self.select(w, next);
        }
        drop(tab);
    }

    fn view(&self, w: usize) -> Option<&WebView> {
        let win = &self.wins[w];
        let t = win.tabs.get(win.active)?;
        t.site_shown().then_some(t.view.as_ref()?)
    }

    fn can_back(t: &Tab) -> bool {
        if t.page.is_some() {
            return t.view.is_some() && t.pos == Pos::After;
        }
        t.error.is_some() || t.under.is_some() || t.view.as_ref().is_some_and(|v| v.can_go_back().unwrap_or(false))
    }
    fn can_fwd(t: &Tab) -> bool {
        if t.page.is_some() {
            return t.view.is_some() && t.pos == Pos::Before;
        }
        t.view.as_ref().is_some_and(|v| v.can_go_forward().unwrap_or(false))
    }

    fn back(&mut self, w: usize) {
        let a = self.wins[w].active;
        let t = &mut self.wins[w].tabs[a];
        if !Self::can_back(t) {
            return;
        }
        if t.page.is_some() {
            t.page = None;
        } else {
            let failed = t.error.take().is_some();
            let more = t.view.as_ref().is_some_and(|v| v.can_go_back().unwrap_or(false));
            // На WebKit неудачный переход не попадает в историю: прежний сайт всё ещё в виде.
            let still = failed && !cfg!(windows) && t.view.as_ref().and_then(|v| v.url().ok()).is_some_and(|u| u.starts_with("http"));
            if still {
                t.url = t.view.as_ref().and_then(|v| v.url().ok()).unwrap_or_default();
            } else if more {
                let _ = t.view.as_ref().unwrap().go_back();
            } else {
                t.page = t.under.clone().or(Some("newtab".into()));
                t.pos = Pos::Before;
            }
        }
        self.show(w);
    }
    fn forward(&mut self, w: usize) {
        let a = self.wins[w].active;
        let t = &mut self.wins[w].tabs[a];
        if !Self::can_fwd(t) {
            return;
        }
        if t.page.is_some() {
            t.page = None;
        } else {
            let _ = t.view.as_ref().unwrap().go_forward();
        }
        self.show(w);
    }
    fn reload(&mut self, w: usize, hard: bool) {
        let a = self.wins[w].active;
        let t = &self.wins[w].tabs[a];
        if let Some(e) = &t.error {
            let u = e["url"].as_str().unwrap_or_default().to_string();
            return self.go(w, a, &u);
        }
        if let Some(v) = self.view(w) {
            plat::reload(v, hard);
        } else {
            self.wins[w].shell.evaluate_script("Q.refresh()").ok();
        }
    }

    // ───────────────────────── события ─────────────────────────

    pub fn on_event(&mut self, t: &Target, ev: Ev) {
        match ev {
            Ev::Tick => self.tick(),
            Ev::Open { urls, private } => {
                let w = if private {
                    self.open_window(t, true, None)
                } else if let Some(i) = self.wins.iter().rposition(|w| !w.private) {
                    i
                } else {
                    self.open_window(t, false, None)
                };
                let last = self.wins.len() - 1;
                self.wins.swap(w, last);
                if urls.is_empty() && !private {
                    self.new_tab(last, None, true, None);
                }
                self.open_urls(urls);
                self.wins[last].window.set_minimized(false);
                self.wins[last].window.set_focus();
            }
            Ev::Ui { win, popup, msg } => {
                if let (Some(w), Ok(v)) = (self.win(win), serde_json::from_str::<Value>(&msg)) {
                    self.ui(t, w, popup, &v);
                }
            }
            Ev::Key(win, a) => {
                if let Some(w) = self.win(win) {
                    self.command(t, w, a);
                }
            }
            Ev::Tab(id, e) => {
                if let Some((w, i)) = self.find_tab(id) {
                    self.tab_event(w, i, e);
                }
            }
            Ev::Adopt { opener, id } => {
                let Some(view) = ADOPT.with(|a| a.borrow_mut().remove(&id)) else { return };
                let Some((w, _)) = self.find_tab(opener) else { return };
                let mut tab = Tab::new(id);
                (tab.page, tab.under, tab.opener, tab.loading) = (None, None, Some(opener), true);
                tab.url = view.url().unwrap_or_default();
                let at = self.insert_at(w, Some(opener));
                self.wins[w].tabs.insert(at, tab);
                if at <= self.wins[w].active {
                    self.wins[w].active += 1;
                }
                self.attach(w, at, view);
                self.select(w, at);
            }
            Ev::OpenTab { opener, url } => {
                if let Some((w, _)) = self.find_tab(opener) {
                    self.new_tab(w, Some(&url), false, Some(opener));
                }
            }
            Ev::AskDl(id) => plat::ask_download(id),
            Ev::Dl(e) => self.download_event(e),
            Ev::Found(win, r) => {
                if let Some(w) = self.win(win) {
                    self.to_popup(w, "found", &serde_json::from_str(&r).unwrap_or(Value::Null));
                }
            }
            Ev::Vpn(e) => {
                let msg = self.vpn.on_event(e);
                self.vpn_changed();
                if let (Some((m, bad)), Some(w)) = (msg, self.wins.len().checked_sub(1)) {
                    self.toast(w, &m, bad);
                }
            }
            Ev::Update(e) => {
                self.update.on_event(e);
                self.mark_all();
                let v = self.update.view();
                for w in 0..self.wins.len() {
                    self.to_shell(w, "update", &v);
                }
            }
            Ev::ExtReady(r) => self.ext_ready(r),
            Ev::ExtSize { win, size } => self.ext_popup_size(win, &size),
            Ev::ExtBlur(win) => {
                if let Some(w) = self.win(win) {
                    self.close_ext_popup(w);
                }
            }
            Ev::ExtId { old, new } => self.ext_native_result(&old, new),
            Ev::ExtCall { ext, from, method, args, reply } => self.ext_call(&ext, from, &method, args, reply),
        }
    }

    fn tick(&mut self) {
        let mut moving = false;
        for d in self.store.put().downloads.iter_mut().filter(|d| d.state == "active") {
            let t = now();
            if d.mark.0 > 0 && t > d.mark.0 {
                let v = d.received.saturating_sub(d.mark.1) as f64 / ((t - d.mark.0) as f64 / 1000.0);
                d.speed = if d.speed > 0.0 { d.speed * 0.6 + v * 0.4 } else { v };
            }
            d.mark = (t, d.received);
            moving = true;
        }
        if moving {
            self.push_downloads();
        }
        for w in 0..self.wins.len() {
            self.measure_ext_popup(w);
        }
        self.save_session();
        self.store.flush();
        self.vpn.refresh_old();
        let auto = self.store.get().settings.auto_update;
        self.update.tick(auto);
    }

    fn save_session(&mut self) {
        if self.frozen {
            return;
        }
        let s: Vec<SavedWindow> = self
            .wins
            .iter()
            .filter(|w| !w.private)
            .map(|w| {
                let sz = w.window.inner_size().to_logical::<f64>(w.window.scale_factor());
                SavedWindow {
                    tabs: w.tabs.iter().map(|t| SavedTab { url: t.shown_url(), title: t.shown_title(), pinned: t.pinned }).collect(),
                    active: w.active,
                    size: (sz.width, sz.height),
                    max: w.window.is_maximized(),
                }
            })
            .collect();
        let mut st = self.store.put();
        if !s.is_empty() && serde_json::to_string(&s).ok() != serde_json::to_string(&st.session).ok() {
            st.session = s;
            st.touch(Part::Session);
        }
    }

    fn tab_event(&mut self, w: usize, i: usize, e: TabEv) {
        let private = self.wins[w].private;
        let active = self.wins[w].active == i;
        let t = &mut self.wins[w].tabs[i];
        let mut changed = true;
        match e {
            TabEv::Title(s) => {
                if !private && t.site_shown() {
                    self.store.put().retitle(&t.url, &s);
                }
                t.title = s;
                if active {
                    let s = format!("{} — Quadro", t.shown_title());
                    self.wins[w].window.set_title(&s);
                }
            }
            TabEv::Start(u) => {
                t.loading = true;
                t.progress = 0.1;
                if u.starts_with("http") {
                    t.url = u;
                }
            }
            TabEv::Url(u) => {
                let h = net::host(&u).unwrap_or_default();
                if h != t.fav_host {
                    t.fav = 0;
                    t.fav_host = h;
                }
                if !private && t.ext.is_none() {
                    self.store.put().visit(&u, &t.title);
                }
                t.url = u;
            }
            TabEv::Committed => {
                if t.error.take().is_some() && active {
                    self.show(w);
                }
                let t = &self.wins[w].tabs[i];
                let z = net::host(&t.url).and_then(|h| self.store.get().settings.zoom.get(&h).copied()).unwrap_or(1.0);
                if let Some(v) = &t.view {
                    let _ = v.zoom(z);
                }
            }
            TabEv::Finished => {
                t.loading = false;
                t.progress = 1.0;
                self.ext_tab_event(w, i, "complete");
            }
            TabEv::Progress(p) => {
                changed = active && (p - t.progress).abs() > 0.04;
                if changed {
                    t.progress = p;
                }
            }
            TabEv::Favicon(png) => {
                if let Some(h) = net::host(&t.url) {
                    t.fav = now();
                    t.fav_host = h.clone();
                    self.store.put().put_favicon(&h, png, private);
                }
            }
            TabEv::Audio(on) => t.audio = on,
            TabEv::Fullscreen(on) => {
                if active {
                    self.close_popup(w, false);
                    self.wins[w].html_full = on;
                    self.wins[w].window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
                    self.layout(w);
                }
            }
            TabEv::Perm { id, origin, kind } => {
                let known = self.store.get().settings.perms.get(&origin).and_then(|m| m.get(kind).copied());
                match known.filter(|_| !private) {
                    Some(ok) => plat::perm_respond(id, ok),
                    None => {
                        let tab = t.id;
                        self.wins[w].perms.push(PermAsk { id, tab, origin, kind });
                        self.next_perm(w);
                    }
                }
            }
            TabEv::Fail { url, kind } => {
                // Сайт ни при чём: наружу никого не выпускает выключившийся VPN.
                let kind = if self.vpn.blocking() && !matches!(kind, "file" | "tls") { "vpn" } else { kind };
                t.loading = false;
                t.error = Some(json!({"url": url, "kind": kind}));
                t.url = url;
                t.title = String::new();
                if active {
                    self.show(w);
                }
            }
            TabEv::Close => return self.close_tab(w, i),
            TabEv::Aborted => {
                if t.error.is_some() {
                    return;
                }
                t.loading = false;
                if t.opener.is_some() && self.wins[w].tabs.len() > 1 {
                    return self.close_tab(w, i);
                }
                self.go(w, i, "quadro://newtab");
            }
            TabEv::Crash => {
                t.loading = false;
                t.error = Some(json!({"url": t.url, "kind": "crash"}));
                if active {
                    self.show(w);
                }
            }
        }
        if changed {
            self.wins[w].dirty = true;
        }
    }

    // ───────────────────────── загрузки ─────────────────────────

    fn download_event(&mut self, e: DlEv) {
        let mut st = self.store.put();
        match e {
            DlEv::Start { id, url, path, total, private } => {
                st.downloads.push(Download { id, url, path, received: 0, total, state: "active".into(), time: now(), speed: 0.0, mark: (now(), 0), private });
                drop(st);
                for w in &self.wins {
                    let _ = w.shell.evaluate_script("Q.pulse()");
                }
                self.store.put().touch(Part::Downloads);
            }
            DlEv::Progress { id, received, total } => {
                if let Some(d) = st.downloads.iter_mut().find(|d| d.id == id) {
                    d.received = received;
                    d.total = total.max(d.total);
                }
                return;
            }
            DlEv::State { id, state } => {
                if let Some(d) = st.downloads.iter_mut().find(|d| d.id == id) {
                    if d.state == "canceled" {
                        return;
                    }
                    d.state = state.into();
                    d.speed = 0.0;
                    if state == "done" {
                        if let Ok(m) = std::fs::metadata(&d.path) {
                            d.received = m.len();
                            d.total = m.len();
                        }
                    }
                    st.touch(Part::Downloads);
                }
                drop(st);
            }
        }
        self.push_downloads();
    }

    fn downloads_json(&self, private: bool) -> Value {
        let st = self.store.get();
        json!(st
            .downloads
            .iter()
            .rev()
            .filter(|d| private || !d.private)
            .map(|d| json!({
                "id": d.id, "url": d.url, "path": d.path, "received": d.received, "total": d.total, "state": d.state, "time": d.time, "speed": d.speed,
                "name": std::path::Path::new(&d.path).file_name().map(|n| n.to_string_lossy()), "host": net::host(&d.url),
                "exists": d.state != "done" || std::path::Path::new(&d.path).exists(), "pausable": plat::CAN_PAUSE,
            }))
            .collect::<Vec<_>>())
    }

    fn push_downloads(&mut self) {
        for w in 0..self.wins.len() {
            let d = self.downloads_json(self.wins[w].private);
            self.to_shell(w, "downloads", &d);
            if self.wins[w].popup_kind.as_deref() == Some("downloads") {
                self.to_popup(w, "downloads", &d);
            }
        }
    }

    fn dl_cmd(&mut self, w: usize, op: &str, id: u64) {
        let Some(d) = self.store.get().downloads.iter().find(|d| d.id == id).cloned() else { return };
        let path = PathBuf::from(&d.path);
        match op {
            "open" => plat::open_path(&path),
            "reveal" => plat::reveal(&path),
            "retry" => {
                self.store.put().downloads.retain(|x| x.id != id);
                // Отдельная вкладка не нужна: качаем через служебный или текущий вид.
                let private = self.wins[w].private;
                let v = self.wins[w].tabs.iter().find_map(|t| t.view.as_ref()).filter(|_| private);
                match v {
                    Some(v) => plat::download(v, &d.url),
                    None if !private => {
                        self.with_svc(|v| plat::download(v, &d.url));
                    }
                    None => {}
                }
            }
            "remove" => self.store.put().downloads.retain(|x| x.id != id),
            "delete" => {
                let _ = std::fs::remove_file(&path);
                self.store.put().downloads.retain(|x| x.id != id);
            }
            "cancel" => {
                plat::dl_ctl(id, op);
                if let Some(d) = self.store.put().downloads.iter_mut().find(|d| d.id == id) {
                    d.state = "canceled".into();
                }
            }
            "pause" | "resume" => plat::dl_ctl(id, op),
            _ => return,
        }
        self.store.put().touch(Part::Downloads);
        self.push_downloads();
    }

    /// Скрытый вид в основном профиле: для очистки данных и расширений.
    pub fn with_svc<R>(&mut self, f: impl FnOnce(&WebView) -> R) -> Option<R> {
        if self.svc_view.is_none() {
            let spec = TabSpec { id: next_id(), win: 0, private: false, url: Some("about:blank"), bounds: rect(0.0, 0.0, 400.0, 300.0), focus: false };
            self.svc_view = self.factory.build_tab(&self.svc_host, spec, None).map_err(|e| eprintln!("quadro: {e}")).ok();
        }
        self.svc_view.as_ref().map(f)
    }

    // ───────────────────────── команды ─────────────────────────

    fn command(&mut self, t: &Target, w: usize, a: &str) {
        let (n, act) = (self.wins[w].tabs.len(), self.wins[w].active);
        match a {
            "new" => {
                self.new_tab(w, None, true, None);
                self.to_shell(w, "focus", &json!("address"));
            }
            "closetab" => self.close_tab(w, act),
            "closewin" => self.close_window(w),
            "reopen" => {
                if let Some((i, s)) = self.wins[w].closed.pop() {
                    self.new_tab(w, Some(&s.url), true, None);
                    let win = &mut self.wins[w];
                    let mut tab = win.tabs.remove(win.active);
                    tab.pinned = s.pinned;
                    let i = i.min(win.tabs.len());
                    win.tabs.insert(i, tab);
                    win.active = i;
                }
            }
            "newwin" => {
                self.open_window(t, false, None);
            }
            "incognito" => {
                self.open_window(t, true, None);
            }
            "address" => {
                if self.wins[w].window.fullscreen().is_none() {
                    let _ = self.wins[w].shell.focus();
                    self.to_shell(w, "focus", &json!("address"));
                }
            }
            "nexttab" => self.select(w, (act + 1) % n),
            "prevtab" => self.select(w, (act + n - 1) % n),
            "tablast" => self.select(w, n - 1),
            "reload" => self.reload(w, false),
            "hardreload" => self.reload(w, true),
            "stop" => {
                if let Some(v) = &self.wins[w].tabs[act].view {
                    plat::stop(v);
                }
                self.wins[w].tabs[act].loading = false;
            }
            "back" => self.back(w),
            "fwd" => self.forward(w),
            "zoomin" | "zoomout" | "zoomreset" => self.zoom(w, a),
            "print" => {
                if let Some(v) = self.view(w) {
                    let _ = v.print();
                }
            }
            "devtools" => {
                if let Some(v) = self.view(w) {
                    if v.is_devtools_open() {
                        v.close_devtools()
                    } else {
                        v.open_devtools()
                    }
                }
            }
            "find" => {
                if self.view(w).is_some() {
                    let q = self.wins[w].find.clone();
                    self.open_popup(w, "find", self.size(w).0 - EDGE - 12.0, TABS_H + BAR_H + 8.0, 360.0, "right", json!({ "q": q }));
                }
            }
            "findnext" => self.find(w, None, 1),
            "findprev" => self.find(w, None, -1),
            "bookmark" => self.toggle_bookmark(w),
            "bar" => {
                {
                    let mut s = self.store.put();
                    s.settings.bookmarks_bar ^= true;
                    s.touch(Part::Settings);
                }
                for i in 0..self.wins.len() {
                    self.layout(i);
                    self.wins[i].dirty = true;
                }
            }
            "bookmarks" | "history" | "downloads" | "settings" | "extensions" | "vpn" => self.open_page(w, a),
            "clearpage" => self.open_page(w, "settings/clear"),
            "fullscreen" => {
                let win = &self.wins[w].window;
                win.set_fullscreen(win.fullscreen().is_none().then_some(Fullscreen::Borderless(None)));
                self.close_popup(w, false);
                self.layout(w);
            }
            "popupclose" => self.close_popup(w, true),
            _ => {
                if let Some(k) = a.strip_prefix("tab").and_then(|k| k.parse::<usize>().ok()) {
                    if k <= n {
                        self.select(w, k - 1);
                    }
                }
            }
        }
        if w < self.wins.len() {
            self.wins[w].dirty = true;
        }
    }

    /// Внутренняя страница: переключаемся на уже открытую или занимаем пустую вкладку.
    pub fn open_page(&mut self, w: usize, page: &str) {
        let root = page.split('/').next().unwrap_or(page).to_string();
        let win = &self.wins[w];
        if let Some(i) = win.tabs.iter().position(|t| t.page.as_deref().is_some_and(|p| p.split('/').next() == Some(&root))) {
            self.go(w, i, &format!("quadro://{page}"));
            return self.select(w, i);
        }
        let a = win.active;
        if win.tabs[a].page.as_deref() == Some("newtab") {
            self.go(w, a, &format!("quadro://{page}"));
        } else {
            let o = win.tabs[a].id;
            self.new_tab(w, Some(&format!("quadro://{page}")), true, Some(o));
        }
    }

    fn zoom(&mut self, w: usize, a: &str) {
        let act = self.wins[w].active;
        let Some(h) = net::host(&self.wins[w].tabs[act].url) else { return };
        const STEPS: [f64; 15] = [0.3, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
        let cur = self.store.get().settings.zoom.get(&h).copied().unwrap_or(1.0);
        let z = match a {
            "zoomin" => STEPS.iter().copied().find(|s| *s > cur + 0.01).unwrap_or(4.0),
            "zoomout" => STEPS.iter().rev().copied().find(|s| *s < cur - 0.01).unwrap_or(0.3),
            _ => 1.0,
        };
        {
            let mut s = self.store.put();
            if (z - 1.0).abs() < 0.01 {
                s.settings.zoom.remove(&h);
            } else {
                s.settings.zoom.insert(h.clone(), z);
            }
            s.touch(Part::Settings);
        }
        for t in self.wins.iter().flat_map(|w| &w.tabs) {
            if net::host(&t.url).as_ref() == Some(&h) {
                if let Some(v) = &t.view {
                    let _ = v.zoom(z);
                }
            }
        }
    }

    fn find(&mut self, w: usize, q: Option<String>, dir: i32) {
        if let Some(q) = q {
            self.wins[w].find = q;
        }
        let (q, id, proxy) = (self.wins[w].find.clone(), self.wins[w].id, self.factory.proxy.clone());
        if let Some(v) = self.view(w) {
            let js = format!("({})({},{dir})", include_str!("../ui/find.js"), json!(q));
            let _ = v.evaluate_script_with_callback(&js, move |r| {
                let _ = proxy.send_event(Ev::Found(id, r));
            });
        }
    }

    fn toggle_bookmark(&mut self, w: usize) {
        let t = &self.wins[w].tabs[self.wins[w].active];
        if t.page.is_some() || t.ext.is_some() {
            return;
        }
        let (url, title) = (t.shown_url(), t.shown_title());
        let mut fresh = false;
        let bm = {
            let mut s = self.store.put();
            match s.bookmarks.iter().find(|b| b.url == url).cloned() {
                Some(b) => b,
                None => {
                    fresh = true;
                    let b = Bookmark { id: s.next_bookmark_id(), url, title, folder: String::new(), time: now() };
                    s.bookmarks.push(b.clone());
                    s.touch(Part::Bookmarks);
                    b
                }
            }
        };
        self.wins.iter_mut().for_each(|w| w.dirty = true);
        let x = self.size(w).0 - EDGE - 4.0;
        self.open_popup(w, "bookmark", x, TABS_H + BAR_H, 340.0, "right", json!({"bm": bm, "fresh": fresh, "folders": self.folders()}));
    }
    fn folders(&self) -> Vec<String> {
        let mut f: Vec<String> = self.store.get().bookmarks.iter().map(|b| b.folder.clone()).filter(|f| !f.is_empty()).collect();
        f.sort();
        f.dedup();
        f
    }

    fn next_perm(&mut self, w: usize) {
        let win = &self.wins[w];
        if win.popup_kind.as_deref() == Some("perm") {
            return;
        }
        let Some(act) = win.tabs.get(win.active).map(|t| t.id) else { return };
        if let Some(p) = win.perms.iter().find(|p| p.tab == act) {
            let d = json!({"id": p.id, "origin": p.origin, "kind": p.kind, "host": net::host(&p.origin)});
            self.open_popup(w, "perm", 150.0, TABS_H + BAR_H, 380.0, "left", d);
        }
    }

    // ───────────────────────── всплывающие панели ─────────────────────────

    pub fn open_popup(&mut self, w: usize, kind: &str, x: f64, y: f64, width: f64, align: &str, data: Value) {
        self.close_ext_popup(w);
        let (ww, _) = self.size(w);
        let width = width.min(ww - 2.0 * EDGE);
        let win = &mut self.wins[w];
        win.popup_kind = Some(kind.into());
        win.popup_at = (x, y, width, align.into());
        let v = json!({"kind": kind, "data": data, "width": width});
        self.to_popup(w, "open", &v);
        self.wins[w].dirty = true;
    }

    /// Интерфейс измерил содержимое и сообщил высоту.
    fn place_popup(&mut self, w: usize, height: f64) {
        let (ww, wh) = self.size(w);
        let win = &self.wins[w];
        let Some(kind) = win.popup_kind.clone() else { return };
        let (x, y, width, align) = win.popup_at.clone();
        let h = height.min(wh - y - EDGE).max(40.0);
        let (x, y) = match align.as_str() {
            "right" => (x - width, y),
            "center" => ((ww - width) / 2.0, ((wh - h) / 3.0).max(EDGE)),
            _ => (x, y),
        };
        plat::set_bounds(&win.popup, rect(x.clamp(EDGE, (ww - width - EDGE).max(EDGE)), y, width, h));
        plat::round_popup(&win.popup, &win.window, 18.0);
        plat::set_visible(&win.popup, true);
        plat::raise(&win.popup);
        plat::settle(&win.host);
        if kind != "suggest" {
            let _ = win.popup.focus();
        }
    }

    fn close_popup(&mut self, w: usize, refocus: bool) {
        let win = &mut self.wins[w];
        let Some(k) = win.popup_kind.take() else { return };
        plat::set_visible(&win.popup, false);
        win.dirty = true;
        win.popup_closed = (k.clone(), now());
        if k == "perm" {
            // Закрыли, не ответив: сейчас отказываем, но решение не запоминаем.
            let act = win.tabs[win.active].id;
            if let Some(i) = win.perms.iter().position(|p| p.tab == act) {
                plat::perm_respond(win.perms.remove(i).id, false);
            }
        }
        if k == "find" {
            win.find.clear();
            self.find(w, None, 0);
        }
        if k == "extinstall" {
            self.cancel_ext();
        }
        if refocus {
            match self.view(w) {
                Some(v) => {
                    let _ = v.focus();
                }
                None => {
                    let _ = self.wins[w].shell.focus();
                }
            }
        }
    }

    fn popup_request(&mut self, w: usize, m: &Value) {
        let kind = m["kind"].as_str().unwrap_or("").to_string();
        // Повторное нажатие на ту же кнопку закрывает панель, а не открывает заново.
        let again = self.wins[w].popup_kind.as_deref() == Some(&kind) || self.wins[w].popup_closed.0 == kind && now() - self.wins[w].popup_closed.1 < 250;
        if again && kind != "suggest" && kind != "tab" {
            self.wins[w].popup_closed.1 = 0;
            return self.close_popup(w, true);
        }
        let f = |k: &str, d: f64| m[k].as_f64().unwrap_or(d);
        let t = &self.wins[w].tabs[self.wins[w].active];
        let host = net::host(&t.url).filter(|_| t.page.is_none());
        let data = match kind.as_str() {
            "menu" => json!({"zoom": host.as_ref().and_then(|h| self.store.get().settings.zoom.get(h).copied()).unwrap_or(1.0), "site": t.site_shown(), "bar": self.store.get().settings.bookmarks_bar, "reopen": !self.wins[w].closed.is_empty(), "bookmarked": self.is_bookmarked(&t.url)}),
            "downloads" => self.downloads_json(self.wins[w].private),
            "site" => {
                let o = net::origin(&t.url).unwrap_or_default();
                let s = self.store.get();
                json!({"host": host, "secure": t.url.starts_with("https://"), "shield": s.settings.shield, "shieldHere": host.as_ref().is_some_and(|h| !s.settings.shield_off.contains(h)), "perms": s.settings.perms.get(&o), "ext": t.ext})
            }
            "tab" => {
                let id = m["id"].as_u64().unwrap_or(0);
                let Some(t) = self.wins[w].tabs.iter().find(|t| t.id == id) else { return };
                json!({"id": id, "pinned": t.pinned, "muted": t.muted, "audio": t.audio, "many": self.wins[w].tabs.len() > 1, "reopen": !self.wins[w].closed.is_empty()})
            }
            "vpn" => self.vpn.view(true),
            "exts" => json!(if self.wins[w].private { vec![] } else { self.exts.iter().filter(|e| e.enabled).map(|e| e.view()).collect::<Vec<_>>() }),
            _ => return,
        };
        self.open_popup(w, &kind, f("x", 0.0), f("y", 0.0), f("w", 300.0), m["align"].as_str().unwrap_or("left"), data);
    }

    fn is_bookmarked(&self, url: &str) -> bool {
        self.store.get().bookmarks.iter().any(|b| b.url == url)
    }

    pub fn to_shell(&self, w: usize, kind: &str, v: &Value) {
        if self.wins[w].ready {
            let _ = self.wins[w].shell.evaluate_script(&format!("Q.on({},{v})", json!(kind)));
        }
    }
    pub fn to_popup(&self, w: usize, kind: &str, v: &Value) {
        let _ = self.wins[w].popup.evaluate_script(&format!("window.P&&P.on({},{v})", json!(kind)));
    }

    /// Короткое сообщение поверх оболочки.
    pub fn toast(&self, w: usize, text: &str, bad: bool) {
        self.to_shell(w, "toast", &json!({"text": text, "bad": bad}));
    }

    pub fn push_all(&mut self) {
        for w in 0..self.wins.len() {
            if self.wins[w].dirty && self.wins[w].ready {
                self.wins[w].dirty = false;
                let s = self.state(w);
                self.to_shell(w, "state", &s);
                self.wins[w].popup.evaluate_script(&format!("window.paint&&paint({},{})", crate::theme::get(&self.store.get().settings.palette).json(), if self.wins[w].private || self.dark { "true" } else { "false" })).ok();
            }
        }
    }

    fn state(&self, w: usize) -> Value {
        let win = &self.wins[w];
        let s = self.store.get();
        let tabs: Vec<Value> = win
            .tabs
            .iter()
            .map(|t| {
                let shown = t.shown_url();
                let site = shown.starts_with("http");
                json!({
                    "id": t.id, "title": t.shown_title(), "url": shown, "loading": t.loading, "page": if t.lazy.is_some() { None } else { t.page.clone() },
                    "pinned": t.pinned, "audio": t.audio, "muted": t.muted, "error": t.error.is_some(), "ext": t.ext,
                    "fav": if site && !t.fav_host.is_empty() { Some(format!("{}?{}", t.fav_host, t.fav)) } else { None },
                })
            })
            .collect();
        let t = &win.tabs[win.active];
        let store = crate::ext::store_id(&t.url).filter(|_| t.site_shown());
        json!({
            "tabs": tabs, "active": t.id, "private": win.private, "dark": win.private || self.dark, "pal": crate::theme::get(&s.settings.palette).json(),
            "back": Self::can_back(t), "fwd": Self::can_fwd(t), "loading": t.loading && t.page.is_none(), "progress": t.progress,
            "error": t.error, "zoom": net::host(&t.url).filter(|_| t.page.is_none()).and_then(|h| s.settings.zoom.get(&h).copied()).unwrap_or(1.0),
            "bookmarked": t.page.is_none() && s.bookmarks.iter().any(|b| b.url == t.url),
            "shield": s.settings.shield && net::host(&t.url).is_none_or(|h| !s.settings.shield_off.contains(&h)),
            "bar": s.settings.bookmarks_bar, "barItems": if s.settings.bookmarks_bar { json!(s.bookmarks.iter().filter(|b| b.folder.is_empty()).take(40).collect::<Vec<_>>()) } else { json!([]) },
            "max": win.window.is_maximized(), "full": win.html_full || win.window.fullscreen().is_some(),
            "popup": win.popup_kind, "engine": s.settings.engine,
            "exts": if win.private { vec![] } else { self.exts.iter().filter(|e| e.enabled).map(|e| e.view()).collect() },
            "store": store.map(|(k, id)| json!({"store": k, "id": id, "has": self.exts.iter().any(|e| e.id == id)})),
            "busy": self.ext_busy, "vpn": self.vpn.view(false), "update": self.update.view(),
        })
    }

    fn data(&self, w: usize, kind: &str, q: &str) -> Value {
        let s = self.store.get();
        match kind {
            "history" => json!(s.search_history(q, 500)),
            "bookmarks" => {
                let ql = q.to_lowercase();
                json!(s.bookmarks.iter().filter(|b| b.title.to_lowercase().contains(&ql) || b.url.to_lowercase().contains(&ql)).collect::<Vec<_>>())
            }
            "downloads" => self.downloads_json(self.wins[w].private),
            "newtab" => json!({
                "top": if self.wins[w].private { vec![] } else { s.top_sites(8) },
                "bookmarks": if self.wins[w].private { vec![] } else { s.bookmarks.iter().rev().take(6).collect::<Vec<_>>() },
                "engine": s.settings.engine,
            }),
            "vpn" => self.vpn.view(true),
            "extensions" => json!({"list": self.exts.iter().map(|e| e.view()).collect::<Vec<_>>(), "native": plat::NATIVE_EXT}),
            "settings" => json!({"s": s.settings, "upd": self.update.view(), "pals": crate::theme::PALETTES.iter().map(|p| p.json()).collect::<Vec<_>>(), "version": env!("CARGO_PKG_VERSION"), "engine": wry::webview_version().unwrap_or_default(), "platform": std::env::consts::OS, "native": plat::NATIVE_EXT}),
            _ => Value::Null,
        }
    }
    pub fn refresh_page(&self, kind: &str) {
        for w in 0..self.wins.len() {
            let _ = self.wins[w].shell.evaluate_script(&format!("window.Q&&Q.refresh({})", json!(kind)));
        }
    }

    // ───────────────────────── сообщения интерфейса ─────────────────────────

    fn ui(&mut self, t: &Target, w: usize, popup: bool, m: &Value) {
        let c = m["c"].as_str().unwrap_or("");
        let str = |k: &str| m[k].as_str().unwrap_or("").to_string();
        let id = m["id"].as_u64().unwrap_or(0);
        let idx = self.wins[w].tabs.iter().position(|t| t.id == id);
        // Пункт меню сначала закрывает меню.
        if popup && m["close"] == true {
            self.close_popup(w, true);
        }
        match c {
            "ready" => {
                self.wins[w].ready = true;
                self.wins[w].dirty = true;
                // Запускаем движок заранее, чтобы первый сайт не ждал его старта.
                if plat::NATIVE_EXT && self.svc_view.is_none() {
                    self.with_svc(|_| ());
                }
                let d = self.downloads_json(self.wins[w].private);
                self.to_shell(w, "downloads", &d);
                self.push_all();
                // Новое окно сразу готово к вводу.
                if self.wins[w].tabs[self.wins[w].active].page.as_deref() == Some("newtab") {
                    let _ = self.wins[w].shell.focus();
                    self.to_shell(w, "focus", &json!("address"));
                }
            }
            "cmd" => return self.command(t, w, &str("a")),
            "go" => {
                self.close_popup(w, false);
                let engine = self.store.get().settings.engine.clone();
                let u = net::resolve(&str("url"), &engine);
                if m["tab"] == true {
                    let o = self.wins[w].tabs[self.wins[w].active].id;
                    self.new_tab(w, Some(&u), m["bg"] != true, Some(o));
                } else {
                    let a = self.wins[w].active;
                    self.go(w, a, &u);
                }
            }
            "private" => {
                let n = self.open_window(t, true, None);
                let engine = self.store.get().settings.engine.clone();
                self.go(n, 0, &net::resolve(&str("url"), &engine));
            }
            "sel" => {
                if let Some(i) = idx {
                    self.select(w, i);
                }
            }
            "close" => {
                if let Some(i) = idx {
                    self.close_tab(w, i);
                }
            }
            "move" => {
                if let Some(i) = idx {
                    let win = &mut self.wins[w];
                    let act = win.tabs[win.active].id;
                    let tab = win.tabs.remove(i);
                    let pins = win.tabs.iter().filter(|t| t.pinned).count();
                    let to = m["to"].as_u64().unwrap_or(0) as usize;
                    let to = if tab.pinned { to.min(pins) } else { to.clamp(pins, win.tabs.len()) };
                    win.tabs.insert(to, tab);
                    win.active = win.tabs.iter().position(|t| t.id == act).unwrap_or(0);
                    win.dirty = true;
                }
            }
            "tab" => {
                if let Some(i) = idx {
                    self.tab_menu(w, i, &str("a"));
                }
            }
            "popup" => self.popup_request(w, m),
            "popupsize" => self.place_popup(w, m["h"].as_f64().unwrap_or(100.0)),
            "popupclose" => {
                if m["only"].is_null() || self.wins[w].popup_kind.as_deref() == m["only"].as_str() {
                    self.close_popup(w, m["blur"] != true);
                }
            }
            "suggest" => {
                let q = str("q");
                let list = if q.trim().is_empty() { vec![] } else { self.store.get().suggest(&q, 6) };
                let list = if self.wins[w].private { list.into_iter().filter(|x| x.2 == "bookmark").collect() } else { list };
                let engine = self.store.get().settings.engine.clone();
                let direct = net::resolve(&q, &engine);
                let site = !direct.starts_with(&net::search_url(&engine, "")) && !q.trim().is_empty();
                let mut items: Vec<Value> = vec![];
                if site {
                    items.push(json!({"kind": "site", "title": q.trim(), "url": direct}));
                }
                if !q.trim().is_empty() {
                    items.push(json!({"kind": "search", "title": q.trim(), "url": net::search_url(&engine, q.trim())}));
                }
                items.extend(list.into_iter().filter(|x| x.0 != direct).map(|(u, t, k)| json!({"kind": k, "title": t, "url": u, "fav": net::host(&u)})));
                self.to_shell(w, "suggest", &json!(items));
                if items.is_empty() {
                    if self.wins[w].popup_kind.as_deref() == Some("suggest") {
                        self.close_popup(w, false);
                    }
                    return;
                }
                let f = |k: &str| m[k].as_f64().unwrap_or(0.0);
                self.open_popup(w, "suggest", f("x"), f("y"), f("w"), "left", json!({"items": items, "sel": m["sel"], "engine": engine}));
            }
            "suggestsel" => self.to_popup(w, "sel", &m["i"]),
            "find" => self.find(w, Some(str("q")), m["dir"].as_i64().unwrap_or(1) as i32),
            "drag" => {
                let _ = self.wins[w].window.drag_window();
            }
            "resize" => {
                let d = match str("d").as_str() {
                    "n" => ResizeDirection::North,
                    "s" => ResizeDirection::South,
                    "e" => ResizeDirection::East,
                    "w" => ResizeDirection::West,
                    "ne" => ResizeDirection::NorthEast,
                    "nw" => ResizeDirection::NorthWest,
                    "se" => ResizeDirection::SouthEast,
                    _ => ResizeDirection::SouthWest,
                };
                let _ = self.wins[w].window.drag_resize_window(d);
            }
            "min" => self.wins[w].window.set_minimized(true),
            "max" => {
                let x = &self.wins[w].window;
                x.set_maximized(!x.is_maximized());
            }
            "bm" => self.bookmark_cmd(w, &str("a"), m),
            "data" => {
                let d = self.data(w, &str("kind"), &str("q"));
                self.to_shell(w, "data", &json!({"kind": m["kind"], "n": m["n"], "v": d}));
            }
            "hist" => {
                let mut s = self.store.put();
                let (time, url) = (m["time"].as_u64(), str("url"));
                s.history.retain(|v| !(Some(v.time) == time && v.url == url));
                s.touch(Part::History);
                drop(s);
                self.refresh_page("history");
            }
            "clear" => self.clear(w, m),
            "dl" => {
                if str("a") == "clear" {
                    self.store.put().downloads.retain(|d| d.state == "active" || d.state == "paused");
                    self.store.put().touch(Part::Downloads);
                    self.push_downloads();
                } else {
                    self.dl_cmd(w, &str("a"), id);
                }
            }
            "perm" => {
                if let Some(i) = self.wins[w].perms.iter().position(|p| p.id == id) {
                    let p = self.wins[w].perms.remove(i);
                    let ok = m["ok"] == true;
                    plat::perm_respond(p.id, ok);
                    if m["save"] == true && !self.wins[w].private {
                        let mut s = self.store.put();
                        s.settings.perms.entry(p.origin).or_default().insert(p.kind.into(), ok);
                        s.touch(Part::Settings);
                    }
                }
                self.wins[w].popup_kind = Some("done".into());
                self.close_popup(w, true);
                self.next_perm(w);
            }
            "update" => match str("a").as_str() {
                "check" => {
                    self.update.check(true);
                    let v = self.update.view();
                    self.to_shell(w, "update", &v);
                }
                "install" => self.update_now(w),
                _ => {}
            },
            "vpn" => self.vpn_cmd(w, &str("a"), m),
            "site" => self.site_cmd(w, &str("a"), m),
            "set" => self.set(w, m),
            "ext" => self.ext_cmd(t, w, &str("a"), m),
            _ => {}
        }
        if w < self.wins.len() {
            self.wins[w].dirty = true;
        }
    }

    // ───────────────────────── VPN и прокси ─────────────────────────

    fn vpn_changed(&mut self) {
        self.mark_all();
        self.refresh_page("vpn");
        let v = self.vpn.view(true);
        for w in 0..self.wins.len() {
            if self.wins[w].popup_kind.as_deref() == Some("vpn") {
                self.to_popup(w, "vpn", &v);
            }
        }
    }

    fn vpn_cmd(&mut self, w: usize, a: &str, m: &Value) {
        let id = m["id"].as_str().unwrap_or("").to_string();
        let done = match a {
            "on" => {
                // На Windows движок узнаёт о шлюзе только при запуске.
                if self.vpn.gate_port().is_none() && plat::NATIVE_EXT {
                    return self.restart();
                }
                self.factory.ctx.set_proxy(self.vpn.open_gate());
                self.vpn.connect();
                Ok(None)
            }
            "off" => {
                self.vpn.disconnect();
                Ok(None)
            }
            "select" => {
                self.vpn.select(&id);
                Ok(None)
            }
            "add" => self.vpn.add_text(m["text"].as_str().unwrap_or("")),
            "proxy" => self.vpn.add_proxy(m).map(|_| Some("Прокси добавлен".into())),
            "import" => self.vpn.import_desktop().map(|n| Some(if n > 0 { format!("Перенесено серверов: {n}") } else { "Всё уже перенесено".into() })),
            "del" => {
                self.vpn.delete(&id);
                Ok(None)
            }
            "refresh" => {
                self.vpn.refresh(&id);
                Ok(None)
            }
            "hwid" => {
                self.vpn.set_hwid(&id, m["on"] == true);
                Ok(None)
            }
            "ping" => {
                self.vpn.ping_all();
                Ok(None)
            }
            "set" => {
                self.vpn.set(m["key"].as_str().unwrap_or(""), &m["value"]);
                Ok(None)
            }
            "restart" => return self.restart(),
            _ => return,
        };
        self.vpn_changed();
        match done {
            Ok(Some(t)) => {
                self.to_shell(w, "vpnadded", &Value::Null);
                self.toast(w, &t, false)
            }
            Ok(None) => {}
            Err(e) => self.toast(w, &e, true),
        }
    }

    /// Закрывает браузер, ставит новую версию и открывает его с теми же вкладками.
    fn update_now(&mut self, w: usize) {
        if self.store.get().downloads.iter().any(|d| d.state == "active") {
            return self.toast(w, "Дождись конца загрузок, потом обнови", true);
        }
        self.save_session();
        self.store.flush();
        if self.update.install(true) {
            self.updating = true;
            self.frozen = true;
            self.wins.clear();
            self.quit = true;
        } else {
            self.toast(w, "Установщик не запустился. Попробуй ещё раз", true);
        }
    }
    pub fn update_on_exit(&mut self) {
        if !self.updating && self.store.get().settings.auto_update {
            self.updating = true;
            self.update.install(false);
        }
    }

    /// Запускает новый Quadro с теми же вкладками и закрывает этот.
    fn restart(&mut self) {
        self.vpn.connect_after_restart();
        self.save_session();
        self.store.flush();
        let dir = self.store.get().dir.clone();
        let me = std::env::current_exe().map(|e| std::process::Command::new(e).arg("--profile").arg(dir).arg("--again").spawn());
        if matches!(me, Ok(Ok(_))) {
            self.updating = true;
            self.frozen = true;
            self.wins.clear();
            self.quit = true;
        }
    }

    fn tab_menu(&mut self, w: usize, i: usize, a: &str) {
        match a {
            "pin" => {
                let win = &mut self.wins[w];
                let act = win.tabs[win.active].id;
                let mut t = win.tabs.remove(i);
                t.pinned = !t.pinned;
                let pins = win.tabs.iter().filter(|t| t.pinned).count();
                win.tabs.insert(pins, t);
                win.active = win.tabs.iter().position(|t| t.id == act).unwrap_or(0);
            }
            "mute" => {
                let t = &mut self.wins[w].tabs[i];
                t.muted = !t.muted;
                if let Some(v) = &t.view {
                    plat::set_muted(v, t.muted);
                }
            }
            "dup" => {
                let (u, o) = (self.wins[w].tabs[i].shown_url(), self.wins[w].tabs[i].id);
                self.new_tab(w, Some(&u), true, Some(o));
            }
            "reload" => {
                self.select(w, i);
                self.reload(w, false);
            }
            "others" | "right" => {
                let keep = self.wins[w].tabs[i].id;
                self.select(w, i);
                let ids: Vec<u64> = self.wins[w].tabs.iter().enumerate().filter(|(j, t)| t.id != keep && !t.pinned && (a == "others" || *j > i)).map(|(_, t)| t.id).collect();
                for id in ids {
                    if let Some(j) = self.wins[w].tabs.iter().position(|t| t.id == id) {
                        self.close_tab(w, j);
                    }
                }
            }
            _ => {}
        }
    }

    fn bookmark_cmd(&mut self, w: usize, a: &str, m: &Value) {
        let id = m["id"].as_u64().unwrap_or(0);
        match a {
            "save" => {
                let mut s = self.store.put();
                if let Some(b) = s.bookmarks.iter_mut().find(|b| b.id == id) {
                    if let Some(t) = m["title"].as_str().filter(|t| !t.trim().is_empty()) {
                        b.title = t.trim().into();
                    }
                    if let Some(f) = m["folder"].as_str() {
                        b.folder = f.trim().into();
                    }
                }
            }
            "del" => self.store.put().bookmarks.retain(|b| b.id != id),
            "import" => {
                if let Some(p) = plat::pick_open("Выбери файл с закладками", &["html", "htm"]) {
                    match std::fs::read(&p) {
                        Ok(b) => {
                            let n = self.store.put().import_bookmarks(&String::from_utf8_lossy(&b));
                            self.toast(w, &if n > 0 { format!("Добавлено закладок: {n}") } else { "Новых закладок в файле нет".into() }, false);
                        }
                        Err(_) => self.toast(w, "Файл не открывается. Выбери другой", true),
                    }
                }
            }
            "export" => {
                if let Some(p) = plat::pick_save(&PathBuf::from("quadro-bookmarks.html")) {
                    let r = std::fs::write(p, self.store.get().export_bookmarks());
                    self.toast(w, if r.is_ok() { "Сохранено" } else { "Файл не сохранился. Выбери другую папку" }, r.is_err());
                }
            }
            _ => return,
        }
        self.store.put().touch(Part::Bookmarks);
        self.wins.iter_mut().for_each(|w| w.dirty = true);
        self.refresh_page("bookmarks");
    }

    fn clear(&mut self, w: usize, m: &Value) {
        let has = |k: &str| m["what"].as_array().is_some_and(|a| a.iter().any(|x| x == k));
        {
            let mut s = self.store.put();
            if has("history") {
                s.history.clear();
                s.touch(Part::History);
                s.favicons.clear();
                let d = s.dir.join("favicons");
                let _ = std::fs::remove_dir_all(&d);
                let _ = std::fs::create_dir_all(&d);
            }
            if has("downloads") {
                s.downloads.retain(|d| d.state == "active");
                s.touch(Part::Downloads);
            }
            if has("perms") {
                s.settings.perms.clear();
                s.settings.zoom.clear();
                s.touch(Part::Settings);
            }
        }
        if has("history") {
            self.wins.iter_mut().for_each(|w| w.closed.clear());
        }
        if has("site") {
            self.with_svc(|v| v.clear_all_browsing_data());
        }
        self.push_downloads();
        self.toast(w, "Очищено", false);
    }

    fn site_cmd(&mut self, w: usize, a: &str, m: &Value) {
        let url = self.wins[w].tabs[self.wins[w].active].url.clone();
        {
            let mut s = self.store.put();
            match a {
                "shield" => {
                    let Some(h) = net::host(&url) else { return };
                    if m["on"] == true {
                        s.settings.shield_off.retain(|x| *x != h);
                    } else if !s.settings.shield_off.contains(&h) {
                        s.settings.shield_off.push(h);
                    }
                }
                "perm" => {
                    let k = m["kind"].as_str().unwrap_or("").to_string();
                    if let Some(p) = net::origin(&url).and_then(|o| s.settings.perms.get_mut(&o)) {
                        p.remove(&k);
                    }
                }
                _ => return,
            }
            s.touch(Part::Settings);
        }
        self.apply_settings();
        if a == "shield" {
            self.reload(w, false);
        }
    }

    fn set(&mut self, w: usize, m: &Value) {
        let k = m["key"].as_str().unwrap_or("");
        if k == "download_dir" {
            let Some(d) = plat::pick_folder("Куда сохранять загрузки") else { return };
            self.store.put().settings.download_dir = d.to_string_lossy().into_owned();
        } else {
            let mut s = self.store.put();
            let mut v = serde_json::to_value(&s.settings).unwrap_or_default();
            // Меняем только известные ключи и только на значение того же типа.
            if v.get(k).is_none() {
                return;
            }
            v[k] = m["value"].clone();
            match serde_json::from_value(v) {
                Ok(n) => s.settings = n,
                Err(_) => return,
            }
        }
        self.store.put().touch(Part::Settings);
        self.apply_settings();
        self.wins[w].dirty = true;
        self.refresh_page("settings");
    }
}
