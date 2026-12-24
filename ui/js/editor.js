/* Marks up a screenshot. The picture itself is never touched: the document is a crop, an output
   size and a list of marks over the original, and undo is a list of earlier documents. */
import { app, btn, choice, dialog, empty, h, icon, invoke, number, src, t, toast } from './core.js';
import { thumb } from './files.js';

const TOOLS = [['select', 'cursor', 'V'], ['crop', 'crop', 'C'], ['resize', 'resize', 'S'], null, ['arrow', 'arrow', 'A'], ['line', 'line', 'L'], ['rect', 'rect', 'R'], ['ellipse', 'ellipse', 'E'], ['draw', 'draw', 'D'], ['text', 'text', 'T'], ['mark', 'mark', 'H'], ['number', 'number', 'N'], null, ['blur', 'blur', 'B'], ['pixel', 'pixel', 'P']];
const COLORS = ['#e5484d', '#f5a524', '#f7d64a', '#45b987', '#6d9de8', '#ffffff', '#17181a'];
const COLORED = ['arrow', 'line', 'rect', 'ellipse', 'draw', 'text', 'mark', 'number'];
const MARGIN = 24; // padding of .sheet
const clone = (d) => structuredClone(d);

/* What is being edited; it survives a visit to another page. */
let file = null, img = null, doc = null, past = [], future = [], saved = '';
let from = null; // the page the picture was opened from; null is the list of this page
let tool = 'arrow', color = COLORS[0], marker = COLORS[2], width = 4, zoom = 0; // zoom 0: fit
const dirty = () => !!doc && JSON.stringify(doc) !== saved;

function load(it) {
  return new Promise((ok, no) => {
    const i = new Image();
    i.crossOrigin = 'anonymous'; // without it the canvas could not be read back
    i.onload = () => ok(i);
    i.onerror = () => no(t('err.open'));
    i.src = src(it);
  });
}

/* ---- drawing ---- */
const box = (i) => ({ x: Math.min(i.x1, i.x2), y: Math.min(i.y1, i.y2), w: Math.abs(i.x2 - i.x1), h: Math.abs(i.y2 - i.y1) });
const font = (i) => `600 ${i.size}px Inter,Geist,"Segoe UI Variable Text","Segoe UI",sans-serif`;
const colorOf = (kind) => (kind === 'mark' ? marker : color); // a highlighter is yellow until told otherwise
const ink = (c) => (['#f7d64a', '#ffffff', '#f5a524'].includes(c) ? '#17181a' : '#fff');
function paint(c, i) {
  c.save();
  c.strokeStyle = c.fillStyle = i.color;
  c.lineWidth = i.width;
  c.lineCap = c.lineJoin = 'round';
  const b = i.x2 != null && box(i);
  c.beginPath();
  if (i.type === 'line') { c.moveTo(i.x1, i.y1); c.lineTo(i.x2, i.y2); c.stroke(); }
  else if (i.type === 'arrow') {
    const a = Math.atan2(i.y2 - i.y1, i.x2 - i.x1), len = Math.hypot(i.x2 - i.x1, i.y2 - i.y1), head = Math.min(i.width * 4 + 6, len);
    c.moveTo(i.x1, i.y1); c.lineTo(i.x2 - Math.cos(a) * head * 0.7, i.y2 - Math.sin(a) * head * 0.7); c.stroke();
    c.beginPath(); c.moveTo(i.x2, i.y2);
    for (const s of [-0.45, 0.45]) c.lineTo(i.x2 - Math.cos(a + s) * head, i.y2 - Math.sin(a + s) * head);
    c.closePath(); c.fill();
  } else if (i.type === 'rect') c.strokeRect(b.x, b.y, b.w, b.h);
  else if (i.type === 'ellipse') { c.ellipse(b.x + b.w / 2, b.y + b.h / 2, b.w / 2, b.h / 2, 0, 0, 7); c.stroke(); }
  else if (i.type === 'draw') { i.points.forEach(([x, y], n) => (n ? c.lineTo(x, y) : c.moveTo(x, y))); if (i.points.length === 1) c.lineTo(...i.points[0]); c.stroke(); }
  else if (i.type === 'mark') { c.globalCompositeOperation = 'multiply'; c.fillRect(b.x, b.y, b.w, b.h); }
  else if (i.type === 'text') { c.font = font(i); c.textBaseline = 'top'; i.text.split('\n').forEach((l, n) => c.fillText(l, i.x1, i.y1 + i.size * (n * 1.25 + 0.125))); }
  else if (i.type === 'number') {
    const r = 10 + i.width * 2;
    c.arc(i.x1, i.y1, r, 0, 7); c.fill();
    c.fillStyle = ink(i.color); c.font = `600 ${r * 1.1}px "Segoe UI",sans-serif`; c.textAlign = 'center'; c.textBaseline = 'middle';
    c.fillText(i.n, i.x1, i.y1 + r * 0.06);
  } else if (b.w >= 1 && b.h >= 1) hide(c, i, b);
  c.restore();
}
/* Blur and pixelate read the original picture, never what is drawn over it. */
function hide(c, i, b) {
  const x = Math.max(0, Math.floor(b.x)), y = Math.max(0, Math.floor(b.y));
  const w = Math.min(img.naturalWidth, Math.ceil(b.x + b.w)) - x, hgt = Math.min(img.naturalHeight, Math.ceil(b.y + b.h)) - y;
  if (w < 1 || hgt < 1) return;
  const cell = 8 + i.width * 2; // both go through a small copy, so nothing can be read back
  const small = new OffscreenCanvas(Math.max(1, Math.round(w / cell)), Math.max(1, Math.round(hgt / cell)));
  const s = small.getContext('2d');
  s.imageSmoothingQuality = 'high';
  s.drawImage(img, x, y, w, hgt, 0, 0, small.width, small.height);
  c.beginPath(); c.rect(x, y, w, hgt); c.clip();
  if (i.type === 'pixel') c.imageSmoothingEnabled = false;
  else c.filter = `blur(${cell}px)`;
  if (i.type === 'blur') c.drawImage(small, x - cell, y - cell, w + 2 * cell, hgt + 2 * cell); // the edges would fade out
  c.drawImage(small, x, y, w, hgt);
}
function render(canvas, d, extra) {
  const { crop } = d;
  canvas.width = crop.w; canvas.height = crop.h;
  const c = canvas.getContext('2d');
  c.translate(-crop.x, -crop.y);
  c.drawImage(img, 0, 0);
  for (const i of d.items) paint(c, i);
  if (extra) paint(c, extra);
  return c;
}
/* The finished picture as PNG bytes. */
async function output() {
  let canvas = document.createElement('canvas');
  render(canvas, doc);
  if (doc.out.w !== doc.crop.w || doc.out.h !== doc.crop.h) {
    const big = canvas;
    canvas = h('canvas', { width: doc.out.w, height: doc.out.h });
    const c = canvas.getContext('2d');
    c.imageSmoothingQuality = 'high';
    c.drawImage(big, 0, 0, doc.out.w, doc.out.h);
  }
  const blob = await new Promise((r) => { canvas.toBlob(r, 'image/png'); });
  if (!blob) throw t('err.image');
  return new Uint8Array(await blob.arrayBuffer());
}

/* ---- the page ---- */
export function editor(path) {
  const el = h('section');
  const page = { el, refresh() { if (!doc) blank(); }, key() {} };
  if (path && path !== file?.path) open(path, app.back);
  else if (doc) work();
  else blank();

  async function open(p, origin = null) {
    el.replaceChildren(h('div', { class: 'loading' }, icon('spin')));
    if (dirty() && !(await leave())) return work();
    try {
      const next = app.lib?.items.find((i) => i.path === p) ?? { path: p, name: p.split('\\').pop(), time: Date.now() };
      img = await load(next);
      file = next;
      from = origin;
      const [w, hgt] = [img.naturalWidth, img.naturalHeight];
      doc = { crop: { x: 0, y: 0, w, h: hgt }, out: { w, h: hgt }, items: [] };
      past = []; future = []; saved = JSON.stringify(doc); zoom = 0;
      if (el.isConnected) work();
    } catch (e) {
      toast(e, 'err');
      doc ? work() : blank();
    }
  }
  async function leave() {
    const a = await dialog({ title: t('edit.unsaved'), text: file.name, ok: t('edit.save'), extra: t('edit.discard') });
    return a === 'extra' || (a === true && (await write(false)));
  }

  /* Leaves the picture, back to where it was opened. Asks before changes are lost. */
  async function close(drop) {
    page.endText?.();
    if (dirty() && !(await (drop ? dialog({ title: t('edit.drop'), text: file.name, ok: t('edit.drop_go'), danger: true }) : leave()))) return;
    file = img = doc = null;
    page.key = () => {};
    page.endText = page.update = null;
    from ? app.go(from) : blank();
  }

  function blank() {
    const shots = (app.lib?.items ?? []).filter((i) => !i.video).slice(0, 8);
    if (!shots.length) return el.replaceChildren(empty('pen', t('edit.none'), t('edit.none_hint'), btn({ label: t('home.shot'), kind: 'primary', onclick: () => app.start(false) })));
    el.replaceChildren(h('div', { class: 'scroll' }, h('div', { class: 'page' }, h('div', { class: 'head' }, h('h1', null, t('edit.pick'))),
      h('div', { class: 'grid' }, shots.map((i) => h('button', { type: 'button', class: 'tile', 'data-tip': i.name, 'aria-label': i.name, onclick: () => open(i.path) }, thumb(i)))))));
  }

  function work() {
    const canvas = h('canvas', { tabindex: '0', 'aria-label': t('edit.canvas') });
    const sheet = h('div', { class: 'sheet' }, canvas);
    const stage = h('div', { class: 'stage' }, sheet);
    const opts = h('div', { class: 'ed-opt' });
    const foot = h('div', { class: 'ed-foot' });
    let drag = null, live = null, cropping = null, picked = -1, area = null, space = false;

    const commit = (change) => { past.push(clone(doc)); if (past.length > 100) past.shift(); future = []; change(doc); picked = Math.min(picked, doc.items.length - 1); update(); };
    const step = (from, to) => { if (!from.length) return; to.push(clone(doc)); doc = from.pop(); picked = -1; cropping = null; update(); };
    const undo = btn({ icon: 'undo', tip: t('edit.undo'), key: 'Ctrl+Z', kind: 'ghost', onclick: () => step(past, future) });
    const redo = btn({ icon: 'redo', tip: t('edit.redo'), key: 'Ctrl+Y', kind: 'ghost', onclick: () => step(future, past) });
    const saveBtn = btn({ label: t('edit.save'), icon: 'save', kind: 'primary', tip: t('edit.save_tip'), key: 'Ctrl+S', onclick: () => write(false, saveBtn) });
    const toolBtns = Object.fromEntries(TOOLS.filter(Boolean).map(([id, ic, k]) => [id, btn({ icon: ic, tip: t(`tool.${id}`), key: k, kind: 'ghost', onclick: () => setTool(id) })]));
    const head = h('div', { class: 'ed-head' }, btn({ label: t('edit.back'), icon: 'back', kind: 'ghost', key: 'Escape', tip: t('edit.back'), onclick: () => close() }), h('b', { class: 'ell fill' }, file.name),
      btn({ label: t('act.copy'), icon: 'copy', tip: t('act.copy'), key: 'Ctrl+C', kind: 'ghost', onclick: () => copy() }), btn({ label: t('mode.text'), icon: 'ocr', tip: t('act.text'), kind: 'ghost', onclick: () => copy('copy_text_data', 'done.text') }), btn({ label: t('edit.copy_file'), kind: 'ghost', tip: t('edit.copy_tip'), key: 'Ctrl+Shift+S', onclick: () => write(true) }), h('i', { class: 'sep' }),
      btn({ label: t('edit.cancel'), tip: t('edit.cancel_tip'), onclick: () => close(true) }), saveBtn);
    const bar = h('div', { class: 'ed-bar', role: 'toolbar', 'aria-label': t('edit.tools') }, undo, redo, h('i', { class: 'sep' }), TOOLS.map((x) => (x ? toolBtns[x[0]] : h('i', { class: 'sep' }))));

    function setTool(id) {
      endText();
      tool = id; picked = -1;
      cropping = id === 'crop' ? { ...doc.crop } : null;
      update();
    }
    /* settings of the chosen tool, or of the picked mark */
    function options() {
      const it = doc.items[picked];
      const kind = it?.type ?? tool;
      const parts = [];
      if (kind === 'crop') {
        parts.push(h('span', null, t('edit.crop_hint')), h('span', { class: 'fill' }), h('span', { class: 'num cropsize' }), btn({ label: t('ui.cancel'), kind: 'small ghost', onclick: () => setTool('select') }), btn({ label: t('edit.apply'), kind: 'small primary', onclick: applyCrop }));
      } else if (kind === 'resize') {
        const r = doc.crop.w / doc.crop.h;
        const w = h('input', { type: 'number', min: 1, max: 30000, value: doc.out.w, 'aria-label': t('edit.width'), oninput: () => { hgt.value = Math.max(1, Math.round(w.value / r)); } });
        const hgt = h('input', { type: 'number', min: 1, max: 30000, value: doc.out.h, 'aria-label': t('edit.height'), oninput: () => { w.value = Math.max(1, Math.round(hgt.value * r)); } });
        const set = (ww, hh) => commit((d) => { d.out = { w: ww, h: hh }; });
        const apply = () => { const [a, b] = [Math.round(w.value), Math.round(hgt.value)]; if (a >= 1 && b >= 1 && a <= 30000 && b <= 30000) set(a, b); else toast(t('edit.bad_size'), 'err'); };
        const enter = (e) => { if (e.key === 'Enter') apply(); };
        w.addEventListener('keydown', enter); hgt.addEventListener('keydown', enter);
        parts.push(w, '×', hgt, 'px', h('i', { class: 'sep' }), [75, 50, 25].map((p) => btn({ label: `${p}%`, kind: 'small ghost', onclick: () => set(Math.max(1, Math.round(doc.crop.w * p / 100)), Math.max(1, Math.round(doc.crop.h * p / 100))) })), h('span', { class: 'fill' }), btn({ label: t('edit.apply'), kind: 'small primary', onclick: apply }));
      } else if (kind === 'select') parts.push(h('span', null, t('edit.select_hint')));
      else {
        const change = (k, v) => { if (it) commit((d) => { d.items[picked][k] = v; if (k === 'width' && it.type === 'text') d.items[picked].size = textSize(v); }); };
        if (COLORED.includes(kind)) {
          const root = h('div', { class: 'row', role: 'radiogroup', 'aria-label': t('edit.color') }, COLORS.map((c) => { const s = h('button', { type: 'button', class: 'swatch', role: 'radio', 'aria-checked': String((it?.color ?? colorOf(kind)) === c), 'aria-label': t(`color.${COLORS.indexOf(c)}`), 'data-tip': t(`color.${COLORS.indexOf(c)}`), onclick: () => { if (kind === 'mark') marker = c; else color = c; change('color', c); options(); } }); s.style.background = c; return s; }));
          parts.push(root);
        }
        if (kind !== 'mark') {
          if (parts.length) parts.push(h('i', { class: 'sep' }));
          parts.push(h('span', null, t(['blur', 'pixel'].includes(kind) ? 'edit.strength' : 'edit.size')), choice([2, 4, 8, 14].map((n, i) => [n, ['S', 'M', 'L', 'XL'][i]]), it?.width ?? width, (v) => { width = v; change('width', v); }, { label: t('edit.size') }));
        }
        if (it) parts.push(h('span', { class: 'fill' }), btn({ label: t('act.delete'), icon: 'trash', kind: 'small ghost', key: 'Delete', onclick: removeItem }));
      }
      opts.replaceChildren(...parts.flat());
    }
    const textSize = (w) => 12 + w * 4;
    const removeItem = () => { if (picked >= 0) { const at = picked; picked = -1; commit((d) => d.items.splice(at, 1)); } };
    function applyCrop() {
      const c = cropping;
      if (!c || c.w < 1 || c.h < 1) return;
      tool = 'select'; cropping = null;
      const k = doc.out.w / doc.crop.w; // a chosen size keeps its scale
      commit((d) => { d.crop = c; d.out = { w: Math.max(1, Math.round(c.w * k)), h: Math.max(1, Math.round(c.h * k)) }; });
    }

    /* view: while cropping, the whole picture is shown */
    const seen = () => (cropping ? { ...doc, crop: { x: 0, y: 0, w: img.naturalWidth, h: img.naturalHeight } } : doc);
    const scale = () => zoom || Math.min(1, (stage.clientWidth - 2 * MARGIN) / seen().crop.w, (stage.clientHeight - 2 * MARGIN) / seen().crop.h);
    function draw() {
      const d = seen(), k = scale();
      const c = render(canvas, d, live);
      canvas.style.width = `${d.crop.w * k}px`;
      canvas.style.height = `${d.crop.h * k}px`;
      canvas.style.cursor = space ? '' : tool === 'select' ? 'default' : tool === 'text' ? 'text' : tool === 'resize' ? 'default' : 'crosshair';
      if (cropping) {
        const r = cropping;
        c.fillStyle = 'rgb(0 0 0/.55)';
        c.beginPath(); c.rect(0, 0, d.crop.w, d.crop.h); c.rect(r.x, r.y, r.w, r.h); c.fill('evenodd');
        c.strokeStyle = '#fff'; c.lineWidth = 1.5 / k; c.strokeRect(r.x, r.y, r.w, r.h);
        c.fillStyle = '#fff';
        for (const [x, y] of handles(r)) c.fillRect(x - 4 / k, y - 4 / k, 8 / k, 8 / k);
        const label = opts.querySelector('.cropsize');
        if (label) label.textContent = `${Math.round(r.w)} × ${Math.round(r.h)}`;
      } else if (doc.items[picked]) {
        const b = bounds(doc.items[picked]), g = 4 / k;
        c.strokeStyle = '#fff'; c.lineWidth = 1 / k; c.setLineDash([4 / k, 3 / k]);
        c.strokeRect(b.x - g, b.y - g, b.w + 2 * g, b.h + 2 * g);
      }
      foot.querySelector('.zoom').textContent = `${Math.round(k * 100)}%`;
    }
    const handles = (r) => [[r.x, r.y], [r.x + r.w, r.y], [r.x, r.y + r.h], [r.x + r.w, r.y + r.h]];
    function bounds(i) {
      if (i.type === 'draw') { const xs = i.points.map((p) => p[0]), ys = i.points.map((p) => p[1]); const x = Math.min(...xs), y = Math.min(...ys); return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y }; }
      if (i.type === 'number') { const r = 10 + i.width * 2; return { x: i.x1 - r, y: i.y1 - r, w: 2 * r, h: 2 * r }; }
      if (i.type === 'text') { const c = canvas.getContext('2d'); c.save(); c.font = font(i); const lines = i.text.split('\n'); const w = Math.max(...lines.map((l) => c.measureText(l).width)); c.restore(); return { x: i.x1, y: i.y1, w, h: lines.length * i.size * 1.25 }; }
      return box(i);
    }
    const hit = (p) => doc.items.findLastIndex((i) => { const b = bounds(i), g = 8 / scale(); return p.x >= b.x - g && p.x <= b.x + b.w + g && p.y >= b.y - g && p.y <= b.y + b.h + g; });
    const at = (e) => { const r = canvas.getBoundingClientRect(), { crop } = seen(); return { x: crop.x + (e.clientX - r.left) * crop.w / r.width, y: crop.y + (e.clientY - r.top) * crop.h / r.height }; };
    const move = (i, dx, dy) => { for (const k of ['x1', 'x2']) if (i[k] != null) i[k] += dx; for (const k of ['y1', 'y2']) if (i[k] != null) i[k] += dy; if (i.points) i.points = i.points.map(([x, y]) => [x + dx, y + dy]); };

    function startText(p) {
      const s = textSize(width), k = scale();
      const c = { type: 'text', x1: p.x, y1: p.y - s / 2, size: s, width, color };
      area = h('textarea', { rows: 1, spellcheck: 'false', 'aria-label': t('tool.text'), onblur: endText, oninput: fit });
      area.item = c;
      Object.assign(area.style, { left: `${MARGIN + (c.x1 - doc.crop.x) * k}px`, top: `${MARGIN + (c.y1 - doc.crop.y) * k}px`, fontSize: `${s * k}px`, color, minWidth: '40px' });
      function fit() { area.style.width = '40px'; area.style.width = `${area.scrollWidth + 8}px`; area.style.height = 'auto'; area.style.height = `${area.scrollHeight}px`; }
      area.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape' || (e.key === 'Enter' && e.ctrlKey)) { e.preventDefault(); endText(); canvas.focus(); } });
      sheet.append(area);
      fit();
      area.focus();
    }
    function endText() {
      if (!area) return;
      const a = area;
      area = null;
      const text = a.value.trimEnd();
      a.remove();
      if (text.trim()) commit((d) => d.items.push({ ...a.item, text }));
    }

    canvas.addEventListener('pointerdown', (e) => {
      if (area) { e.preventDefault(); return endText(); }
      if (e.button === 1 || (e.button === 0 && space)) { e.preventDefault(); canvas.setPointerCapture(e.pointerId); drag = { pan: true, x: e.clientX, y: e.clientY, l: stage.scrollLeft, t: stage.scrollTop }; return; }
      if (e.button !== 0) return;
      const p = at(e);
      if (tool === 'resize') return;
      if (tool === 'text') { e.preventDefault(); return startText(p); }
      canvas.setPointerCapture(e.pointerId);
      if (tool === 'crop') {
        const g = 10 / scale();
        const corner = handles(cropping).findIndex(([x, y]) => Math.abs(x - p.x) < g && Math.abs(y - p.y) < g);
        drag = { from: corner < 0 ? p : { x: cropping.x + (corner % 2 ? 0 : cropping.w), y: cropping.y + (corner > 1 ? 0 : cropping.h) } };
      } else if (tool === 'select') {
        picked = hit(p);
        drag = picked >= 0 ? { from: p, before: clone(doc) } : null;
        options(); draw();
      } else if (tool === 'number') {
        commit((d) => d.items.push({ type: 'number', x1: p.x, y1: p.y, n: Math.max(0, ...d.items.filter((i) => i.type === 'number').map((i) => i.n)) + 1, color, width }));
      } else {
        drag = { from: p };
        live = tool === 'draw' ? { type: 'draw', points: [[p.x, p.y]], color, width } : { type: tool, x1: p.x, y1: p.y, x2: p.x, y2: p.y, color: colorOf(tool), width };
      }
    });
    canvas.addEventListener('pointermove', (e) => {
      if (!drag) return;
      if (drag.pan) { stage.scrollLeft = drag.l - e.clientX + drag.x; stage.scrollTop = drag.t - e.clientY + drag.y; return; }
      const p = at(e);
      if (cropping) {
        const lim = (v, m) => Math.round(Math.max(0, Math.min(m, v)));
        const [x1, x2] = [lim(drag.from.x, img.naturalWidth), lim(p.x, img.naturalWidth)], [y1, y2] = [lim(drag.from.y, img.naturalHeight), lim(p.y, img.naturalHeight)];
        if (Math.abs(x2 - x1) > 3 && Math.abs(y2 - y1) > 3) cropping = { x: Math.min(x1, x2), y: Math.min(y1, y2), w: Math.abs(x2 - x1), h: Math.abs(y2 - y1) };
      } else if (tool === 'select') {
        doc = clone(drag.before);
        move(doc.items[picked], p.x - drag.from.x, p.y - drag.from.y);
        drag.moved = true;
      } else if (live.points) live.points.push([p.x, p.y]);
      else {
        live.x2 = p.x; live.y2 = p.y;
        if (e.shiftKey) { // squares, circles and 45 degree lines
          const [dx, dy] = [p.x - live.x1, p.y - live.y1];
          if (['line', 'arrow'].includes(live.type)) { const a = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * Math.PI / 4, l = Math.hypot(dx, dy); live.x2 = live.x1 + Math.cos(a) * l; live.y2 = live.y1 + Math.sin(a) * l; }
          else { const m = Math.max(Math.abs(dx), Math.abs(dy)); live.x2 = live.x1 + Math.sign(dx) * m; live.y2 = live.y1 + Math.sign(dy) * m; }
        }
      }
      draw();
    });
    const up = () => {
      if (!drag) return;
      const d = drag, i = live;
      drag = null; live = null;
      if (d.moved) { past.push(d.before); future = []; update(); }
      else if (i && (i.points || Math.hypot(i.x2 - i.x1, i.y2 - i.y1) > 3)) commit((x) => x.items.push(i));
      else if (i) draw();
    };
    canvas.addEventListener('pointerup', up);
    canvas.addEventListener('pointercancel', up);
    stage.addEventListener('wheel', (e) => { if (e.ctrlKey) { e.preventDefault(); setZoom(scale() * (e.deltaY < 0 ? 1.15 : 1 / 1.15), e); } }, { passive: false });

    /* keeps the point under the mouse where it is */
    function setZoom(z, e) {
      endText();
      const r = canvas.getBoundingClientRect(), s = stage.getBoundingClientRect();
      const x = e?.clientX ?? s.left + s.width / 2, y = e?.clientY ?? s.top + s.height / 2;
      const [fx, fy] = [(x - r.left) / r.width, (y - r.top) / r.height];
      zoom = z && Math.max(0.05, Math.min(8, z));
      draw();
      const n = canvas.getBoundingClientRect();
      stage.scrollLeft += n.left + fx * n.width - x;
      stage.scrollTop += n.top + fy * n.height - y;
    }
    foot.append(h('span', { class: 'muted num dim' }), h('span', { class: 'fill' }),
      btn({ icon: 'minus', tip: t('edit.zoom_out'), key: 'Ctrl+-', kind: 'small ghost', onclick: () => setZoom(scale() / 1.25) }),
      h('button', { type: 'button', class: 'btn small ghost num zoom', 'data-tip': t('edit.zoom_full'), 'data-key': 'Ctrl+1', onclick: () => setZoom(1) }),
      btn({ icon: 'plus', tip: t('edit.zoom_in'), key: 'Ctrl++', kind: 'small ghost', onclick: () => setZoom(scale() * 1.25) }),
      btn({ label: t('edit.fit'), kind: 'small ghost', key: 'Ctrl+0', tip: t('edit.fit'), onclick: () => setZoom(0) }));
    foot.querySelector('.zoom').removeAttribute('data-key'); // Ctrl+1 is the first page

    function update() {
      for (const [id, b] of Object.entries(toolBtns)) b.setAttribute('aria-pressed', id === tool);
      undo.disabled = !past.length; redo.disabled = !future.length;
      saveBtn.disabled = !dirty();
      foot.querySelector('.dim').textContent = `${number(doc.out.w)} × ${number(doc.out.h)} px${dirty() ? `  ·  ${t('edit.changed')}` : ''}`;
      options();
      draw();
    }
    page.update = update;

    page.key = (e, typing) => {
      if (typing) return;
      const c = e.ctrlKey && !e.altKey;
      const run = c ? { KeyZ: () => (e.shiftKey ? step(future, past) : step(past, future)), KeyY: () => step(future, past), KeyS: () => write(e.shiftKey), KeyC: copy, Digit0: () => setZoom(0), Equal: () => setZoom(scale() * 1.25), NumpadAdd: () => setZoom(scale() * 1.25), Minus: () => setZoom(scale() / 1.25), NumpadSubtract: () => setZoom(scale() / 1.25) }[e.code]
        : { Delete: removeItem, Backspace: removeItem, Enter: cropping && !e.target.closest('button') && applyCrop, Escape: () => (cropping ? setTool('select') : picked >= 0 ? (picked = -1, options(), draw()) : close()) }[e.key];
      if (run) { e.preventDefault(); return run(); }
      if (c || e.altKey) return;
      if (e.code === 'Space' && !e.target.closest('button')) { e.preventDefault(); space = true; stage.classList.add('pan'); canvas.style.cursor = ''; return; }
      const next = TOOLS.find((x) => x && x[2] === e.key.toUpperCase());
      if (next) setTool(next[0]);
    };
    const release = (e) => { if (e.code === 'Space') { space = false; stage.classList.remove('pan'); if (stage.isConnected) draw(); } };
    addEventListener('keyup', release);
    const watch = new ResizeObserver(() => { if (stage.isConnected) { if (!zoom) draw(); } else { watch.disconnect(); removeEventListener('keyup', release); } });
    page.endText = endText;

    if (tool === 'crop') tool = 'select';
    el.replaceChildren(head, bar, opts, stage, foot);
    update();
    watch.observe(stage);
  }

  async function write(copyFile, button) {
    page.endText?.();
    if (button) button.disabled = true;
    try {
      const at = JSON.stringify(doc);
      // header values are ASCII
      const ascii = JSON.stringify(file.path).replace(/[\u007f-\uffff]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`);
      const out = await invoke('save_image', await output(), { headers: { 'x-path': ascii, 'x-copy': copyFile ? '1' : '0' } });
      saved = at;
      toast(copyFile ? t('edit.saved_copy', out.split('\\').pop()) : t('done.saved'));
      page.update?.();
      return true;
    } catch (e) {
      toast(e, 'err');
      page.update?.();
      return false;
    }
  }
  async function copy(cmd = 'copy_image_data', done = 'done.copied') {
    page.endText?.();
    try { await invoke(cmd, await output()); toast(t(done)); } catch (e) { toast(e, 'err'); }
  }
  return page;
}
