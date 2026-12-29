//! Windows: WebView2 (Chromium). Расширения исполняет сам движок.

use crate::{
    app::{next_id, DlEv, Ev, From_, TabEv},
    ext::Extension,
    net::Blocker,
};
use serde_json::Value;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};
use tao::{event_loop::EventLoopProxy, platform::windows::WindowBuilderExtWindows, window::Window};
use webview2_com::{take_pwstr, Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn},
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT},
            Shell::ShellExecuteW,
            WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL},
        },
    },
};
use wry::{
    http::{Request, Response},
    NewWindowFeatures, NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

pub const CAN_PAUSE: bool = true;
pub const NATIVE_EXT: bool = true;

type Proxy = EventLoopProxy<Ev>;
type Protocol = fn(Request<Vec<u8>>) -> Response<Cow<'static, [u8]>>;
type Asked = (ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral, Proxy, bool);
type R = windows::core::Result<()>;

thread_local! {
    static PERMS: RefCell<HashMap<u64, (ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral)>> = RefCell::default();
    static DLS: RefCell<HashMap<u64, ICoreWebView2DownloadOperation>> = RefCell::default();
    static ASK: RefCell<HashMap<u64, Asked>> = RefCell::default();
    static DL_CFG: RefCell<(PathBuf, bool)> = RefCell::default();
    static BLOCK: RefCell<Blocker> = RefCell::default();
    static PATTERNS: RefCell<Rc<Vec<HSTRING>>> = RefCell::default();
    /// Какие шаблоны уже стоят в каждом виде.
    static APPLIED: RefCell<HashMap<isize, Rc<Vec<HSTRING>>>> = RefCell::default();
    static SIZES: RefCell<HashMap<isize, (i32, i32, f64)>> = RefCell::default();
    static POPUPS: RefCell<Vec<(String, bool)>> = RefCell::default();
}

/// Строка из COM-метода вида `fn(*mut PWSTR)`.
fn text(f: impl FnOnce(*mut PWSTR) -> R) -> String {
    let mut p = PWSTR::null();
    if f(&mut p).is_ok() {
        take_pwstr(p)
    } else {
        String::new()
    }
}
fn flag(f: impl FnOnce(*mut BOOL) -> R) -> bool {
    let mut b = BOOL(0);
    f(&mut b).is_ok() && b.as_bool()
}
fn num(f: impl FnOnce(*mut i64) -> R) -> u64 {
    let mut n = 0;
    let _ = f(&mut n);
    n.max(0) as u64
}

pub fn init() {}

/// Без движка показывать нечего: объясняем, что делать.
pub fn fatal(e: &str) -> ! {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONWARNING, MB_YESNO};
    let t = HSTRING::from(format!("Движок Microsoft WebView2 не запустился. Без него Quadro не откроется.\n\nОткрыть страницу, где его можно скачать?\n\nПодробности: {e}"));
    unsafe {
        if MessageBoxW(None, &t, w!("Quadro"), MB_YESNO | MB_ICONWARNING) == IDYES {
            ShellExecuteW(None, w!("open"), w!("https://developer.microsoft.com/microsoft-edge/webview2/"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
    std::process::exit(1)
}

pub fn window_builder(b: tao::window::WindowBuilder) -> tao::window::WindowBuilder {
    use tao::platform::windows::IconExtWindows;
    b.with_undecorated_shadow(true).with_window_icon(tao::window::Icon::from_resource(1, None).ok())
}

#[derive(Clone)]
pub struct Host {
    window: Rc<Window>,
}
pub fn make_host(w: &Rc<Window>) -> Host {
    Host { window: w.clone() }
}
pub fn settle(_: &Host) {}
pub fn hook_window_keys(_: &Host, _: u64, _: &Proxy) {}

fn key_name(vk: u32) -> Option<&'static str> {
    const L: &str = "abcdefghijklmnopqrstuvwxyz";
    const D: &str = "0123456789";
    const F: [&str; 12] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];
    Some(match vk {
        0x41..=0x5A => &L[vk as usize - 0x41..][..1],
        0x30..=0x39 => &D[vk as usize - 0x30..][..1],
        0x60 => "0",
        0x70..=0x7B => F[vk as usize - 0x70],
        0x09 => "tab",
        0x21 => "pageup",
        0x22 => "pagedown",
        0x25 => "left",
        0x27 => "right",
        0x2E => "delete",
        0xBB | 0x6B => "=",
        0xBD | 0x6D => "-",
        0xBC => ",",
        _ => return None,
    })
}

pub fn hook_keys(v: &WebView, win: u64, proxy: &Proxy) {
    let p = proxy.clone();
    let h = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, a| {
        let Some(a) = a else { return Ok(()) };
        let (mut kind, mut vk) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
        unsafe {
            a.KeyEventKind(&mut kind)?;
            a.VirtualKey(&mut vk)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                return Ok(());
            }
            let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
            if let Some(c) = key_name(vk).and_then(|k| super::shortcut(down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU), k)) {
                a.SetHandled(true)?;
                let _ = p.send_event(Ev::Key(win, c));
            }
        }
        Ok(())
    }));
    let _ = unsafe { v.controller().add_AcceleratorKeyPressed(&h, &mut 0) };
}

// ───────────────────────── создание видов ─────────────────────────

pub struct Ctx {
    main: RefCell<WebContext>,
    ui: RefCell<WebContext>,
    main_env: RefCell<Option<ICoreWebView2Environment>>,
    ui_env: RefCell<Option<ICoreWebView2Environment>>,
    gate: Cell<Option<u16>>,
}

impl Ctx {
    pub fn new(dir: &Path, _: Proxy) -> Self {
        Self {
            main: RefCell::new(WebContext::new(Some(dir.join("web")))),
            ui: RefCell::new(WebContext::new(Some(dir.join("ui")))),
            main_env: RefCell::default(),
            ui_env: RefCell::default(),
            gate: Cell::new(None),
        }
    }

    /// Работает, пока не открыт ни один сайт: движок читает настройку при запуске.
    pub fn set_proxy(&self, port: Option<u16>) {
        if self.main_env.borrow().is_none() {
            self.gate.set(port);
        }
    }
    fn args(&self) -> String {
        let base = "--disable-features=msWebOOUI,msPdfOOUI";
        match self.gate.get() {
            // WebRTC мимо шлюза не пускаем: иначе сайт узнал бы настоящий адрес.
            Some(p) => format!("{base} --proxy-server=http://127.0.0.1:{p} --webrtc-ip-handling-policy=disable_non_proxied_udp --force-webrtc-ip-handling-policy=disable_non_proxied_udp"),
            None => base.into(),
        }
    }

    pub fn build_ui(&self, host: &Host, bounds: wry::Rect, visible: bool, handler: Protocol, f: impl for<'a> FnOnce(WebViewBuilder<'a>) -> WebViewBuilder<'a>) -> wry::Result<WebView> {
        let env = self.ui_env.borrow().clone();
        let mut ctx = self.ui.borrow_mut();
        let b = match env {
            Some(e) => WebViewBuilder::new().with_environment(e),
            None => WebViewBuilder::new_with_web_context(&mut ctx),
        };
        let v = f(b).with_bounds(bounds).with_visible(visible).with_custom_protocol(crate::assets::SCHEME.into(), move |_, r| handler(r)).build_as_child(&*host.window)?;
        *self.ui_env.borrow_mut() = Some(v.environment());
        set_bounds(&v, bounds);
        Ok(v)
    }

    pub fn build(&self, host: &Host, bounds: wry::Rect, visible: bool, private: bool, opener: Option<&NewWindowFeatures>, f: impl for<'a> FnOnce(WebViewBuilder<'a>) -> WebViewBuilder<'a>) -> wry::Result<WebView> {
        let env = opener.map(|o| o.opener.environment.clone()).or_else(|| self.main_env.borrow().clone());
        let tune = |b: WebViewBuilder<'_>| {
            f(b).with_bounds(bounds)
                .with_visible(visible)
                .with_incognito(private)
                .with_browser_extensions_enabled(true)
                // Свой список флагов нужен, чтобы wry не выключил SmartScreen.
                .with_additional_browser_args(self.args())
                .build_as_child(&*host.window)
        };
        // При готовом окружении контекст не занимаем: создание вида крутит цикл
        // сообщений, и внутри может понадобиться ещё один вид.
        let v = match env {
            Some(e) => tune(WebViewBuilder::new().with_environment(e))?,
            None => tune(WebViewBuilder::new_with_web_context(&mut self.main.borrow_mut()))?,
        };
        *self.main_env.borrow_mut() = Some(v.environment());
        set_bounds(&v, bounds);
        Ok(v)
    }
    pub fn end_private(&self) {}
}

pub fn machine_id() -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY};
    let (mut b, mut n) = ([0u16; 64], 128u32);
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\Cryptography"), w!("MachineGuid"), RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY, None, Some(b.as_mut_ptr() as _), Some(&mut n)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}

/// Ядро VPN закроется вместе с браузером, даже если тот упадёт.
pub fn tie_to_us(c: &std::process::Child) {
    use std::{os::windows::io::AsRawHandle, sync::OnceLock};
    use windows::Win32::{
        Foundation::HANDLE,
        System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE},
    };
    static JOB: OnceLock<isize> = OnceLock::new();
    unsafe {
        let j = *JOB.get_or_init(|| {
            let Ok(j) = CreateJobObjectW(None, PCWSTR::null()) else { return 0 };
            let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(j, JobObjectExtendedLimitInformation, &i as *const _ as _, std::mem::size_of_val(&i) as u32);
            j.0 as isize
        });
        if j != 0 {
            let _ = AssignProcessToJobObject(HANDLE(j as _), HANDLE(c.as_raw_handle() as _));
        }
    }
}

pub fn created(v: &WebView) -> NewWindowResponse {
    NewWindowResponse::Create { webview: v.webview() }
}

/// Окна, которые сайт открыл без нажатия человека, не пускаем. Обработчик в `hook`
/// срабатывает раньше и записывает, было ли нажатие.
pub fn allow_new_window(url: &str) -> bool {
    POPUPS.with(|l| {
        let mut l = l.borrow_mut();
        l.iter().position(|x| x.0 == url).is_none_or(|i| l.remove(i).1)
    })
}

pub fn set_bounds(v: &WebView, r: wry::Rect) {
    let h = v.hwnd();
    let d = unsafe { GetDpiForWindow(h) };
    let k = if d == 0 { 1.0 } else { d as f64 / 96.0 };
    let z = r.size.to_physical::<i32>(k);
    SIZES.with(|m| m.borrow_mut().insert(h.0 as isize, (z.width, z.height, k)));
    let _ = v.set_bounds(r);
}
pub fn set_visible(v: &WebView, on: bool) {
    let _ = v.set_visible(on);
}
pub fn raise(v: &WebView) {
    let _ = unsafe { SetWindowPos(v.hwnd(), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

fn region(h: HWND, r: f64) {
    let Some((w, z, k)) = SIZES.with(|m| m.borrow().get(&(h.0 as isize)).copied()) else { return };
    unsafe {
        if r <= 0.0 {
            SetWindowRgn(h, None, true);
        } else {
            let d = (r * 2.0 * k) as i32;
            // Областью дальше владеет система.
            SetWindowRgn(h, Some(CreateRoundRectRgn(0, 0, w + 1, z + 1, d, d)), true);
        }
    }
}
pub fn round(v: &WebView, _: &Window, r: f64, _: bool, _: bool) {
    region(v.hwnd(), r)
}
pub fn round_popup(v: &WebView, _: &Window, r: f64) {
    region(v.hwnd(), r)
}
pub fn frame_popup(v: &WebView, _: &Window) {
    region(v.hwnd(), 14.0)
}

pub fn hook_tab(v: &WebView, tab: u64, _win: u64, private: bool, proxy: &Proxy) {
    if let Err(e) = unsafe { hook(v, tab, private, proxy) } {
        eprintln!("quadro: {e}");
    }
}

fn source(w: &ICoreWebView2) -> String {
    text(|p| unsafe { w.Source(p) })
}

unsafe fn hook(v: &WebView, tab: u64, private: bool, proxy: &Proxy) -> R {
    let w = v.webview();
    // Номер окна мог достаться от закрытой вкладки.
    APPLIED.with(|a| a.borrow_mut().remove(&(v.hwnd().0 as isize)));
    let p = proxy.clone();
    let send = move |e: TabEv| {
        let _ = p.send_event(Ev::Tab(tab, e));
    };
    let t = &mut 0i64;

    let s = send.clone();
    let h = DocumentTitleChangedEventHandler::create(Box::new(move |w, _| {
        if let Some(w) = w {
            s(TabEv::Title(text(|p| unsafe { w.DocumentTitle(p) })));
        }
        Ok(())
    }));
    w.add_DocumentTitleChanged(&h, t)?;

    let s = send.clone();
    let h = NavigationStartingEventHandler::create(Box::new(move |_, a| {
        if let Some(a) = a {
            let u = text(|p| unsafe { a.Uri(p) });
            if u.starts_with("quadro:") {
                unsafe { a.SetCancel(true)? };
            } else {
                s(TabEv::Start(u));
            }
        }
        Ok(())
    }));
    w.add_NavigationStarting(&h, t)?;

    let s = send.clone();
    let h = SourceChangedEventHandler::create(Box::new(move |w, _| {
        if let Some(u) = w.map(|w| source(&w)).filter(|u| !u.is_empty() && u != "about:blank") {
            s(TabEv::Url(u));
        }
        Ok(())
    }));
    w.add_SourceChanged(&h, t)?;

    // Показывает ли движок свою страницу ошибки.
    let failed = Rc::new(Cell::new(false));
    let (s, f) = (send.clone(), failed.clone());
    let h = ContentLoadingEventHandler::create(Box::new(move |_, a| {
        f.set(a.is_some_and(|a| flag(|b| unsafe { a.IsErrorPage(b) })));
        if !f.get() {
            s(TabEv::Committed);
        }
        s(TabEv::Progress(0.6));
        Ok(())
    }));
    w.add_ContentLoading(&h, t)?;

    let s = send.clone();
    let h = NavigationCompletedEventHandler::create(Box::new(move |w, a| {
        let (Some(w), Some(a)) = (w, a) else { return Ok(()) };
        let mut st = COREWEBVIEW2_WEB_ERROR_STATUS::default();
        unsafe { a.WebErrorStatus(&mut st)? };
        let kind = if flag(|b| unsafe { a.IsSuccess(b) }) {
            None
        } else {
            match st {
                COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => Some("dns"),
                COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => Some("offline"),
                COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => Some("timeout"),
                COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => Some("refused"),
                COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
                | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
                | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
                | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => Some("tls"),
                // Отмена, загрузка файла, ответ 404: показываем то, что есть в движке.
                _ => None,
            }
        };
        match kind {
            Some(kind) => s(TabEv::Fail { url: source(&w), kind }),
            // Ссылка в новой вкладке оказалась файлом: вкладка не нужна.
            None if st == COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED && matches!(source(&w).as_str(), "" | "about:blank") => s(TabEv::Aborted),
            // Шлюз VPN отказал в соединении: движок называет это неизвестной ошибкой.
            None if failed.get() && st == COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN => s(TabEv::Fail { url: source(&w), kind: "refused" }),
            None => s(TabEv::Finished),
        }
        Ok(())
    }));
    w.add_NavigationCompleted(&h, t)?;

    let s = send.clone();
    let h = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |w, _| {
        if let Some(w) = w {
            s(TabEv::Fullscreen(flag(|b| unsafe { w.ContainsFullScreenElement(b) })));
        }
        Ok(())
    }));
    w.add_ContainsFullScreenElementChanged(&h, t)?;

    let s = send.clone();
    let h = ProcessFailedEventHandler::create(Box::new(move |_, a| {
        let mut k = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(a) = a {
            unsafe { a.ProcessFailedKind(&mut k)? };
            if k == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED || k == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                s(TabEv::Crash);
            }
        }
        Ok(())
    }));
    w.add_ProcessFailed(&h, t)?;

    let s = send.clone();
    let h = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
        s(TabEv::Close);
        Ok(())
    }));
    w.add_WindowCloseRequested(&h, t)?;

    let h = NewWindowRequestedEventHandler::create(Box::new(move |_, a| {
        if let Some(a) = a {
            let (u, user) = (text(|p| unsafe { a.Uri(p) }), flag(|b| unsafe { a.IsUserInitiated(b) }));
            POPUPS.with(|l| l.borrow_mut().push((u, user)));
        }
        Ok(())
    }));
    w.add_NewWindowRequested(&h, t)?;

    let s = send.clone();
    let h = PermissionRequestedEventHandler::create(Box::new(move |_, a| {
        let Some(a) = a else { return Ok(()) };
        let mut k = COREWEBVIEW2_PERMISSION_KIND::default();
        unsafe { a.PermissionKind(&mut k)? };
        let kind = match k {
            COREWEBVIEW2_PERMISSION_KIND_CAMERA => "camera",
            COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "mic",
            COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "geo",
            COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => "notif",
            COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "clipboard",
            COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => return Ok(()),
            _ => "other",
        };
        let Some(origin) = crate::net::origin(&text(|p| unsafe { a.Uri(p) })) else { return Ok(()) };
        // Решения храним сами, в профиль движка не пишем.
        if let Ok(a3) = a.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
            unsafe { a3.SetSavesInProfile(false)? };
        }
        let id = next_id();
        let d = unsafe { a.GetDeferral()? };
        PERMS.with(|p| p.borrow_mut().insert(id, (a, d)));
        s(TabEv::Perm { id, origin, kind });
        Ok(())
    }));
    w.add_PermissionRequested(&h, t)?;

    if let Ok(w4) = w.cast::<ICoreWebView2_4>() {
        let p = proxy.clone();
        let h = DownloadStartingEventHandler::create(Box::new(move |_, a| {
            let Some(a) = a else { return Ok(()) };
            let id = next_id();
            unsafe { a.SetHandled(true)? };
            if DL_CFG.with(|c| c.borrow().1) {
                // Окно выбора нельзя открывать внутри события: откладываем до цикла сообщений.
                let d = unsafe { a.GetDeferral()? };
                ASK.with(|m| m.borrow_mut().insert(id, (a, d, p.clone(), private)));
                let _ = p.send_event(Ev::AskDl(id));
                return Ok(());
            }
            unsafe { track(id, &a, &p, private) }
        }));
        w4.add_DownloadStarting(&h, t)?;
    }

    if let Ok(w8) = w.cast::<ICoreWebView2_8>() {
        let s = send.clone();
        let h = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |w, _| {
            if let Some(w) = w.and_then(|w| w.cast::<ICoreWebView2_8>().ok()) {
                s(TabEv::Audio(flag(|b| unsafe { w.IsDocumentPlayingAudio(b) })));
            }
            Ok(())
        }));
        w8.add_IsDocumentPlayingAudioChanged(&h, t)?;
    }

    if let Ok(w15) = w.cast::<ICoreWebView2_15>() {
        let s = send.clone();
        let h = FaviconChangedEventHandler::create(Box::new(move |w, _| {
            let Some(w) = w.and_then(|w| w.cast::<ICoreWebView2_15>().ok()) else { return Ok(()) };
            let s = s.clone();
            let got = GetFaviconCompletedHandler::create(Box::new(move |_, st| {
                let Some(st) = st else { return Ok(()) };
                let (mut out, mut buf) = (vec![], [0u8; 8192]);
                loop {
                    let mut n = 0u32;
                    let r = unsafe { st.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut n)) };
                    if r.is_err() || n == 0 || out.len() > 1 << 20 {
                        break;
                    }
                    out.extend_from_slice(&buf[..n as usize]);
                }
                if !out.is_empty() {
                    s(TabEv::Favicon(out));
                }
                Ok(())
            }));
            unsafe { w.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &got) }
        }));
        w15.add_FaviconChanged(&h, t)?;
    }

    let env = v.environment();
    let h = WebResourceRequestedEventHandler::create(Box::new(move |w, a| {
        let (Some(w), Some(a)) = (w, a) else { return Ok(()) };
        let mut c = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
        unsafe { a.ResourceContext(&mut c)? };
        if c == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
            return Ok(());
        }
        let r = unsafe { a.Request()? };
        let url = text(|p| unsafe { r.Uri(p) });
        if BLOCK.with(|b| b.borrow().blocks(&source(&w), &url)) {
            unsafe { a.SetResponse(&env.CreateWebResourceResponse(None, 403, w!("Blocked"), w!(""))?)? };
        }
        Ok(())
    }));
    w.add_WebResourceRequested(&h, t)
}

/// Следит за загрузкой и докладывает о ней.
unsafe fn track(id: u64, a: &ICoreWebView2DownloadStartingEventArgs, p: &Proxy, private: bool) -> R {
    if flag(|b| a.Cancel(b)) {
        return Ok(());
    }
    let op = a.DownloadOperation()?;
    let start = DlEv::Start { id, url: text(|x| op.Uri(x)), path: text(|x| a.ResultFilePath(x)), total: num(|n| op.TotalBytesToReceive(n)), private };
    let _ = p.send_event(Ev::Dl(start));
    let (q, last) = (p.clone(), Cell::new(0u64));
    let h = BytesReceivedChangedEventHandler::create(Box::new(move |op, _| {
        let now = crate::store::now();
        if let (Some(op), true) = (op, now - last.get() > 150) {
            last.set(now);
            let e = DlEv::Progress { id, received: num(|n| unsafe { op.BytesReceived(n) }), total: num(|n| unsafe { op.TotalBytesToReceive(n) }) };
            let _ = q.send_event(Ev::Dl(e));
        }
        Ok(())
    }));
    op.add_BytesReceivedChanged(&h, &mut 0)?;
    let q = p.clone();
    let h = StateChangedEventHandler::create(Box::new(move |op, _| {
        let Some(op) = op else { return Ok(()) };
        let mut s = COREWEBVIEW2_DOWNLOAD_STATE::default();
        unsafe { op.State(&mut s)? };
        let state = match s {
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => "done",
            COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => {
                // Паузу движок тоже показывает как прерывание.
                let mut why = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                unsafe { op.InterruptReason(&mut why)? };
                if why == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
                    "paused"
                } else {
                    "failed"
                }
            }
            _ => "active",
        };
        if state == "done" || state == "failed" {
            DLS.with(|m| m.borrow_mut().remove(&id));
        }
        let _ = q.send_event(Ev::Dl(DlEv::State { id, state }));
        Ok(())
    }));
    op.add_StateChanged(&h, &mut 0)?;
    DLS.with(|m| m.borrow_mut().insert(id, op));
    Ok(())
}

pub fn tune_view(v: &WebView, dark: bool, passwords: bool) {
    let _ = v.set_theme(if dark { wry::Theme::Dark } else { wry::Theme::Light });
    unsafe {
        let w = v.webview();
        if let Ok(s) = w.Settings().and_then(|s| s.cast::<ICoreWebView2Settings4>()) {
            let _ = s.SetIsPasswordAutosaveEnabled(passwords);
        }
        // Никогда не ставим фильтр «*»: тогда каждый запрос страницы ждал бы нас.
        let new = PATTERNS.with(|p| p.borrow().clone());
        let old = APPLIED.with(|a| a.borrow_mut().insert(v.hwnd().0 as isize, new.clone())).unwrap_or_default();
        if !Rc::ptr_eq(&old, &new) {
            for p in old.iter() {
                let _ = w.RemoveWebResourceRequestedFilter(p, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
            }
            for p in new.iter() {
                let _ = w.AddWebResourceRequestedFilter(p, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
            }
        }
    }
}
pub fn set_dark(_: bool) {}
pub fn set_palette(_: &'static crate::theme::Palette) {}
pub fn set_blocker(b: Blocker, _: &Path) {
    let new: Vec<HSTRING> = b.patterns().iter().map(HSTRING::from).collect();
    PATTERNS.with(|p| {
        if **p.borrow() != new {
            *p.borrow_mut() = Rc::new(new);
        }
    });
    BLOCK.with(|x| *x.borrow_mut() = b);
}
pub fn set_muted(v: &WebView, m: bool) {
    if let Ok(w) = v.webview().cast::<ICoreWebView2_8>() {
        let _ = unsafe { w.SetIsMuted(m) };
    }
}
pub fn stop(v: &WebView) {
    let _ = unsafe { v.webview().Stop() };
}
pub fn reload(v: &WebView, hard: bool) {
    let _ = unsafe {
        if hard {
            let h = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
            v.webview().CallDevToolsProtocolMethod(w!("Page.reload"), w!("{\"ignoreCache\":true}"), &h)
        } else {
            v.webview().Reload()
        }
    };
}
pub fn perm_respond(id: u64, ok: bool) {
    if let Some((a, d)) = PERMS.with(|p| p.borrow_mut().remove(&id)) {
        unsafe {
            let _ = a.SetState(if ok { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY });
            let _ = d.Complete();
        }
    }
}

// ───────────────────────── загрузки и файлы ─────────────────────────

pub fn set_downloads(dir: &str, ask: bool) {
    DL_CFG.with(|c| *c.borrow_mut() = (dir.into(), ask));
}
pub fn choose_download_path(path: &mut PathBuf) -> bool {
    let dir = DL_CFG.with(|c| c.borrow().0.clone());
    let _ = std::fs::create_dir_all(&dir);
    if let Some(p) = super::unique(&dir, path) {
        *path = p;
    }
    true
}
/// Продолжение отложенной загрузки: спрашиваем, куда сохранить.
pub fn ask_download(id: u64) {
    let Some((a, d, p, private)) = ASK.with(|m| m.borrow_mut().remove(&id)) else { return };
    unsafe {
        match pick_save(Path::new(&text(|x| a.ResultFilePath(x)))) {
            Some(to) => {
                let _ = a.SetResultFilePath(&HSTRING::from(to.as_path()));
                let _ = track(id, &a, &p, private);
            }
            None => {
                let _ = a.SetCancel(true);
            }
        }
        let _ = d.Complete();
    }
}
pub fn dl_ctl(id: u64, op: &str) {
    if let Some(d) = DLS.with(|m| m.borrow().get(&id).cloned()) {
        let _ = unsafe {
            match op {
                "cancel" => d.Cancel(),
                "pause" => d.Pause(),
                _ => d.Resume(),
            }
        };
    }
}
pub fn download(v: &WebView, url: &str) {
    let _ = v.load_url(url);
}
pub fn open_path(p: &Path) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(p), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}
pub fn reveal(p: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
}
pub fn pick_open(title: &str, exts: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).add_filter("Файлы", exts).pick_file()
}
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}
pub fn pick_save(p: &Path) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title("Сохранить как");
    if let Some(n) = p.file_name() {
        d = d.set_file_name(n.to_string_lossy());
    }
    if let Some(dir) = p.parent().filter(|d| d.is_dir()) {
        d = d.set_directory(dir);
    }
    d.save_file()
}

// ───────────────────────── расширения ─────────────────────────

fn profile(v: &WebView) -> windows::core::Result<ICoreWebView2Profile7> {
    unsafe { v.webview().cast::<ICoreWebView2_13>()?.Profile()?.cast() }
}

pub fn ext_install(v: &WebView, e: &Extension, proxy: &Proxy) {
    let (old, p) = (e.id.clone(), proxy.clone());
    let done = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |r, x| {
        let new = match (r, x) {
            (Ok(()), Some(x)) => Ok(text(|p| unsafe { x.Id(p) })),
            (Err(e), _) => Err(e.message()),
            _ => Err("движок не принял расширение".into()),
        };
        let _ = p.send_event(Ev::ExtId { old: old.clone(), new });
        Ok(())
    }));
    if let Err(x) = profile(v).and_then(|f| unsafe { f.AddBrowserExtension(&HSTRING::from(e.dir.as_path()), &done) }) {
        let old_engine = x.code() == windows::Win32::Foundation::E_NOINTERFACE;
        let new = Err(if old_engine { "обнови Microsoft Edge WebView2 до свежей версии".into() } else { x.message() });
        let _ = proxy.send_event(Ev::ExtId { old: e.id.clone(), new });
    }
}

fn with_ext(v: &WebView, id: &str, f: impl Fn(&ICoreWebView2BrowserExtension) -> R + 'static) {
    let id = id.to_string();
    let h = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |_, l| {
        let Some(l) = l else { return Ok(()) };
        let mut n = 0;
        unsafe { l.Count(&mut n)? };
        for i in 0..n {
            let x = unsafe { l.GetValueAtIndex(i)? };
            if text(|p| unsafe { x.Id(p) }) == id {
                f(&x)?;
            }
        }
        Ok(())
    }));
    let _ = profile(v).and_then(|p| unsafe { p.GetBrowserExtensions(&h) });
}
pub fn ext_enable(v: &WebView, id: &str, on: bool) {
    with_ext(v, id, move |x| unsafe { x.Enable(on, &BrowserExtensionEnableCompletedHandler::create(Box::new(|_| Ok(())))) });
}
pub fn ext_remove(v: &WebView, id: &str) {
    with_ext(v, id, |x| unsafe { x.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(|_| Ok(())))) });
}
pub fn ext_url(id: &str, page: &str) -> String {
    format!("chrome-extension://{id}/{page}")
}
pub fn on_blur(v: &WebView, win: u64, proxy: &Proxy) {
    let p = proxy.clone();
    let h = FocusChangedEventHandler::create(Box::new(move |_, _| {
        let _ = p.send_event(Ev::ExtBlur(win));
        Ok(())
    }));
    let _ = unsafe { v.controller().add_LostFocus(&h, &mut 0) };
}

// Своя среда chrome.* нужна только на WebKit: здесь всё делает Chromium.
pub fn ext_sync(_: &[Extension]) {}
pub fn ext_attach(_: &WebView, _: u64, _: &[Extension], _: &Proxy) {}
pub fn ext_reply(_: u64, _: &Value) {}
pub fn ext_push(_: &WebView, _: &str, _: bool, _: &str, _: &Value) {}
pub fn ext_exec(_: &WebView, _: &str, _: bool, _: &str, done: impl FnOnce(Value) + 'static) {
    done(Value::Null)
}
pub fn has_background(_: &Extension) -> bool {
    false
}
#[allow(clippy::too_many_arguments)]
pub fn ext_page(_: &Ctx, _: &Host, _: &Extension, _: &str, _: From_, _: wry::Rect, _: bool, _: Option<u64>, _: &Proxy) -> wry::Result<WebView> {
    Err(wry::Error::UnsupportedWindowHandle)
}
