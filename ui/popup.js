"use strict";
const R = document.getElementById("r"); let kind = "", D = null, W = 300;
const STICKY = ["suggest", "find", "perm", "extinstall"];
const fire = (c, o = {}) => send(c, { close: true, ...o });
const mi = (icon, t, c, o, kb, x = {}) => h("button.mi" + (x.red ? ".red" : ""), { onclick: () => fire(c, o), disabled: x.off }, icon ? ic(icon) : null, h("span.g.ell", t), kb && h("kbd", kb));
const mc = (icon, t, a, kb, x) => mi(icon, t, "cmd", { a }, kb, x);
const KIND = { camera: ["Камера", "photo_camera"], mic: ["Микрофон", "mic"], camera_mic: ["Камера и микрофон", "photo_camera"], geo: ["Местоположение", "location_on"], notif: ["Уведомления", "notifications"], clipboard: ["Буфер обмена", "content_paste"], screen: ["Запись экрана", "screen_share"], drm: ["Защищённое видео", "movie"], other: ["Особый доступ", "tune"] };
const V = {
  menu(d) {
    const z = h("span.num", Math.round(d.zoom * 100) + "%"), zb = (i, t, a) => btn("ib", i, t, () => { send("cmd", { a }); const s = [.3, .5, .67, .75, .8, .9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4]; d.zoom = a === "zoomin" ? s.find(x => x > d.zoom + .01) || 4 : s.reverse().find(x => x < d.zoom - .01) || .3; z.textContent = Math.round(d.zoom * 100) + "%"; }, { disabled: !d.site });
    return [mc("add", "Новая вкладка", "new", "Ctrl+T"), mc("new_window", "Новое окно", "newwin", "Ctrl+N"), mc("visibility_off", "Окно инкогнито", "incognito", "Ctrl+Shift+N"), d.reopen && mc("undo", "Вернуть вкладку", "reopen", "Ctrl+Shift+T"), h("hr"),
      h("div.z", h("span.g", "Масштаб"), zb("remove", "Мельче", "zoomout"), z, zb("add", "Крупнее", "zoomin"), btn("ib", "fullscreen", "На весь экран (F11)", () => fire("cmd", { a: "fullscreen" }))), h("hr"),
      mc("search", "Найти на странице", "find", "Ctrl+F", { off: !d.site }), mc("print", "Напечатать", "print", "Ctrl+P", { off: !d.site }), h("hr"),
      mc("bookmarks", "Закладки", "bookmarks", "Ctrl+Shift+O"), mc("history", "История", "history", "Ctrl+H"), mc("download", "Загрузки", "downloads", "Ctrl+J"), mc("extension", "Расширения", "extensions"), mc("vpn_lock", "VPN и прокси", "vpn"), h("hr"),
      mc("code", "Инструменты разработчика", "devtools", "F12", { off: !d.site }), mc("settings", "Настройки", "settings", "Ctrl+,")];
  },
  tab: d => [mi("refresh", "Обновить", "tab", { id: d.id, a: "reload" }), mi("content_copy", "Дублировать", "tab", { id: d.id, a: "dup" }), mi(d.pinned ? "keep-fill" : "keep", d.pinned ? "Открепить" : "Закрепить", "tab", { id: d.id, a: "pin" }), mi(d.muted ? "volume_up" : "volume_off", d.muted ? "Включить звук" : "Выключить звук", "tab", { id: d.id, a: "mute" }), h("hr"), mi("close", "Закрыть", "close", { id: d.id }, "Ctrl+W"), d.many && mi("tab_close", "Закрыть остальные", "tab", { id: d.id, a: "others" }), d.many && mi("tab_close", "Закрыть справа", "tab", { id: d.id, a: "right" }), d.reopen && mc("undo", "Вернуть закрытую", "reopen", "Ctrl+Shift+T")],
  downloads: d => [h("div.hd", h("h2", "Загрузки"), h("button.btn.text", { onclick: () => fire("cmd", { a: "downloads" }) }, "Все")), d.length ? d.slice(0, 5).map(dlRow) : h("div.dim", { style: "padding:6px 12px 14px" }, "Скачанные файлы появятся здесь.")],
  site: d => h("div.p", h("h2.ell", d.host || "Страница"), h("div.ln", ic(d.ext ? "extension" : d.secure ? "lock" : "warning"), h("div.g", d.ext ? "Страница расширения" : d.secure ? "Соединение защищено" : "Соединение не защищено", !d.secure && !d.ext && h("div.muted", "Не вводи здесь пароли и данные карты."))),
    d.host && !d.ext && h("label.ln", ic("shield"), h("div.g", "Защита от рекламы и слежки", !d.shield && h("div.muted", "Выключена в настройках")), h("input.switch", { type: "checkbox", disabled: !d.shield, checked: d.shield && d.shieldHere, onchange: e => fire("site", { a: "shield", on: e.target.checked }) })),
    Object.entries(d.perms || {}).map(([k, ok]) => h("div.ln", ic((KIND[k] || KIND.other)[1]), h("div.g", (KIND[k] || KIND.other)[0], h("div.muted", ok ? "Разрешено" : "Запрещено")), h("button.btn.text", { onclick: () => fire("site", { a: "perm", kind: k }) }, "Сбросить")))),
  exts: d => [h("div.hd", h("h2", "Расширения"), h("button.btn.text", { onclick: () => fire("cmd", { a: "extensions" }) }, "Управлять")), d.length ? d.map(e => h("button.mi", { onclick: () => fire("ext", { a: "click", id: e.id, x: innerWidth ? 1e5 : 0, y: 110 }) }, e.icon ? h("img.eic", { src: "/exticon/" + e.id, alt: "" }) : ic("extension"), h("span.g.ell", e.name), e.badge && h("span.muted", e.badge))) : h("div.dim", { style: "padding:6px 12px 14px" }, "Пока ни одного. Нажми «Управлять», чтобы добавить.")],
  vpn(d) {
    const go = (a, o = {}) => fire("vpn", { a, ...o }), page = () => fire("cmd", { a: "vpn" }), live = d.state !== "off";
    if (!d.has) return h("div.p", h("h2", "VPN и прокси"), h("div.dim", "Добавь ключ, подписку или свой прокси. Работать будет только для вкладок Quadro."), h("div.acts", d.desktop && h("button.btn", { onclick: () => { send("vpn", { a: "import" }); page(); } }, "Перенести из VPN"), h("button.btn.primary", { onclick: page }, "Добавить")));
    return [h("div.p", { style: "padding-bottom:6px" }, h("label.ln", ic(d.state === "on" ? "vpn_lock-fill" : "vpn_lock", 24), h("div.g", h("h2", { style: "color:" + (live ? vpnTone(d) : "") }, vpnTitle(d)), h("div.dim", d.need_restart ? "Quadro перезапустится, вкладки вернутся" : vpnText(d))), h("input.switch", { type: "checkbox", checked: live, "aria-label": "VPN", onchange: e => send("vpn", { a: e.target.checked ? "on" : "off" }) }))), h("hr"),
      h("div", { style: "max-height:260px;overflow:auto" }, d.servers.slice().sort((a, b) => b.on - a.on).slice(0, 60).map(s => h("button.mi" + (s.on ? ".sel" : ""), { onclick: () => send("vpn", { a: "select", id: s.id }) }, ic(s.on ? "check" : "dns"), h("span.g.ell", s.name), pingEl(s.ping)))), h("hr"),
      d.state === "error" && h("button.mi", { onclick: () => send("vpn", { a: "on" }) }, ic("refresh"), h("span.g", "Подключить снова")), h("button.mi", { onclick: page }, ic("tune"), h("span.g", "Серверы и правила"))];
  },
  suggest: d => d.items.map((s, i) => h("button.mi" + (i === d.sel ? ".sel" : ""), { onmousedown: e => { e.preventDefault(); if (e.button === 0) fire("go", { url: s.url }); } }, s.kind === "search" ? ic("search") : s.kind === "site" ? ic("language") : fav(s.fav, s.title), h("span.g.ell", s.title || nice(s.url)), h("span.muted.ell", { style: "max-width:45%" }, s.kind === "search" ? "Искать в " + ({ yandex: "Яндексе", duckduckgo: "DuckDuckGo", bing: "Bing" }[d.engine] || "Google") : s.kind === "site" ? "Открыть сайт" : nice(s.url).replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "")))),
  find(d) {
    const i = h("input.field", { value: d.q, placeholder: "Найти на странице", "aria-label": "Найти на странице", oninput: () => send("find", { q: i.value, dir: 1 }), onkeydown: e => { if (e.key === "Enter") send("find", { q: i.value, dir: e.shiftKey ? -1 : 1 }); } });
    setTimeout(() => { i.focus(); i.select(); if (i.value) send("find", { q: i.value, dir: 1 }); }, 30);
    return h("div.f", i, h("span.num.muted", { id: "fn", role: "status" }), btn("ib", "keyboard_arrow_up", "Предыдущее", () => send("find", { q: i.value, dir: -1 })), btn("ib", "keyboard_arrow_down", "Следующее", () => send("find", { q: i.value, dir: 1 })), btn("ib", "close", "Закрыть", () => fire("popupclose")));
  },
  bookmark(d) {
    const t = h("input.field", { id: "bt", value: d.bm.title }), f = h("input.field", { id: "bf", value: d.bm.folder, placeholder: "Без папки", list: "fl" }), save = () => fire("bm", { a: "save", id: d.bm.id, title: t.value, folder: f.value });
    setTimeout(() => { t.focus(); t.select(); }, 30); R.onkeydown = e => { if (e.key === "Enter" && e.target.matches("input")) save(); };
    return h("div.p", h("h2", d.fresh ? "Закладка добавлена" : "Закладка"), h("div", h("label.lb", { htmlFor: "bt" }, "Название"), t), h("div", h("label.lb", { htmlFor: "bf" }, "Папка"), f, h("datalist", { id: "fl" }, d.folders.map(x => h("option", { value: x })))), h("div.acts", h("button.btn.danger", { onclick: () => fire("bm", { a: "del", id: d.bm.id }) }, "Удалить"), h("button.btn.primary", { onclick: save }, "Сохранить")));
  },
  perm(d) {
    const [n, i] = KIND[d.kind] || KIND.other, c = h("input.switch", { type: "checkbox", checked: true }), a = ok => send("perm", { id: d.id, ok, save: c.checked });
    return h("div.p", h("div.ln", ic(i, 24), h("div.g", h("h2.ell", d.host), h("div.dim", "Просит доступ: " + n.toLowerCase()))), h("label.ln", h("span.g.dim", "Запомнить для этого сайта"), c), h("div.acts", h("button.btn", { onclick: () => a(false) }, "Запретить"), h("button.btn.primary", { onclick: () => a(true) }, "Разрешить")));
  },
  extinstall: d => h("div.p", { style: "padding:16px" }, h("h2.d", d.update ? "Обновить?" : "Добавить?"), h("div", h("h2", d.name), h("div.dim", "Версия " + d.version)), d.warnings.length ? [h("div.dim", "Оно сможет:"), h("ul", d.warnings.map(w => h("li", ic("warning"), w)))] : h("div.dim", "Особых доступов не просит."), h("div.acts", h("button.btn", { onclick: () => fire("popupclose") }, "Отмена"), h("button.btn.primary", { onclick: () => { kind = ""; send("ext", { a: "confirm" }); send("popupclose"); } }, d.update ? "Обновить" : "Добавить"))),
};
const fit = () => { if (kind) send("popupsize", { h: Math.ceil(R.scrollHeight + 2) }); };
window.P = {
  on(k, v) {
    if (k === "open") { kind = v.kind; D = v.data; W = v.width; R.style.width = W + "px"; R.onkeydown = null; R.style.maxHeight = "none"; R.replaceChildren(...[V[kind](D)].flat(3).filter(Boolean)); fit(); if (!STICKY.includes(kind) && kind !== "bookmark") setTimeout(() => { R.tabIndex = -1; R.style.outline = "none"; R.focus(); }, 20); requestAnimationFrame(() => R.style.maxHeight = ""); }
    else if (k === "downloads" && kind === "downloads") { D = v; R.style.maxHeight = "none"; R.replaceChildren(...V.downloads(v).flat(3)); fit(); }
    else if (k === "vpn" && kind === "vpn") { const y = R.querySelector("div[style*=max-height]")?.scrollTop || 0; D = v; R.style.maxHeight = "none"; R.replaceChildren(...[V.vpn(v)].flat(3).filter(Boolean)); fit(); const b = R.querySelector("div[style*=max-height]"); if (b) b.scrollTop = y; }
    else if (k === "sel") [...R.children].forEach((e, i) => e.classList.toggle("sel", i === v));
    else if (k === "found") { const e = document.getElementById("fn"); if (e) { e.textContent = v && v.q ? (v.n ? v.i + " из " + v.n : "Нет") : ""; e.style.color = v && v.q && !v.n ? "var(--danger)" : ""; } }
  },
};
addEventListener("keydown", e => {
  if (e.key === "Escape") return fire("popupclose");
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp" || STICKY.includes(kind)) return;
  const l = [...R.querySelectorAll("button:not(:disabled)")]; if (!l.length) return; e.preventDefault(); const i = l.indexOf(document.activeElement); l[(i + (e.key === "ArrowDown" ? 1 : -1) + l.length + (i < 0 && e.key === "ArrowUp" ? 1 : 0)) % l.length].focus();
});
addEventListener("blur", () => { if (kind && !STICKY.includes(kind)) send("popupclose", { only: kind, blur: true }); });
