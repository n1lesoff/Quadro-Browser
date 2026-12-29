"use strict";
const $ = s => document.querySelector(s);
let S = { tabs: [], exts: [] }, DL = [], waits = {}, wn = 0, sugg = [], sel = -1, typed = null, typing = null, pageKey = "";
const act = () => S.tabs.find(t => t.id === S.active) || {};
const cmd = a => send("cmd", { a });
const anchor = (el, right) => { const r = el.getBoundingClientRect(); return { x: right ? r.right : r.left, y: r.bottom + 6, align: right ? "right" : "left" }; };
const pop = (kind, el, w, right, o = {}) => send("popup", { kind, w, ...anchor(el, right), ...o });

/* Запрос данных у Rust */
const get = (kind, q = "") => new Promise(r => { waits[++wn] = r; send("data", { kind, q, n: wn }); });

const Q = window.Q = {
  on(k, v) {
    if (k === "state") { S = v; draw(); }
    else if (k === "data") { const f = waits[v.n]; delete waits[v.n]; f && f(v.v); }
    else if (k === "downloads") { DL = v; drawDl(); Pages.downloads(v); }
    else if (k === "suggest") { sugg = v; sel = -1; }
    else if (k === "focus") { const a = $("#addr input"); if (act().page === "newtab" && $(".nt input")) { a.value = ""; } a.focus(); a.select(); }
    else if (k === "update") { S.update = v; Pages.update(v); }
    else if (k === "vpnadded") Pages.vpnAdded();
    else if (k === "toast") toast(v.text, v.bad);
  },
  pulse() { const b = $("#dlb"); b.hidden = false; b.classList.remove("pulse"); void b.offsetWidth; b.classList.add("pulse"); },
  refresh(kind) { const p = act().page; if (p && (!kind || p.split("/")[0] === kind || p === "newtab")) Pages.show(act(), S, true); },
};
let tt;
function toast(text, bad) { const t = $("#toast"); t.replaceChildren(ic(bad ? "error" : "check"), text); t.className = "on" + (bad ? " bad" : ""); clearTimeout(tt); tt = setTimeout(() => t.className = bad ? "bad" : "", bad ? 6000 : 2600); }

/* ── вкладки ── */
const nodes = new Map();
function tabNode(t) {
  const e = h("div.tab", { role: "tab", tabIndex: -1 }, h("span.f"), h("span.t.ell"), h("button.au", { tabIndex: -1, onclick(ev) { ev.stopPropagation(); send("tab", { id: t.id, a: "mute" }); } }),
    h("button.x", { tabIndex: -1, title: "Закрыть вкладку", "aria-label": "Закрыть вкладку", onclick(ev) { ev.stopPropagation(); send("close", { id: t.id }); } }, ic("close", 17)));
  e.addEventListener("pointerdown", ev => dragTab(ev, e, t.id));
  e.addEventListener("auxclick", ev => { if (ev.button === 1) send("close", { id: t.id }); });
  e.addEventListener("contextmenu", ev => send("popup", { kind: "tab", id: t.id, x: ev.clientX, y: ev.clientY, w: 260, align: "left" }));
  return e;
}
function drawTabs() {
  const box = $("#tabs");
  if (!$("#newtab")) box.append(btn("ib", "add", "Новая вкладка (Ctrl+T)", () => cmd("new"), { id: "newtab" }), h("div", { id: "fill" }));
  for (const [id, n] of nodes) if (!S.tabs.some(t => t.id === id)) { n.remove(); nodes.delete(id); }
  let prev = null;
  for (const t of S.tabs) {
    let n = nodes.get(t.id); if (!n) nodes.set(t.id, n = tabNode(t));
    const want = prev ? prev.nextSibling : box.firstChild; if (want !== n) box.insertBefore(n, want); prev = n;
    n.classList.toggle("on", t.id === S.active); n.classList.toggle("pin", t.pinned); n.setAttribute("aria-selected", t.id === S.active);
    n.title = t.title + (t.url.startsWith("quadro:") ? "" : "\n" + nice(t.url));
    const fk = t.loading ? "~" : t.error ? "!" : t.page ? "p" + t.page.split("/")[0] : "f" + (t.fav || t.title[0]);
    if (n.fk !== fk) { n.fk = fk; n.children[0].replaceChildren(t.loading ? h("span.spin") : t.error ? ic("error", 18) : t.page ? ic(PICON[t.page.split("/")[0]] || "tab", 18) : fav(t.fav && t.fav, t.title)); }
    n.children[1].textContent = t.title;
    const au = n.children[2]; au.hidden = !(t.audio || t.muted) || t.pinned; if (!au.hidden && au.m !== t.muted) { au.m = t.muted; au.title = t.muted ? "Включить звук" : "Выключить звук"; au.replaceChildren(ic(t.muted ? "volume_off" : "volume_up", 17)); }
  }
  fit();
}
const PICON = { newtab: "home", history: "history", bookmarks: "bookmarks", downloads: "download", extensions: "extension", settings: "settings", vpn: "vpn_lock" };
function fit() { const T = $("#tabs"); T.classList.toggle("over", T.scrollWidth > T.clientWidth + 1); const o = nodes.get(S.active); if (o && o !== fit.o) { fit.o = o; o.scrollIntoView({ block: "nearest", inline: "nearest" }); } for (const n of nodes.values()) n.classList.toggle("narrow", n.offsetWidth < 72 && !n.classList.contains("pin")); }
function dragTab(ev, el, id) {
  if (ev.button !== 0 || ev.target.closest("button")) return;
  send("sel", { id }); const x0 = ev.clientX, r0 = el.getBoundingClientRect(); let on = false, to = -1;
  el.setPointerCapture(ev.pointerId);
  const mv = e => {
    const d = e.clientX - x0; if (!on && Math.abs(d) < 6) return; on = true; el.classList.add("drag"); el.style.transform = `translateX(${d}px)`;
    const c = r0.left + r0.width / 2 + d; to = 0; for (const t of S.tabs) { if (t.id === id) continue; const r = nodes.get(t.id).getBoundingClientRect(); if (r.left + r.width / 2 < c) to++; }
  };
  const up = () => { el.removeEventListener("pointermove", mv); el.classList.remove("drag"); el.style.transform = ""; if (on && to >= 0) send("move", { id, to }); };
  el.addEventListener("pointermove", mv); el.addEventListener("pointerup", up, { once: true }); el.addEventListener("pointercancel", up, { once: true });
}

/* ── панель ── */
function build() {
  $("#priv").append(ic("visibility_off", 17), "Инкогнито");
  $("#ctl").append(btn("ib", "remove", "Свернуть", () => send("min")), btn("ib", "crop_square", "Развернуть", () => send("max"), { size: 17 }), btn("ib.cl", "close", "Закрыть окно", () => cmd("closewin")));
  const input = h("input", { type: "text", spellcheck: false, autocomplete: "off", "aria-label": "Адрес или запрос", placeholder: "Адрес или запрос" });
  $("#tools").append(
    btn("ib", "arrow_back", "Назад (Alt+←)", () => cmd("back"), { id: "back" }), btn("ib", "arrow_forward", "Вперёд (Alt+→)", () => cmd("fwd"), { id: "fwd" }),
    btn("ib", "refresh", "Обновить (Ctrl+R)", () => cmd(S.loading ? "stop" : "reload"), { id: "rel" }),
    h("div", { id: "addr" }, h("button.ib", { id: "lock", onclick(e) { if (!act().page) pop("site", e.currentTarget, 340); else input.focus(); } }), input, h("span", { id: "extra", style: "display:contents" }), btn("ib", "star", "В закладки (Ctrl+D)", () => cmd("bookmark"), { id: "star" }), h("div", { id: "prog" })),
    h("button.vchip.on", { id: "upd", hidden: true, onclick: () => send("update", { a: "install" }) }, ic("refresh"), "Обновить"),
    h("button", { id: "vpn", onclick: e => pop("vpn", e.currentTarget, 340, true) }),
    h("span", { id: "eb", style: "display:contents" }),
    btn("ib", "extension", "Расширения", e => pop("exts", e.currentTarget, 340, true), { id: "exb" }),
    h("button.ib", { id: "dlb", hidden: true, title: "Загрузки (Ctrl+J)", "aria-label": "Загрузки", onclick: e => pop("downloads", e.currentTarget, 400, true) }, ic("download")),
    btn("ib", "more_vert", "Меню", e => pop("menu", e.currentTarget, 300, true), { id: "mn" }));
  wire(input, $("#addr"), true);
  const drag = e => { if (e.button || e.target.closest(".tab,button,input,#addr")) return; if (e.detail === 2) send("max"); else send("drag"); };
  $("#top").addEventListener("mousedown", drag); $("#tools").addEventListener("mousedown", drag);
  $("#top").addEventListener("dblclick", e => { if (e.target.id === "fill") cmd("new"); });
  const E = { n: "top:0;left:12px;right:12px;height:4px;cursor:n-resize", s: "bottom:0;left:12px;right:12px;height:6px;cursor:s-resize", w: "left:0;top:12px;bottom:12px;width:6px;cursor:w-resize", e: "right:0;top:12px;bottom:12px;width:5px;cursor:e-resize", nw: "top:0;left:0;width:12px;height:12px;cursor:nw-resize", ne: "top:0;right:0;width:10px;height:8px;cursor:ne-resize", sw: "bottom:0;left:0;width:12px;height:12px;cursor:sw-resize", se: "bottom:0;right:0;width:12px;height:12px;cursor:se-resize" };
  for (const d in E) $("#edges").append(h("i", { style: E[d], onmousedown: e => { e.preventDefault(); send("resize", { d }); } }));
  new ResizeObserver(fit).observe($("#tabs"));
}
/* Поле ввода с подсказками: адресная строка и поиск на новой вкладке */
function wire(input, box, isAddr) {
  const ask = () => { const r = box.getBoundingClientRect(); send("suggest", { q: input.value, x: r.left, y: r.bottom + 6, w: r.width }); };
  const hide = () => { sugg = []; sel = -1; send("popupclose", { only: "suggest", blur: true }); };
  input.addEventListener("focus", () => { typing = input; if (isAddr) { input.value = act().page && act().page !== "x" ? (act().page === "newtab" ? "" : act().url) : nice(act().url || ""); setTimeout(() => input.select()); } });
  input.addEventListener("blur", () => { typing = null; Pages.hero(false); setTimeout(() => { if (typing !== input) hide(); }, 160); if (isAddr) { typed = null; address(); } });
  input.addEventListener("input", () => { typed = input.value; Pages.hero(!isAddr && !!input.value); ask(); });
  input.addEventListener("keydown", e => {
    if ((e.key === "ArrowDown" || e.key === "ArrowUp") && sugg.length) {
      e.preventDefault(); sel = (sel + (e.key === "ArrowDown" ? 1 : -1) + sugg.length + 1) % (sugg.length + 1); if (sel === sugg.length) sel = -1;
      input.value = sel < 0 ? typed : sugg[sel].kind === "search" ? typed : nice(sugg[sel].url); send("suggestsel", { i: sel });
    } else if (e.key === "Enter") {
      const u = sel >= 0 && sugg[sel] ? sugg[sel].url : input.value; if (!u.trim()) return; input.blur(); send("go", { url: u, tab: e.altKey });
    } else if (e.key === "Escape") { if (sugg.length) hide(); else { typed = null; input.blur(); } }
  });
}
function address() {
  const i = $("#addr input"), t = act(); if (typing === i) return;
  i.value = !t.url || t.page === "newtab" ? "" : nice(t.url).replace(/^https:\/\/(www\.)?/, "").replace(/\/$/, "");
}
function draw() {
  const t = act(); paint(S.pal, S.dark);
  document.body.className = [S.private && "private", S.bar && "hasbar", S.full && "full", !t.page && !S.error && "site", S.loading && "busy", document.hidden && "asleep"].filter(Boolean).join(" ");
  drawTabs(); $("#priv").hidden = !S.private; $("#edges").hidden = S.max;
  $("#back").disabled = !S.back; $("#fwd").disabled = !S.fwd;
  const r = $("#rel"), rk = S.loading ? "close" : "refresh"; if (r.k !== rk) { r.k = rk; r.replaceChildren(ic(rk)); r.title = S.loading ? "Остановить" : "Обновить (Ctrl+R)"; }
  const mx = $("#ctl").children[1], mk = S.max ? "filter_none" : "crop_square"; if (mx.k !== mk) { mx.k = mk; mx.replaceChildren(ic(mk, S.max ? 16 : 17)); mx.title = S.max ? "Свернуть в окно" : "Развернуть"; }
  if (typing === $("#addr input") && typed === null && draw.t !== t.id + (t.page || "")) typing.value = t.page === "newtab" ? "" : nice(t.url || ""); draw.t = t.id + (t.page || "");
  address();
  const http = /^http:/.test(t.url || ""), lk = $("#lock"), k = t.page ? "search" : t.ext ? "extension" : http ? "lock_open" : S.shield ? "gpp" : "lock";
  if (lk.k !== k) { lk.k = k; lk.replaceChildren(ic(k === "gpp" ? "shield" : k)); }
  lk.title = lk.ariaLabel = t.page ? "Поиск" : http ? "Соединение не защищено" : S.shield ? "Сайт и защита" : "Сайт";
  lk.style.color = http && !t.page ? "var(--warn)" : "";
  const st = $("#star"); st.hidden = !!t.page || !!t.ext; if (st.b !== S.bookmarked) { st.b = S.bookmarked; st.classList.toggle("on", S.bookmarked); st.replaceChildren(ic(S.bookmarked ? "star-fill" : "star")); }
  const ex = []; if (S.store) ex.push(S.store.has ? h("span.chip", ic("check"), "Установлено") : h("button.chip", { disabled: !!S.busy, onclick: () => send("ext", { a: "store", id: S.store.id, store: S.store.store }) }, ic("extension"), S.busy ? "Скачиваю…" : "Установить в Quadro"));
  if (Math.abs(S.zoom - 1) > .01) ex.push(h("button.chip.num", { title: "Вернуть 100%", onclick: () => cmd("zoomreset") }, Math.round(S.zoom * 100) + "%"));
  $("#extra").replaceChildren(...ex);
  const p = $("#prog"); p.style.opacity = S.loading ? 1 : 0; p.style.transform = `scaleX(${S.loading ? Math.max(.08, S.progress) : 1})`;
  const U = $("#upd"), up = S.update.state === "ready"; U.hidden = !up; if (up) U.title = "Поставить версию " + S.update.version;
  const V = S.vpn, vb = $("#vpn"), vk = V.state + V.alive; vb.title = "VPN и прокси: " + vpnTitle(V).toLowerCase();
  if (vb.k !== vk) { vb.k = vk; const bad = V.state === "error" || V.alive === false; vb.className = V.state === "off" ? "ib" : "vchip" + (V.state === "on" && !bad ? " on" : bad ? " bad" : ""); vb.replaceChildren(V.state === "connecting" ? h("span.spin") : ic(bad ? "warning" : V.state === "on" ? "vpn_lock-fill" : "vpn_lock"), V.state === "off" ? "" : "VPN"); vb.setAttribute("aria-label", vb.title); }
  $("#exb").hidden = S.private; const many = innerWidth < 760;
  $("#eb").replaceChildren(...(many ? [] : S.exts.slice(0, 4)).map(e => h("button.ib.eb", { title: e.name, "aria-label": e.name, onclick: ev => { const r = ev.currentTarget.getBoundingClientRect(); send("ext", { a: "click", id: e.id, x: r.right, y: r.bottom + 6 }); } }, e.icon ? h("img", { src: "/exticon/" + e.id, alt: "" }) : ic("extension"), e.badge && h("b", e.badge))));
  const b = $("#books"); b.hidden = !S.bar || S.full; if (S.bar) b.replaceChildren(...(S.barItems.length ? S.barItems.map(x => h("button", { title: x.title + "\n" + nice(x.url), onclick: e => send("go", { url: x.url, tab: e.ctrlKey, bg: true }), onauxclick: e => e.button === 1 && send("go", { url: x.url, tab: true, bg: true }) }, fav(hostOf(x.url), x.title), h("span.ell", x.title))) : [h("span.muted", { style: "padding:0 10px" }, "Здесь появятся закладки. Добавь первую: Ctrl+D")]));
  drawDl();
  const key = t.id + "|" + (S.error ? "e" + JSON.stringify(S.error) : t.page || "") + "|" + S.private; if (key !== pageKey) { pageKey = key; Pages.show(t, S); }
}
function drawDl() {
  const live = DL.filter(d => d.state === "active"), b = $("#dlb"); if (DL.length) b.hidden = false;
  let ring = b.querySelector(".ring"); if (!live.length) { ring && ring.remove(); return; }
  if (!ring) b.append(ring = h("span.ring")); const tot = live.reduce((a, d) => a + d.total, 0); ring.style.setProperty("--p", (tot ? 100 * live.reduce((a, d) => a + d.received, 0) / tot : 25) + "%");
}
document.addEventListener("visibilitychange", () => document.body.classList.toggle("asleep", document.hidden));
addEventListener("blur", () => document.body.classList.add("asleep")); addEventListener("focus", () => document.body.classList.remove("asleep"));
build(); send("ready");
