//! Расширения: установка из магазина, .crx, .zip или папки.
//!
//! На Windows их исполняет сам Chromium внутри WebView2. На Linux работает
//! собственная среда (ui/ext_shim.js + plat/linux.rs): скрипты сайтов в изолированном
//! мире, фоновая страница, всплывающее окно, хранилище и вкладки.

use base64::Engine;
use ring::{digest, signature};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub dir: PathBuf,
    #[serde(skip)]
    pub manifest: Value,
    #[serde(skip)]
    pub messages: Value,
    #[serde(skip)]
    pub badge: String,
}

/// Распакованное, но ещё не подтверждённое расширение.
pub struct Pending {
    pub ext: Extension,
    pub warnings: Vec<String>,
}

fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)
}

/// В manifest.json разрешены комментарии `//` и `/* */`.
fn parse_json(b: &[u8]) -> Result<Value, String> {
    let s = String::from_utf8_lossy(strip_bom(b));
    serde_json::from_str(&s).or_else(|e| {
        let (mut out, mut it, mut in_str) = (String::new(), s.chars().peekable(), false);
        while let Some(c) = it.next() {
            if in_str {
                out.push(c);
                if c == '\\' {
                    out.extend(it.next());
                } else if c == '"' {
                    in_str = false;
                }
            } else if c == '"' {
                in_str = true;
                out.push(c);
            } else if c == '/' && it.peek() == Some(&'/') {
                for c in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            } else if c == '/' && it.peek() == Some(&'*') {
                it.next();
                let mut prev = ' ';
                for c in it.by_ref() {
                    if prev == '*' && c == '/' {
                        break;
                    }
                    prev = c;
                }
            } else {
                out.push(c);
            }
        }
        serde_json::from_str(&out).map_err(|_| format!("manifest.json не читается: {e}"))
    })
}

/// ID расширения Chrome: первые 16 байт SHA-256, буквы a–p.
pub fn id_from_bytes(b: &[u8]) -> String {
    let mut id = String::new();
    for x in &b[..16] {
        id.push((b'a' + (x >> 4)) as char);
        id.push((b'a' + (x & 15)) as char);
    }
    id
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| (b'a'..=b'p').contains(&c))
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let (mut v, mut s) = (0u64, 0);
    loop {
        let x = *b.get(*i)?;
        *i += 1;
        v |= ((x & 127) as u64) << s;
        if x < 128 {
            return Some(v);
        }
        s += 7;
        if s > 63 {
            return None;
        }
    }
}
/// Поля protobuf с длиной (тип 2): (номер, данные).
fn fields(b: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let (mut i, mut out) = (0, vec![]);
    while i < b.len() {
        let k = varint(b, &mut i)?;
        match k & 7 {
            0 => {
                varint(b, &mut i)?;
            }
            1 => i += 8,
            2 => {
                let n = varint(b, &mut i)? as usize;
                out.push((k >> 3, b.get(i..i.checked_add(n)?)?));
                i += n;
            }
            5 => i += 4,
            _ => return None,
        }
    }
    Some(out)
}

/// Достаёт RSAPublicKey из SubjectPublicKeyInfo (ring ждёт именно его).
fn spki_inner(der: &[u8]) -> Option<&[u8]> {
    fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        let tag = *b.first()?;
        let l = *b.get(1)? as usize;
        let (len, hdr) = if l < 128 {
            (l, 2)
        } else {
            let n = l & 127;
            if n == 0 || n > 4 {
                return None;
            }
            (b.get(2..2 + n)?.iter().fold(0, |a, x| a << 8 | *x as usize), 2 + n)
        };
        Some((tag, b.get(hdr..hdr + len)?, b.get(hdr + len..)?))
    }
    let (_, seq, _) = tlv(der)?;
    let (_, _, rest) = tlv(seq)?;
    let (tag, bits, _) = tlv(rest)?;
    (tag == 3 && bits.first() == Some(&0)).then(|| &bits[1..])
}

/// Проверяет подпись CRX3. Возвращает (id, публичный ключ, zip).
pub fn open_crx(b: &[u8]) -> Result<(String, Vec<u8>, &[u8]), String> {
    let bad = || "Файл .crx повреждён".to_string();
    let u32_at = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
    if b.get(..4) != Some(b"Cr24") {
        return Err(bad());
    }
    if u32_at(4) != Some(3) {
        return Err("Старый формат .crx не поддерживается. Возьми свежую версию расширения".into());
    }
    let hlen = u32_at(8).ok_or_else(bad)?;
    let header = b.get(12..12usize.checked_add(hlen).ok_or_else(bad)?).ok_or_else(bad)?;
    let zip = &b[12 + hlen..];
    let f = fields(header).ok_or_else(bad)?;
    let signed = f.iter().find(|x| x.0 == 10000).ok_or_else(bad)?.1;
    let crx_id = fields(signed).ok_or_else(bad)?.iter().find(|x| x.0 == 1).ok_or_else(bad)?.1;
    if crx_id.len() != 16 {
        return Err(bad());
    }
    for (n, proof) in &f {
        if *n != 2 && *n != 3 {
            continue;
        }
        let p = fields(proof).ok_or_else(bad)?;
        let (Some(key), Some(sig)) = (p.iter().find(|x| x.0 == 1), p.iter().find(|x| x.0 == 2)) else { continue };
        if &digest::digest(&digest::SHA256, key.1).as_ref()[..16] != crx_id {
            continue; // это подпись магазина, а не автора
        }
        let mut msg = b"CRX3 SignedData\x00".to_vec();
        msg.extend((signed.len() as u32).to_le_bytes());
        msg.extend(signed);
        msg.extend(zip);
        let ok = if *n == 2 {
            spki_inner(key.1).is_some_and(|k| {
                signature::UnparsedPublicKey::new(&signature::RSA_PKCS1_2048_8192_SHA256, k).verify(&msg, sig.1).is_ok()
                    || signature::UnparsedPublicKey::new(&signature::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY, k)
                        .verify(&msg, sig.1)
                        .is_ok()
            })
        } else {
            spki_inner(key.1).is_some_and(|k| {
                signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, k).verify(&msg, sig.1).is_ok()
            })
        };
        return if ok { Ok((id_from_bytes(crx_id), key.1.to_vec(), zip)) } else { Err("Подпись расширения не сходится. Скачай его заново".into()) };
    }
    Err("В .crx нет подписи автора".into())
}

const MAX_UNPACKED: u64 = 512 << 20;

fn unzip(b: &[u8], to: &Path) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(Cursor::new(b)).map_err(|_| "Архив не открывается".to_string())?;
    // Архив с одной папкой внутри: снимаем лишний уровень.
    let names: Vec<String> = z.file_names().map(|s| s.replace('\\', "/")).collect();
    let prefix = if names.iter().any(|n| n == "manifest.json") {
        String::new()
    } else {
        names
            .iter()
            .filter_map(|n| n.strip_suffix("manifest.json"))
            .min_by_key(|p| p.len())
            .map(String::from)
            .ok_or("В архиве нет manifest.json")?
    };
    let mut total = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(p) = f.enclosed_name() else { return Err("В архиве небезопасные пути".into()) };
        let p = p.to_string_lossy().replace('\\', "/");
        let Some(rel) = p.strip_prefix(&prefix) else { continue };
        // Служебная папка магазина: Chromium не грузит с ней распакованные расширения.
        if rel.is_empty() || rel.starts_with("_metadata") || f.is_symlink() {
            continue;
        }
        let dst = to.join(rel);
        if f.is_dir() {
            fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(d) = dst.parent() {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(&dst).map_err(|e| e.to_string())?;
        total += std::io::copy(&mut f.by_ref().take(MAX_UNPACKED - total + 1), &mut out).map_err(|e| e.to_string())?;
        if total > MAX_UNPACKED {
            return Err("Расширение слишком большое".into());
        }
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let t = e.file_type()?;
        if t.is_symlink() || e.file_name() == ".git" || e.file_name() == "_metadata" {
            continue;
        }
        if t.is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()))?;
        } else {
            fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

impl Extension {
    pub fn load(dir: &Path, id: &str) -> Result<Self, String> {
        let raw = fs::read(dir.join("manifest.json")).map_err(|_| "В папке нет manifest.json".to_string())?;
        let manifest = parse_json(&raw)?;
        let mv = manifest["manifest_version"].as_u64().unwrap_or(0);
        if !(2..=3).contains(&mv) {
            return Err("Неизвестная версия манифеста расширения".into());
        }
        let mut messages = Value::Null;
        if let Some(def) = manifest["default_locale"].as_str() {
            for l in [def, "en", "ru"] {
                // Поздние языки перекрывают ранние, русский главный.
                if let Ok(Value::Object(m)) = fs::read(dir.join("_locales").join(l).join("messages.json")).map_err(|e| e.to_string()).and_then(|b| parse_json(&b)) {
                    if l == "en" && def != "en" && !messages.is_null() {
                        continue;
                    }
                    let mut cur = messages.as_object().cloned().unwrap_or_default();
                    cur.extend(m.into_iter().map(|(k, v)| (k.to_lowercase(), v)));
                    messages = Value::Object(cur);
                }
            }
        }
        let mut e = Self {
            id: id.into(),
            name: String::new(),
            version: manifest["version"].as_str().unwrap_or("?").into(),
            description: String::new(),
            enabled: true,
            dir: dir.into(),
            manifest,
            messages,
            badge: String::new(),
        };
        e.name = e.tr(e.manifest["name"].as_str().unwrap_or("Без названия"));
        e.description = e.tr(e.manifest["description"].as_str().unwrap_or(""));
        Ok(e)
    }

    /// Подставляет `__MSG_ключ__`.
    pub fn tr(&self, s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("__MSG_") {
            out += &rest[..i];
            let tail = &rest[i + 6..];
            let Some(e) = tail.find("__") else { break };
            out += self.messages[tail[..e].to_lowercase()]["message"].as_str().unwrap_or("");
            rest = &tail[e + 2..];
        }
        out + rest
    }

    fn action(&self) -> &Value {
        ["action", "browser_action", "page_action"].iter().map(|k| &self.manifest[*k]).find(|v| v.is_object()).unwrap_or(&Value::Null)
    }
    pub fn popup(&self) -> Option<String> {
        self.action()["default_popup"].as_str().filter(|s| !s.is_empty()).map(|s| s.trim_start_matches('/').into())
    }
    pub fn options(&self) -> Option<String> {
        self.manifest["options_ui"]["page"].as_str().or(self.manifest["options_page"].as_str()).map(|s| s.trim_start_matches('/').into())
    }
    pub fn icon(&self) -> Option<PathBuf> {
        let pick = |v: &Value| -> Option<String> {
            if let Some(s) = v.as_str() {
                return Some(s.into());
            }
            let m = v.as_object()?;
            let mut k: Vec<(u32, &str)> = m.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?))).collect();
            k.sort();
            k.iter().find(|x| x.0 >= 48).or(k.last()).map(|x| x.1.to_string())
        };
        let rel = pick(&self.manifest["icons"]).or_else(|| pick(&self.action()["default_icon"]))?;
        self.file(&rel)
    }
    /// Файл внутри расширения; выйти за его папку нельзя.
    pub fn file(&self, rel: &str) -> Option<PathBuf> {
        let rel = rel.trim_start_matches('/');
        let p = fs::canonicalize(self.dir.join(rel)).ok()?;
        (p.starts_with(fs::canonicalize(&self.dir).ok()?) && p.is_file()).then_some(p)
    }

    pub fn host_patterns(&self) -> Vec<String> {
        let list = |k: &str| self.manifest[k].as_array().cloned().unwrap_or_default();
        let mut v: Vec<String> = list("permissions").iter().chain(&list("host_permissions")).filter_map(|x| x.as_str()).filter(|s| s.contains("://") || *s == "<all_urls>").map(Into::into).collect();
        for c in list("content_scripts") {
            v.extend(c["matches"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(String::from));
        }
        v.sort();
        v.dedup();
        v
    }

    /// Что сможет расширение, простыми словами.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = vec![];
        let hosts = self.host_patterns();
        let wide = |h: &String| h == "<all_urls>" || h.contains("://*/");
        if hosts.iter().any(wide) {
            out.push("Читать и менять данные на всех сайтах".into());
        } else if !hosts.is_empty() {
            let mut names: Vec<_> = hosts.iter().filter_map(|h| h.split("://").nth(1)?.split('/').next()).map(|h| h.trim_start_matches("*.").to_string()).collect();
            names.sort();
            names.dedup();
            let more = names.len().saturating_sub(4);
            names.truncate(4);
            out.push(format!("Читать и менять данные на сайтах: {}{}", names.join(", "), if more > 0 { format!(" и ещё {more}") } else { String::new() }));
        }
        for p in self.manifest["permissions"].as_array().into_iter().flatten().filter_map(|p| p.as_str()) {
            let t = match p {
                "tabs" | "webNavigation" => "Видеть адреса открытых вкладок",
                "history" => "Читать и менять историю",
                "bookmarks" => "Читать и менять закладки",
                "downloads" => "Управлять загрузками",
                "cookies" => "Читать и менять cookie",
                "clipboardRead" => "Читать буфер обмена",
                "nativeMessaging" => "Общаться с программами на компьютере",
                "management" => "Управлять другими расширениями",
                "proxy" => "Менять настройки прокси",
                "notifications" => "Показывать уведомления",
                "geolocation" => "Узнавать местоположение",
                "debugger" => "Полностью управлять страницами через отладчик",
                _ => continue,
            };
            if !out.iter().any(|x| x == t) {
                out.push(t.into());
            }
        }
        out
    }

    pub fn view(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "version": self.version, "description": self.description,
            "enabled": self.enabled, "popup": self.popup().is_some(), "options": self.options().is_some(),
            "icon": self.icon().is_some(), "badge": self.badge, "warnings": self.warnings(),
        })
    }
}

/// Распаковывает источник (.crx, .zip или папку) во временную папку профиля.
pub fn prepare(src: &Source, root: &Path) -> Result<Pending, String> {
    let tmp = root.join(format!("_new-{}", crate::store::now()));
    fs::create_dir_all(&tmp).map_err(|e| format!("Не получилось создать папку: {e}"))?;
    let r = (|| {
        let id = match src {
            Source::Folder(p) => {
                copy_dir(p, &tmp).map_err(|e| e.to_string())?;
                None
            }
            Source::Bytes(b, expect) => {
                if b.starts_with(b"Cr24") {
                    let (id, key, zip) = open_crx(b)?;
                    if expect.as_ref().is_some_and(|e| *e != id) {
                        return Err("Магазин прислал другое расширение. Установка остановлена".into());
                    }
                    unzip(zip, &tmp)?;
                    // Ключ в манифесте сохраняет расширению его настоящий ID.
                    let mp = tmp.join("manifest.json");
                    let mut m = parse_json(&fs::read(&mp).map_err(|e| e.to_string())?)?;
                    m["key"] = json!(base64::engine::general_purpose::STANDARD.encode(key));
                    fs::write(&mp, serde_json::to_vec_pretty(&m).unwrap()).map_err(|e| e.to_string())?;
                    Some(id)
                } else {
                    if expect.is_some() {
                        return Err("Магазин прислал не расширение. Попробуй ещё раз".into());
                    }
                    unzip(b, &tmp)?;
                    None
                }
            }
        };
        let mut ext = Extension::load(&tmp, "")?;
        ext.id = id.unwrap_or_else(|| {
            let key = ext.manifest["key"].as_str().and_then(|k| base64::engine::general_purpose::STANDARD.decode(k).ok());
            let seed = key.unwrap_or_else(|| format!("quadro:{}", ext.name).into_bytes());
            id_from_bytes(digest::digest(&digest::SHA256, &seed).as_ref())
        });
        Ok(Pending { warnings: ext.warnings(), ext })
    })();
    if r.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    r
}

pub enum Source {
    Folder(PathBuf),
    Bytes(Vec<u8>, Option<String>),
}

/// ID расширения на странице магазина Chrome или Edge.
pub fn store_id(url: &str) -> Option<(&'static str, String)> {
    let u = url::Url::parse(url).ok()?;
    let store = match u.host_str()? {
        "chromewebstore.google.com" => "chrome",
        "chrome.google.com" if u.path().starts_with("/webstore") => "chrome",
        "microsoftedge.microsoft.com" if u.path().starts_with("/addons") => "edge",
        _ => return None,
    };
    if !u.path().contains("/detail/") {
        return None;
    }
    u.path_segments()?.find(|s| valid_id(s)).map(|s| (store, s.to_string()))
}

pub fn fetch(store: &str, id: &str) -> Result<Vec<u8>, String> {
    let url = if store == "edge" {
        format!("https://edge.microsoft.com/extensionwebstorebase/v1/crx?response=redirect&x=id%3D{id}%26installsource%3Dondemand%26uc")
    } else {
        format!("https://clients2.google.com/service/update2/crx?response=redirect&prodversion=140.0.0.0&acceptformat=crx3&x=id%3D{id}%26installsource%3Dondemand%26uc")
    };
    let r = crate::vpn::agent(120)
        .get(&url)
        .call()
        .map_err(|_| "Магазин не отвечает. Проверь интернет и попробуй ещё раз".to_string())?;
    let mut b = vec![];
    r.into_reader().take(MAX_UNPACKED).read_to_end(&mut b).map_err(|_| "Загрузка прервалась. Попробуй ещё раз".to_string())?;
    if b.is_empty() {
        return Err("Магазин не отдал это расширение. Возможно, его там больше нет".into());
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{rand, signature::KeyPair};
    use std::io::Write;

    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (n, c) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(c.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }
    fn pb(n: u64, d: &[u8]) -> Vec<u8> {
        let vi = |mut v: u64| {
            let mut o = vec![];
            while v > 127 {
                o.push((v as u8 & 127) | 128);
                v >>= 7;
            }
            o.push(v as u8);
            o
        };
        [vi(n << 3 | 2), vi(d.len() as u64), d.to_vec()].concat()
    }
    /// Настоящий CRX3 с подписью ECDSA.
    fn crx(zip: &[u8]) -> (Vec<u8>, String) {
        let rng = rand::SystemRandom::new();
        let alg = &signature::ECDSA_P256_SHA256_ASN1_SIGNING;
        let doc = signature::EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let kp = signature::EcdsaKeyPair::from_pkcs8(alg, doc.as_ref(), &rng).unwrap();
        let mut spki = vec![0x30, 0x59, 0x30, 0x13, 6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1, 6, 8, 0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7, 3, 0x42, 0];
        spki.extend(kp.public_key().as_ref());
        let h = digest::digest(&digest::SHA256, &spki);
        let signed = pb(1, &h.as_ref()[..16]);
        let msg = [b"CRX3 SignedData\x00".as_slice(), &(signed.len() as u32).to_le_bytes(), &signed, zip].concat();
        let sig = kp.sign(&rng, &msg).unwrap();
        let header = [pb(3, &[pb(1, &spki), pb(2, sig.as_ref())].concat()), pb(10000, &signed)].concat();
        ([b"Cr24".as_slice(), &3u32.to_le_bytes(), &(header.len() as u32).to_le_bytes(), &header, zip].concat(), id_from_bytes(h.as_ref()))
    }
    fn root(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("quadro-ext-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    const M: &str = r#"{ // комментарий
      "manifest_version":3,"name":"__MSG_n__","version":"1.2","default_locale":"en",
      "permissions":["tabs","storage"],"host_permissions":["https://*.habr.com/*"],"action":{"default_popup":"p.html"}}"#;

    #[test]
    fn signed_crx_installs() {
        let z = zip_of(&[("manifest.json", M), ("_locales/en/messages.json", r#"{"n":{"message":"Тест"}}"#), ("_metadata/x", "")]);
        let (c, id) = crx(&z);
        let p = prepare(&Source::Bytes(c.clone(), Some(id.clone())), &root("a")).unwrap();
        assert_eq!((p.ext.id.as_str(), p.ext.name.as_str()), (id.as_str(), "Тест"));
        assert!(valid_id(&id));
        assert!(!p.ext.dir.join("_metadata").exists());
        assert!(p.warnings.iter().any(|w| w.contains("habr.com")));
        // Чужой ID и испорченные данные не проходят.
        assert!(prepare(&Source::Bytes(c.clone(), Some("a".repeat(32))), &root("b")).is_err());
        let mut broken = c;
        let n = broken.len() - 30;
        broken[n] ^= 1;
        assert!(prepare(&Source::Bytes(broken, None), &root("c")).is_err());
    }
    #[test]
    fn nested_zip_and_traversal() {
        let p = prepare(&Source::Bytes(zip_of(&[("my-ext/manifest.json", M), ("my-ext/a.js", "1")]), None), &root("d")).unwrap();
        assert!(p.ext.file("a.js").is_some());
        assert!(p.ext.file("../../../../etc/passwd").is_none());
        assert!(prepare(&Source::Bytes(zip_of(&[("manifest.json", M), ("../evil", "1")]), None), &root("e")).is_err());
    }
    #[test]
    fn store_links() {
        let id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
        assert_eq!(store_id(&format!("https://chromewebstore.google.com/detail/ublock/{id}?hl=ru")), Some(("chrome", id.into())));
        assert_eq!(store_id(&format!("https://evil.com/detail/x/{id}")), None);
    }
}
