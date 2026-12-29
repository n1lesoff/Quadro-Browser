//! Linux: GTK 3 и WebKitGTK.

use crate::{
    app::{next_id, DlEv, Ev, From_, TabEv},
    ext::Extension,
    net::Blocker,
};
use gtk::{cairo, gdk, gio, glib, glib::translate::*, prelude::*};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};
use tao::{event_loop::EventLoopProxy, platform::unix::WindowExtUnix, window::Window};
use webkit2gtk::{self as wk, DownloadExt, LoadEvent, PermissionRequestExt, SettingsExt, URIRequestExt, UserContentManagerExt, WebContextExt, WebViewExt};
use webkit2gtk_sys as sys;
use wry::{
    http::{Request, Response},
    NewWindowFeatures, NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix,
};

/// WebKit не умеет ставить загрузку на паузу.
pub const CAN_PAUSE: bool = false;
/// Расширения исполняет собственная среда Quadro.
pub const NATIVE_EXT: bool = false;

type Proxy = EventLoopProxy<Ev>;
type Protocol = fn(Request<Vec<u8>>) -> Response<Cow<'static, [u8]>>;

thread_local! {
    static PERMS: RefCell<HashMap<u64, wk::PermissionRequest>> = RefCell::default();
    static DLS: RefCell<HashMap<u64, wk::Download>> = RefCell::default();
    static DL_CFG: RefCell<(PathBuf, bool)> = RefCell::default();
    static VIEWS: RefCell<Vec<glib::WeakRef<wk::WebView>>> = RefCell::default();
    static FILTER: RefCell<(String, Option<*mut sys::WebKitUserContentFilter>)> = RefCell::default();
    static REPLIES: RefCell<HashMap<u64, (*mut sys::WebKitScriptMessageReply, javascriptcore::Value)>> = RefCell::default();
    static PALETTE: Cell<&'static crate::theme::Palette> = const { Cell::new(&crate::theme::PALETTES[0]) };
    static EXTS: RefCell<HashMap<String, Extension>> = RefCell::default();
}

pub fn init() {
    // Без этого часть видеокарт показывает пустые страницы.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() && Path::new("/proc/driver/nvidia").exists() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
}

pub fn fatal(e: &str) -> ! {
    eprintln!("Движок WebKitGTK не запустился: {e}");
    std::process::exit(1)
}

pub fn window_builder(b: tao::window::WindowBuilder) -> tao::window::WindowBuilder {
    b
}

#[derive(Clone)]
pub struct Host {
    overlay: gtk::Overlay,
    window: gtk::ApplicationWindow,
}

pub fn make_host(w: &Rc<Window>) -> Host {
    // Overlay рисует слои строго по порядку: оболочка, сайт, всплывающая панель.
    let overlay = gtk::Overlay::new();
    let vbox = w.default_vbox().expect("vbox");
    vbox.pack_start(&overlay, true, true, 0);
    // Место каждого слоя задаём сами: отступы GTK при скрытии вкладок съезжали.
    overlay.connect_get_child_position(|_, w| unsafe { w.data::<Cell<gdk::Rectangle>>("rect").map(|r| r.as_ref().get()) });
    overlay.show();
    Host { overlay, window: w.gtk_window().clone() }
}

impl Host {
    /// Слой для нового вида. Первый слой растянут на всё окно.
    fn layer(&self) -> gtk::Box {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        if self.overlay.child().is_none() {
            self.overlay.add(&b);
        } else {
            unsafe { b.set_data("rect", Cell::new(gdk::Rectangle::new(0, 0, 1, 1))) };
            self.overlay.add_overlay(&b);
        }
        b
    }
    fn put(&self, b: WebViewBuilder<'_>, bounds: wry::Rect, visible: bool) -> wry::Result<WebView> {
        let l = self.layer();
        let v = b.build_gtk(&l)?;
        let l2 = l.downgrade();
        v.webview().connect_destroy(move |_| {
            if let Some(l) = l2.upgrade() {
                unsafe { l.destroy() }
            }
        });
        v.webview().show();
        set_bounds(&v, bounds);
        set_visible(&v, visible);
        Ok(v)
    }
}

/// Первый кадр новой панели приходит с задержкой: дорисовываем окно ещё раз.
pub fn settle(h: &Host) {
    for ms in [40, 160] {
        let o = h.overlay.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
            if let Some(o) = o.upgrade() {
                o.queue_draw();
            }
        });
    }
}

fn layer_of(v: &WebView) -> Option<gtk::Widget> {
    v.webview().parent()
}
pub fn set_bounds(v: &WebView, r: wry::Rect) {
    let Some(l) = layer_of(v) else { return };
    let (p, z) = (r.position.to_logical::<i32>(1.0), r.size.to_logical::<i32>(1.0));
    // У оболочки места нет: она следует за окном сама.
    if let Some(c) = unsafe { l.data::<Cell<gdk::Rectangle>>("rect") } {
        unsafe { c.as_ref() }.set(gdk::Rectangle::new(p.x, p.y, z.width, z.height));
        l.queue_resize();
    }
}
pub fn set_visible(v: &WebView, on: bool) {
    if let Some(l) = layer_of(v) {
        l.set_visible(on);
    }
}

fn key_name(code: u16) -> Option<&'static str> {
    Some(match code {
        9 => "esc",
        10..=19 => ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"][code as usize - 10],
        20 | 82 => "-",
        21 | 86 => "=",
        90 => "0",
        23 => "tab",
        24..=33 => ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"][code as usize - 24],
        38..=46 => ["a", "s", "d", "f", "g", "h", "j", "k", "l"][code as usize - 38],
        52..=58 => ["z", "x", "c", "v", "b", "n", "m"][code as usize - 52],
        59 => ",",
        67..=76 => ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10"][code as usize - 67],
        95 => "f11",
        96 => "f12",
        112 => "pageup",
        113 => "left",
        114 => "right",
        117 => "pagedown",
        119 => "delete",
        _ => return None,
    })
}

pub fn hook_window_keys(h: &Host, win: u64, proxy: &Proxy) {
    let proxy = proxy.clone();
    h.window.connect_key_press_event(move |_, e| {
        use gdk::ModifierType as M;
        let s = e.state();
        let hit = key_name(e.hardware_keycode()).and_then(|k| super::shortcut(s.contains(M::CONTROL_MASK), s.contains(M::SHIFT_MASK), s.contains(M::MOD1_MASK), k));
        match hit {
            Some(a) => {
                let _ = proxy.send_event(Ev::Key(win, a));
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    });
}
pub fn hook_keys(_: &WebView, _: u64, _: &Proxy) {}

// ───────────────────────── создание видов ─────────────────────────

pub struct Ctx {
    proxy: Proxy,
    main: RefCell<WebContext>,
    ui: RefCell<WebContext>,
    ui_ready: Cell<bool>,
    hooked: Cell<bool>,
    private: RefCell<Option<wk::WebView>>,
    gate: Cell<Option<u16>>,
    dir: PathBuf,
}

impl Ctx {
    pub fn new(dir: &Path, proxy: Proxy) -> Self {
        Self {
            proxy,
            main: RefCell::new(WebContext::new(Some(dir.join("web")))),
            ui: RefCell::new(WebContext::new(Some(dir.join("ui")))),
            ui_ready: Cell::new(false),
            hooked: Cell::new(false),
            private: RefCell::new(None),
            gate: Cell::new(None),
            dir: dir.into(),
        }
    }

    /// Пускает все вкладки через шлюз VPN. WebKit принимает это на ходу.
    pub fn set_proxy(&self, port: Option<u16>) {
        if self.gate.replace(port) == port {
            return;
        }
        if let Some(p) = port {
            let views = VIEWS.with(|l| l.borrow().iter().filter_map(|w| w.upgrade()).collect::<Vec<_>>());
            for m in views.iter().filter_map(|w| w.context()?.website_data_manager()) {
                use wk::WebsiteDataManagerExt;
                m.set_network_proxy_settings(wk::NetworkProxyMode::Custom, Some(&mut wk::NetworkProxySettings::new(Some(&format!("http://127.0.0.1:{p}")), &[])));
            }
        }
    }

    pub fn build_ui(&self, host: &Host, bounds: wry::Rect, visible: bool, handler: Protocol, f: impl for<'a> FnOnce(WebViewBuilder<'a>) -> WebViewBuilder<'a>) -> wry::Result<WebView> {
        let mut ctx = self.ui.borrow_mut();
        let mut b = f(WebViewBuilder::new_with_web_context(&mut ctx));
        if !self.ui_ready.replace(true) {
            b = b.with_custom_protocol(crate::assets::SCHEME.into(), move |_, r| handler(r));
        }
        host.put(b, bounds, visible)
    }

    pub fn build(&self, host: &Host, bounds: wry::Rect, visible: bool, private: bool, opener: Option<&NewWindowFeatures>, f: impl for<'a> FnOnce(WebViewBuilder<'a>) -> WebViewBuilder<'a>) -> wry::Result<WebView> {
        let gate = self.gate.get();
        if let Some(o) = opener {
            return host.put(gated(f(WebViewBuilder::new()), gate).with_related_view(o.opener.webview.clone()), bounds, visible);
        }
        if private {
            // Все вкладки инкогнито делят одну сессию в памяти, как в обычных браузерах.
            let rel = self.private.borrow().clone();
            return match rel {
                Some(r) => host.put(gated(f(WebViewBuilder::new()), gate).with_related_view(r), bounds, visible),
                None => {
                    let v = host.put(gated(f(WebViewBuilder::new()), gate).with_incognito(true), bounds, visible)?;
                    self.hook_context(&v, true);
                    *self.private.borrow_mut() = Some(v.webview());
                    Ok(v)
                }
            };
        }
        let mut ctx = self.main.borrow_mut();
        let v = host.put(gated(f(WebViewBuilder::new_with_web_context(&mut ctx)), gate), bounds, visible)?;
        if !self.hooked.replace(true) {
            self.hook_context(&v, false);
        }
        Ok(v)
    }

    pub fn end_private(&self) {
        *self.private.borrow_mut() = None;
    }

    fn hook_context(&self, v: &WebView, private: bool) {
        let Some(c) = v.webview().context() else { return };
        if !private {
            c.set_favicon_database_directory(Some(&self.dir.join("web/icons").to_string_lossy()));
            register_ext_scheme(&c);
        }
        let proxy = self.proxy.clone();
        c.connect_download_started(move |_, d| {
            let id = next_id();
            let total = |d: &wk::Download| d.response().map(|r| wk::URIResponseExt::content_length(&r)).unwrap_or(0);
            let p = proxy.clone();
            d.connect_created_destination(move |d, dest| {
                DLS.with(|m| m.borrow_mut().insert(id, d.clone()));
                let url = d.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
                let path = dest.strip_prefix("file://").map(|_| glib::filename_from_uri(dest).map(|x| x.0.to_string_lossy().into_owned()).unwrap_or_default()).unwrap_or_else(|| dest.into());
                let _ = p.send_event(Ev::Dl(DlEv::Start { id, url, path, total: total(d), private }));
            });
            let (p, last) = (proxy.clone(), Cell::new(0u64));
            d.connect_received_data(move |d, _| {
                let t = crate::store::now();
                if t - last.get() > 150 {
                    last.set(t);
                    let _ = p.send_event(Ev::Dl(DlEv::Progress { id, received: d.received_data_length(), total: total(d) }));
                }
            });
            let (p, failed) = (proxy.clone(), Rc::new(Cell::new(false)));
            let f = failed.clone();
            d.connect_failed(move |_, _| f.set(true));
            d.connect_finished(move |_| {
                DLS.with(|m| m.borrow_mut().remove(&id));
                let _ = p.send_event(Ev::Dl(DlEv::State { id, state: if failed.get() { "failed" } else { "done" } }));
            });
        });
    }
}

fn gated(b: WebViewBuilder<'_>, port: Option<u16>) -> WebViewBuilder<'_> {
    match port {
        Some(p) => b.with_proxy_config(wry::ProxyConfig::Http(wry::ProxyEndpoint { host: "127.0.0.1".into(), port: p.to_string() })),
        None => b,
    }
}

pub fn machine_id() -> Option<String> {
    std::fs::read_to_string("/etc/machine-id").ok().map(|s| s.trim().into())
}

pub fn created(v: &WebView) -> NewWindowResponse {
    NewWindowResponse::Create { webview: v.webview() }
}
/// WebKit сам не пускает окна без действия человека.
pub fn allow_new_window(_: &str) -> bool {
    true
}

pub fn raise(v: &WebView) {
    if let Some(l) = layer_of(v) {
        if let Some(o) = l.parent().and_then(|p| p.downcast::<gtk::Overlay>().ok()) {
            o.reorder_overlay(&l, -1);
        }
    }
}

/// Скругляет углы вида. Кадр сайта приходит с видеокарты и обрезку не замечает,
/// поэтому уголки закрашиваем сверху тем же фоном со свечением, что и в shell.css.
pub fn round(v: &WebView, _: &Window, r: f64, dark: bool, private: bool) {
    let Some(w) = layer_of(v) else { return };
    let now = (r, dark, private);
    unsafe {
        if let Some(c) = w.data::<Rc<Cell<(f64, bool, bool)>>>("qr") {
            if c.as_ref().replace(now) != now {
                w.queue_draw();
            }
            return;
        }
        let c = Rc::new(Cell::new(now));
        w.set_data("qr", c.clone());
        w.connect_local("draw", true, move |a| {
            let (Ok(w), Ok(cr)) = (a[0].get::<gtk::Widget>(), a[1].get::<cairo::Context>()) else { return Some(false.to_value()) };
            let (r, dark, private) = c.get();
            if r > 0.0 {
                corners(&w, &cr, r, dark, private);
            }
            Some(false.to_value())
        });
    }
}

/// Панели скругляет CSS: их фон прозрачный.
pub fn round_popup(_: &WebView, _: &Window, _: f64) {}

/// Тонкая рамка у окна расширения, чтобы оно не сливалось с сайтом.
pub fn frame_popup(v: &WebView, _: &Window) {
    let Some(w) = layer_of(v) else { return };
    unsafe {
        if w.data::<bool>("fr").is_some() {
            return;
        }
        w.set_data("fr", true);
    }
    w.connect_local("draw", true, |a| {
        if let (Ok(w), Ok(cr)) = (a[0].get::<gtk::Widget>(), a[1].get::<cairo::Context>()) {
            cr.rectangle(0.5, 0.5, w.allocated_width() as f64 - 1.0, w.allocated_height() as f64 - 1.0);
            cr.set_source_rgba(0.49, 0.53, 0.71, 0.9);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
        }
        Some(false.to_value())
    });
}

fn corners(w: &gtk::Widget, cr: &cairo::Context, r: f64, dark: bool, private: bool) -> Option<()> {
    use std::f64::consts::FRAC_PI_2 as Q;
    let (ww, wh) = (w.allocated_width() as f64, w.allocated_height() as f64);
    let top = w.toplevel()?;
    let (ox, oy) = w.translate_coordinates(&top, 0, 0)?;
    let (tw, th) = (top.allocated_width() as f64, top.allocated_height() as f64);
    cr.new_path();
    for (i, (x, y)) in [(0.0, 0.0), (ww, 0.0), (ww, wh), (0.0, wh)].into_iter().enumerate() {
        let (cx, cy) = (if x == 0.0 { r } else { ww - r }, if y == 0.0 { r } else { wh - r });
        let start = Q * (i as f64 + 2.0);
        cr.move_to(x, y);
        cr.arc(cx, cy, r, start, start + Q);
        cr.close_path();
    }
    cr.clip();
    let p = PALETTE.get();
    let f = |c: [u8; 3]| c.map(|x| x as f64);
    let ink = if dark { f(p.ink) } else { [238.0, 241.0, 255.0] };
    cr.set_source_rgb(ink[0] / 255.0, ink[1] / 255.0, ink[2] / 255.0);
    cr.paint().ok()?;
    let s = tw.max(th);
    // Снизу вверх: центр X, Y, радиус, цвет, прозрачность в центре и на 45%.
    let spots: &[(f64, f64, f64, [f64; 3], f64, f64)] = if private {
        &[(0.0, 0.0, 0.30, f(p.c[2]), 0.22, 0.121), (0.98, 1.0, 0.48, f(p.c[2]), 0.48, 0.17)]
    } else {
        &[(0.98, 1.0, 0.48, f(p.c[2]), 0.48, 0.17), (0.02, 0.98, 0.40, f(p.c[1]), 0.38, 0.13), (0.06, 0.02, 0.42, f(p.c[0]), 0.42, 0.15)]
    };
    for (x, y, k, c, a0, a1) in spots {
        let (cx, cy) = (x * tw - ox as f64, y * th - oy as f64);
        let g = cairo::RadialGradient::new(cx, cy, 0.0, cx, cy, k * s);
        for (at, a) in [(0.0, *a0), (0.45, *a1), (1.0, 0.0)] {
            g.add_color_stop_rgba(at, c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, a * p.glow);
        }
        cr.set_source(&g).ok()?;
        cr.paint().ok()?;
    }
    Some(())
}

pub fn hook_tab(v: &WebView, tab: u64, _win: u64, _private: bool, proxy: &Proxy) {
    let w = v.webview();
    VIEWS.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|x| x.upgrade().is_some());
        l.push(w.downgrade());
    });
    if let (Some(m), Some(f)) = (w.user_content_manager(), FILTER.with(|f| f.borrow().1)) {
        unsafe { sys::webkit_user_content_manager_add_filter(m.to_glib_none().0, f) };
    }
    let send = {
        let p = proxy.clone();
        move |e: TabEv| {
            let _ = p.send_event(Ev::Tab(tab, e));
        }
    };
    let uri = |w: &wk::WebView| w.uri().map(|u| u.to_string()).unwrap_or_default();
    let s = send.clone();
    w.connect_title_notify(move |w| s(TabEv::Title(w.title().map(|t| t.to_string()).unwrap_or_default())));
    let s = send.clone();
    w.connect_load_changed(move |w, e| match e {
        LoadEvent::Started => s(TabEv::Start(uri(w))),
        LoadEvent::Committed => {
            s(TabEv::Url(uri(w)));
            s(TabEv::Committed);
        }
        LoadEvent::Finished => s(TabEv::Finished),
        _ => {}
    });
    let s = send.clone();
    w.connect_uri_notify(move |w| {
        // Переходы внутри одностраничных сайтов.
        let u = uri(w);
        if !w.is_loading() && !u.is_empty() {
            s(TabEv::Url(u))
        }
    });
    let s = send.clone();
    w.connect_estimated_load_progress_notify(move |w| s(TabEv::Progress(w.estimated_load_progress())));
    let s = send.clone();
    w.connect_favicon_notify(move |w| {
        if let Some(png) = w.favicon().and_then(|f| {
            let i = cairo::ImageSurface::try_from(f).ok()?;
            let mut b = vec![];
            i.write_to_png(&mut b).ok()?;
            Some(b)
        }) {
            s(TabEv::Favicon(png));
        }
    });
    let s = send.clone();
    w.connect_is_playing_audio_notify(move |w| s(TabEv::Audio(w.is_playing_audio())));
    let s = send.clone();
    w.connect_enter_fullscreen(move |_| {
        s(TabEv::Fullscreen(true));
        true
    });
    let s = send.clone();
    w.connect_leave_fullscreen(move |_| {
        s(TabEv::Fullscreen(false));
        true
    });
    let s = send.clone();
    w.connect_permission_request(move |w, r| {
        let kind = if let Some(m) = r.downcast_ref::<wk::UserMediaPermissionRequest>() {
            use wk::UserMediaPermissionRequestExt;
            match (m.is_for_audio_device(), m.is_for_video_device()) {
                (true, true) => "camera_mic",
                (true, _) => "mic",
                (_, true) => "camera",
                _ => "screen",
            }
        } else if r.is::<wk::GeolocationPermissionRequest>() {
            "geo"
        } else if r.is::<wk::NotificationPermissionRequest>() {
            "notif"
        } else if r.is::<wk::PointerLockPermissionRequest>() {
            r.allow();
            return true;
        } else if r.is::<wk::MediaKeySystemPermissionRequest>() {
            "drm"
        } else if r.is::<wk::DeviceInfoPermissionRequest>() || r.is::<wk::WebsiteDataAccessPermissionRequest>() {
            r.deny();
            return true;
        } else {
            "other"
        };
        let Some(origin) = crate::net::origin(&uri(w)) else {
            r.deny();
            return true;
        };
        let id = next_id();
        PERMS.with(|p| p.borrow_mut().insert(id, r.clone()));
        s(TabEv::Perm { id, origin, kind });
        true
    });
    let s = send.clone();
    w.connect_load_failed(move |w, _, url, e| {
        if cfg!(debug_assertions) {
            eprintln!("quadro: {url}: {e:?}");
        }
        if e.matches(wk::PolicyError::FrameLoadInterruptedByPolicyChange) && w.back_forward_list().and_then(|l| wk::BackForwardListExt::current_item(&l)).is_none() {
            s(TabEv::Aborted);
            return true;
        }
        // Отмена и передача в загрузки ошибками не считаются.
        if e.matches(wk::NetworkError::Cancelled) || e.matches(wk::PolicyError::FrameLoadInterruptedByPolicyChange) || e.matches(gio::IOErrorEnum::Cancelled) {
            s(TabEv::Finished);
            return true;
        }
        let kind = if e.matches(gio::ResolverError::NotFound) || e.matches(gio::ResolverError::TemporaryFailure) {
            "dns"
        } else if e.matches(gio::IOErrorEnum::TimedOut) {
            "timeout"
        } else if e.matches(gio::IOErrorEnum::NetworkUnreachable) || e.matches(gio::IOErrorEnum::HostUnreachable) {
            "offline"
        } else if e.matches(wk::NetworkError::FileDoesNotExist) || e.matches(gio::IOErrorEnum::NotFound) {
            "file"
        } else if e.domain() == glib::Quark::from_str("g-tls-error-quark") {
            "tls"
        } else {
            "refused"
        };
        s(TabEv::Fail { url: url.into(), kind });
        true
    });
    let s = send.clone();
    w.connect_load_failed_with_tls_errors(move |_, url, _, _| {
        s(TabEv::Fail { url: url.into(), kind: "tls" });
        true
    });
    let s = send.clone();
    w.connect_web_process_terminated(move |_, _| s(TabEv::Crash));
    let s = send.clone();
    w.connect_close(move |_| s(TabEv::Close));

    let p = proxy.clone();
    w.connect_decide_policy(move |w, d, t| {
        use wk::{NavigationPolicyDecisionExt, NavigationType, PolicyDecisionExt, ResponsePolicyDecisionExt, URIResponseExt};
        match t {
            wk::PolicyDecisionType::NavigationAction => {
                let Some(n) = d.downcast_ref::<wk::NavigationPolicyDecision>() else { return false };
                let Some(a) = n.navigation_action() else { return false };
                let url = a.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
                let here = uri(w);
                // Сайты не могут увести вкладку на страницу расширения или в файлы диска.
                if (url.starts_with("qext:") && !here.starts_with("qext:") && a.is_user_gesture()) || url.starts_with("quadro:") {
                    d.ignore();
                    return true;
                }
                let ctrl = a.modifiers() & gdk::ModifierType::CONTROL_MASK.bits() != 0;
                if a.navigation_type() == NavigationType::LinkClicked && (a.mouse_button() == 2 || ctrl && a.mouse_button() == 1) {
                    let _ = p.send_event(Ev::OpenTab { opener: tab, url });
                    d.ignore();
                    return true;
                }
                false
            }
            wk::PolicyDecisionType::Response => {
                let Some(r) = d.downcast_ref::<wk::ResponsePolicyDecision>() else { return false };
                let attach = r.response().and_then(|x| x.http_headers()).and_then(|h| h.one("Content-Disposition")).is_some_and(|c| c.trim_start().to_ascii_lowercase().starts_with("attachment"));
                let bad = r.response().is_some_and(|x| x.status_code() >= 400);
                if bad && !r.is_mime_type_supported() {
                    let url = r.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
                    d.ignore();
                    if r.is_main_frame_main_resource() {
                        let _ = p.send_event(Ev::Tab(tab, TabEv::Fail { url, kind: "refused" }));
                    }
                    return true;
                }
                if attach || !r.is_mime_type_supported() {
                    d.download();
                    return true;
                }
                false
            }
            _ => false,
        }
    });
}

pub fn tune_view(v: &WebView, _dark: bool, _passwords: bool) {
    if let Some(s) = WebViewExt::settings(&v.webview()) {
        s.set_enable_smooth_scrolling(true);
        s.set_enable_media_stream(true);
        s.set_enable_encrypted_media(true);
        s.set_javascript_can_open_windows_automatically(false);
    }
}
pub fn set_palette(p: &'static crate::theme::Palette) {
    if !std::ptr::eq(PALETTE.replace(p), p) {
        for w in VIEWS.with(|l| l.borrow().iter().filter_map(|w| w.upgrade()).collect::<Vec<_>>()) {
            w.queue_draw();
        }
    }
}
pub fn set_dark(dark: bool) {
    if let Some(s) = gtk::Settings::default() {
        s.set_gtk_application_prefer_dark_theme(dark);
    }
}
pub fn set_muted(v: &WebView, m: bool) {
    v.webview().set_is_muted(m);
}
pub fn stop(v: &WebView) {
    v.webview().stop_loading();
}
pub fn reload(v: &WebView, hard: bool) {
    if hard {
        v.webview().reload_bypass_cache()
    } else {
        v.webview().reload()
    }
}
pub fn perm_respond(id: u64, ok: bool) {
    if let Some(r) = PERMS.with(|p| p.borrow_mut().remove(&id)) {
        if ok {
            r.allow()
        } else {
            r.deny()
        }
    }
}

// ───────────────────────── загрузки и файлы ─────────────────────────

pub fn set_downloads(dir: &str, ask: bool) {
    DL_CFG.with(|c| *c.borrow_mut() = (dir.into(), ask));
}
pub fn choose_download_path(path: &mut PathBuf) -> bool {
    let (dir, ask) = DL_CFG.with(|c| c.borrow().clone());
    let _ = std::fs::create_dir_all(&dir);
    if let Some(p) = super::unique(&dir, path) {
        *path = p;
    }
    if ask {
        match pick_save(path) {
            Some(p) => *path = p,
            None => return false,
        }
    }
    true
}
pub fn ask_download(_: u64) {}
pub fn dl_ctl(id: u64, op: &str) {
    if op == "cancel" {
        if let Some(d) = DLS.with(|m| m.borrow().get(&id).cloned()) {
            d.cancel();
        }
    }
}
pub fn download(v: &WebView, url: &str) {
    v.webview().download_uri(url);
}
pub fn open_path(p: &Path) {
    let _ = gio::AppInfo::launch_default_for_uri(&gio::File::for_path(p).uri(), gio::AppLaunchContext::NONE);
}
pub fn reveal(p: &Path) {
    if let Some(d) = p.parent() {
        open_path(d);
    }
}

fn dialog(title: &str, action: gtk::FileChooserAction, ok: &str, exts: &[&str], name: Option<&Path>) -> Option<PathBuf> {
    let d = gtk::FileChooserNative::new(Some(title), gtk::Window::NONE, action, Some(ok), Some("Отмена"));
    if let Some(n) = name {
        if let Some(dir) = n.parent().filter(|d| d.is_dir()) {
            d.set_current_folder(dir);
        }
        if let Some(f) = n.file_name() {
            d.set_current_name(&f.to_string_lossy());
        }
        d.set_do_overwrite_confirmation(true);
    }
    if !exts.is_empty() {
        let f = gtk::FileFilter::new();
        for e in exts {
            f.add_pattern(&format!("*.{e}"));
        }
        d.add_filter(f);
    }
    let r = d.run();
    let p = d.filename();
    d.destroy();
    (r == gtk::ResponseType::Accept).then_some(p).flatten()
}
pub fn pick_open(title: &str, exts: &[&str]) -> Option<PathBuf> {
    dialog(title, gtk::FileChooserAction::Open, "Открыть", exts, None)
}
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    dialog(title, gtk::FileChooserAction::SelectFolder, "Выбрать", &[], None)
}
pub fn pick_save(p: &Path) -> Option<PathBuf> {
    dialog("Сохранить как", gtk::FileChooserAction::Save, "Сохранить", &[], Some(p))
}

// ───────────────────────── блокировщик ─────────────────────────

pub fn set_blocker(b: Blocker, dir: &Path) {
    let rules = if b.enabled { b.webkit_rules() } else { String::new() };
    if FILTER.with(|f| f.borrow().0 == rules && (rules.is_empty() || f.borrow().1.is_some())) {
        return;
    }
    FILTER.with(|f| f.borrow_mut().0 = rules.clone());
    fn apply(f: Option<*mut sys::WebKitUserContentFilter>) {
        FILTER.with(|x| x.borrow_mut().1 = f);
        for m in VIEWS.with(|l| l.borrow().iter().filter_map(|w| w.upgrade()?.user_content_manager()).collect::<Vec<_>>()) {
            m.remove_all_filters();
            if let Some(f) = f {
                unsafe { sys::webkit_user_content_manager_add_filter(m.to_glib_none().0, f) };
            }
        }
    }
    if rules.is_empty() {
        return apply(None);
    }
    unsafe extern "C" fn done(src: *mut glib::gobject_ffi::GObject, res: *mut gio::ffi::GAsyncResult, _: glib::ffi::gpointer) {
        let mut err = std::ptr::null_mut();
        let f = sys::webkit_user_content_filter_store_save_finish(src as *mut _, res, &mut err);
        if f.is_null() {
            let e: glib::Error = from_glib_full(err);
            eprintln!("quadro: правила защиты не собрались: {e}");
        } else {
            apply(Some(f)); // ссылка живёт до замены правил
        }
    }
    unsafe {
        let path = dir.join("web/filters").to_string_lossy().into_owned();
        let store = sys::webkit_user_content_filter_store_new(path.to_glib_none().0);
        let bytes = glib::Bytes::from_owned(rules.into_bytes());
        sys::webkit_user_content_filter_store_save(store, "shield".to_glib_none().0, bytes.to_glib_none().0, std::ptr::null_mut(), Some(done), std::ptr::null_mut());
        glib::gobject_ffi::g_object_unref(store as *mut _);
    }
}

// ───────────────────────── расширения ─────────────────────────

pub fn ext_sync(list: &[Extension]) {
    EXTS.with(|m| *m.borrow_mut() = list.iter().filter(|e| e.enabled).map(|e| (e.id.clone(), e.clone())).collect());
}
pub fn ext_install(_: &WebView, _: &Extension, _: &Proxy) {}
pub fn ext_enable(_: &WebView, _: &str, _: bool) {}
pub fn ext_remove(_: &WebView, _: &str) {}

fn shim(e: &Extension, page: bool) -> String {
    let cfg = json!({
        "id": e.id, "handler": format!("q_{}", e.id), "manifest": e.manifest, "messages": e.messages, "page": page,
        "lang": std::env::var("LANG").ok().and_then(|l| l.get(..2).map(String::from)).unwrap_or("ru".into()),
    });
    format!("({})({cfg});", include_str!("../../ui/ext_shim.js"))
}

/// Ставит скрипты расширений во вкладку. Каждое живёт в своём изолированном мире:
/// сайт не видит ни его переменных, ни chrome.*.
pub fn ext_attach(v: &WebView, tab: u64, exts: &[Extension], proxy: &Proxy) {
    use wk::{UserContentInjectedFrames as Fr, UserScript, UserScriptInjectionTime as At};
    let w = v.webview();
    let Some(m) = w.user_content_manager() else { return };
    m.remove_all_scripts();
    for e in exts.iter().filter(|e| e.enabled) {
        let world = format!("ext_{}", e.id);
        let scripts = e.manifest["content_scripts"].as_array().cloned().unwrap_or_default();
        connect_bridge(&m, &e.id, Some(&world), From_::Tab(tab), proxy);
        m.add_script(&UserScript::for_world(&shim(e, false), Fr::AllFrames, At::Start, &world, &[], &[]));
        for (n, c) in scripts.iter().enumerate() {
            let read = |k: &str| -> String {
                c[k].as_array().into_iter().flatten().filter_map(|f| std::fs::read_to_string(e.file(f.as_str()?)?).ok()).collect::<Vec<_>>().join("\n;\n")
            };
            let rule = json!({"m": c["matches"], "x": c["exclude_matches"], "ig": c["include_globs"], "xg": c["exclude_globs"], "blank": c["match_about_blank"]});
            let frames = if c["all_frames"] == true { Fr::AllFrames } else { Fr::TopFrame };
            // world: MAIN просит работать прямо в странице, без chrome.*
            let main = c["world"] == "MAIN";
            let css = read("css");
            if !css.is_empty() {
                let js = format!("__quadro_rt.match({rule})&&__quadro_rt.css({});", json!(css));
                m.add_script(&UserScript::for_world(&js, frames, At::Start, &world, &[], &[]));
            }
            let js = read("js");
            if !js.is_empty() {
                let at = if c["run_at"] == "document_start" { At::Start } else { At::End };
                let src = if main {
                    format!("if(({})({rule},location))(function(){{\n{js}\n}})();\n//# sourceURL=ext-{}-{n}.js", include_str!("../../ui/ext_match.js"), e.id)
                } else {
                    format!("if(__quadro_rt.match({rule}))(function(){{\n{js}\n}}).call(globalThis);\n//# sourceURL=ext-{}-{n}.js", e.id)
                };
                m.add_script(&if main { UserScript::new(&src, frames, at, &[], &[]) } else { UserScript::for_world(&src, frames, at, &world, &[], &[]) });
            }
        }
    }
}

type Bridge = (String, From_, Proxy);

/// Канал chrome.* → Rust с ответом. Имя канала привязано к расширению самим движком,
/// подделать чужой ID скрипт не может.
fn connect_bridge(m: &wk::UserContentManager, ext: &str, world: Option<&str>, from: From_, proxy: &Proxy) {
    let name = format!("q_{ext}");
    unsafe {
        if m.data::<HashSet<String>>("qb").is_none() {
            m.set_data("qb", HashSet::<String>::new());
        }
        if !m.data::<HashSet<String>>("qb").unwrap().as_mut().insert(name.clone()) {
            return;
        }
        unsafe extern "C" fn got(_: *mut sys::WebKitUserContentManager, val: *mut jsc_sys::JSCValue, reply: *mut sys::WebKitScriptMessageReply, data: glib::ffi::gpointer) -> glib::ffi::gboolean {
            let (ext, from, proxy) = &*(data as *const Bridge);
            let val: javascriptcore::Value = from_glib_none(val);
            let id = next_id();
            sys::webkit_script_message_reply_ref(reply);
            use javascriptcore::ValueExt;
            let v: Value = serde_json::from_str(&val.to_str()).unwrap_or(Value::Null);
            REPLIES.with(|r| r.borrow_mut().insert(id, (reply, val)));
            let _ = proxy.send_event(Ev::ExtCall { ext: ext.clone(), from: from.clone(), method: v["m"].as_str().unwrap_or("").into(), args: v["a"].clone(), reply: id });
            1
        }
        unsafe extern "C" fn free(d: glib::ffi::gpointer, _: *mut glib::gobject_ffi::GClosure) {
            drop(Box::from_raw(d as *mut Bridge));
        }
        let sig = std::ffi::CString::new(format!("script-message-with-reply-received::{name}")).unwrap();
        let data: Box<Bridge> = Box::new((ext.into(), from, proxy.clone()));
        let ptr: *mut sys::WebKitUserContentManager = m.to_glib_none().0;
        #[allow(clippy::missing_transmute_annotations)]
        glib::gobject_ffi::g_signal_connect_data(ptr as *mut _, sig.as_ptr(), Some(std::mem::transmute(got as *const ())), Box::into_raw(data) as _, Some(free), 0);
        let w = world.map(|w| std::ffi::CString::new(w).unwrap());
        sys::webkit_user_content_manager_register_script_message_handler_with_reply(ptr, name.to_glib_none().0, w.as_ref().map_or(std::ptr::null(), |w| w.as_ptr()));
    }
}

pub fn ext_reply(id: u64, v: &Value) {
    use javascriptcore::ValueExt;
    let Some((r, val)) = REPLIES.with(|m| m.borrow_mut().remove(&id)) else { return };
    unsafe {
        if let Some(ctx) = val.context() {
            let s = javascriptcore::Value::new_string(&ctx, Some(&v.to_string()));
            sys::webkit_script_message_reply_return_value(r, s.to_glib_none().0);
        }
        sys::webkit_script_message_reply_unref(r);
    }
}

/// Событие из Rust в расширение. `world` пуст для его собственных страниц.
pub fn ext_push(v: &WebView, ext: &str, page: bool, kind: &str, data: &Value) {
    let world = format!("ext_{ext}");
    let js = format!("globalThis.__quadro_rt&&__quadro_rt.push({},{data});undefined", json!(kind));
    v.webview().evaluate_javascript(&js, (!page).then_some(world.as_str()), None, gio::Cancellable::NONE, |_| {});
}

/// scripting.executeScript: возвращает JSON результата.
pub fn ext_exec(v: &WebView, ext: &str, main: bool, js: &str, done: impl FnOnce(Value) + 'static) {
    use javascriptcore::ValueExt;
    let world = format!("ext_{ext}");
    v.webview().evaluate_javascript(js, (!main).then_some(world.as_str()), None, gio::Cancellable::NONE, move |r| {
        done(r.ok().and_then(|v| serde_json::from_str(&v.to_json(0)?).ok()).unwrap_or(Value::Null))
    });
}

/// Собственная страница расширения: фоновая, всплывающая или настройки во вкладке.
#[allow(clippy::too_many_arguments)]
pub fn ext_page(ctx: &Ctx, host: &Host, e: &Extension, url: &str, from: From_, bounds: wry::Rect, visible: bool, tab: Option<u64>, proxy: &Proxy) -> wry::Result<WebView> {
    let v = ctx.build(host, bounds, visible, false, None, |b| {
        b.with_focused(false).with_devtools(true).with_transparent(false).with_new_window_req_handler(|_, _| NewWindowResponse::Deny).with_download_started_handler(|_, p| choose_download_path(p))
    })?;
    let w = v.webview();
    let m = w.user_content_manager().expect("ucm");
    if let Some(t) = tab {
        hook_tab(&v, t, 0, false, proxy);
    }
    connect_bridge(&m, &e.id, None, from, proxy);
    m.add_script(&wk::UserScript::new(&shim(e, true), wk::UserContentInjectedFrames::TopFrame, wk::UserScriptInjectionTime::Start, &[], &[]));
    if !e.host_patterns().is_empty() {
        // Расширениям с доступом к сайтам положены запросы к ним без CORS.
        if let Some(s) = WebViewExt::settings(&w) {
            s.set_disable_web_security(true);
        }
    }
    let (own, p, t) = (format!("qext://{}/", e.id), proxy.clone(), tab.unwrap_or(0));
    w.connect_decide_policy(move |w, d, k| {
        use wk::{NavigationPolicyDecisionExt, PolicyDecisionExt};
        if k == wk::PolicyDecisionType::Response {
            return false;
        }
        let Some(n) = d.downcast_ref::<wk::NavigationPolicyDecision>() else { return false };
        let url = n.navigation_action().and_then(|a| a.request()?.uri()).map(|u| u.to_string()).unwrap_or_default();
        if url.starts_with(&own) || url == "about:blank" || url.starts_with("about:srcdoc") {
            return false;
        }
        // Мост chrome.* не должен достаться чужому сайту: внешние ссылки открываем отдельно.
        d.ignore();
        let main = w.uri().is_some_and(|u| u.starts_with(&own));
        if main && url.starts_with("http") {
            let _ = p.send_event(Ev::OpenTab { opener: t, url });
        }
        true
    });
    v.load_url(url)?;
    Ok(v)
}

pub fn ext_url(id: &str, page: &str) -> String {
    format!("qext://{id}/{page}")
}

pub fn on_blur(v: &WebView, win: u64, proxy: &Proxy) {
    let p = proxy.clone();
    v.webview().connect_focus_out_event(move |_, _| {
        let _ = p.send_event(Ev::ExtBlur(win));
        glib::Propagation::Proceed
    });
}

fn mime(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

fn background_html(e: &Extension) -> Option<String> {
    let b = &e.manifest["background"];
    if let Some(p) = b["page"].as_str() {
        return std::fs::read_to_string(e.file(p)?).ok();
    }
    let module = b["type"] == "module";
    let files: Vec<String> = match b["service_worker"].as_str() {
        Some(s) => vec![s.into()],
        None => b["scripts"].as_array()?.iter().filter_map(|s| s.as_str().map(Into::into)).collect(),
    };
    let tags: String = files.iter().map(|f| format!("<script{} src=\"/{}\"></script>", if module { " type=module" } else { "" }, f.trim_start_matches('/').replace('"', ""))).collect();
    Some(format!("<!doctype html><meta charset=utf-8>{tags}"))
}
pub fn has_background(e: &Extension) -> bool {
    e.manifest["background"].is_object()
}

fn register_ext_scheme(c: &wk::WebContext) {
    use wk::{SecurityManagerExt, URISchemeRequestExt};
    if let Some(s) = c.security_manager() {
        s.register_uri_scheme_as_secure("qext");
        s.register_uri_scheme_as_cors_enabled("qext");
    }
    c.register_uri_scheme("qext", |r| {
        let fail = |r: &wk::URISchemeRequest| r.finish_error(&mut glib::Error::new(gio::IOErrorEnum::NotFound, "нет файла"));
        let url = r.uri().map(|u| u.to_string()).unwrap_or_default();
        let Ok(u) = url::Url::parse(&url) else { return fail(r) };
        let Some(e) = EXTS.with(|m| m.borrow().get(u.host_str().unwrap_or("")).cloned()) else { return fail(r) };
        let path = percent(u.path().trim_start_matches('/'));
        let own = r.web_view().and_then(|w| w.uri()).is_some_and(|p| p.starts_with(&format!("qext://{}/", e.id)));
        if !own && !accessible(&e, &path) {
            return fail(r);
        }
        let body = if path == "_background.html" { background_html(&e).map(String::into_bytes) } else { e.file(&path).and_then(|f| std::fs::read(f).ok()) };
        match body {
            Some(b) => {
                let n = b.len() as i64;
                r.finish(&gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(b)), n, Some(mime(&path)))
            }
            None => fail(r),
        }
    });
}
fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut o, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(x) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                o.push(x);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}
/// web_accessible_resources: что из расширения доступно сайтам.
fn accessible(e: &Extension, path: &str) -> bool {
    let w = &e.manifest["web_accessible_resources"];
    w.as_array().into_iter().flatten().any(|x| match x.as_str() {
        Some(p) => glob(p.trim_start_matches('/'), path),
        None => x["resources"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).any(|p| glob(p.trim_start_matches('/'), path)),
    })
}
fn glob(p: &str, s: &str) -> bool {
    match p.split_once('*') {
        None => p == s,
        Some((a, rest)) => s.strip_prefix(a).is_some_and(|t| rest.is_empty() || (0..=t.len()).filter(|i| t.is_char_boundary(*i)).any(|i| glob(rest, &t[i..]))),
    }
}
