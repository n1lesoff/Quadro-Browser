function (q, dir) {
  const K = Symbol.for("quadro.find"), st = window[K] || (window[K] = {});
  const HL = window.Highlight && CSS.highlights;
  const clear = () => { if (HL) { CSS.highlights.delete("quadro-all"); CSS.highlights.delete("quadro-now"); } };
  if (!dir || !q) { clear(); delete window[K]; return { q: "", n: 0, i: 0 }; }
  if (st.q !== q || !st.r || (st.r[0] && !st.r[0].startContainer.isConnected)) {
    clear(); st.q = q; st.r = []; st.i = -1;
    const low = q.toLowerCase(), w = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT, { acceptNode(n) { const p = n.parentElement; return p && !/^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|TEMPLATE)$/.test(p.tagName) && n.data.trim() ? 1 : 2; } });
    for (let n; (n = w.nextNode()) && st.r.length < 5000;) {
      const t = n.data.toLowerCase(); if (t.length !== n.data.length) continue;
      for (let i = t.indexOf(low); i >= 0; i = t.indexOf(low, i + low.length)) { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + low.length); if (r.getClientRects().length) st.r.push(r); }
    }
    if (HL) {
      if (!st.css) { st.css = new CSSStyleSheet(); st.css.replaceSync("::highlight(quadro-all){background:#FFB547;color:#070A1C}::highlight(quadro-now){background:#2F7BFF;color:#fff}"); document.adoptedStyleSheets = [...document.adoptedStyleSheets, st.css]; }
      CSS.highlights.set("quadro-all", new Highlight(...st.r));
    }
    if (dir > 0) { const k = st.r.findIndex(r => r.getBoundingClientRect().top >= 0); st.i = (k < 0 ? 0 : k) - 1; }
  }
  const n = st.r.length; if (!n) return { q, n: 0, i: 0 };
  st.i = (st.i + dir + n) % n; const r = st.r[st.i], b = r.getBoundingClientRect();
  if (HL) { const now = new Highlight(r); now.priority = 1; CSS.highlights.set("quadro-now", now); } else { const s = getSelection(); s.removeAllRanges(); s.addRange(r); }
  if (b.top < 60 || b.bottom > innerHeight - 40 || b.left < 0 || b.right > innerWidth) r.startContainer.parentElement.scrollIntoView({ block: "center" });
  return { q, n, i: st.i + 1 };
}
