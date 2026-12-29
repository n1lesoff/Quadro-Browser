//! Всё, что зависит от системы. Обе реализации дают одинаковый набор функций.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

/// Свободное имя файла: `отчёт.pdf`, `отчёт (1).pdf`…
fn unique(dir: &std::path::Path, suggested: &std::path::Path) -> Option<std::path::PathBuf> {
    let name = suggested.file_name()?;
    let (stem, ext) = (std::path::Path::new(name).file_stem()?.to_string_lossy(), std::path::Path::new(name).extension());
    // Движок уже мог добавить номер из-за файла в другой папке, убираем его.
    let stem = match stem.rsplit_once(" (") {
        Some((a, b)) if b.strip_suffix(')').is_some_and(|n| n.parse::<u32>().is_ok()) && suggested.parent() != Some(dir) => a.to_string(),
        _ => stem.into_owned(),
    };
    let make = |n: u32| {
        let s = if n == 0 { stem.clone() } else { format!("{stem} ({n})") };
        dir.join(ext.map_or(s.clone(), |e| format!("{s}.{}", e.to_string_lossy())))
    };
    (0..10_000).map(make).find(|p| !p.exists())
}

/// Сочетания клавиш. `key` — физическая клавиша, поэтому работает в любой раскладке.
pub fn shortcut(ctrl: bool, shift: bool, alt: bool, key: &str) -> Option<&'static str> {
    Some(match (ctrl, shift, alt, key) {
        (true, false, false, "t") => "new",
        (true, true, false, "t") => "reopen",
        (true, false, false, "w" | "f4") => "closetab",
        (true, true, false, "w") => "closewin",
        (true, false, false, "n") => "newwin",
        (true, true, false, "n") => "incognito",
        (true, false, false, "l") | (false, false, true, "d") | (false, false, false, "f6") => "address",
        (true, false, false, "tab" | "pagedown") => "nexttab",
        (true, true, false, "tab") | (true, false, false, "pageup") => "prevtab",
        (true, false, false, "1") => "tab1",
        (true, false, false, "2") => "tab2",
        (true, false, false, "3") => "tab3",
        (true, false, false, "4") => "tab4",
        (true, false, false, "5") => "tab5",
        (true, false, false, "6") => "tab6",
        (true, false, false, "7") => "tab7",
        (true, false, false, "8") => "tab8",
        (true, false, false, "9") => "tablast",
        (true, false, false, "r") | (false, false, false, "f5") => "reload",
        (true, true, false, "r") | (true, false, false, "f5") => "hardreload",
        (false, false, true, "left") => "back",
        (false, false, true, "right") => "fwd",
        (true, false, false, "f") => "find",
        (true, false, false, "g") | (false, false, false, "f3") => "findnext",
        (true, true, false, "g") | (false, true, false, "f3") => "findprev",
        (true, _, false, "=") => "zoomin",
        (true, _, false, "-") => "zoomout",
        (true, false, false, "0") => "zoomreset",
        (true, false, false, "d") => "bookmark",
        (true, true, false, "b") => "bar",
        (true, true, false, "o") => "bookmarks",
        (true, false, false, "h") => "history",
        (true, false, false, "j") => "downloads",
        (true, false, false, "p") => "print",
        (true, false, false, ",") => "settings",
        (true, true, false, "delete") => "clearpage",
        (false, false, false, "f11") => "fullscreen",
        (false, false, false, "f12") | (true, true, false, "i") => "devtools",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys() {
        assert_eq!(super::shortcut(true, false, false, "t"), Some("new"));
        assert_eq!(super::shortcut(true, true, false, "n"), Some("incognito"));
        assert_eq!(super::shortcut(true, false, true, "t"), None);
        assert_eq!(super::shortcut(false, false, false, "t"), None);
    }
}
