//! Адресная строка и список блокировки.

use std::collections::HashSet;
use url::Url;

pub fn host(u: &str) -> Option<String> {
    Url::parse(u).ok()?.host_str().map(|h| h.trim_start_matches("www.").to_string())
}

pub fn origin(u: &str) -> Option<String> {
    let u = Url::parse(u).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.origin().ascii_serialization())
}

pub fn encode(q: &str) -> String {
    url::form_urlencoded::byte_serialize(q.as_bytes()).collect()
}

pub fn search_url(engine: &str, q: &str) -> String {
    let q = encode(q);
    match engine {
        "yandex" => format!("https://yandex.ru/search/?text={q}"),
        "duckduckgo" => format!("https://duckduckgo.com/?q={q}"),
        "bing" => format!("https://www.bing.com/search?q={q}"),
        _ => format!("https://www.google.com/search?q={q}"),
    }
}

/// Превращает ввод в адрес: сайт, внутренняя страница или поиск.
pub fn resolve(input: &str, engine: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return "quadro://newtab".into();
    }
    if s.contains(char::is_whitespace) && !s.contains("://") {
        return search_url(engine, s);
    }
    if let Ok(u) = Url::parse(s) {
        match u.scheme() {
            "http" | "https" | "file" | "quadro" | "chrome-extension" | "qext" | "view-source" | "blob" => return u.to_string(),
            "about" if s == "about:blank" => return s.into(),
            // javascript: и data: из адресной строки не выполняем
            "javascript" | "data" => return search_url(engine, s),
            _ => {}
        }
    }
    if s.starts_with('/') && std::path::Path::new(s).exists() {
        if let Ok(u) = Url::from_file_path(s) {
            return u.to_string();
        }
    }
    let head = s.split(['/', '?', '#']).next().unwrap_or("");
    let (name, port) = head.rsplit_once(':').map_or((head, None), |(a, b)| (a, Some(b)));
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()));
    let is_ip = name.parse::<std::net::Ipv4Addr>().is_ok() || head.starts_with('[');
    let local = name == "localhost" || name.ends_with(".localhost");
    let last = name.rsplit('.').next().unwrap_or("");
    let domain = name.contains('.')
        && !name.starts_with('.')
        && !name.contains("..")
        && last.chars().count() >= 2
        && !last.chars().all(|c| c.is_ascii_digit())
        && name.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    if port_ok && (is_ip || local || domain) {
        let scheme = if is_ip || local { "http" } else { "https" };
        if let Ok(u) = Url::parse(&format!("{scheme}://{s}")) {
            return u.to_string();
        }
    }
    search_url(engine, s)
}

/// Рекламные и следящие домены. Свои можно добавить в настройках.
const LIST: &str = "doubleclick.net googlesyndication.com googleadservices.com google-analytics.com googletagservices.com adservice.google.com pagead2.googlesyndication.com 2mdn.net adnxs.com adsrvr.org adform.net adroll.com advertising.com amazon-adsystem.com criteo.com criteo.net outbrain.com taboola.com pubmatic.com rubiconproject.com openx.net casalemedia.com indexww.com smartadserver.com sharethrough.com sovrn.com lijit.com bidswitch.net contextweb.com yieldmo.com teads.tv media.net moatads.com adsafeprotected.com doubleverify.com serving-sys.com flashtalking.com scorecardresearch.com quantserve.com quantcount.com chartbeat.com chartbeat.net hotjar.com hotjar.io mouseflow.com crazyegg.com fullstory.com luckyorange.com mixpanel.com amplitude.com segment.io heapanalytics.com kissmetrics.com newrelic.com nr-data.net appsflyer.com adjust.com kochava.com bluekai.com krxd.net demdex.net everesttech.net omtrdc.net rlcdn.com agkn.com tapad.com exelator.com eyeota.net crwdcntrl.net mathtag.com turn.com simpli.fi zemanta.com zedo.com propellerads.com popads.net popcash.net adcash.com exoclick.com juicyads.com trafficjunky.net revcontent.com mgid.com ads.linkedin.com px.ads.linkedin.com analytics.tiktok.com ads.tiktok.com analytics.twitter.com ads-twitter.com static.ads-twitter.com bat.bing.com clarity.ms ads.pinterest.com ct.pinterest.com tr.snapchat.com sc-static.net an.yandex.ru mc.yandex.ru mc.yandex.com yandexadexchange.net adfox.ru ads.adfox.ru bs.yandex.ru yabs.yandex.ru top-fwz1.mail.ru ad.mail.ru target.my.com rs.mail.ru counter.yadro.ru tns-counter.ru adriver.ru begun.ru mediametrics.ru smi2.ru smi2.net relap.io lentainform.com directadvert.ru marketgid.com buzzoola.com betweendigital.com otm-r.com hybrid.ai getintent.com adhigh.net digitaltarget.ru sape.ru rtb.house creativecdn.com weborama.fr weborama.com weborama.ru dmg.digitaltarget.ru statcounter.com histats.com openstat.net onthe.io";

#[derive(Default, Clone)]
pub struct Blocker {
    hosts: HashSet<String>,
    pub enabled: bool,
    pub off: Vec<String>,
}

#[cfg_attr(target_os = "linux", allow(dead_code))] // на Linux список применяет сам WebKit
fn suffix<'a>(h: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::successors(Some(h), |h| h.split_once('.').map(|x| x.1)).filter(|h| h.contains('.'))
}

impl Blocker {
    pub fn new(enabled: bool, off: &[String], custom: &[String]) -> Self {
        let mut hosts: HashSet<String> = LIST.split_whitespace().map(Into::into).collect();
        hosts.extend(custom.iter().map(|h| h.trim().trim_start_matches("www.").to_lowercase()).filter(|h| h.contains('.')));
        Self { hosts, enabled, off: off.to_vec() }
    }
    /// Блокируем только сторонние запросы: сам сайт открыть всегда можно.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn blocks(&self, page: &str, request: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let (Some(rh), Some(ph)) = (host(request), host(page)) else { return false };
        if self.off.contains(&ph) {
            return false;
        }
        let hit = suffix(&rh).find(|h| self.hosts.contains(*h));
        hit.is_some_and(|d| ph != d && !ph.ends_with(&format!(".{d}")) && !d.ends_with(&format!(".{ph}")))
    }
    /// Шаблоны адресов для WebView2: движок сам отбирает по ним запросы и спрашивает
    /// нас только о подозрительных, остальные идут без задержки.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn patterns(&self) -> Vec<String> {
        if !self.enabled {
            return vec![];
        }
        let mut v: Vec<String> = self.hosts.iter().flat_map(|h| [format!("*://{h}/*"), format!("*://*.{h}/*")]).collect();
        v.sort();
        v
    }
    /// Правила для WebKit (формат Content Blocker).
    #[cfg_attr(windows, allow(dead_code))]
    pub fn webkit_rules(&self) -> String {
        let off: Vec<String> = self.off.iter().map(|h| format!("*{h}")).collect();
        let mut hosts: Vec<_> = self.hosts.iter().collect();
        hosts.sort();
        let rules: Vec<_> = hosts
            .iter()
            .map(|h| {
                let mut t = serde_json::json!({
                    "url-filter": format!("^https?://([^/]+\\.)?{}[:/]", h.replace('.', "\\.")),
                    "load-type": ["third-party"],
                });
                if !off.is_empty() {
                    t["unless-domain"] = serde_json::json!(off);
                }
                serde_json::json!({"trigger": t, "action": {"type": "block"}})
            })
            .collect();
        serde_json::to_string(&rules).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn address_bar() {
        let r = |s| resolve(s, "duckduckgo");
        assert_eq!(r("habr.com/ru"), "https://habr.com/ru");
        assert_eq!(r("localhost:3000/a"), "http://localhost:3000/a");
        assert_eq!(r("192.168.0.1"), "http://192.168.0.1/");
        assert_eq!(r("http://x.ru"), "http://x.ru/");
        assert!(r("погода в москве").starts_with("https://duckduckgo.com/?q="));
        assert!(r("rust").contains("?q=rust"));
        assert!(r("3.14").contains("?q=3.14"));
        assert!(r("что такое a.b").contains("?q="));
        assert!(r("javascript:alert(1)").contains("duckduckgo"));
        assert!(r("почта.рф").starts_with("https://xn--"));
        assert_eq!(r("quadro://settings"), "quadro://settings");
        assert!(r("site:habr.com rust").contains("?q="));
        assert!(r("file.tar:abc").contains("?q="));
    }
    #[test]
    fn blocker() {
        let b = Blocker::new(true, &["off.ru".into()], &["ads.my.ru".into()]);
        assert!(b.blocks("https://news.ru/", "https://stats.g.doubleclick.net/x"));
        assert!(b.blocks("https://news.ru/", "https://ads.my.ru/x"));
        assert!(!b.blocks("https://off.ru/", "https://doubleclick.net/x"));
        assert!(!b.blocks("https://hotjar.com/", "https://static.hotjar.com/x"));
        assert!(!b.blocks("https://news.ru/", "https://cdn.news.ru/x"));
        assert!(!b.blocks("https://news.ru/", "https://notdoubleclick.net/x"));
        serde_json::from_str::<serde_json::Value>(&b.webkit_rules()).unwrap();
        // Обычные запросы под шаблоны не попадают, рекламные попадают.
        let hit = |u: &str| {
            b.patterns().iter().any(|p| {
                let mut rest = u;
                p.split('*').filter(|s| !s.is_empty()).all(|s| rest.find(s).map(|i| rest = &rest[i + s.len()..]).is_some())
            })
        };
        assert!(hit("https://doubleclick.net/x") && hit("https://stats.g.doubleclick.net/x") && hit("https://ads.my.ru/x"));
        assert!(!hit("https://cdn.news.ru/app.js") && !hit("https://notdoubleclick.net/x"));
        assert!(Blocker::new(false, &[], &[]).patterns().is_empty());
    }
}
