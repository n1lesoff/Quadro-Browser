//! Конфиг Xray для браузера: один вход (HTTP-прокси на 127.0.0.1) и сервер на выходе.
//! Сборка исходящего подключения перенесена из Quadro VPN (desktop/src/xray.rs).

use super::parser::{Link, Protocol, Security, Transport};
use serde_json::{json, Map, Value};

/// Популярные российские сервисы — напрямую (как «РФ-сервисы» на Android).
pub const RU_SERVICES: &[&str] = &[
    "domain:2gis.ru", "domain:2gis.com", "domain:aif.ru", "domain:aeroflot.ru",
    "domain:alfabank.ru", "domain:avito.ru", "domain:beeline.ru", "domain:dzen.ru",
    "domain:gazprombank.ru", "domain:gismeteo.ru", "domain:gosuslugi.ru", "domain:hh.ru",
    "domain:kinopoisk.ru", "domain:kontur.ru", "domain:lenta.ru", "domain:mail.ru",
    "domain:max.ru", "domain:megafon.ru", "domain:mts.ru", "domain:ok.ru", "domain:ozon.ru",
    "domain:rambler.ru", "domain:rbc.ru", "domain:ria.ru", "domain:rustore.ru",
    "domain:rutube.ru", "domain:rzd.ru", "domain:sberbank.ru", "domain:sber.ru",
    "domain:t2.ru", "domain:tbank.ru", "domain:tinkoff.ru", "domain:tutu.ru", "domain:vk.com",
    "domain:vk.ru", "domain:vkvideo.ru", "domain:vtb.ru", "domain:wildberries.ru",
    "domain:wb.ru", "domain:x5.ru", "domain:ya.ru", "domain:yandex.ru", "domain:yandex.net",
    "domain:yandex.com", "domain:yastatic.net", "domain:yandexcloud.net",
    "domain:xn--p1ai", "domain:ru", "domain:su",
];

pub struct Options<'a> {
    pub port: u16,
    /// Рядом с ядром лежат geoip.dat и geosite.dat.
    pub geo: bool,
    pub ru_direct: bool,
    pub direct: &'a [String],
    pub via: &'a [String],
}

pub fn build(link: &Link, o: &Options) -> Value {
    const YANDEX_DNS: &str = "77.88.8.8";
    let mut rules = vec![
        json!({"type": "field", "inboundTag": ["dns-module"], "ip": [YANDEX_DNS], "outboundTag": "direct"}),
        json!({"type": "field", "inboundTag": ["dns-module"], "outboundTag": "proxy"}),
    ];
    let mut rule = |key: &str, list: Vec<Value>, to: &str| {
        if !list.is_empty() {
            rules.push(json!({"type": "field", key: list, "outboundTag": to}));
        }
    };
    rule("domain", domain_list(o.via), "proxy");
    rule("domain", domain_list(o.direct), "direct");
    rule("domain", ["full:localhost", "domain:local", "domain:lan"].map(|d| json!(d)).to_vec(), "direct");
    rule("ip", ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "127.0.0.0/8", "169.254.0.0/16", "::1/128", "fc00::/7", "fe80::/10"].map(|d| json!(d)).to_vec(), "direct");
    let mut ru: Vec<Value> = vec![];
    if o.ru_direct {
        // Сервисы проверки IP идут через сервер, чтобы было видно, что он работает.
        rule("domain", ["full:ip-api.com", "full:cp.cloudflare.com", "domain:ipinfo.io", "domain:2ip.ru", "domain:2ip.io"].map(|d| json!(d)).to_vec(), "proxy");
        ru = RU_SERVICES.iter().map(|d| json!(d)).collect();
        if o.geo {
            ru.push(json!("geosite:category-ru"));
        }
        rule("domain", ru.clone(), "direct");
        if o.geo {
            rule("ip", vec![json!("geoip:ru")], "direct");
        }
    }
    rules.push(json!({"type": "field", "network": "tcp,udp", "outboundTag": "proxy"}));

    // Имена сайтов узнаём через сервер. Мимо него спрашиваем только про то, что и так
    // открывается напрямую, иначе провайдер видел бы, куда ты ходишь.
    let mut dns = vec![json!("https://1.1.1.1/dns-query")];
    let mut plain = ru;
    plain.extend(domain_list(o.direct));
    if !plain.is_empty() {
        dns.push(json!({"address": YANDEX_DNS, "domains": plain, "skipFallback": true}));
    }
    dns.push(json!({"address": "localhost", "domains": ["full:localhost", "domain:local", "domain:lan"], "skipFallback": true}));
    json!({
        "log": {"loglevel": "warning", "access": "none"},
        "dns": {"tag": "dns-module", "servers": dns, "queryStrategy": "UseIPv4"},
        "inbounds": [{
            "tag": "http-in", "protocol": "http", "listen": "127.0.0.1", "port": o.port, "settings": {},
            "sniffing": {"enabled": true, "destOverride": ["http", "tls"], "routeOnly": true}
        }],
        "outbounds": [
            outbound(link),
            {"tag": "direct", "protocol": "freedom", "streamSettings": {"sockopt": {"domainStrategy": "UseIPv4"}}},
        ],
        "routing": {"domainStrategy": if o.ru_direct && o.geo { "IPIfNonMatch" } else { "AsIs" }, "rules": rules},
        "policy": {"levels": {"0": {"handshake": 6, "connIdle": 300, "uplinkOnly": 1, "downlinkOnly": 1}}}
    })
}

/// Короткий конфиг для проверки одного сервера.
pub fn probe(link: &Link, port: u16) -> Value {
    json!({
        "log": {"loglevel": "none"},
        "inbounds": [{"protocol": "http", "listen": "127.0.0.1", "port": port, "settings": {}}],
        "outbounds": [outbound(link)]
    })
}

/// "example.com" → "domain:example.com"; уже с префиксом — как есть.
fn domain_list(list: &[String]) -> Vec<Value> {
    list.iter()
        .map(|d| d.trim().trim_start_matches("*.").trim_start_matches('.').to_lowercase())
        .filter(|d| !d.is_empty())
        .map(|d| {
            if d.contains(':') {
                json!(d)
            } else {
                json!(format!("domain:{d}"))
            }
        })
        .collect()
}

pub fn outbound(l: &Link) -> Value {
    let protocol = match l.protocol {
        Protocol::Vless => "vless",
        Protocol::Vmess => "vmess",
        Protocol::Trojan => "trojan",
        Protocol::Shadowsocks => "shadowsocks",
        Protocol::Hysteria2 => "hysteria",
        Protocol::Socks => "socks",
        Protocol::Http => "http",
    };
    json!({
        "tag": "proxy",
        "protocol": protocol,
        "settings": outbound_settings(l),
        "streamSettings": stream_settings(l),
    })
}

fn outbound_settings(l: &Link) -> Value {
    match l.protocol {
        Protocol::Vless => json!({"vnext": [{
            "address": l.address, "port": l.port,
            "users": [{"id": l.uuid, "encryption": l.encryption.clone().unwrap_or_else(|| "none".into()),
                       "flow": l.flow.clone().unwrap_or_default()}]
        }]}),
        Protocol::Vmess => json!({"vnext": [{
            "address": l.address, "port": l.port,
            "users": [{"id": l.uuid, "security": "auto"}]
        }]}),
        Protocol::Trojan => json!({"servers": [{
            "address": l.address, "port": l.port, "password": l.password.clone().unwrap_or_default()
        }]}),
        Protocol::Shadowsocks => json!({"servers": [{
            "address": l.address, "port": l.port,
            "method": l.method.clone().unwrap_or_else(|| "chacha20-ietf-poly1305".into()),
            "password": l.password.clone().unwrap_or_default()
        }]}),
        Protocol::Hysteria2 => json!({"version": 2, "address": l.address, "port": l.port}),
        Protocol::Socks | Protocol::Http => {
            let mut srv = json!({"address": l.address, "port": l.port});
            if !l.uuid.is_empty() {
                srv["users"] = json!([{"user": l.uuid, "pass": l.password.clone().unwrap_or_default()}]);
            }
            json!({"servers": [srv]})
        }
    }
}

/// Отпечатки сертификата в виде, который понимает ядро: hex через запятую.
fn format_pins(raw: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for p in raw.split(',').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let hex: String = p.chars().filter(|c| *c != ':').collect::<String>().to_lowercase();
        if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            out.push(hex);
        } else if let Some(b) = super::parser::b64_decode(p).filter(|b| b.len() == 32) {
            out.push(b.iter().map(|x| format!("{x:02x}")).collect());
        }
    }
    out.join(",")
}

/// Проверка сертификата. `allowInsecure` ядро больше не принимает — конфиг с ним
/// не запускается. Вместо него закрепляем отпечаток: из ссылки или узнаём сами.
fn tls_verify(l: &Link, t: &mut Map<String, Value>) {
    let mut pins = l.pin_sha256.as_deref().map(format_pins).unwrap_or_default();
    if pins.is_empty() && l.allow_insecure && l.protocol != Protocol::Hysteria2 {
        let sni = l.sni.as_deref().filter(|s| !s.is_empty()).unwrap_or(&l.address);
        pins = super::cert_sha256(&l.address, l.port, sni).unwrap_or_default();
    }
    if !pins.is_empty() {
        t.insert("pinnedPeerCertSha256".into(), json!(pins));
    }
    if let Some(n) = &l.verify_cert_name {
        t.insert("verifyPeerCertByName".into(), json!(n));
    }
}

fn stream_settings(l: &Link) -> Value {
    let mut m = Map::new();
    if l.protocol == Protocol::Hysteria2 {
        m.insert("network".into(), json!("hysteria"));
        m.insert("security".into(), json!("tls"));
        let mut tls = Map::new();
        tls.insert("serverName".into(), json!(l.sni.clone().unwrap_or_else(|| l.address.clone())));
        tls_verify(l, &mut tls);
        m.insert("tlsSettings".into(), Value::Object(tls));
        m.insert("hysteriaSettings".into(), json!({"version": 2, "auth": l.password.clone().unwrap_or_default()}));
        if let Some(op) = &l.obfs_password {
            m.insert("finalmask".into(), json!({"udp": [{"type": "salamander", "settings": {"password": op}}]}));
        }
        return Value::Object(m);
    }

    if matches!(l.protocol, Protocol::Socks | Protocol::Http) {
        return json!({"network": "tcp", "security": "none"});
    }
    m.insert("network".into(), json!(l.transport.xray_name()));
    let sec = match l.security {
        Security::None => "none",
        Security::Tls => "tls",
        Security::Reality => "reality",
    };
    m.insert("security".into(), json!(sec));

    match l.security {
        Security::Reality => {
            let mut r = Map::new();
            r.insert("serverName".into(), json!(l.sni.clone().unwrap_or_default()));
            r.insert("fingerprint".into(), json!(l.fingerprint.clone().unwrap_or_else(|| "chrome".into())));
            r.insert("publicKey".into(), json!(l.public_key.clone().unwrap_or_default()));
            r.insert("shortId".into(), json!(l.short_id.clone().unwrap_or_default()));
            r.insert("spiderX".into(), json!(l.spider_x.clone().unwrap_or_default()));
            if let Some(pq) = &l.pq_key {
                r.insert("mldsa65Verify".into(), json!(pq));
            }
            m.insert("realitySettings".into(), Value::Object(r));
        }
        Security::Tls => {
            let mut t = Map::new();
            t.insert("serverName".into(), json!(l.sni.clone().unwrap_or_default()));
            tls_verify(l, &mut t);
            if let Some(fp) = &l.fingerprint {
                t.insert("fingerprint".into(), json!(fp));
            }
            if let Some(a) = &l.alpn {
                let list: Vec<&str> = a.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
                t.insert("alpn".into(), json!(list));
            }
            if let Some(e) = &l.ech {
                t.insert("echConfigList".into(), json!(e));
            }
            m.insert("tlsSettings".into(), Value::Object(t));
        }
        Security::None => {}
    }

    let path = l.path.clone().unwrap_or_else(|| "/".into());
    match l.transport {
        Transport::Ws => {
            m.insert("wsSettings".into(), json!({"path": path, "headers": {"Host": l.host.clone().unwrap_or_default()}}));
        }
        Transport::Grpc => {
            m.insert("grpcSettings".into(), json!({"serviceName": l.service_name.clone().unwrap_or_default()}));
        }
        Transport::Xhttp => {
            let mut x = Map::new();
            x.insert("path".into(), json!(path));
            if let Some(h) = &l.host {
                x.insert("host".into(), json!(h));
            }
            if let Some(mode) = &l.xhttp_mode {
                x.insert("mode".into(), json!(mode));
            }
            if let Some(e) = &l.xhttp_extra {
                x.insert("extra".into(), Value::Object(e.clone()));
            }
            m.insert("xhttpSettings".into(), Value::Object(x));
        }
        Transport::SplitHttp => {
            let mut x = Map::new();
            x.insert("path".into(), json!(path));
            if let Some(h) = &l.host {
                x.insert("host".into(), json!(h));
            }
            m.insert("splithttpSettings".into(), Value::Object(x));
        }
        Transport::HttpUpgrade => {
            let mut x = Map::new();
            x.insert("path".into(), json!(path));
            if let Some(h) = &l.host {
                x.insert("host".into(), json!(h));
            }
            m.insert("httpupgradeSettings".into(), Value::Object(x));
        }
        _ => {}
    }
    if let Some(fm) = &l.finalmask {
        m.insert("finalmask".into(), Value::Object(fm.clone()));
    }
    Value::Object(m)
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Каждый вид ссылки проверяет само ядро. Нужен путь к нему: QUADRO_XRAY=…/xray
    #[test]
    fn core_accepts_configs() {
        let links = [
            "vless://11111111-2222-3333-4444-555555555555@example.com:443?security=reality&type=tcp&flow=xtls-rprx-vision&sni=www.google.com&pbk=Z84J2IelR9ch3k8VtlVhhs5ycBUlXA7wHBWcBrjqnAw&sid=ab&fp=chrome#a",
            "vless://11111111-2222-3333-4444-555555555555@example.com:443?security=tls&type=ws&path=%2Fp&host=h.com&sni=h.com#b",
            "vless://11111111-2222-3333-4444-555555555555@example.com:443?security=tls&type=xhttp&path=%2Fp&mode=auto&sni=h.com#c",
            "vless://11111111-2222-3333-4444-555555555555@example.com:443?security=tls&type=grpc&serviceName=s&sni=h.com#d",
            "trojan://p@h.com:443?sni=h.com#e",
            "ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpwYXNz@1.2.3.4:8388#f",
            "hy2://pw@1.2.3.4:8443?sni=a.com&obfs=salamander&obfs-password=x#g",
            "socks5://u:p@1.2.3.4:1080#h",
            "socks5://1.2.3.4:1080#i",
            "httpproxy://u:p@1.2.3.4:3128#j",
        ];
        let list = ["example.org".to_string()];
        for uri in links {
            let l = super::super::parser::parse(uri).unwrap();
            for ru in [true, false] {
                let c = build(&l, &Options { port: 18099, geo: true, ru_direct: ru, direct: &list, via: &list });
                assert_eq!(c["outbounds"][0]["tag"], "proxy");
                assert_eq!(c["inbounds"][0]["listen"], "127.0.0.1");
                let Ok(x) = std::env::var("QUADRO_XRAY") else { continue };
                let mut p = std::process::Command::new(&x).args(["run", "-test", "-c", "stdin:"]).env("XRAY_LOCATION_ASSET", std::path::Path::new(&x).parent().unwrap()).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
                p.stdin.take().unwrap().write_all(c.to_string().as_bytes()).unwrap();
                let o = p.wait_with_output().unwrap();
                assert!(o.status.success(), "{uri}: {}", String::from_utf8_lossy(&o.stdout));
            }
        }
    }
}
