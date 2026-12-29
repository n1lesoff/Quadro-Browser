function (C) {
  "use strict";
  const G = globalThis; if (G.__quadro_rt) return;
  if (C.page && (location.protocol !== "qext:" || location.host !== C.id)) return;
  const H = G.webkit.messageHandlers[C.handler], root = "qext://" + C.id + "/", MATCH = function (r, loc) {
  const re = g => new RegExp("^" + g.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*") + "$");
  const pat = p => {
    if (p === "<all_urls>") return /^(https?|file):/.test(loc.href);
    const m = /^(\*|https?|file):\/\/([^/]*)(\/.*)$/.exec(p); if (!m) return false;
    const s = loc.protocol.slice(0, -1); if (m[1] === "*" ? !/^https?$/.test(s) : m[1] !== s) return false;
    const h = m[2].replace(/:\*$/, ""), H = /:\d+$/.test(h) ? loc.host : loc.hostname;
    if (h !== "*" && h !== "" && h !== H && !(h.startsWith("*.") && (H === h.slice(2) || H.endsWith(h.slice(1))))) return false;
    return re(m[3]).test(loc.pathname + loc.search);
  };
  const any = (l, f) => (l || []).some(f), href = loc.href.split("#")[0], glob = g => re(g).test(href);
  if (!any(r.m, pat) || any(r.x, pat)) return false;
  return !(r.ig && !any(r.ig, glob)) && !any(r.xg, glob);
};
  let lastError;
  const call = async (m, ...a) => { const r = JSON.parse(await H.postMessage(JSON.stringify({ m, a }))); if (r && r.e) throw new Error(r.e); return r ? r.v ?? undefined : undefined; };
  /* Метод chrome.*: с колбэком или промисом */
  const fin = (p, cb) => { if (typeof cb !== "function") return p; p.then(v => cb(v), e => { lastError = { message: e.message }; try { cb(); } finally { lastError = undefined; } }); };
  const fn = (m, prep) => (...a) => { const cb = typeof a[a.length - 1] === "function" ? a.pop() : null; return fin(prep ? prep(...a) : call(m, ...a), cb); };
  const nop = v => fn("", async () => v);
  class Ev { constructor() { this.l = new Set(); } addListener(f) { this.l.add(f); } removeListener(f) { this.l.delete(f); } hasListener(f) { return this.l.has(f); } hasListeners() { return this.l.size > 0; } fire(...a) { for (const f of [...this.l]) try { f(...a); } catch (e) { console.error(e); } } }
  const me = () => ({ url: location.href, origin: location.origin, top: G.top === G });
  const E = {}, ev = n => E[n] ||= new Ev();
  const P = new Map();
  const port = (pid, name, sender) => { const p = { name, sender, onMessage: new Ev(), onDisconnect: new Ev(), postMessage: x => void call("_port", pid, x), disconnect() { P.delete(pid); void call("_portClose", pid); } }; P.set(C.id + ":" + pid.split(":").pop(), p); return p; };
  const connect = (tab, info) => { const pid = Math.random().toString(36).slice(2) + Date.now(); const p = port(pid, info && info.name || "", undefined); void call("_connect", pid, p.name, tab, me()).catch(() => {}); return Object.assign(p, { postMessage: x => void call("_port", C.id + ":" + pid, x), disconnect() { P.delete(C.id + ":" + pid); void call("_portClose", C.id + ":" + pid); } }); };
  const area = n => ({ get: fn("", k => call("storage.get", n, k)), set: fn("", o => call("storage.set", n, o)), remove: fn("", k => call("storage.remove", n, k)), clear: fn("", () => call("storage.clear", n)), getBytesInUse: nop(0), setAccessLevel: nop(), onChanged: ev("st_" + n), QUOTA_BYTES: 1e7 });
  const msg = (k, s) => { const m = C.messages && C.messages[String(k).toLowerCase()]; if (k === "@@ui_locale") return C.lang; if (k === "@@extension_id") return C.id; if (k === "@@bidi_dir") return "ltr"; if (!m) return ""; s = s === undefined ? [] : [].concat(s); const sub = t => t.replace(/\$(\d)/g, (_, i) => s[i - 1] ?? ""); return sub(m.message.replace(/\$([A-Za-z0-9_@]+)\$/g, (a, n) => { const p = m.placeholders && Object.entries(m.placeholders).find(([k]) => k.toLowerCase() === n.toLowerCase()); return p ? p[1].content : a; })).replace(/\$\$/g, "$"); };
  const TM = {}, alarm = (n, o) => { if (typeof n !== "string") { o = n; n = ""; } clearTimeout(TM[n] && TM[n].t); const per = o.periodInMinutes, d = o.when ? o.when - Date.now() : (o.delayInMinutes ?? per ?? 0) * 6e4; const a = { name: n, scheduledTime: Date.now() + d, periodInMinutes: per }; const run = () => { ev("alarm").fire(a); if (per) { TM[n].t = setTimeout(run, per * 6e4); a.scheduledTime = Date.now() + per * 6e4; } else delete TM[n]; }; TM[n] = { a, t: setTimeout(run, Math.max(0, d)) }; };
  const src = o => ({ ...o, func: o.func ? String(o.func) : undefined });
  const badge = nop(), act = { setBadgeText: fn("", o => call("action.badge", o.text || "")), getBadgeText: nop(""), setBadgeBackgroundColor: badge, setBadgeTextColor: badge, setIcon: badge, setTitle: badge, getTitle: nop(C.manifest.name), setPopup: badge, getPopup: nop(""), enable: badge, disable: badge, isEnabled: nop(true), openPopup: badge, show: badge, hide: badge, onClicked: ev("action") };
  const runtime = {
    id: C.id, getManifest: () => structuredClone(C.manifest), getURL: p => root + String(p).replace(/^\//, ""), get lastError() { return lastError; },
    sendMessage: fn("", (...a) => { if (a.length > 1 && typeof a[0] === "string" && /^[a-p]{32}$/.test(a[0])) a.shift(); return call("runtime.sendMessage", a[0], me()); }),
    connect: (...a) => connect(null, a.find(x => x && typeof x === "object")), openOptionsPage: fn("runtime.openOptionsPage"), getPlatformInfo: nop({ os: "linux", arch: "x86-64" }), setUninstallURL: nop(), reload() { location.reload(); }, requestUpdateCheck: nop({ status: "no_update" }), getContexts: nop([]),
    onMessage: ev("msg"), onConnect: ev("connect"), onInstalled: ev("installed"), onStartup: ev("startup"), onSuspend: ev("suspend"), onMessageExternal: ev("mx"), onConnectExternal: ev("cx"), onUpdateAvailable: ev("ua"), OnInstalledReason: { INSTALL: "install", UPDATE: "update" },
  };
  const i18n = { getMessage: msg, getUILanguage: () => C.lang, getAcceptLanguages: nop([C.lang]) };
  const c = { runtime, i18n, storage: { local: area("local"), sync: area("sync"), session: area("session"), managed: { get: nop({}), onChanged: ev("st_m") }, onChanged: ev("storage") }, extension: { getURL: runtime.getURL, inIncognitoContext: false, getBackgroundPage: () => null, onMessage: runtime.onMessage, sendMessage: runtime.sendMessage } };
  if (C.page) {
    const tid = (a, n) => { a = [...a]; if (typeof a[0] !== "number") { if (a.length < n || a[0] == null) a[0] == null && a.length >= n ? 0 : a.unshift(null); } return a; };
    Object.assign(c, {
      tabs: { query: fn("", async q => { const l = await call("tabs.query", q || {}), u = q && q.url && [].concat(q.url); return u ? l.filter(t => { try { return MATCH({ m: u }, new URL(t.url)); } catch { return false; } }) : l; }), get: fn("tabs.get"), getCurrent: fn("tabs.getCurrent"), create: fn("tabs.create"), remove: fn("tabs.remove"), update: fn("", (...a) => call("tabs.update", ...tid(a, 2))), reload: fn("", (...a) => call("tabs.reload", typeof a[0] === "number" ? a[0] : null)), sendMessage: fn("", (id, m) => call("tabs.sendMessage", id, m)), connect: (id, i) => connect(id, i),
        executeScript: fn("", (...a) => { a = tid(a, 2); const d = a[1] || {}; return call("exec", a[0], { files: d.file ? [d.file] : [], code: d.code }).then(r => r.map(x => x.result)); }), insertCSS: fn("", (...a) => { a = tid(a, 2); const d = a[1] || {}; return call("css", a[0], { files: d.file ? [d.file] : [], css: d.code }).then(() => {}); }),
        onUpdated: ev("tabUpdated"), onActivated: ev("ta"), onRemoved: ev("tr"), onCreated: ev("tc"), onReplaced: ev("trp"), TAB_ID_NONE: -1 },
      scripting: { executeScript: fn("", o => call("exec", o.target.tabId, src(o))), insertCSS: fn("", o => call("css", o.target.tabId, o).then(() => {})), removeCSS: nop(), registerContentScripts: nop(), unregisterContentScripts: nop(), getRegisteredContentScripts: nop([]) },
      action: act, browserAction: act, pageAction: act,
      alarms: { create: alarm, clear: fn("", async n => { const t = TM[n || ""]; if (t) { clearTimeout(t.t); delete TM[n || ""]; } return !!t; }), clearAll: fn("", async () => { for (const k in TM) { clearTimeout(TM[k].t); delete TM[k]; } return true; }), get: fn("", async n => TM[n || ""] && TM[n || ""].a), getAll: fn("", async () => Object.values(TM).map(t => t.a)), onAlarm: ev("alarm") },
      windows: { getCurrent: fn("", async () => ({ id: ((await call("tabs.query", { active: true, currentWindow: true }))[0] || {}).windowId, focused: true, type: "normal", incognito: false })), getAll: nop([]), create: fn("", o => call("tabs.create", { url: [].concat(o && o.url || [])[0] })), onFocusChanged: ev("wf"), onCreated: ev("wc"), onRemoved: ev("wr"), WINDOW_ID_CURRENT: -2, WINDOW_ID_NONE: -1 },
      contextMenus: { create: (o, cb) => { cb && cb(); return o && o.id; }, update: nop(), remove: nop(), removeAll: nop(), onClicked: ev("cm") }, commands: { getAll: nop([]), onCommand: ev("cmd") },
      permissions: { contains: nop(true), request: nop(true), getAll: nop({ permissions: C.manifest.permissions || [], origins: C.manifest.host_permissions || [] }), remove: nop(false), onAdded: ev("pa"), onRemoved: ev("pr") },
      webNavigation: { onCommitted: ev("n1"), onCompleted: ev("n2"), onBeforeNavigate: ev("n3"), onDOMContentLoaded: ev("n4"), onHistoryStateUpdated: ev("n5"), onCreatedNavigationTarget: ev("n6") },
      notifications: { create: nop(""), clear: nop(true), getAll: nop({}), onClicked: ev("nc"), onClosed: ev("nx"), onButtonClicked: ev("nb") }, idle: { queryState: nop("active"), onStateChanged: ev("id") },
    });
    c.extension.getViews = () => [G]; c.extension.isAllowedIncognitoAccess = nop(false);
    G.importScripts = (...l) => { for (const u of l) { const x = new XMLHttpRequest(); x.open("GET", new URL(u, location.href), false); x.send(); (0, eval)(x.responseText + "\n//# sourceURL=" + u); } };
    G.close = () => void call("_close");
    if (!/_background/.test(location.pathname)) addEventListener("load", () => { new ResizeObserver(() => call("_sized")).observe(document.body); void call("_sized"); });
    else { G.skipWaiting ||= async () => {}; G.clients ||= { claim: async () => {}, matchAll: async () => [] }; }
  }
  G.__quadro_rt = {
    match: r => MATCH(r, location),
    css(t) { const s = new CSSStyleSheet(); s.replaceSync(t); document.adoptedStyleSheets = [...document.adoptedStyleSheets, s]; },
    push(k, d) {
      if (k === "msg") {
        const l = [...ev("msg").l]; let done = false, wait = false; const ans = (has, v) => { if (done) return; done = true; call("_reply", d.mid, has, v ?? null); };
        for (const f of l) { let r; try { r = f(d.msg, d.sender, v => ans(true, v)); } catch (e) { console.error(e); } if (r === true) wait = true; else if (r && typeof r.then === "function") { wait = true; r.then(v => ans(true, v), () => ans(false)); } }
        if (!wait && !done) ans(false);
      } else if (k === "connect") { const p = port(d.pid, d.name, d.sender); ev("connect").fire(p); }
      else if (k === "port") { const p = P.get(d.pid); p && p.onMessage.fire(d.msg, p); }
      else if (k === "portClose") { const p = P.get(d.pid); if (p) { P.delete(d.pid); p.onDisconnect.fire(p); } }
      else if (k === "storage") { ev("storage").fire(d.changes, d.area); ev("st_" + d.area).fire(d.changes); }
      else if (k === "tabUpdated") ev(k).fire(d.id, d.change, d.tab);
      else ev(k).fire(d);
    },
  };
  Object.defineProperty(G, "chrome", { value: c, configurable: true, writable: true }); G.browser ??= c;
}
