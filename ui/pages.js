"use strict";
const Pages = (() => {
  let cur = "", dlBox = null;
  const root = () => document.querySelector("#page");
  const go = (url, e) => send("go", { url, tab: !!e && (e.ctrlKey || e.button === 1), bg: true });
  const head = (t, s) => [h("h1.title", t), s && h("p.sub", s)];
  const empty = (icon, t, s, b) => h("div.card.empty", ic(icon), h("h3", t), h("div.dim", s), b);
  const day = ms => { const d = new Date(ms), n = new Date(), f = x => new Date(x.getFullYear(), x.getMonth(), x.getDate()); const k = Math.round((f(n) - f(d)) / 864e5); return k === 0 ? "Сегодня" : k === 1 ? "Вчера" : d.toLocaleDateString("ru", { day: "numeric", month: "long", year: d.getFullYear() === n.getFullYear() ? undefined : "numeric" }); };
  let gid = 0;
  const hero = cls => { const id = "g" + (++gid), w = document.createElement("div"); w.className = "hero " + cls;
    // Четыре плитки складываются в букву Q: нижняя правая выезжает, как хвостик.
    const err = cls === "err"; w.innerHTML = `<svg viewBox="0 0 240 240" aria-hidden="true"><defs><linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="20" y1="20" x2="225" y2="225">${err ? '<stop stop-color="#FF8A6B"/><stop offset="1" stop-color="#FF5A5F"/>' : '<stop style="stop-color:var(--c1)"/><stop offset=".5" style="stop-color:var(--c2)"/><stop offset="1" style="stop-color:var(--c3)"/>'}</linearGradient></defs><g fill="url(#${id})"><rect class="a" x="24" y="24" width="90" height="90" rx="34"/><rect class="b" x="126" y="24" width="90" height="90" rx="34"/><rect class="c" x="24" y="126" width="90" height="90" rx="34"/><rect class="d" x="142" y="142" width="74" height="74" rx="28"/></g></svg>`; return w; };

  async function newtab(S) {
    const d = await get("newtab"), i = h("input.field", { placeholder: "Адрес или запрос", "aria-label": "Адрес или запрос", autocomplete: "off", spellcheck: false });
    const off = !navigator.onLine;
    const form = h("form", { onsubmit(e) { e.preventDefault(); } }, i, h("button.btn.primary", { type: "button", onclick() { i.value.trim() ? send("go", { url: i.value }) : i.focus(); } }, "Найти"));
    const he = hero(off ? "off" : ""); he.onclick = () => i.focus(); wire(i, i, false);
    const l = h("div.l", he, h("h1.status" + (off ? "" : ".on"), off ? "Нет сети" : S.private ? "Без следов" : "Куда пойдём?"), form);
    if (S.private) return h("div.nt.solo", l, h("div.r", h("div.card", h("h3", "Инкогнито"), h("p.dim", { style: "margin:6px 0 0" }, "История, cookie и данные форм исчезнут, когда закроешь последнее окно инкогнито. Скачанные файлы и закладки останутся."), h("p.dim", { style: "margin:8px 0 0" }, "Сайты, провайдер и администратор сети всё равно видят, куда ты заходишь."))));
    const site = v => h("button", { title: v.title + "\n" + nice(v.url), onclick: e => go(v.url, e), onauxclick: e => e.button === 1 && go(v.url, e) }, fav(hostOf(v.url), v.title), h("span.ell", hostOf(v.url)));
    return h("div.nt", l, h("div.r",
      h("div.card", h("h3", "Частые сайты"), d.top.length ? h("div.sites", { style: "margin-top:8px" }, d.top.map(site)) : h("p.dim", { style: "margin:6px 0 0" }, "Здесь появятся сайты, куда ты заходишь чаще всего.")),
      h("div.card", h("div", { style: "display:flex;align-items:center" }, h("h3", { style: "flex:1" }, "Закладки"), d.bookmarks.length ? h("button.btn.text", { style: "min-height:28px", onclick: () => cmd("bookmarks") }, "Все") : null),
        d.bookmarks.length ? h("div", { style: "margin:6px -8px -8px" }, d.bookmarks.slice(0, 4).map(b => h("button.it", { style: "min-height:40px", title: nice(b.url), onclick: e => go(b.url, e) }, fav(hostOf(b.url), b.title), h("span.ell", b.title)))) : h("p.dim", { style: "margin:6px 0 0" }, "Нажми звёздочку в адресной строке, и страница окажется здесь."))));
  }

  const search = (ph, draw) => { let t; const f = h("input.field", { placeholder: ph, "aria-label": ph, spellcheck: false, oninput() { clearTimeout(t); t = setTimeout(() => draw(f.value), 120); } }); return f; };
  async function history() {
    const box = h("div"), draw = async q => { const v = await get("history", q || ""); const out = []; let last = "", list;
      if (!v.length) return box.replaceChildren(q ? empty("search", "Ничего не нашлось", "Попробуй другое слово.") : empty("history", "История пуста", "Здесь появятся сайты, которые ты откроешь.", h("button.btn.primary", { onclick: () => cmd("new") }, "Открыть сайт")));
      for (const x of v) { const d = day(x.time); if (d !== last) { last = d; out.push(h("div.section", d), list = h("div.list")); }
        list.append(h("div.it", h("time.num", new Date(x.time).toLocaleTimeString("ru", { hour: "2-digit", minute: "2-digit" })), fav(hostOf(x.url), x.title), h("button.lk", { title: nice(x.url), onclick: e => go(x.url, e), onauxclick: e => e.button === 1 && go(x.url, e) }, h("span.ell", x.title || nice(x.url)), h("span.muted.ell", hostOf(x.url))), btn("ib", "close", "Убрать из истории", () => send("hist", { time: x.time, url: x.url })))); }
      box.replaceChildren(...out); };
    const f = search("Найти в истории", draw); await draw("");
    return h("div.wrap", head("История", "Хранится только на этом компьютере"), h("div.acts", h("div", { style: "flex:1;min-width:200px" }, f), h("button.btn.danger", { onclick: () => cmd("clearpage") }, "Очистить")), box);
  }
  async function bookmarks() {
    const box = h("div"), draw = async q => { const v = await get("bookmarks", q || "");
      if (!v.length) return box.replaceChildren(h("div", { style: "height:16px" }), q ? empty("search", "Ничего не нашлось", "Попробуй другое слово.") : empty("bookmarks", "Здесь появятся твои закладки", "Перенеси их из другого браузера или добавь первую через Ctrl+D.", h("button.btn.primary", { onclick: () => send("bm", { a: "import" }) }, "Перенести")));
      const g = {}; for (const b of v) (g[b.folder] ||= []).push(b);
      box.replaceChildren(...Object.keys(g).sort().flatMap(k => [h("div.section", k || "Без папки"), h("div.list", g[k].map(b => h("div.it", fav(hostOf(b.url), b.title), h("button.lk", { title: nice(b.url), onclick: e => go(b.url, e), onauxclick: e => e.button === 1 && go(b.url, e) }, h("span.ell", b.title), h("span.muted.ell", hostOf(b.url))), btn("ib", "edit", "Изменить", e => edit(e, b)), btn("ib", "delete", "Удалить", () => send("bm", { a: "del", id: b.id })))))])); };
    const edit = (e, b) => { const t = h("input.field", { value: b.title, "aria-label": "Название" }), f = h("input.field", { value: b.folder, placeholder: "Папка", "aria-label": "Папка" }); const row = e.currentTarget.closest(".it"); const save = () => send("bm", { a: "save", id: b.id, title: t.value, folder: f.value }); row.replaceChildren(t, f, h("button.btn", { onclick: save }, "Сохранить")); row.onkeydown = e => { if (e.key === "Enter") save(); if (e.key === "Escape") draw(); }; t.focus(); };
    const f = search("Найти в закладках", draw); await draw("");
    return h("div.wrap", head("Закладки", "Переносятся файлом из любого браузера"), h("div.acts", h("div", { style: "flex:1;min-width:200px" }, f), h("button.btn", { onclick: () => send("bm", { a: "import" }) }, ic("upload_file"), "Перенести"), h("button.btn", { onclick: () => send("bm", { a: "export" }) }, "Сохранить в файл")), box);
  }
  function drawDls(v) { if (!dlBox) return; dlBox.replaceChildren(v.length ? h("div.list", v.map(dlRow)) : empty("download", "Загрузок пока нет", "Скачанные файлы появятся здесь.")); }
  async function downloads() {
    dlBox = h("div"); drawDls(await get("downloads"));
    return h("div.wrap", head("Загрузки", "Файлы остаются в папке, даже если очистить список"), h("div.acts", { style: "margin-bottom:16px" }, h("button.btn", { onclick: () => send("dl", { a: "clear" }) }, ic("delete_sweep"), "Очистить список"), h("button.btn", { onclick: () => cmd("settings") }, "Выбрать папку")), dlBox);
  }
  async function extensions() {
    const d = await get("extensions"); const card = e => {
      const rm = h("button.btn.danger", { onclick() { if (rm.sure) return send("ext", { a: "remove", id: e.id }); rm.sure = 1; rm.textContent = "Точно удалить?"; setTimeout(() => { rm.sure = 0; rm.textContent = "Удалить"; }, 4000); } }, "Удалить");
      return h("div.card.ext" + (e.enabled ? "" : ".off"), e.icon ? h("img", { src: "/exticon/" + e.id, alt: "" }) : h("div.px", ic("extension", 24)),
        h("div.g", h("h3", e.name), h("div.muted", "Версия " + e.version)), h("input.switch", { type: "checkbox", checked: e.enabled, "aria-label": "Включить " + e.name, onchange: ev => send("ext", { a: "toggle", id: e.id, on: ev.target.checked }) }),
        h("div.more", e.description && h("div.dim", { style: "width:100%" }, e.description), h("details", { style: "width:100%" }, h("summary.muted", { style: "cursor:pointer" }, "Что может"), h("div.dim", e.warnings.length ? e.warnings.map(w => h("div", w)) : "Особых доступов нет")), e.options && h("button.btn", { onclick: () => send("ext", { a: "options", id: e.id }) }, "Настройки"), rm)); };
    return h("div.wrap", head("Расширения", d.native ? "Подходят расширения Chrome и Edge" : "Открой расширение в магазине и нажми «Установить в Quadro»"),
      h("div.acts", { style: "margin-bottom:16px" }, h("button.btn.primary", { onclick: () => send("go", { url: "https://chromewebstore.google.com/category/extensions?hl=ru", tab: true }) }, "Открыть магазин"), h("button.btn", { onclick: () => send("ext", { a: "file" }) }, ic("folder_zip"), "Из файла"), h("button.btn", { onclick: () => send("ext", { a: "folder" }) }, ic("folder_open"), "Из папки")),
      h("div.stack", !d.native && h("div.hint", ic("info"), h("div", h("b", "На Linux часть расширений может не заработать"), h("div.dim", "Скрипты для сайтов, окна, настройки и хранилище работают. Блокировщики рекламы нет, но у Quadro есть своя защита."))), d.list.length ? d.list.map(card) : empty("extension", "Расширений пока нет", "Поставь первое из магазина или из файла.")));
  }
  async function settings(S, sub) {
    const { s, upd, pals, version, engine, platform, native } = await get("settings"), set = (key, value) => send("set", { key, value });
    const sw = (key, t, m) => h("label.row", h("div.g", h("b", t), h("div.muted", m)), h("input.switch", { type: "checkbox", checked: s[key], onchange: e => set(key, e.target.checked) }));
    const seg = (key, t, m, o) => h("div.row", h("div.g", h("b", t), m && h("div.muted", m)), h("div.seg", { role: "radiogroup", "aria-label": t }, Object.entries(o).map(([k, n]) => h("button", { role: "radio", "aria-checked": String(s[key] === k), onclick: () => set(key, k) }, n))));
    const own = h("textarea.field", { value: s.custom_block.join("\n"), placeholder: "ads.example.com", "aria-label": "Свои домены", onchange: () => { set("custom_block", own.value.split(/\s+/).filter(Boolean)); toast("Сохранено"); } });
    const what = { history: "История и значки сайтов", site: "Cookie, кэш и данные сайтов", downloads: "Список загрузок", perms: "Разрешения и масштаб сайтов" }, pick = new Set(["history", "site"]);
    const clr = h("button.btn.danger", { onclick: () => send("clear", { what: [...pick] }) }, ic("delete_sweep"), "Очистить");
    const page = h("div.wrap", head("Настройки", "Сохраняются сами"),
      h("div.section", "Вид"), h("div.stack", h("div.row.col", h("div.g", { style: "flex-basis:100%" }, h("b", "Тема"), h("div.muted", "Полночь — самая тёмная: почти чёрный фон и слабое свечение")), h("div.pals", { role: "radiogroup", "aria-label": "Тема" }, pals.map(p => h("button.pal", { role: "radio", "aria-checked": String(s.palette === p.id), onclick: () => set("palette", p.id) }, h("i", { style: `background:radial-gradient(circle at 10% 0,rgb(${p.c[0].join(" ")}/${.75 * p.glow}),transparent 60%),radial-gradient(circle at 100% 100%,rgb(${p.c[2].join(" ")}/${.85 * p.glow}),transparent 65%),linear-gradient(90deg,rgb(${p.c[1].join(" ")}),rgb(${p.c[2].join(" ")})) 50% 50%/44% 12px no-repeat,rgb(${p.ink.join(" ")})` }), p.name)))), seg("theme", "Режим", "Сайты с тёмной версией тоже переключатся", { dark: "Тёмная", light: "Светлая", auto: "Как в системе" }), sw("bookmarks_bar", "Панель закладок", "Показывать под адресной строкой")),
      h("div.section", "Поиск и запуск"), h("div.stack", seg("engine", "Поисковик", "Для запросов из адресной строки", { google: "Google", yandex: "Яндекс", duckduckgo: "DuckDuckGo", bing: "Bing" }), seg("startup", "При запуске", "", { newtab: "Новая вкладка", restore: "Прошлые вкладки" })),
      h("div.section", "Загрузки"), h("div.stack", h("button.row", { onclick: () => set("download_dir") }, h("div.g", h("b", "Папка"), h("div.muted.ell", s.download_dir)), ic("keyboard_arrow_right")), sw("ask_download", "Спрашивать, куда сохранить", "Перед каждой загрузкой")),
      h("div.section", "Защита"), h("div.stack", sw("shield", "Блокировать рекламу и слежку", "На отдельном сайте выключается щитом в адресной строке"), h("div.row.col", h("div.g", { style: "flex-basis:100%" }, h("b", "Свои домены для блокировки"), h("div.muted", "По одному на строку")), own),
        s.shield_off.length ? h("div.row.col", h("div.g", { style: "flex-basis:100%" }, h("b", "Сайты без защиты")), s.shield_off.map(x => h("button.chip", { title: "Включить защиту", onclick: () => set("shield_off", s.shield_off.filter(y => y !== x)) }, x, ic("close")))) : null,
        native && sw("passwords", "Запоминать пароли", "Хранит WebView2 в защищённом профиле")),
      h("div.section", { id: "clear" }, "Очистка"), h("div.stack", Object.entries(what).map(([k, t]) => h("label.row", { style: "min-height:52px" }, h("div.g", h("b", t)), h("input.switch", { type: "checkbox", checked: pick.has(k), onchange: e => { e.target.checked ? pick.add(k) : pick.delete(k); clr.disabled = !pick.size; } }))), h("div", clr)),
      h("div.section", "Обновления"), h("div.stack", updBox = h("div.row"), sw("auto_update", "Обновлять автоматически", "Новая версия скачается сама и поставится, когда закроешь Quadro")),
      h("div.section", "О браузере"), h("div.card", h("h3", "Quadro " + version), h("div.dim.num", { style: "margin-top:4px" }, (platform === "windows" ? "Движок WebView2 " : "Движок WebKitGTK ") + engine)));
    drawUpdate(upd);
    if (sub === "clear") setTimeout(() => page.querySelector("#clear").scrollIntoView()); return page;
  }
  let draft = {};
  async function vpn() {
    const v = await get("vpn"), a = (x, o = {}) => () => send("vpn", { a: x, ...o }), set = (key, value) => send("vpn", { a: "set", key, value });
    const keep = (k, p = {}) => h("input.field", { value: draft[k] || "", spellcheck: false, autocomplete: "off", oninput: e => draft[k] = e.target.value, ...p });
    const lab = (t, el) => h("div", h("label.lb", t), (el.ariaLabel = t, el));
    const live = v.state === "on" || v.state === "connecting";
    const main = v.need_restart ? h("button.btn.primary", { onclick: a("restart") }, "Подключить") : live || v.state === "error" ? h("button.btn" + (v.state === "error" ? ".primary" : ""), { onclick: a(v.state === "error" ? "on" : "off") }, v.state === "error" ? "Подключить снова" : "Отключить") : h("button.btn.primary", { onclick: a("on"), disabled: !v.has }, "Подключить");
    const status = h("div.card.vst", h("span", { style: "color:" + vpnTone(v) }, v.state === "connecting" ? h("span.spin", { style: "width:26px;height:26px;animation:sp .8s linear infinite" }) : ic(v.state === "on" ? "vpn_lock-fill" : v.state === "error" ? "warning" : "vpn_lock", 30)),
      h("div.g", h("h2", { style: "color:" + (v.state === "off" ? "" : vpnTone(v)) }, vpnTitle(v)), h("div.dim", v.need_restart ? "Quadro один раз перезапустится, вкладки вернутся сами" : v.has ? vpnText(v) : "Добавь сервер, подписку или прокси"), v.has && h("div.muted.ell", v.name + " · " + v.kind)), v.state === "error" && h("button.btn", { onclick: a("off") }, "Выключить VPN"), main);
    const row = s => h("div.srv" + (s.on ? ".on" : ""), h("button.pick", { onclick: a("select", { id: s.id }), "aria-pressed": String(s.on) }, ic(s.on ? "check" : /прокси|SOCKS/.test(s.kind) ? "lan" : "dns"), h("span.ell", s.name), h("span.muted", s.kind)), pingEl(s.ping), !s.sub && btn("ib", "delete", "Удалить", a("del", { id: s.id })));
    const own = v.servers.filter(s => !s.sub), gb = b => size(b);
    const subs = v.subs.map(u => { const l = v.servers.filter(s => s.sub === u.id), days = u.expire && Math.ceil((u.expire * 1000 - Date.now()) / 864e5);
      return h("div", h("div.shead", h("div.g", h("h3", { style: "margin:0;font-size:15px" }, u.name), h("div.muted.num", [l.length + " " + plural(l.length, "сервер", "сервера", "серверов"), u.total ? gb(u.used || 0) + " из " + gb(u.total) : u.used ? gb(u.used) : null, u.expire && (days > 0 ? "ещё " + days + " " + plural(days, "день", "дня", "дней") : "срок вышел")].filter(Boolean).join(" · ")), u.error && h("div.dim", { style: "color:var(--danger)" }, u.error)),
        h("label.muted", { style: "display:flex;align-items:center;gap:8px;cursor:pointer", title: "Нужно провайдерам, которые ограничивают число устройств" }, "ID устройства", h("input.switch", { type: "checkbox", checked: u.hwid, onchange: e => send("vpn", { a: "hwid", id: u.id, on: e.target.checked }) })), btn("ib", "sync", "Обновить", a("refresh", { id: u.id }), { disabled: v.busy }), btn("ib", "delete", "Удалить подписку", a("del", { id: u.id }))), h("div.list", l.map(row))); });
    const kind = draft.kind || "socks5", key = keep("key", { placeholder: "vless://… или https://адрес-подписки", onkeydown: e => e.key === "Enter" && add() }), add = () => key.value.trim() ? send("vpn", { a: "add", text: key.value }) : key.focus();
    const px = { host: keep("host", { placeholder: "1.2.3.4 или адрес:порт:логин:пароль" }), port: keep("port", { placeholder: "1080", inputMode: "numeric" }), user: keep("user"), pass: keep("pass", { type: "password" }) };
    const list = (k, t, m) => { const x = h("textarea.field", { value: v.set[k].join("\n"), placeholder: "example.com", "aria-label": t, onchange: () => set(k, x.value.split(/\s+/)) }); return h("div.row.col", h("div.g", { style: "flex-basis:100%" }, h("b", t), h("div.muted", m)), x); };
    const sw = (k, t, m) => h("label.row", h("div.g", h("b", t), h("div.muted", m)), h("input.switch", { type: "checkbox", checked: v.set[k], onchange: e => set(k, e.target.checked) }));
    return h("div.wrap", head("VPN и прокси", "Работает только для вкладок Quadro, остальные программы не затрагивает"), status,
      h("div.section", "Добавить"), h("div.stack",
        v.desktop && h("button.row", { onclick: a("import") }, ic("sync"), h("div.g", h("b", "Перенести из Quadro VPN"), h("div.muted", "Серверы, подписки и исключения с этого компьютера")), ic("keyboard_arrow_right")),
        h("div.card", lab("Ключ сервера или адрес подписки", key), h("div.acts", { style: "margin-top:12px" }, h("button.btn" + (v.has ? "" : ".primary"), { onclick: add, disabled: v.busy }, v.busy ? "Загружаю…" : "Добавить"))),
        h("details.card", { open: !!draft.open, ontoggle: e => draft.open = e.target.open }, h("summary", { style: "cursor:pointer;font-weight:700;font-size:15px" }, "Свой прокси"), h("div", { style: "display:grid;gap:12px;margin-top:14px" },
          h("div.seg", { role: "radiogroup", style: "width:fit-content" }, [["socks5", "SOCKS5"], ["http", "HTTP"]].map(([k, n]) => h("button", { role: "radio", "aria-checked": String(kind === k), onclick: () => { draft.kind = k; Q.refresh("vpn"); } }, n))),
          h("div.grid2", lab("Адрес", px.host), lab("Порт", px.port)), h("div.grid2", { style: "grid-template-columns:1fr 1fr" }, lab("Логин, если есть", px.user), lab("Пароль, если есть", px.pass)),
          h("div.muted", "Сам прокси трафик до сервера не шифрует."), h("div.acts", h("button.btn", { onclick: () => send("vpn", { a: "proxy", kind, host: px.host.value, port: px.port.value, user: px.user.value, pass: px.pass.value }) }, "Добавить прокси"))))),
      v.servers.length ? [h("div", { style: "display:flex;align-items:center" }, h("div.section", { style: "flex:1" }, "Серверы"), h("button.btn.text", { onclick: a("ping"), disabled: v.pinging, style: "min-height:36px" }, ic("network_ping"), v.pinging ? "Проверяю…" : "Проверить все")), own.length ? h("div.list", own.map(row)) : null, subs] : subs,
      h("div.section", "Правила"), h("div.stack", sw("auto", "Подключаться при запуске", "До подключения вкладки не выйдут в сеть"), sw("ru_direct", "Российские сайты напрямую", "Банки, Госуслуги и другие откроются без VPN"), list("direct", "Всегда напрямую", "По одному сайту на строку"), list("via", "Всегда через VPN", "Важнее остальных правил")),
      h("div.hint", { style: "margin-top:16px;--c:var(--blue)" }, ic("info"), h("div.dim", "Если VPN оборвётся, вкладки не пойдут напрямую: сайты закроются, пока он не вернётся или ты его не выключишь.")));
  }
  let updBox = null;
  function drawUpdate(u) {
    if (!updBox) return; const go = (t, a) => h("button.btn" + (a === "install" ? ".primary" : ""), { onclick: () => send("update", { a }) }, t);
    const [icon, title, sub, b] = { idle: ["sync", "Проверить обновления", "Quadro проверяет их сам несколько раз в день", go("Проверить", "check")], checking: ["sync", "Проверяю…", "", null], current: ["check", "Стоит последняя версия", "", go("Проверить", "check")], loading: ["download", "Скачиваю версию " + u.version, u.percent + "%", null], ready: ["check", "Версия " + u.version + " готова", "Quadro закроется, обновится и вернёт вкладки", go("Обновить", "install")], manual: ["info", "Вышла версия " + u.version, "Скачай её со страницы на GitHub", h("button.btn", { onclick: () => send("go", { url: u.page, tab: true }) }, "Открыть")], error: ["error", "Обновиться не вышло", u.error, go("Ещё раз", "check")] }[u.state];
    updBox.replaceChildren(ic(icon), h("div.g", h("b", title), sub && h("div.muted.num", sub), u.notes && ["loading", "ready", "manual"].includes(u.state) && h("details", { style: "margin-top:6px" }, h("summary.muted", { style: "cursor:pointer" }, "Что нового"), h("div.dim", { style: "white-space:pre-line;margin-top:4px" }, u.notes))), b);
  }
  const ERR = { vpn: ["VPN не работает", "Quadro не пускает вкладки в сеть, чтобы не показать твой настоящий адрес. Подключи VPN снова или выключи его."], dns: ["Сайт не нашёлся", "Проверь, нет ли опечатки в адресе, и работает ли интернет."], offline: ["Нет сети", "Подключись к интернету и попробуй ещё раз."], timeout: ["Сервер не отвечает", "Попробуй ещё раз через минуту."], refused: ["Сайт не открылся", "Сервер не принял соединение. Попробуй ещё раз через минуту."], tls: ["Опасное соединение", "Сертификат сайта не прошёл проверку. Кто-то может подменить страницу, поэтому Quadro её не открыл."], crash: ["Страница сломалась", "Она перестала отвечать. Обнови, и всё должно заработать."], file: ["Файла нет", "Проверь путь: файл могли удалить или переместить."], engine: ["Не получилось открыть", "Закрой лишние вкладки и попробуй ещё раз."] };
  function error(e) {
    if (e.kind === "vpn") return h("div.nt.solo", h("div.l", hero("err"), h("h1.status", ERR.vpn[0]), h("div.hint", { style: "--c:var(--danger);width:100%" }, ic("vpn_lock"), h("div.dim", ERR.vpn[1])), h("div.acts", h("button.btn.primary", { onclick: () => cmd("reload") }, "Попробовать ещё раз"), h("button.btn", { onclick: () => cmd("vpn") }, "Открыть VPN"))));
    const [t, m] = ERR[e.kind] || ERR.refused, plain = /^https:/.test(e.url) && (e.kind === "refused" || e.kind === "timeout");
    return h("div.nt.solo", h("div.l", hero("err"), h("h1.status", t), h("div.hint", { style: "--c:var(--danger);width:100%" }, ic(e.kind === "tls" ? "gpp_maybe" : "cloud_off"), h("div", h("div.dim", m), h("div.muted", { style: "margin-top:6px;overflow-wrap:anywhere" }, nice(e.url)))),
      h("div.acts", h("button.btn.primary", { onclick: () => cmd("reload") }, "Попробовать ещё раз"), plain && h("button.btn", { onclick: () => send("go", { url: e.url.replace(/^https:/, "http:") }) }, "Открыть без шифрования"))));
  }
  return {
    async show(t, S, keep) {
      const key = S.error && !t.page ? "error" : t.page || "", [p, sub] = key.split("/"), my = cur = key + "|" + t.id, y = root().scrollTop; dlBox = null;
      if (!key) return root().replaceChildren();
      const f = { newtab, history, bookmarks, downloads, extensions, settings, vpn }[p]; const el = p === "error" ? error(S.error) : f ? await f(S, sub) : await newtab(S);
      if (cur !== my) return; root().replaceChildren(el); root().scrollTop = keep ? y : 0;
      if (sub === "clear" && !keep) el.querySelector("#clear").scrollIntoView();
    },
    update: u => drawUpdate(u),
    vpnAdded() { draft = { open: draft.open, kind: draft.kind }; Q.refresh("vpn"); },
    downloads: v => dlBox && drawDls(v),
    hero: on => { const e = document.querySelector(".hero"); e && e.classList.toggle("go", on); },
  };
})();
addEventListener("online", () => Q.refresh("newtab")); addEventListener("offline", () => Q.refresh("newtab"));
