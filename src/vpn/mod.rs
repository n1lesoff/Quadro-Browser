//! VPN и прокси внутри браузера. Ядро Xray работает рядом и обслуживает только вкладки
//! Quadro: системные настройки не трогаем, права администратора не нужны.

mod gate;
pub mod parser;
mod xray;

use crate::{app::Ev, store};
use gate::{Gate, Route};
use parser::Link;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU16, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tao::event_loop::EventLoopProxy;

#[derive(Serialize, Deserialize, Clone)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub uri: String,
    #[serde(default)]
    pub sub: Option<String>,
    /// Задержка; None — не проверяли, 0 — не отвечает.
    #[serde(default)]
    pub ping: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Sub {
    pub id: String,
    pub name: String,
    pub url: String,
    pub updated: u64,
    pub used: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<i64>,
    /// Провайдер различает устройства: отправлять ему ID компьютера.
    pub hwid: bool,
    pub error: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Store {
    pub servers: Vec<Server>,
    pub subs: Vec<Sub>,
    pub selected: Option<String>,
    pub ru_direct: bool,
    pub direct: Vec<String>,
    pub via: Vec<String>,
    /// Подключаться при запуске браузера.
    pub auto: bool,
    /// Подключиться один раз: браузер перезапустился ради VPN.
    pub once: bool,
    pub device: String,
}
impl Default for Store {
    fn default() -> Self {
        Self { servers: vec![], subs: vec![], selected: None, ru_direct: true, direct: vec![], via: vec![], auto: false, once: false, device: String::new() }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Off,
    Connecting,
    On,
    Error(String),
}

#[derive(Debug)]
pub enum VpnEv {
    Up { session: u64, port: u16 },
    Down { session: u64, error: String },
    Check { session: u64, delay: Option<u32>, ip: Option<(String, String)> },
    Retry { session: u64 },
    Sub { url: String, hwid: bool, result: Result<SubBody, String> },
    Ping { id: String, ms: u32 },
    PingDone,
}
#[derive(Debug)]
pub struct SubBody {
    pub links: Vec<String>,
    pub title: Option<String>,
    pub info: parser::SubInfo,
}

pub struct Vpn {
    pub store: Store,
    pub state: State,
    pub delay: Option<u32>,
    /// Прошла ли проверка: пропускает ли сервер трафик.
    pub alive: Option<bool>,
    pub ip: Option<(String, String)>,
    pub pinging: bool,
    pub busy: bool,
    gate: Option<Gate>,
    session: Arc<AtomicU64>,
    child: Arc<Mutex<Option<Child>>>,
    tries: u32,
    dir: PathBuf,
    proxy: EventLoopProxy<Ev>,
}

/// Порт шлюза для собственных запросов браузера (магазин расширений, подписки): 0 — шлюза нет.
static GATE: AtomicU16 = AtomicU16::new(0);

/// HTTP-клиент, который ходит тем же путём, что и вкладки.
pub fn agent(secs: u64) -> ureq::Agent {
    agent_on(GATE.load(Ordering::Relaxed), secs)
}
fn agent_on(port: u16, secs: u64) -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(secs));
    if port > 0 {
        if let Ok(p) = ureq::Proxy::new(format!("http://127.0.0.1:{port}")) {
            b = b.proxy(p);
        }
    }
    b.build()
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0)).and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(18080)
}
fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{:x}{:x}", store::now(), N.fetch_add(1, Ordering::Relaxed))
}

fn core_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?;
    let name = if cfg!(windows) { "xray.exe" } else { "xray" };
    [here.join("bin").join(name), PathBuf::from("/usr/lib/quadro").join(name)].into_iter().find(|p| p.is_file())
}

/// Запускает ядро. Конфиг с ключами уходит через stdin и на диск не попадает.
fn spawn_core(cfg: &Value) -> Result<Child, String> {
    let exe = core_path().ok_or("Не найдено ядро Xray. Переустанови Quadro: возможно, файл удалил антивирус")?;
    let mut c = Command::new(&exe);
    c.args(["run", "-c", "stdin:"]).env("XRAY_LOCATION_ASSET", exe.parent().unwrap_or(Path::new("."))).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // без чёрного окна
    }
    // На Linux ядро закроется вместе с потоком, который за ним следит, то есть и с браузером.
    #[cfg(target_os = "linux")]
    unsafe {
        use std::os::unix::process::CommandExt;
        c.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let mut ch = c.spawn().map_err(|e| format!("Ядро Xray не запустилось: {e}"))?;
    #[cfg(windows)]
    crate::plat::tie_to_us(&ch);
    if let Some(mut i) = ch.stdin.take() {
        i.write_all(cfg.to_string().as_bytes()).map_err(|e| format!("Ядро Xray не запустилось: {e}"))?;
    }
    Ok(ch)
}

/// Ждёт, пока ядро откроет порт. При ошибке возвращает последнюю строку его журнала.
fn wait_core(ch: &mut Child, port: u16, secs: u64) -> Result<(), String> {
    let log = Arc::new(Mutex::new(String::new()));
    if let Some(out) = ch.stdout.take() {
        let log = log.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            // Читать нужно до конца, иначе ядро остановится на полной трубе.
            for l in std::io::BufReader::new(out).split(b'\n').map_while(Result::ok) {
                let l = String::from_utf8_lossy(&l).into_owned();
                if l.to_lowercase().contains("failed") {
                    *log.lock().unwrap() = l;
                }
            }
        });
    }
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Ok(Some(_)) = ch.try_wait() {
            std::thread::sleep(Duration::from_millis(100));
            let l = log.lock().unwrap().clone();
            return Err(l.rsplit(" > ").next().filter(|s| !s.is_empty()).unwrap_or("ядро завершилось").into());
        }
        if TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(200)).is_ok() {
            return Ok(());
        }
        if Instant::now() > end {
            return Err("ядро не ответило".into());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn delay_on(port: u16) -> Option<u32> {
    let a = agent_on(port, 8);
    // Первый запрос прогревает соединение, второй — честный замер.
    a.get("http://cp.cloudflare.com/generate_204").call().ok()?;
    let t = Instant::now();
    a.get("http://cp.cloudflare.com/generate_204").call().ok()?;
    Some(t.elapsed().as_millis().max(1) as u32)
}
fn ip_on(port: u16) -> Option<(String, String)> {
    let s = agent_on(port, 8).get("http://ip-api.com/json/?fields=query,country&lang=ru").call().ok()?.into_string().ok()?;
    let v: Value = serde_json::from_str(&s).ok()?;
    Some((v["query"].as_str()?.into(), v["country"].as_str().unwrap_or("").into()))
}

fn probe(uri: &str) -> Option<u32> {
    let l = parser::parse(uri)?;
    if l.unsupported().is_some() {
        return None;
    }
    // Быстрый отсев закрытых портов. Hysteria2 работает по UDP, для неё не годится.
    if l.protocol != parser::Protocol::Hysteria2 {
        let a = (l.address.as_str(), l.port).to_socket_addrs().ok()?.next()?;
        TcpStream::connect_timeout(&a, Duration::from_secs(3)).ok()?;
    }
    let port = free_port();
    let mut ch = spawn_core(&xray::probe(&l, port)).ok()?;
    let r = wait_core(&mut ch, port, 5).ok().and_then(|_| delay_on(port));
    let _ = ch.kill();
    let _ = ch.wait();
    r
}

/// Отпечаток сертификата сервера: нужен ссылкам с allowInsecure, которые ядро без него
/// больше не принимает.
#[allow(deprecated)] // постквантовые ключи здесь не нужны: читаем только сертификат
fn cert_sha256(host: &str, port: u16, sni: &str) -> Option<String> {
    use rustls::{
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        pki_types::{CertificateDer, ServerName, UnixTime},
        ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme,
    };
    #[derive(Debug)]
    struct Any(Arc<rustls::crypto::CryptoProvider>);
    impl ServerCertVerifier for Any {
        fn verify_server_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
        }
        fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }
    let p = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(p.clone()).with_safe_default_protocol_versions().ok()?.dangerous().with_custom_certificate_verifier(Arc::new(Any(p))).with_no_client_auth();
    let mut tls = ClientConnection::new(Arc::new(cfg), ServerName::try_from(sni.to_string()).ok()?).ok()?;
    let a = (host, port).to_socket_addrs().ok()?.next()?;
    let mut s = TcpStream::connect_timeout(&a, Duration::from_secs(5)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(5))).ok()?;
    while tls.is_handshaking() {
        tls.complete_io(&mut s).ok()?;
    }
    let c = tls.peer_certificates()?.first()?.clone();
    Some(ring::digest::digest(&ring::digest::SHA256, &c).as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// Технические ошибки простыми словами: что случилось и что нажать.
fn explain(e: &str) -> String {
    let l = e.to_lowercase();
    let has = |k: &[&str]| k.iter().any(|k| l.contains(k));
    if has(&["не найдено ядро", "больше не поддерживает", "выбери сервер"]) {
        return e.into();
    }
    (if has(&["x509", "certificate"]) {
        "Сертификат сервера не прошёл проверку. Проверь дату на компьютере или обнови подписку"
    } else if has(&["reality"]) {
        "Ключ в ссылке устарел. Обнови подписку или возьми новую ссылку"
    } else if has(&["no such host", "lookup"]) {
        "Адрес сервера не находится. Проверь интернет или обнови подписку"
    } else if has(&["denied", "запрещ", "отказано"]) {
        "Windows не дала запустить ядро Xray. Добавь папку Quadro в исключения антивируса"
    } else if has(&["config", "parse", "build", "invalid", "unknown"]) {
        "Ссылка повреждена или не поддерживается. Обнови подписку или возьми новую"
    } else {
        "Подключение оборвалось. Попробуй ещё раз или выбери другой сервер"
    })
    .into()
}

fn fetch_sub(url: &str, hwid: Option<&str>) -> Result<SubBody, String> {
    let mut r = agent(20).get(url.trim()).set("User-Agent", concat!("Quadro ", env!("CARGO_PKG_VERSION")));
    if let Some(h) = hwid {
        r = r.set("X-Hwid", h).set("X-Device-Os", if cfg!(windows) { "Windows" } else { "Linux" }).set("X-Device-Model", "Quadro Browser").set("X-Ver-Os", "10");
    }
    let yes = |r: &ureq::Response, n: &str| r.header(n).is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    const LIMIT: &str = "Достигнут лимит устройств. Отвяжи старое устройство у провайдера";
    let r = r.call().map_err(|e| match e {
        ureq::Error::Status(_, r) if yes(&r, "x-hwid-max-devices-reached") => LIMIT.to_string(),
        ureq::Error::Status(c, _) => format!("Провайдер не отдал подписку (ответ {c}). Проверь ссылку"),
        _ => "Провайдер не отвечает. Проверь интернет и ссылку".into(),
    })?;
    let (limit, need) = (yes(&r, "x-hwid-max-devices-reached"), yes(&r, "x-hwid-not-supported"));
    let info = r.header("subscription-userinfo").map(parser::parse_userinfo_header).unwrap_or_default();
    let title = r.header("profile-title").map(|t| match t.strip_prefix("base64:") {
        Some(b) => parser::b64_decode(b).and_then(|v| String::from_utf8(v).ok()).unwrap_or_else(|| t.into()),
        None => t.to_string(),
    });
    let mut body = String::new();
    r.into_reader().take(20 << 20).read_to_string(&mut body).map_err(|_| "Подписка не дочиталась. Попробуй ещё раз".to_string())?;
    let links = parser::parse_subscription_body(&body);
    if links.is_empty() || limit {
        return Err(if limit { LIMIT } else if need { "Провайдеру нужен ID устройства. Включи его у этой подписки" } else { "В подписке нет подходящих серверов" }.into());
    }
    Ok(SubBody { links, title, info })
}

/// Настройки установленного Quadro VPN.
fn desktop_file() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPDATA")?).join("Quadro").join("quadro.json");
    p.is_file().then_some(p)
}

impl Vpn {
    pub fn new(dir: &Path, proxy: EventLoopProxy<Ev>) -> Self {
        let store: Store = std::fs::read(dir.join("vpn.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut v = Self {
            store,
            state: State::Off,
            delay: None,
            alive: None,
            ip: None,
            pinging: false,
            busy: false,
            gate: None,
            session: Arc::default(),
            child: Arc::default(),
            tries: 0,
            dir: dir.into(),
            proxy,
        };
        // Пока серверов нет, сеть браузера не трогаем совсем.
        if !v.store.servers.is_empty() {
            v.open_gate();
        }
        v
    }

    pub fn open_gate(&mut self) -> Option<u16> {
        if self.gate.is_none() {
            // Если подключимся сразу, до готовности VPN ничего не выпускаем.
            let r = if self.wants() && self.current().is_some() { Route::Block } else { Route::Direct };
            self.gate = Gate::start(r).ok();
            GATE.store(self.gate_port().unwrap_or(0), Ordering::Relaxed);
        }
        self.gate_port()
    }
    /// Нужно ли подключаться при запуске.
    fn wants(&self) -> bool {
        self.store.auto || self.store.once
    }
    pub fn autostart(&mut self) {
        if self.wants() && self.current().is_some() {
            self.connect();
        }
        if std::mem::take(&mut self.store.once) {
            self.save();
        }
    }
    pub fn connect_after_restart(&mut self) {
        self.store.once = true;
        self.save();
    }
    pub fn gate_port(&self) -> Option<u16> {
        self.gate.as_ref().map(|g| g.port)
    }
    /// VPN включён, но сейчас ничего не пропускает.
    pub fn blocking(&self) -> bool {
        matches!(self.state, State::Connecting | State::Error(_))
    }

    fn save(&self) {
        let p = self.dir.join("vpn.json");
        store::save_json(&p, &self.store);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
        }
    }

    pub fn current(&self) -> Option<&Server> {
        self.store.servers.iter().find(|s| Some(&s.id) == self.store.selected.as_ref()).or(self.store.servers.first())
    }

    pub fn connect(&mut self) {
        self.tries = 0;
        self.start();
    }

    fn start(&mut self) {
        self.stop();
        self.state = State::Connecting;
        if let Some(g) = &self.gate {
            g.set(Route::Block);
        }
        let session = self.session.load(Ordering::SeqCst);
        let link = self.current().and_then(|s| parser::parse(&s.uri));
        let (now, child, tx) = (self.session.clone(), self.child.clone(), self.proxy.clone());
        let (ru, direct, via) = (self.store.ru_direct, self.store.direct.clone(), self.store.via.clone());
        std::thread::spawn(move || {
            let send = |e| {
                let _ = tx.send_event(Ev::Vpn(e));
            };
            let go = |link: Option<Link>| -> Result<u16, String> {
                let l = link.ok_or("Сначала выбери сервер")?;
                if let Some(w) = l.unsupported() {
                    return Err(format!("{w}: ядро такое больше не поддерживает. Возьми новую ссылку"));
                }
                let port = free_port();
                let geo = core_path().and_then(|p| Some(p.parent()?.join("geoip.dat").is_file())).unwrap_or(false);
                let cfg = xray::build(&l, &xray::Options { port, geo, ru_direct: ru, direct: &direct, via: &via });
                let mut ch = spawn_core(&cfg)?;
                let r = wait_core(&mut ch, port, 10);
                // Пока запускались, могли выбрать другой сервер или выключить VPN.
                let mut slot = child.lock().unwrap();
                if r.is_err() || now.load(Ordering::SeqCst) != session {
                    let _ = ch.kill();
                    let _ = ch.wait();
                } else {
                    *slot = Some(ch);
                }
                r.map(|_| port)
            };
            let port = match go(link) {
                Ok(p) => p,
                Err(e) => return send(VpnEv::Down { session, error: e }),
            };
            if now.load(Ordering::SeqCst) != session {
                return;
            }
            send(VpnEv::Up { session, port });
            let tx2 = tx.clone();
            std::thread::spawn(move || {
                let delay = delay_on(port);
                let ip = delay.and_then(|_| ip_on(port));
                let _ = tx2.send_event(Ev::Vpn(VpnEv::Check { session, delay, ip }));
            });
            // Следим, жив ли процесс.
            while now.load(Ordering::SeqCst) == session {
                std::thread::sleep(Duration::from_millis(500));
                let mut s = child.lock().unwrap();
                if now.load(Ordering::SeqCst) == session && s.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None))) {
                    *s = None;
                    return send(VpnEv::Down { session, error: "ядро завершилось".into() });
                }
            }
        });
    }

    fn stop(&mut self) {
        self.session.fetch_add(1, Ordering::SeqCst);
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        (self.delay, self.ip, self.alive) = (None, None, None);
    }

    pub fn disconnect(&mut self) {
        self.stop();
        self.state = State::Off;
        if let Some(g) = &self.gate {
            g.set(Route::Direct);
        }
    }

    /// Возвращает текст для всплывающего сообщения и признак ошибки.
    pub fn on_event(&mut self, e: VpnEv) -> Option<(String, bool)> {
        let live = |s: u64| self.session.load(Ordering::SeqCst) == s;
        match e {
            VpnEv::Up { session, port } if live(session) => {
                self.state = State::On;
                if let Some(g) = &self.gate {
                    g.set(Route::Via(port));
                }
            }
            VpnEv::Down { session, error } if live(session) => {
                self.stop();
                self.state = State::Error(explain(&error));
                if let Some(g) = &self.gate {
                    g.set(Route::Block);
                }
                // Оборвалось само: пробуем ещё, вкладки всё это время закрыты.
                if self.tries < 3 && error == "ядро завершилось" {
                    self.tries += 1;
                    let (s, wait, tx) = (self.session.load(Ordering::SeqCst), 2u64 << self.tries, self.proxy.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(wait));
                        let _ = tx.send_event(Ev::Vpn(VpnEv::Retry { session: s }));
                    });
                }
            }
            VpnEv::Retry { session } if live(session) => self.start(),
            VpnEv::Check { session, delay, ip } if live(session) => {
                self.alive = Some(delay.is_some());
                self.delay = delay;
                self.ip = ip;
                if delay.is_some() {
                    self.tries = 0;
                }
                let id = self.current().map(|s| s.id.clone());
                if let Some(s) = self.store.servers.iter_mut().find(|s| Some(&s.id) == id.as_ref()) {
                    s.ping = Some(delay.unwrap_or(0));
                }
            }
            VpnEv::Ping { id, ms } => {
                if let Some(s) = self.store.servers.iter_mut().find(|s| s.id == id) {
                    s.ping = Some(ms);
                }
            }
            VpnEv::PingDone => {
                self.pinging = false;
                self.save();
            }
            VpnEv::Sub { url, hwid, result } => {
                self.busy = false;
                return self.sub_loaded(&url, hwid, result);
            }
            _ => {}
        }
        None
    }

    fn sub_loaded(&mut self, url: &str, hwid: bool, r: Result<SubBody, String>) -> Option<(String, bool)> {
        let known = self.store.subs.iter().position(|s| s.url == url);
        let b = match r {
            Ok(b) => b,
            Err(e) => {
                if let Some(i) = known {
                    self.store.subs[i].error = e.clone();
                    self.save();
                }
                return Some((e, true));
            }
        };
        let i = known.unwrap_or_else(|| {
            self.store.subs.push(Sub { id: new_id(), url: url.into(), hwid, ..Sub::default() });
            self.store.subs.len() - 1
        });
        let s = &mut self.store.subs[i];
        s.name = b.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| if s.name.is_empty() { crate::net::host(url).unwrap_or_else(|| "Подписка".into()) } else { s.name.clone() });
        s.updated = store::now();
        s.error.clear();
        s.total = b.info.total.filter(|t| *t > 0);
        s.used = b.info.upload.zip(b.info.download).map(|(a, b)| a + b);
        s.expire = b.info.expire;
        let (id, n) = (s.id.clone(), b.links.len());
        // Серверы с прежней ссылкой сохраняют себя: выбор не сбивается.
        let mut old: Vec<Server> = vec![];
        self.store.servers.retain(|x| {
            let mine = x.sub.as_ref() == Some(&id);
            if mine {
                old.push(x.clone());
            }
            !mine
        });
        let chosen = old.iter().find(|x| Some(&x.id) == self.store.selected.as_ref()).map(|x| x.name.clone());
        for u in b.links {
            let name = parser::parse(&u).map(|l| l.name).unwrap_or_default();
            let prev = old.iter().position(|x| x.uri == u).map(|i| old.remove(i));
            self.store.servers.push(prev.unwrap_or(Server { id: new_id(), name, uri: u, sub: Some(id.clone()), ping: None }));
        }
        if let (Some(name), true) = (chosen, self.store.servers.iter().all(|x| Some(&x.id) != self.store.selected.as_ref())) {
            self.store.selected = self.store.servers.iter().find(|x| x.name == name).map(|x| x.id.clone());
        }
        self.save();
        Some((format!("Подписка обновлена, серверов: {n}"), false))
    }

    pub fn fetch(&mut self, url: &str, hwid: bool) {
        self.busy = true;
        let (url, tx) = (url.trim().to_string(), self.proxy.clone());
        let id = hwid.then(|| self.device());
        std::thread::spawn(move || {
            let result = fetch_sub(&url, id.as_deref());
            let _ = tx.send_event(Ev::Vpn(VpnEv::Sub { url, hwid, result }));
        });
    }

    /// Тот же ID, что у Quadro VPN на этом компьютере: провайдер не посчитает браузер новым устройством.
    fn device(&mut self) -> String {
        if self.store.device.len() < 16 {
            let seed = crate::plat::machine_id().unwrap_or_else(new_id);
            let h = ring::digest::digest(&ring::digest::SHA256, format!("quadro:{seed}").as_bytes());
            self.store.device = h.as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect();
            self.save();
        }
        self.store.device.clone()
    }

    fn add_server(&mut self, uri: &str, sub: Option<String>) -> bool {
        let Some(l) = parser::parse(uri) else { return false };
        if self.store.servers.iter().any(|s| s.uri == uri) {
            return false;
        }
        self.store.servers.push(Server { id: new_id(), name: l.name, uri: uri.into(), sub, ping: None });
        true
    }

    /// Вставленный текст: ссылки серверов, адрес подписки или quadro://import.
    pub fn add_text(&mut self, text: &str) -> Result<Option<String>, String> {
        let mut lines: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        if let Some(q) = lines.first().filter(|l| l.to_lowercase().starts_with("quadro://")) {
            lines = match parser::parse_quadro_link(q)? {
                parser::QuadroImport::Lines(l, _) => l,
                parser::QuadroImport::Url(u) => vec![u],
            };
        }
        let (mut n, mut seen, mut sub) = (0, 0, false);
        for l in &lines {
            if parser::is_link(l) {
                seen += parser::parse(l).is_some() as usize;
                n += self.add_server(l, None) as usize;
            } else if l.starts_with("https://") || l.starts_with("http://") {
                self.fetch(l, false);
                sub = true;
            }
        }
        if n > 0 {
            self.save();
            return Ok(Some(format!("Добавлено серверов: {n}")));
        }
        match (sub, seen) {
            (true, _) => Ok(None),
            (_, 1..) => Err("Такой сервер уже есть".into()),
            _ => Err("Это не похоже на ссылку. Вставь ключ сервера или адрес подписки".into()),
        }
    }

    pub fn add_proxy(&mut self, m: &Value) -> Result<(), String> {
        let s = |k: &str| m[k].as_str().unwrap_or("").trim().to_string();
        let (mut host, mut port, mut user, mut pass) = (s("host"), s("port"), s("user"), s("pass"));
        // Продавцы прокси дают строку «адрес:порт:логин:пароль».
        let parts: Vec<String> = host.split(':').map(Into::into).collect();
        if let [h, p, rest @ ..] = &parts[..] {
            if parts.len() == 2 || parts.len() == 4 {
                (host, port) = (h.clone(), p.clone());
                if let [u, w] = rest {
                    (user, pass) = (u.clone(), w.clone());
                }
            }
        }
        if host.is_empty() || host.contains(['/', '@', ' ']) {
            return Err("Напиши адрес прокси без http:// и пробелов".into());
        }
        let port: u16 = port.parse().ok().filter(|p| *p > 0).ok_or("Порт — это число от 1 до 65535")?;
        let e = |x: &str| percent_encoding::utf8_percent_encode(x, percent_encoding::NON_ALPHANUMERIC).to_string();
        let auth = if user.is_empty() { String::new() } else { format!("{}:{}@", e(&user), e(&pass)) };
        let scheme = if s("kind") == "http" { "httpproxy" } else { "socks5" };
        let name = if s("name").is_empty() { String::new() } else { format!("#{}", e(&s("name"))) };
        if !self.add_server(&format!("{scheme}://{auth}{host}:{port}{name}"), None) {
            return Err("Такой прокси уже есть".into());
        }
        self.store.selected = self.store.servers.last().map(|s| s.id.clone());
        self.save();
        Ok(())
    }

    /// Забирает серверы, подписки и исключения из Quadro VPN на этом компьютере.
    pub fn import_desktop(&mut self) -> Result<usize, String> {
        let p = desktop_file().ok_or("Quadro VPN на этом компьютере не найден")?;
        let v: Value = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("Настройки Quadro VPN не читаются")?;
        Ok(self.import_value(&v))
    }
    fn import_value(&mut self, v: &Value) -> usize {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let mut ids = std::collections::HashMap::new();
        for s in list(&v["subscriptions"]) {
            let (Some(id), Some(url)) = (s["id"].as_str(), s["url"].as_str()) else { continue };
            if let Some(x) = self.store.subs.iter().find(|x| x.url == url) {
                ids.insert(id.to_string(), x.id.clone());
                continue;
            }
            let hwid = s["hwid"].as_bool().unwrap_or(v["settings"]["hwid_enabled"].as_bool().unwrap_or(true));
            let n = Sub { id: new_id(), name: s["name"].as_str().unwrap_or("Подписка").into(), url: url.into(), updated: s["updated_at"].as_u64().unwrap_or(0) * 1000, used: s["used_bytes"].as_u64(), total: s["total_bytes"].as_u64(), expire: s["expire_at"].as_i64(), hwid, error: String::new() };
            ids.insert(id.to_string(), n.id.clone());
            self.store.subs.push(n);
        }
        let mut n = 0;
        for s in list(&v["servers"]) {
            let Some(uri) = s["uri"].as_str() else { continue };
            if self.add_server(uri, s["sub_id"].as_str().and_then(|i| ids.get(i).cloned())) {
                n += 1;
                if s["id"] == v["selected"] {
                    self.store.selected = self.store.servers.last().map(|s| s.id.clone());
                }
            }
        }
        let set = &v["settings"];
        if let Some(b) = set["ru_direct"].as_bool() {
            self.store.ru_direct = b;
        }
        for (k, to) in [("direct_domains", &mut self.store.direct), ("proxy_domains", &mut self.store.via)] {
            for d in list(&set[k]).iter().filter_map(|d| d.as_str()) {
                if !to.iter().any(|x| x == d) {
                    to.push(d.into());
                }
            }
        }
        if let Some(d) = v["device_id"].as_str().filter(|d| d.len() >= 16) {
            self.store.device = d.into();
        }
        self.save();
        n
    }

    pub fn ping_all(&mut self) {
        if self.pinging || self.store.servers.is_empty() {
            return;
        }
        self.pinging = true;
        let list: Vec<(String, String)> = self.store.servers.iter().map(|s| (s.id.clone(), s.uri.clone())).collect();
        let (queue, tx) = (Arc::new(Mutex::new(list.into_iter())), self.proxy.clone());
        std::thread::spawn(move || {
            let hands: Vec<_> = (0..4)
                .map(|_| {
                    let (q, tx) = (queue.clone(), tx.clone());
                    std::thread::spawn(move || loop {
                        let Some((id, uri)) = q.lock().unwrap().next() else { return };
                        let _ = tx.send_event(Ev::Vpn(VpnEv::Ping { id, ms: probe(&uri).unwrap_or(0) }));
                    })
                })
                .collect();
            for h in hands {
                let _ = h.join();
            }
            let _ = tx.send_event(Ev::Vpn(VpnEv::PingDone));
        });
    }

    pub fn select(&mut self, id: &str) {
        if self.store.servers.iter().any(|s| s.id == id) {
            self.store.selected = Some(id.into());
            self.save();
            if self.state != State::Off {
                self.connect();
            }
        }
    }
    pub fn delete(&mut self, id: &str) {
        let cur = self.current().map(|s| s.id.clone());
        self.store.servers.retain(|s| s.id != id && s.sub.as_deref() != Some(id));
        self.store.subs.retain(|s| s.id != id);
        self.save();
        if self.state != State::Off && self.current().map(|s| s.id.clone()) != cur {
            self.disconnect();
        }
    }
    pub fn refresh(&mut self, id: &str) {
        if let Some((u, h)) = self.store.subs.iter().find(|s| s.id == id).map(|s| (s.url.clone(), s.hwid)) {
            self.fetch(&u, h);
        }
    }
    /// Подписки старше 12 часов обновляем сами, по одной за раз.
    pub fn refresh_old(&mut self) {
        if !self.busy && !self.blocking() {
            let t = store::now();
            if let Some(s) = self.store.subs.iter_mut().find(|s| t.saturating_sub(s.updated) > 12 * 3_600_000 && s.error.is_empty()) {
                let id = s.id.clone();
                self.refresh(&id);
            }
        }
    }
    pub fn set(&mut self, k: &str, v: &Value) {
        let list = || v.as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| x.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_lowercase()).filter(|x| x.contains('.')).collect::<Vec<_>>()).unwrap_or_default();
        let restart = k != "auto";
        match k {
            "auto" => self.store.auto = v == true,
            "ru_direct" => self.store.ru_direct = v == true,
            "direct" => self.store.direct = list(),
            "via" => self.store.via = list(),
            _ => return,
        }
        self.save();
        if restart && self.state != State::Off {
            self.connect();
        }
    }
    pub fn set_hwid(&mut self, id: &str, on: bool) {
        if let Some(s) = self.store.subs.iter_mut().find(|s| s.id == id) {
            s.hwid = on;
            s.error.clear();
        }
        self.save();
        self.refresh(id);
    }

    /// Для интерфейса. Ссылки с ключами в оболочку не отдаём.
    pub fn view(&self, full: bool) -> Value {
        let cur = self.current();
        let kind = |s: &Server| parser::parse(&s.uri).map(|l| l.protocol.label()).unwrap_or("?");
        let mut v = json!({
            "state": match &self.state { State::Off => "off", State::Connecting => "connecting", State::On => "on", State::Error(_) => "error" },
            "error": match &self.state { State::Error(e) => Some(e), _ => None },
            "name": cur.map(|s| &s.name), "kind": cur.map(kind), "has": !self.store.servers.is_empty(),
            "delay": self.delay, "alive": self.alive, "ip": self.ip, "need_restart": crate::plat::NATIVE_EXT && !self.store.servers.is_empty() && self.gate.is_none(),
        });
        if full {
            v["servers"] = json!(self.store.servers.iter().map(|s| json!({"id": s.id, "name": s.name, "sub": s.sub, "ping": s.ping, "kind": kind(s), "on": cur.is_some_and(|c| c.id == s.id)})).collect::<Vec<_>>());
            v["subs"] = json!(self.store.subs.iter().map(|s| json!({"id": s.id, "name": s.name, "updated": s.updated, "used": s.used, "total": s.total, "expire": s.expire, "hwid": s.hwid, "error": s.error})).collect::<Vec<_>>());
            v["set"] = json!({"ru_direct": self.store.ru_direct, "direct": self.store.direct, "via": self.store.via, "auto": self.store.auto});
            v["pinging"] = json!(self.pinging);
            v["busy"] = json!(self.busy);
            v["desktop"] = json!(desktop_file().is_some());
        }
        v
    }
}

impl Drop for Vpn {
    fn drop(&mut self) {
        self.stop();
    }
}
