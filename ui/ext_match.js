function (r, loc) {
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
}
