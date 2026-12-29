//! Один профиль — один процесс. Адреса второго запуска уходят первому.

use crate::app::Ev;
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    time::Duration,
};
use tao::event_loop::EventLoopProxy;

pub fn forward(dir: &Path, private: bool, urls: &[String]) -> bool {
    let Ok(s) = fs::read_to_string(dir.join("instance")) else { return false };
    let Some((port, token)) = s.split_once(' ') else { return false };
    let Ok(port) = port.parse::<u16>() else { return false };
    let Ok(mut c) = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(400)) else { return false };
    let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
    let cwd = std::env::current_dir().unwrap_or_default();
    let urls: Vec<String> = urls.iter().map(|u| if Path::new(u).exists() { cwd.join(u).to_string_lossy().into_owned() } else { u.clone() }).collect();
    let line = serde_json::json!({"token": token.trim(), "private": private, "urls": urls}).to_string();
    if writeln!(c, "{line}").is_err() {
        return false;
    }
    let mut ans = String::new();
    BufReader::new(c).read_line(&mut ans).is_ok() && ans.trim() == "ok"
}

/// Ждёт, пока прошлый процесс и его движок отпустят профиль.
pub fn wait_gone(dir: &Path) {
    let end = std::time::Instant::now() + Duration::from_secs(12);
    let busy = || {
        let port = fs::read_to_string(dir.join("instance")).ok().and_then(|s| s.split(' ').next()?.parse::<u16>().ok());
        port.is_some_and(|p| TcpStream::connect_timeout(&([127, 0, 0, 1], p).into(), Duration::from_millis(300)).is_ok()) || dir.join("web/EBWebView/lockfile").exists()
    };
    while busy() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(150));
    }
}

pub fn listen(dir: &Path, proxy: EventLoopProxy<Ev>) {
    let Ok(l) = TcpListener::bind(("127.0.0.1", 0)) else { return };
    let mut raw = [0u8; 24];
    if SystemRandom::new().fill(&mut raw).is_err() {
        return;
    }
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let Ok(addr) = l.local_addr() else { return };
    let file = dir.join("instance");
    let _ = fs::write(&file, format!("{} {token}", addr.port()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
    }
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let _ = c.set_read_timeout(Some(Duration::from_secs(1)));
            let mut line = String::new();
            let Ok(mut w) = c.try_clone() else { continue };
            if BufReader::new(std::io::Read::take(c, 64 << 10)).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            if v["token"] != token.as_str() {
                continue;
            }
            let urls = v["urls"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
            let _ = writeln!(w, "ok");
            if proxy.send_event(Ev::Open { urls, private: v["private"] == true }).is_err() {
                return;
            }
        }
    });
}
