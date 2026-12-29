"use strict";
const send = (c, o = {}) => window.ipc.postMessage(JSON.stringify({ c, ...o }));
/* Тема: три фирменных цвета, фон и сила свечения приходят из theme.rs */
function paint(p, dark) {
  const d = document.documentElement, s = d.style, rgb = c => c.join(" "); d.dataset.theme = dark ? "dark" : "light";
  p.c.forEach((c, i) => { s.setProperty("--c" + (i + 1), `rgb(${rgb(c)})`); s.setProperty("--g" + (i + 1), rgb(c)); }); s.setProperty("--k", p.glow);
  for (const [k, c] of [["--ink", p.ink], ["--sheet", p.sheet]]) dark ? s.setProperty(k, `rgb(${rgb(c)})`) : s.removeProperty(k);
}
function ic(n, size) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 -960 960 960"); s.setAttribute("class", "i"); s.setAttribute("aria-hidden", "true");
  if (size) s.style.width = s.style.height = size + "px";
  const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p.setAttribute("d", ICONS[n] || ""); s.append(p); return s;
}
/* h("button.btn", {onclick}, "текст"): строки всегда вставляются как текст, не как HTML */
function h(sel, props, ...kids) {
  if (props === null || typeof props !== "object" || props instanceof Node || Array.isArray(props)) { kids.unshift(props); props = {}; }
  const [tag, ...cls] = sel.split("."); const e = document.createElement(tag || "div");
  if (cls.length) e.className = cls.join(" ");
  for (const k in props) {
    const v = props[k]; if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k in e && k !== "style" && k !== "list" && k !== "role") e[k] = v; else e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...kids.flat(3).filter(x => x !== null && x !== undefined && x !== false)); return e;
}
const btn = (sel, icon, title, onclick, p = {}) => h("button." + sel, { title, "aria-label": title, onclick, ...p }, ic(icon, p.size));
function hostOf(u) { try { return new URL(u).hostname.replace(/^www\./, ""); } catch { return ""; } }
const nice = u => { try { return decodeURI(u); } catch { return u; } };
/* Значок сайта; если его нет — первая буква */
function fav(host, title) {
  const letter = () => h("span.fav.l", (host || title || "?").replace(/^www\./, "")[0].toUpperCase());
  if (!host) return letter();
  const i = h("img.fav", { src: "/fav/" + host, alt: "" }); i.onerror = () => i.replaceWith(letter()); return i;
}
/* Состояние VPN словами */
function vpnText(v) {
  if (v.state === "connecting") return "Подключаюсь…";
  if (v.state === "error") return v.error;
  if (v.state === "off") return "Вкладки идут напрямую";
  if (v.alive === false) return "Сервер не пропускает трафик. Выбери другой";
  return [v.ip && (v.ip[1] ? v.ip[1] + ", " + v.ip[0] : v.ip[0]), v.delay && v.delay + " мс"].filter(Boolean).join(" · ") || "Проверяю сервер…";
}
const vpnTitle = v => ({ off: "Выключен", connecting: "Подключаюсь", on: v.alive === false ? "Нет ответа" : "Подключён", error: "Не работает" })[v.state];
const vpnTone = v => v.state === "error" || v.alive === false ? "var(--danger)" : v.state === "on" ? "var(--good)" : "var(--text-dim)";
const pingEl = p => p === null || p === undefined ? null : h("span.num.ping", { style: `color:var(--${p === 0 ? "danger" : p < 300 ? "good" : "warn"})` }, p === 0 ? "Не отвечает" : p + " мс");
function plural(n, a, b, c) { const x = n % 10, y = n % 100; return x === 1 && y !== 11 ? a : x > 1 && x < 5 && (y < 12 || y > 14) ? b : c; }
function size(b) { const u = ["Б", "КБ", "МБ", "ГБ", "ТБ"]; let i = 0; while (b >= 1000 && i < 4) { b /= 1024; i++; } return (i && b < 100 ? b.toFixed(1).replace(".", ",") : Math.round(b)) + " " + u[i]; }
function left(s) { return s < 60 ? Math.ceil(s) + " с" : s < 3600 ? Math.ceil(s / 60) + " мин" : Math.floor(s / 3600) + " ч " + Math.ceil(s % 3600 / 60) + " мин"; }
function fileIcon(n) {
  const e = n.split(".").pop().toLowerCase(), m = { image: "png jpg jpeg gif webp svg avif bmp", video_file: "mp4 mkv webm avi mov", audio_file: "mp3 flac wav ogg m4a", folder_zip: "zip rar 7z gz xz tar", picture_as_pdf: "pdf", description: "doc docx txt md rtf odt xls xlsx csv", install_desktop: "exe msi deb rpm appimage dmg apk" };
  return Object.keys(m).find(k => m[k].split(" ").includes(e)) || "draft";
}
function dlText(d) {
  if (d.state === "active") { const p = [d.total ? size(d.received) + " из " + size(d.total) : size(d.received)]; if (d.speed > 0) { p.push(size(d.speed) + "/с"); if (d.total > d.received) p.push("ещё " + left((d.total - d.received) / d.speed)); } return p.join(" · "); }
  if (d.state === "paused") return "На паузе · " + size(d.received) + (d.total ? " из " + size(d.total) : "");
  if (d.state === "done") return d.exists ? size(d.total || d.received) + (d.host ? " · " + d.host : "") : "Файл удалён или перемещён";
  return d.state === "canceled" ? "Отменено" : "Не скачалось. Попробуй ещё раз";
}
/* Одна загрузка: строка для панели и для страницы */
function dlRow(d) {
  const a = (x) => () => send("dl", { a: x, id: d.id }), live = d.state === "active" || d.state === "paused";
  const open = d.state === "done" && d.exists;
  return h("div.dl" + (d.state === "failed" ? ".bad" : ""), { "data-id": d.id },
    h("div.dlic", ic(fileIcon(d.name || ""), 24)),
    h("div.dlm", open ? h("button.dln.ell.link", { onclick: a("open"), title: d.path }, d.name) : h("div.dln.ell", { title: d.path }, d.name || d.url),
      live && h("div.bar", h("i", { style: `transform:scaleX(${d.total ? Math.min(1, d.received / d.total) : .15})` })),
      h("div.muted.num.ell", d.state === "failed" && ic("error", 17), dlText(d))),
    h("div.dla",
      d.state === "active" && d.pausable && btn("ib", "pause", "Пауза", a("pause")),
      d.state === "paused" && btn("ib", "play_arrow", "Продолжить", a("resume")),
      live && btn("ib", "close", "Отменить", a("cancel")),
      open && btn("ib", "folder_open", "Показать в папке", a("reveal")),
      (d.state === "failed" || d.state === "canceled") && btn("ib", "refresh", "Скачать снова", a("retry")),
      !live && btn("ib", "delete", "Убрать из списка", a("remove"))));
}
document.addEventListener("contextmenu", e => { if (!e.target.closest("input,textarea")) e.preventDefault(); });
document.addEventListener("dragover", e => e.preventDefault());
document.addEventListener("drop", e => e.preventDefault());
