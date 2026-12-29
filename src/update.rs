//! Обновления с GitHub Releases.
//!
//! Последний релиз содержит latest.json и установщик. Файлы берём по постоянной ссылке, а не
//! через API: у него лимит запросов на адрес, а через VPN этот адрес общий с чужими людьми.

use crate::{app::Ev, store, vpn};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tao::event_loop::EventLoopProxy;

/// При сборке в GitHub Actions сюда попадает репозиторий, из которого идёт сборка.
pub const REPO: &str = match option_env!("QUADRO_REPO") {
    Some(r) => r,
    None => "n1lesoff/Quadro-Browser",
};
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const FILE: &str = "Quadro-Browser-Setup.exe";
const EVERY: u64 = 6 * 3_600_000;
const MAX: u64 = 300 << 20;

#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct Info {
    pub version: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Idle,
    Checking,
    /// Стоит последняя версия.
    Current,
    Loading(u8),
    /// Скачано и проверено.
    Ready(PathBuf),
    /// Новая версия есть, но поставить её сами не можем (Linux или запуск без установки).
    Manual,
    Error(String),
}

#[derive(Debug)]
pub enum UpdEv {
    State(State),
    Found(Info),
}

pub struct Updater {
    pub state: State,
    pub info: Option<Info>,
    checked: u64,
    dir: PathBuf,
    proxy: EventLoopProxy<Ev>,
}

fn parts(v: &str) -> Option<[u32; 3]> {
    let mut p = v.trim().trim_start_matches('v').split('.').map(|x| x.parse::<u32>().ok());
    let r = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(r)
}
fn newer(a: &str, than: &str) -> bool {
    matches!((parts(a), parts(than)), (Some(a), Some(b)) if a > b)
}

fn base() -> String {
    // Подмена адреса нужна только для проверки и есть только в отладочной сборке.
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("QUADRO_UPDATE_URL") {
        return u;
    }
    format!("https://github.com/{REPO}/releases")
}

fn latest() -> Result<Option<Info>, String> {
    let r = match vpn::agent(20).get(&format!("{}/latest/download/latest.json", base())).call() {
        Ok(r) => r,
        // Релизов ещё нет: это не ошибка человека.
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(_) => return Err("GitHub не отвечает. Проверь интернет и попробуй ещё раз".into()),
    };
    let mut s = String::new();
    r.into_reader().take(1 << 20).read_to_string(&mut s).map_err(|_| "GitHub не отвечает. Попробуй ещё раз".to_string())?;
    let i: Info = serde_json::from_str(&s).map_err(|_| "Описание новой версии не читается".to_string())?;
    if parts(&i.version).is_none() || i.sha256.len() != 64 || i.size > MAX {
        return Err("Описание новой версии не читается".into());
    }
    Ok(newer(&i.version, VERSION).then_some(i))
}

fn sha256(p: &Path) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let (mut c, mut b) = (ring::digest::Context::new(&ring::digest::SHA256), vec![0u8; 1 << 16]);
    loop {
        let n = f.read(&mut b).ok()?;
        if n == 0 {
            break;
        }
        c.update(&b[..n]);
    }
    Some(c.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

fn load(i: &Info, dir: &Path, step: impl Fn(u8)) -> Result<PathBuf, String> {
    let to = dir.join(format!("Quadro-Browser-{}.exe", i.version.trim_start_matches('v')));
    if sha256(&to).is_some_and(|h| h.eq_ignore_ascii_case(&i.sha256)) {
        return Ok(to);
    }
    // Старые и недокачанные установщики больше не нужны.
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|_| "Не хватает места для обновления".to_string())?;
    let again = || "Обновление не докачалось. Попробуй ещё раз".to_string();
    // Адрес собираем сами: файл описания не может отправить нас за установщиком на другой сайт.
    let r = vpn::agent(900).get(&format!("{}/download/v{}/{FILE}", base(), i.version.trim_start_matches('v'))).call().map_err(|_| again())?;
    let (tmp, mut b, mut got, mut last) = (to.with_extension("part"), vec![0u8; 1 << 16], 0u64, 0u8);
    let mut f = std::fs::File::create(&tmp).map_err(|_| again())?;
    let mut r = r.into_reader().take(MAX);
    loop {
        let n = r.read(&mut b).map_err(|_| again())?;
        if n == 0 {
            break;
        }
        f.write_all(&b[..n]).map_err(|_| "Не хватает места для обновления".to_string())?;
        got += n as u64;
        let p = (got * 100 / i.size.max(1)).min(99) as u8;
        if p >= last + 3 {
            last = p;
            step(p);
        }
    }
    drop(f);
    if !sha256(&tmp).is_some_and(|h| h.eq_ignore_ascii_case(&i.sha256)) {
        let _ = std::fs::remove_file(&tmp);
        return Err("Файл обновления повреждён, поэтому не установлен. Попробуй ещё раз".into());
    }
    std::fs::rename(&tmp, &to).map_err(|_| again())?;
    Ok(to)
}

/// Программа поставлена установщиком, значит, её можно им же и обновить.
fn installed() -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("QUADRO_UPDATE_URL").is_some() {
        return true;
    }
    cfg!(windows) && std::env::current_exe().is_ok_and(|e| e.with_file_name("uninstall.exe").is_file())
}

impl Updater {
    pub fn new(dir: &Path, proxy: EventLoopProxy<Ev>) -> Self {
        // Первая проверка через 20 секунд после запуска, чтобы не мешать открытию вкладок.
        Self { state: State::Idle, info: None, checked: store::now().saturating_sub(EVERY - 20_000), dir: dir.join("update"), proxy }
    }

    pub fn tick(&mut self, auto: bool) {
        if auto && store::now().saturating_sub(self.checked) > EVERY && !matches!(self.state, State::Ready(_)) {
            self.check(true);
        }
    }

    /// `fetch`: сразу скачать найденное.
    pub fn check(&mut self, fetch: bool) {
        if matches!(self.state, State::Checking | State::Loading(_)) {
            return;
        }
        self.checked = store::now();
        self.state = State::Checking;
        let (dir, tx) = (self.dir.clone(), self.proxy.clone());
        std::thread::spawn(move || {
            let send = |e| {
                let _ = tx.send_event(Ev::Update(e));
            };
            let i = match latest() {
                Ok(Some(i)) => i,
                Ok(None) => {
                    // Обновились: установщик больше не нужен.
                    let _ = std::fs::remove_dir_all(&dir);
                    return send(UpdEv::State(State::Current));
                }
                Err(e) => return send(UpdEv::State(State::Error(e))),
            };
            send(UpdEv::Found(i.clone()));
            if !installed() || !fetch {
                return send(UpdEv::State(State::Manual));
            }
            send(UpdEv::State(State::Loading(0)));
            send(UpdEv::State(match load(&i, &dir, |p| send(UpdEv::State(State::Loading(p)))) {
                Ok(p) => State::Ready(p),
                Err(e) => State::Error(e),
            }));
        });
    }

    pub fn on_event(&mut self, e: UpdEv) {
        match e {
            UpdEv::State(s) => self.state = s,
            UpdEv::Found(i) => self.info = Some(i),
        }
    }

    /// Запускает установщик без окон. Он сам дождётся, пока Quadro закроется.
    pub fn install(&mut self, reopen: bool) -> bool {
        let State::Ready(p) = &self.state else { return false };
        // Файл лежал на диске: проверяем ещё раз прямо перед запуском.
        let good = self.info.as_ref().is_some_and(|i| sha256(p).is_some_and(|h| h.eq_ignore_ascii_case(&i.sha256)));
        if !good {
            self.state = State::Error("Файл обновления повреждён. Попробуй ещё раз".into());
            return false;
        }
        let mut c = std::process::Command::new(p);
        c.args(["/S", "/UPDATE"]);
        if reopen {
            c.arg("/REOPEN");
        }
        c.spawn().is_ok()
    }

    pub fn view(&self) -> Value {
        json!({
            "state": match &self.state {
                State::Idle => "idle", State::Checking => "checking", State::Current => "current", State::Loading(_) => "loading",
                State::Ready(_) => "ready", State::Manual => "manual", State::Error(_) => "error",
            },
            "percent": match self.state { State::Loading(p) => p, _ => 0 },
            "error": match &self.state { State::Error(e) => Some(e), _ => None },
            "version": self.info.as_ref().map(|i| &i.version), "notes": self.info.as_ref().map(|i| &i.notes),
            "page": format!("https://github.com/{REPO}/releases/latest"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("v0.10.0", "0.9.9") && newer("1.0.0", "0.99.99"));
        assert!(!newer("0.3.0", "0.3.0") && !newer("0.2.9", "0.3.0"));
        // Непонятная версия никогда не считается новой.
        assert!(!newer("9.0", "0.3.0") && !newer("9.0.0/../../x", "0.3.0") && !newer("", "0.3.0"));
    }
}
