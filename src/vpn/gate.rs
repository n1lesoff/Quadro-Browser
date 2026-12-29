//! Шлюз: локальный HTTP-прокси, через который ходят все вкладки.
//!
//! Движок не умеет менять прокси на ходу, поэтому он всегда смотрит на шлюз, а шлюз
//! решает, куда пустить соединение: напрямую, через VPN или никуда. При смене пути все
//! открытые соединения рвутся, чтобы ничего не осталось идти по старому.

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Route {
    Direct,
    /// HTTP-вход ядра на этом порту.
    Via(u16),
    /// VPN включён, но не работает: не выпускаем ничего.
    Block,
}

#[derive(Default)]
struct Live {
    route: Option<Route>,
    conns: HashMap<u64, Vec<TcpStream>>,
}

#[derive(Clone)]
pub struct Gate {
    pub port: u16,
    live: Arc<Mutex<Live>>,
}

static ID: AtomicU64 = AtomicU64::new(1);

impl Gate {
    pub fn start(route: Route) -> std::io::Result<Gate> {
        let l = TcpListener::bind(("127.0.0.1", 0))?;
        let live = Arc::new(Mutex::new(Live { route: Some(route), conns: HashMap::new() }));
        let g = Gate { port: l.local_addr()?.port(), live: live.clone() };
        std::thread::Builder::new().name("gate".into()).spawn(move || {
            for c in l.incoming().flatten() {
                let live = live.clone();
                let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
                    let id = ID.fetch_add(1, Ordering::Relaxed);
                    let _ = serve(c, id, &live);
                    live.lock().unwrap().conns.remove(&id);
                });
            }
        })?;
        Ok(g)
    }

    pub fn set(&self, r: Route) {
        let mut l = self.live.lock().unwrap();
        if l.route == Some(r) {
            return;
        }
        l.route = Some(r);
        for s in l.conns.drain().flat_map(|c| c.1) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    #[cfg(test)]
    pub fn route(&self) -> Option<Route> {
        self.live.lock().unwrap().route
    }
}

/// Запоминает соединение, если путь за это время не сменился.
fn keep(live: &Mutex<Live>, id: u64, route: Route, s: &TcpStream) -> std::io::Result<()> {
    let mut l = live.lock().unwrap();
    if l.route != Some(route) {
        return Err(std::io::ErrorKind::ConnectionAborted.into());
    }
    l.conns.entry(id).or_default().push(s.try_clone()?);
    Ok(())
}

/// Для обычного http просто закрываем: ответ с кодом движок показал бы пустой страницей.
fn fail(c: &mut TcpStream, connect: bool, code: &str) -> std::io::Result<()> {
    if connect { refuse(c, code) } else { c.shutdown(Shutdown::Both) }
}
fn refuse(c: &mut TcpStream, code: &str) -> std::io::Result<()> {
    c.write_all(format!("HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
}

fn loopback(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']);
    h == "localhost" || h.ends_with(".localhost") || h.parse::<std::net::IpAddr>().is_ok_and(|i| i.is_loopback())
}

fn split_host(hp: &str, port: u16) -> Option<(String, u16)> {
    if let Some(r) = hp.strip_prefix('[') {
        let (h, p) = r.split_once(']')?;
        return Some((h.into(), p.strip_prefix(':').map_or(Some(port), |p| p.parse().ok())?));
    }
    match hp.rsplit_once(':') {
        Some((h, p)) => Some((h.into(), p.parse().ok()?)),
        None => Some((hp.into(), port)),
    }
}

fn dial(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut all: Vec<SocketAddr> = (host, port).to_socket_addrs()?.collect();
    all.sort_by_key(|a| a.is_ipv6()); // IPv6 чаще бывает настроен наполовину
    let mut last = std::io::Error::from(std::io::ErrorKind::NotFound);
    for a in all.iter().take(4) {
        match TcpStream::connect_timeout(a, Duration::from_secs(6)) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn serve(mut c: TcpStream, id: u64, live: &Mutex<Live>) -> std::io::Result<()> {
    c.set_nodelay(true)?;
    c.set_read_timeout(Some(Duration::from_secs(60)))?;
    let (mut head, mut buf) = (vec![], [0u8; 4096]);
    let end = loop {
        let n = c.read(&mut buf)?;
        if n == 0 || head.len() > 64 << 10 {
            return Ok(());
        }
        let from = head.len().saturating_sub(3);
        head.extend_from_slice(&buf[..n]);
        if let Some(i) = head[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            break from + i + 4;
        }
    };
    c.set_read_timeout(None)?;
    let text = String::from_utf8_lossy(&head[..end]).into_owned();
    let mut first = text.lines().next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let connect = method == "CONNECT";
    let addr = if connect {
        split_host(target, 443)
    } else {
        target.strip_prefix("http://").and_then(|r| split_host(r.split(['/', '?']).next()?, 80))
    };
    // Обычный запрос к нам как к сайту: мы не сайт.
    let Some((host, port)) = addr else { return refuse(&mut c, "400 Bad Request") };

    let mut route = live.lock().unwrap().route.unwrap_or(Route::Block);
    keep(live, id, route, &c)?;
    let asked = route;
    if loopback(&host) {
        route = Route::Direct;
    }
    let upstream = match route {
        Route::Block => return fail(&mut c, connect, "502 VPN is not connected"),
        Route::Via(p) => Some(TcpStream::connect(("127.0.0.1", p))),
        Route::Direct if !loopback(&host) => system_proxy(connect).map(|(h, p)| dial(&h, p)),
        Route::Direct => None,
    };
    let s = match upstream {
        // Следующий прокси поймёт запрос как есть.
        Some(Ok(mut s)) => {
            s.set_nodelay(true)?;
            s.write_all(&head)?;
            s
        }
        Some(Err(_)) => return fail(&mut c, connect, "502 Bad Gateway"),
        None => match dial(&host, port) {
            Ok(mut s) => {
                s.set_nodelay(true)?;
                if connect {
                    c.write_all(b"HTTP/1.1 200 OK\r\n\r\n")?;
                } else {
                    s.write_all(origin_form(&text, target).as_bytes())?;
                }
                s.write_all(&head[end..])?;
                s
            }
            Err(e) => {
                let slow = e.kind() == std::io::ErrorKind::TimedOut;
                return fail(&mut c, connect, if slow { "504 Gateway Timeout" } else { "502 Bad Gateway" });
            }
        },
    };
    keep(live, id, asked, &s)?;
    let (mut a, mut b) = (c.try_clone()?, s.try_clone()?);
    let t = std::thread::Builder::new().stack_size(128 << 10).spawn(move || pump(&mut a, &mut b))?;
    pump(&mut { s }, &mut c);
    let _ = t.join();
    Ok(())
}

fn pump(from: &mut TcpStream, to: &mut TcpStream) {
    let mut buf = vec![0u8; 32 << 10];
    loop {
        match from.read(&mut buf) {
            Ok(n) if n > 0 => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            _ => break,
        }
    }
    let _ = to.shutdown(Shutdown::Write);
    let _ = from.shutdown(Shutdown::Read);
}

/// `GET http://сайт/путь` → `GET /путь`, одно соединение на запрос.
fn origin_form(head: &str, target: &str) -> String {
    let rest = &target[7..];
    let path = rest.find(['/', '?']).map_or("/".to_string(), |i| if rest[i..].starts_with('?') { format!("/{}", &rest[i..]) } else { rest[i..].into() });
    let mut lines = head.split("\r\n");
    let mut out = lines.next().unwrap_or("").replacen(target, &path, 1) + "\r\n";
    let upgrade = head.to_ascii_lowercase().contains("\r\nupgrade:");
    for l in lines.filter(|l| !l.is_empty()) {
        let k = l.split(':').next().unwrap_or("").to_ascii_lowercase();
        if k == "proxy-connection" || k == "proxy-authorization" || (k == "connection" && !upgrade) {
            continue;
        }
        out += l;
        out += "\r\n";
    }
    out + if upgrade { "\r\n" } else { "Connection: close\r\n\r\n" }
}

/// Системный прокси: без VPN шлюз ведёт себя так же, как вёл бы себя сам движок.
#[cfg(windows)]
fn system_proxy(_: bool) -> Option<(String, u16)> {
    use windows::{
        core::{w, PCWSTR},
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ},
    };
    const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    unsafe {
        let (mut on, mut n) = (0u32, 4u32);
        let r = RegGetValueW(HKEY_CURRENT_USER, KEY, w!("ProxyEnable"), RRF_RT_REG_DWORD, None, Some(&mut on as *mut _ as _), Some(&mut n));
        if r.is_err() || on == 0 {
            return None;
        }
        let mut b = [0u16; 512];
        let mut n = 1024u32;
        RegGetValueW(HKEY_CURRENT_USER, KEY, w!("ProxyServer"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
        let s = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]);
        pick_proxy(&s)
    }
}
#[cfg(not(windows))]
fn system_proxy(tls: bool) -> Option<(String, u16)> {
    let v = std::env::var(if tls { "https_proxy" } else { "http_proxy" }).ok()?;
    pick_proxy(v.trim_end_matches('/'))
}
/// `адрес:порт` или `http=адрес:порт;https=адрес:порт`.
fn pick_proxy(s: &str) -> Option<(String, u16)> {
    let one = if s.contains('=') { s.split(';').find_map(|p| p.strip_prefix("https=")).or_else(|| s.split(';').find_map(|p| p.strip_prefix("http=")))? } else { s };
    split_host(one.trim_start_matches("http://"), 80)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(answer: &'static str) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut b = [0u8; 2048];
                    while let Ok(n) = c.read(&mut b) {
                        if n == 0 {
                            break;
                        }
                        let line = String::from_utf8_lossy(&b[..n]).lines().next().unwrap_or("").to_string();
                        let _ = c.write_all(format!("{answer}|{line}").as_bytes());
                    }
                });
            }
        });
        p
    }
    fn say(c: &mut TcpStream, s: &str) -> String {
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        c.write_all(s.as_bytes()).unwrap();
        let mut b = [0u8; 2048];
        let n = c.read(&mut b).unwrap_or(0);
        String::from_utf8_lossy(&b[..n]).into_owned()
    }

    #[test]
    fn routes_and_kill_switch() {
        let (p, up) = (site("site"), site("vpn"));
        let g = Gate::start(Route::Direct).unwrap();
        let dial = || TcpStream::connect(("127.0.0.1", g.port)).unwrap();
        // Обычный запрос превращается в запрос к сайту.
        assert_eq!(say(&mut dial(), &format!("GET http://127.0.0.1:{p}/a?b HTTP/1.1\r\nHost: x\r\n\r\n")), "site|GET /a?b HTTP/1.1");
        let mut c = dial();
        assert!(say(&mut c, &format!("CONNECT 127.0.0.1:{p} HTTP/1.1\r\n\r\n")).contains(" 200 "));
        assert_eq!(say(&mut c, "hi"), "site|hi");
        // Смена пути рвёт уже открытое соединение.
        g.set(Route::Via(up));
        assert_eq!(g.route(), Some(Route::Via(up)));
        assert_eq!(say(&mut c, "hi"), "");
        assert_eq!(say(&mut dial(), "CONNECT example.com:443 HTTP/1.1\r\n\r\n"), "vpn|CONNECT example.com:443 HTTP/1.1");
        // Свой компьютер всегда напрямую.
        assert!(say(&mut dial(), &format!("CONNECT localhost:{p} HTTP/1.1\r\n\r\n")).contains(" 200 "));
        // VPN упал: наружу не выходит ничего.
        g.set(Route::Block);
        assert!(say(&mut dial(), "CONNECT example.com:443 HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 502"));
        assert!(say(&mut dial(), "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 400"));
    }
    #[test]
    fn system_proxy_forms() {
        assert_eq!(pick_proxy("127.0.0.1:10809"), Some(("127.0.0.1".into(), 10809)));
        assert_eq!(pick_proxy("http=a:1;https=b:2"), Some(("b".into(), 2)));
        assert_eq!(pick_proxy("ftp=a:1"), None);
    }
}
