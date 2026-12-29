//! Разбор ссылок vless:// vmess:// trojan:// ss:// hy2:// и тела подписки.
//! Перенесено из Quadro VPN (desktop/src/parser.rs), добавлены обычные прокси:
//! socks5://логин:пароль@адрес:порт и httpproxy://…

use base64::Engine;
use serde_json::{Map, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Vless,
    Vmess,
    Trojan,
    Shadowsocks,
    Hysteria2,
    /// Обычный прокси без шифрования до сервера.
    Socks,
    Http,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Protocol::Vless => "VLESS",
            Protocol::Vmess => "VMess",
            Protocol::Trojan => "Trojan",
            Protocol::Shadowsocks => "Shadowsocks",
            Protocol::Hysteria2 => "Hysteria2",
            Protocol::Socks => "SOCKS5",
            Protocol::Http => "HTTP-прокси",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    None,
    Tls,
    Reality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Tcp,
    Ws,
    Grpc,
    Http2,
    Quic,
    Xhttp,
    HttpUpgrade,
    SplitHttp,
}

impl Transport {
    pub fn xray_name(self) -> &'static str {
        match self {
            Transport::Tcp => "tcp",
            Transport::Ws => "ws",
            Transport::Grpc => "grpc",
            Transport::Http2 => "h2",
            Transport::Quic => "quic",
            Transport::Xhttp => "xhttp",
            Transport::HttpUpgrade => "httpupgrade",
            Transport::SplitHttp => "splithttp",
        }
    }
}

/// Разобранная ссылка на сервер.
#[derive(Debug, Clone)]
pub struct Link {
    pub name: String,
    pub protocol: Protocol,
    pub address: String,
    pub port: u16,
    pub uuid: String,
    pub security: Security,
    pub transport: Transport,
    pub sni: Option<String>,
    pub path: Option<String>,
    pub host: Option<String>,
    pub service_name: Option<String>,
    pub fingerprint: Option<String>,
    pub public_key: Option<String>,
    pub short_id: Option<String>,
    pub spider_x: Option<String>,
    pub pq_key: Option<String>,
    pub flow: Option<String>,
    pub encryption: Option<String>,
    pub method: Option<String>,
    pub password: Option<String>,
    pub obfs_password: Option<String>,
    pub allow_insecure: bool,
    pub pin_sha256: Option<String>,
    pub verify_cert_name: Option<String>,
    pub xhttp_mode: Option<String>,
    pub xhttp_extra: Option<Map<String, Value>>,
    pub finalmask: Option<Map<String, Value>>,
    pub alpn: Option<String>,
    pub ech: Option<String>,
}

impl Link {
    fn new(name: String, protocol: Protocol, address: String, port: u16) -> Self {
        Link {
            name,
            protocol,
            address,
            port,
            uuid: String::new(),
            security: Security::None,
            transport: Transport::Tcp,
            sni: None,
            path: None,
            host: None,
            service_name: None,
            fingerprint: None,
            public_key: None,
            short_id: None,
            spider_x: None,
            pq_key: None,
            flow: None,
            encryption: None,
            method: None,
            password: None,
            obfs_password: None,
            allow_insecure: false,
            pin_sha256: None,
            verify_cert_name: None,
            xhttp_mode: None,
            xhttp_extra: None,
            finalmask: None,
            alpn: None,
            ech: None,
        }
    }

    /// Почему ядро не примет этот сервер (None — всё в порядке). Новые версии
    /// Xray убрали часть старых настроек; лучше сказать об этом понятно.
    pub fn unsupported(&self) -> Option<&'static str> {
        match self.transport {
            Transport::Quic => return Some("Устаревший транспорт QUIC"),
            Transport::Http2 => return Some("Устаревший транспорт HTTP/2"),
            _ => {}
        }
        let encrypted = self.security != Security::None
            || (self.protocol == Protocol::Vless
                && self.encryption.as_deref().is_some_and(|e| !e.is_empty() && e != "none"));
        if matches!(self.protocol, Protocol::Vless | Protocol::Trojan) && !encrypted && !is_private_host(&self.address) {
            return Some("Ссылка без шифрования (TLS)");
        }
        None
    }
}

fn is_private_host(h: &str) -> bool {
    match h.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => {
            let o = a.octets();
            a.is_private() || a.is_loopback() || a.is_link_local() || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => !h.contains('.') || h.ends_with(".local") || h.ends_with(".lan"),
    }
}

pub fn is_link(s: &str) -> bool {
    let l = s.trim().to_ascii_lowercase();
    ["vless://", "vmess://", "trojan://", "ss://", "hy2://", "hysteria2://", "socks5://", "socks://", "httpproxy://"]
        .iter()
        .any(|p| l.starts_with(p))
}

pub fn parse(uri: &str) -> Option<Link> {
    let uri = uri.trim();
    let lower = uri.to_ascii_lowercase();
    if lower.starts_with("vless://") {
        parse_userinfo_link(uri, 8, Protocol::Vless)
    } else if lower.starts_with("vmess://") {
        parse_vmess(&uri[8..])
    } else if lower.starts_with("trojan://") {
        parse_userinfo_link(uri, 9, Protocol::Trojan)
    } else if lower.starts_with("ss://") {
        parse_ss(&uri[5..])
    } else if lower.starts_with("hysteria2://") {
        parse_userinfo_link(uri, 12, Protocol::Hysteria2)
    } else if lower.starts_with("hy2://") {
        parse_userinfo_link(uri, 6, Protocol::Hysteria2)
    } else if lower.starts_with("socks5://") || lower.starts_with("socks://") {
        parse_proxy(&uri[uri.find("://")? + 3..], Protocol::Socks, 1080)
    } else if lower.starts_with("httpproxy://") {
        parse_proxy(&uri[12..], Protocol::Http, 8080)
    } else {
        None
    }
}

// ── helpers ────────────────────────────────────────────────────

fn pct_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

/// Как Uri.splitQueryString в Dart: '+' → пробел, затем percent-decode.
fn split_query(q: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for part in q.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = match part.find('=') {
            Some(i) => (&part[..i], &part[i + 1..]),
            None => (part, ""),
        };
        m.insert(pct_decode(&k.replace('+', " ")), pct_decode(&v.replace('+', " ")));
    }
    m
}

fn clean_name(name: &str) -> String {
    name.trim_start_matches(|c: char| c.is_whitespace() || c == '-' || c == '—' || c == '–')
        .trim()
        .to_string()
}

fn host_port(hp: &str, default_port: u16) -> (String, u16) {
    let hp = hp.trim_end_matches('/');
    if let Some(rest) = hp.strip_prefix('[') {
        if let Some(close) = rest.find(']') {
            let host = rest[..close].to_string();
            let after = &rest[close + 1..];
            let port = after
                .strip_prefix(':')
                .and_then(|p| p.parse().ok())
                .unwrap_or(default_port);
            return (host, port);
        }
    }
    match hp.rfind(':') {
        Some(i) => (
            hp[..i].to_string(),
            hp[i + 1..].parse().unwrap_or(default_port),
        ),
        None => (hp.to_string(), default_port),
    }
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let std = clean.replace('-', "+").replace('_', "/");
    let trimmed = std.trim_end_matches('=');
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(trimmed)
        .ok()
}

fn parse_json_obj(raw: Option<&String>) -> Option<Map<String, Value>> {
    let raw = raw?;
    if raw.is_empty() {
        return None;
    }
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

fn security_of(s: &str) -> Security {
    match s.to_ascii_lowercase().as_str() {
        "tls" => Security::Tls,
        "reality" => Security::Reality,
        _ => Security::None,
    }
}

fn transport_of(s: &str) -> Transport {
    match s.to_ascii_lowercase().as_str() {
        "ws" => Transport::Ws,
        "grpc" => Transport::Grpc,
        "h2" | "http" => Transport::Http2,
        "quic" => Transport::Quic,
        "xhttp" => Transport::Xhttp,
        "httpupgrade" => Transport::HttpUpgrade,
        "splithttp" => Transport::SplitHttp,
        _ => Transport::Tcp,
    }
}

fn non_empty(v: Option<&String>) -> Option<String> {
    v.filter(|s| !s.is_empty()).cloned()
}

fn truthy(v: Option<&str>) -> bool {
    matches!(v.map(|s| s.to_ascii_lowercase()).as_deref(), Some("1") | Some("true"))
}

fn insecure(p: &HashMap<String, String>) -> bool {
    ["allowInsecure", "allow_insecure", "insecure", "skip-cert-verify"].iter().any(|k| truthy(p.get(*k).map(|s| s.as_str())))
}

// ── vless / trojan / hysteria2 ─────────────────────────────────

fn parse_userinfo_link(uri: &str, scheme_len: usize, proto: Protocol) -> Option<Link> {
    let rest = &uri[scheme_len..];
    let (main, name) = match rest.find('#') {
        Some(i) => (&rest[..i], clean_name(&pct_decode(&rest[i + 1..]))),
        None => (rest, String::new()),
    };
    let at = main.rfind('@')?;
    let userinfo = &main[..at];
    let host_part = &main[at + 1..];
    let (hp, query) = match host_part.find('?') {
        Some(i) => (&host_part[..i], &host_part[i + 1..]),
        None => (host_part, ""),
    };
    let (host, port) = host_port(hp, 443);
    if host.is_empty() {
        return None;
    }
    let p = split_query(query);
    let name = if name.is_empty() { format!("{host}:{port}") } else { name };
    let mut l = Link::new(name, proto, host.clone(), port);

    match proto {
        Protocol::Vless => {
            l.uuid = pct_decode(userinfo);
            l.security = security_of(p.get("security").map(|s| s.as_str()).unwrap_or("none"));
            l.transport = transport_of(p.get("type").map(|s| s.as_str()).unwrap_or("tcp"));
            l.allow_insecure = insecure(&p);
            l.pin_sha256 = non_empty(p.get("pcs")).or(non_empty(p.get("pinSHA256")));
            l.verify_cert_name = non_empty(p.get("vcn"));
            l.sni = non_empty(p.get("sni").or(p.get("serverName")));
            l.path = Some(p.get("path").cloned().unwrap_or_else(|| "/".into()));
            l.host = non_empty(p.get("host"));
            l.service_name = non_empty(p.get("serviceName"));
            l.fingerprint = non_empty(p.get("fp"));
            l.public_key = non_empty(p.get("pbk"));
            l.short_id = p.get("sid").cloned();
            l.spider_x = non_empty(p.get("spx"));
            l.pq_key = non_empty(p.get("pqv"));
            l.flow = non_empty(p.get("flow"));
            l.encryption = Some(p.get("encryption").cloned().unwrap_or_else(|| "none".into()));
            l.xhttp_mode = non_empty(p.get("mode"));
            l.xhttp_extra = parse_json_obj(p.get("extra"));
            l.finalmask = parse_json_obj(p.get("fm"));
            l.alpn = non_empty(p.get("alpn"));
            l.ech = non_empty(p.get("ech"));
        }
        Protocol::Trojan => {
            l.password = Some(pct_decode(userinfo));
            // Trojan без TLS не бывает, но бывает поверх Reality.
            l.security = match security_of(p.get("security").map(|s| s.as_str()).unwrap_or("tls")) {
                Security::Reality => Security::Reality,
                _ => Security::Tls,
            };
            l.public_key = non_empty(p.get("pbk"));
            l.short_id = p.get("sid").cloned();
            l.spider_x = non_empty(p.get("spx"));
            l.pq_key = non_empty(p.get("pqv"));
            l.ech = non_empty(p.get("ech"));
            l.transport = transport_of(p.get("type").map(|s| s.as_str()).unwrap_or("tcp"));
            l.allow_insecure = insecure(&p);
            l.pin_sha256 = non_empty(p.get("pcs")).or(non_empty(p.get("pinSHA256")));
            l.verify_cert_name = non_empty(p.get("vcn"));
            l.sni = non_empty(p.get("sni").or(p.get("peer")));
            l.path = non_empty(p.get("path"));
            l.host = non_empty(p.get("host"));
            l.fingerprint = non_empty(p.get("fp"));
            l.service_name = non_empty(p.get("serviceName"));
            l.xhttp_mode = non_empty(p.get("mode"));
            l.xhttp_extra = parse_json_obj(p.get("extra"));
            l.alpn = non_empty(p.get("alpn"));
        }
        Protocol::Hysteria2 => {
            l.password = Some(pct_decode(userinfo));
            l.security = Security::Tls;
            l.allow_insecure = insecure(&p);
            l.pin_sha256 = non_empty(p.get("pcs")).or(non_empty(p.get("pinSHA256")));
            l.verify_cert_name = non_empty(p.get("vcn"));
            l.sni = non_empty(p.get("sni"));
            if p.get("obfs").map(|s| s.as_str()) == Some("salamander") {
                l.obfs_password = non_empty(p.get("obfs-password"));
            }
        }
        _ => {}
    }
    Some(l)
}

// ── обычные прокси ─────────────────────────────────────────────

fn parse_proxy(rest: &str, proto: Protocol, port: u16) -> Option<Link> {
    let (main, name) = rest.split_once('#').map_or((rest, String::new()), |(m, n)| (m, clean_name(&pct_decode(n))));
    let main = main.split(['/', '?']).next().unwrap_or("");
    let (user, hp) = main.rsplit_once('@').map_or((None, main), |(u, h)| (Some(u), h));
    let (host, port) = host_port(hp, port);
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    let mut l = Link::new(if name.is_empty() { format!("{host}:{port}") } else { name }, proto, host, port);
    if let Some(u) = user {
        let (u, p) = u.split_once(':').unwrap_or((u, ""));
        l.uuid = pct_decode(u);
        l.password = Some(pct_decode(p));
    }
    Some(l)
}

// ── vmess ──────────────────────────────────────────────────────

fn parse_vmess(encoded: &str) -> Option<Link> {
    let raw = b64_decode(encoded.split('#').next().unwrap_or(""))?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let s = |k: &str| -> Option<String> {
        match v.get(k) {
            Some(Value::String(x)) if !x.is_empty() => Some(x.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        }
    };
    let host = s("add")?;
    let port: u16 = s("port").and_then(|p| p.parse().ok()).unwrap_or(443);
    let name = clean_name(&s("ps").unwrap_or_else(|| format!("{host}:{port}")));
    let mut l = Link::new(name, Protocol::Vmess, host, port);
    l.uuid = s("id").unwrap_or_default();
    l.security = if s("tls").as_deref() == Some("tls") { Security::Tls } else { Security::None };
    l.transport = transport_of(s("net").as_deref().unwrap_or("tcp"));
    l.sni = s("sni");
    l.path = s("path");
    l.host = s("host");
    l.service_name = s("path");
    l.fingerprint = s("fp");
    l.alpn = s("alpn");
    l.xhttp_mode = s("mode");
    l.allow_insecure = ["allowInsecure", "insecure", "skip-cert-verify"].iter().any(|k| match v.get(*k) {
        Some(Value::Bool(b)) => *b,
        _ => truthy(s(k).as_deref()),
    });
    l.pin_sha256 = s("pcs");
    l.verify_cert_name = s("vcn");
    if let Some(Value::Object(m)) = v.get("extra") {
        l.xhttp_extra = Some(m.clone());
    }
    Some(l)
}

// ── shadowsocks ────────────────────────────────────────────────

fn parse_ss(rest: &str) -> Option<Link> {
    let (main, name) = match rest.find('#') {
        Some(i) => (&rest[..i], clean_name(&pct_decode(&rest[i + 1..]))),
        None => (rest, String::new()),
    };
    let (method, password, host, port);
    if let Some(at) = main.rfind('@') {
        let userinfo = &main[..at];
        let host_part = &main[at + 1..];
        let hp = host_part.split('?').next().unwrap_or("");
        let decoded = b64_decode(userinfo)
            .and_then(|b| String::from_utf8(b).ok())
            .filter(|d| d.contains(':'))
            .unwrap_or_else(|| pct_decode(userinfo));
        let c = decoded.find(':')?;
        method = decoded[..c].to_string();
        password = decoded[c + 1..].to_string();
        (host, port) = host_port(hp, 8388);
    } else {
        let decoded = String::from_utf8(b64_decode(main.split('?').next().unwrap_or(""))?).ok()?;
        let at = decoded.rfind('@')?;
        let userinfo = &decoded[..at];
        let hp = decoded[at + 1..].split('?').next().unwrap_or("").to_string();
        let c = userinfo.find(':')?;
        method = userinfo[..c].to_string();
        password = userinfo[c + 1..].to_string();
        (host, port) = host_port(&hp, 8388);
    }
    if host.is_empty() {
        return None;
    }
    let name = if name.is_empty() { format!("{host}:{port}") } else { name };
    let mut l = Link::new(name, Protocol::Shadowsocks, host, port);
    l.method = Some(method);
    l.password = Some(password);
    Some(l)
}

// ── subscription body ──────────────────────────────────────────

/// Тело подписки: base64 со ссылками построчно или просто ссылки.
pub fn parse_subscription_body(body: &str) -> Vec<String> {
    let body = body.trim();
    let text = if body.lines().any(is_link) {
        body.to_string()
    } else {
        b64_decode(body)
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_else(|| body.to_string())
    };
    text.lines()
        .map(|l| l.trim())
        .filter(|l| is_link(l) && parse(l).is_some())
        .map(|l| l.to_string())
        .collect()
}

/// Заголовок subscription-userinfo: upload=..; download=..; total=..; expire=..
#[derive(Debug, Clone, Default)]
pub struct SubInfo {
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<i64>,
}

pub fn parse_userinfo_header(h: &str) -> SubInfo {
    let mut info = SubInfo::default();
    for part in h.split(';') {
        let mut kv = part.splitn(2, '=');
        let k = kv.next().unwrap_or("").trim().to_ascii_lowercase();
        let v = kv.next().unwrap_or("").trim();
        let n = v.parse::<f64>().ok().map(|x| x as i64);
        match k.as_str() {
            "upload" => info.upload = n.map(|x| x as u64),
            "download" => info.download = n.map(|x| x as u64),
            "total" => info.total = n.map(|x| x as u64),
            "expire" => info.expire = n.filter(|x| *x > 0),
            _ => {}
        }
    }
    info
}

// ── Ссылки quadro://import/… ──────────────────────────────────

/// Что содержит ссылка quadro://.
pub enum QuadroImport {
    #[allow(dead_code)]
    /// Серверы и подписки уже внутри ссылки: строки для обычного импорта
    /// (ссылки серверов и адреса подписок) и сколько записей пропущено.
    Lines(Vec<String>, usize),
    /// Данные лежат по адресу — их нужно скачать (JSON того же вида).
    Url(String),
}

/// `quadro://import/connections?data=<base64>` · `?url=https://…`
/// (и то же с `profile`: на ПК из профиля берутся только серверы и подписки).
pub fn parse_quadro_link(raw: &str) -> Result<QuadroImport, String> {
    let raw = raw.trim();
    let rest = raw
        .get(..9)
        .filter(|p| p.eq_ignore_ascii_case("quadro://"))
        .map(|_| &raw[9..])
        .ok_or("Это не ссылка quadro://")?;
    let rest = rest.strip_prefix("import/").ok_or("Неизвестная ссылка quadro://")?;
    let (kind, query) = rest.split_once('?').ok_or("В ссылке quadro:// нет данных")?;
    if !matches!(kind.to_ascii_lowercase().as_str(), "connections" | "profile") {
        return Err("Неизвестный тип ссылки quadro://".into());
    }
    // Здесь нельзя менять «+» на пробел: это часть base64.
    let mut data = None;
    let mut url = None;
    for part in query.split('&') {
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "data" => data = Some(pct_decode(v)),
                "url" => url = Some(pct_decode(v)),
                _ => {}
            }
        }
    }
    if let Some(d) = data {
        let bytes = b64_decode(&d).ok_or("Ссылка quadro:// повреждена")?;
        let json: Value = serde_json::from_slice(&bytes).map_err(|_| "Ссылка quadro:// повреждена")?;
        let (lines, skipped) = bundle_lines(&json);
        return Ok(QuadroImport::Lines(lines, skipped));
    }
    match url {
        Some(u) if u.starts_with("https://") || u.starts_with("http://") => Ok(QuadroImport::Url(u)),
        _ => Err("В ссылке quadro:// нет данных".into()),
    }
}

/// Достаёт из набора Quadro (экспорт с телефона) ссылки серверов и адреса
/// подписок. Записи могут быть строками или объектами.
pub fn bundle_lines(json: &Value) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut skipped = 0;
    // Сначала подписки: серверы, пришедшие из подписок, добавлять отдельно не нужно.
    let mut sub_ids = std::collections::HashSet::new();
    for e in json.get("subscriptions").and_then(|v| v.as_array()).into_iter().flatten() {
        let url = match e {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => {
                if let Some(id) = o.get("id").and_then(|v| v.as_str()) {
                    sub_ids.insert(id.to_string());
                }
                o.get("url").and_then(|v| v.as_str()).map(|s| s.to_string())
            }
            _ => None,
        };
        match url {
            Some(u) if u.starts_with("http") => lines.push(u),
            _ => skipped += 1,
        }
    }
    for e in json.get("configs").and_then(|v| v.as_array()).into_iter().flatten() {
        match e {
            Value::String(s) if is_link(s) => lines.push(s.clone()),
            Value::Object(o) => {
                let from_sub = o
                    .get("subscriptionId")
                    .and_then(|v| v.as_str())
                    .map(|id| sub_ids.contains(id))
                    .unwrap_or(false);
                if from_sub {
                    continue;
                }
                match o.get("rawUri").and_then(|v| v.as_str()) {
                    Some(u) if is_link(u) => lines.push(u.to_string()),
                    _ => skipped += 1,
                }
            }
            _ => skipped += 1,
        }
    }
    (lines, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vless_reality() {
        let l = parse("vless://11111111-2222-3333-4444-555555555555@example.com:443?security=reality&type=tcp&flow=xtls-rprx-vision&sni=www.google.com&pbk=KEY&sid=ab&fp=chrome#%D0%9C%D0%BE%D0%B9").unwrap();
        assert_eq!(l.protocol, Protocol::Vless);
        assert_eq!(l.port, 443);
        assert_eq!(l.security, Security::Reality);
        assert_eq!(l.name, "Мой");
        assert_eq!(l.flow.as_deref(), Some("xtls-rprx-vision"));
    }

    #[test]
    fn ss_sip002() {
        let l = parse("ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpwYXNz@1.2.3.4:8388#SS").unwrap();
        assert_eq!(l.method.as_deref(), Some("chacha20-ietf-poly1305"));
        assert_eq!(l.password.as_deref(), Some("pass"));
        assert_eq!(l.address, "1.2.3.4");
    }

    #[test]
    fn vmess_b64() {
        let j = r#"{"v":"2","ps":"vm","add":"h.com","port":"8443","id":"x","net":"ws","path":"/p","tls":"tls"}"#;
        let enc = base64::engine::general_purpose::STANDARD.encode(j);
        let l = parse(&format!("vmess://{enc}")).unwrap();
        assert_eq!(l.port, 8443);
        assert_eq!(l.transport, Transport::Ws);
        assert_eq!(l.security, Security::Tls);
    }

    #[test]
    fn trojan_reality_and_flags() {
        let l = parse("trojan://p@h.com:443?security=reality&pbk=K&sid=1&sni=a.com#t").unwrap();
        assert_eq!(l.security, Security::Reality);
        assert_eq!(l.public_key.as_deref(), Some("K"));
        assert_eq!(parse("trojan://p@h.com:443#t").unwrap().security, Security::Tls);
        let enc = base64::engine::general_purpose::STANDARD.encode(r#"{"add":"h.com","port":1,"id":"x","tls":"tls","allowInsecure":true,"vcn":"q.com"}"#);
        let l = parse(&format!("vmess://{enc}")).unwrap();
        assert!(l.allow_insecure);
        assert_eq!(l.verify_cert_name.as_deref(), Some("q.com"));
    }

    #[test]
    fn unsupported() {
        let why = |u: &str| parse(u).unwrap().unsupported();
        assert!(why("vless://a@h.com:443?type=quic&security=tls").is_some());
        assert!(why("vless://a@h.com:443?type=h2&security=tls").is_some());
        assert!(why("vless://a@h.com:80").is_some());
        assert!(why("vless://a@h.com:80?encryption=mlkem768x25519plus.x").is_none());
        assert!(why("vless://a@192.168.1.5:80").is_none());
        assert!(why("vless://a@[fd00::1]:80").is_none());
        assert!(why("vless://a@h.com:443?security=reality&pbk=k").is_none());
        assert!(why("ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpwYXNz@1.2.3.4:8388").is_none());
        assert!(parse("bypass://").is_none() && !is_link("bypass://"));
    }

    #[test]
    fn proxies() {
        let l = parse("socks5://us%40er:p%3Aw@1.2.3.4:1081#Мой").unwrap();
        assert_eq!((l.protocol, l.uuid.as_str(), l.password.as_deref(), l.port, l.name.as_str()), (Protocol::Socks, "us@er", Some("p:w"), 1081, "Мой"));
        let l = parse("httpproxy://proxy.example.com").unwrap();
        assert_eq!((l.protocol, l.port, l.password), (Protocol::Http, 8080, None));
        assert!(l.name == "proxy.example.com:8080" && parse("socks5://").is_none());
    }

    #[test]
    fn hy2() {
        let l = parse("hy2://pw@[2001:db8::1]:8443?sni=a.com&obfs=salamander&obfs-password=x#h").unwrap();
        assert_eq!(l.address, "2001:db8::1");
        assert_eq!(l.port, 8443);
        assert_eq!(l.obfs_password.as_deref(), Some("x"));
    }

    #[test]
    fn quadro_link() {
        let j = r#"{"version":1,"exportedAt":"2026-01-01T00:00:00","configs":["vless://a@b.com:443#1",{"name":"x","rawUri":"trojan://p@c.com:443#2","subscriptionId":null},{"name":"y","rawUri":"vless://q@d.com:443#3","subscriptionId":"s1"}],"subscriptions":[{"id":"s1","name":"S","url":"https://ex.com/sub"}]}"#;
        let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(j);
        match parse_quadro_link(&format!("quadro://import/connections?data={enc}")).unwrap() {
            QuadroImport::Lines(l, skipped) => {
                assert_eq!(l, vec!["https://ex.com/sub", "vless://a@b.com:443#1", "trojan://p@c.com:443#2"]);
                assert_eq!(skipped, 0);
            }
            _ => panic!(),
        }
        assert!(matches!(
            parse_quadro_link("quadro://import/profile?url=https%3A%2F%2Fex.com%2Fp.json"),
            Ok(QuadroImport::Url(u)) if u == "https://ex.com/p.json"
        ));
        assert!(parse_quadro_link("quadro://nope").is_err());
    }

    #[test]
    fn sub_body() {
        let body = "vless://a@b.com:443#1\ntrojan://p@c.com:443#2\njunk";
        let enc = base64::engine::general_purpose::STANDARD.encode(body);
        assert_eq!(parse_subscription_body(&enc).len(), 2);
        assert_eq!(parse_subscription_body(body).len(), 2);
    }
}
