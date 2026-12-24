/* Shared by every page: calls to the app, texts, icons and the small components. */
const T = window.__TAURI__;
export const invoke = (cmd, args, opt) => T.core.invoke(cmd, args, opt);
export const here = () => T.webviewWindow.getCurrentWebviewWindow();
export const src = (it) => `${T.core.convertFileSrc(it.path)}?v=${it.time ?? 0}`; // a new time after an edit skips the cache

/* ---- texts ---- */
let texts = {};
export let lang = 'en';
export async function loadLang(l) {
  texts = await (await fetch(`/lang/${l}.json`)).json();
  lang = l;
  document.documentElement.lang = l;
}
export const t = (key, x) => (texts[key] ?? key).replace('{x}', x ?? '');
const fmt = (make) => { const seen = {}; return () => (seen[lang] ??= make(lang)); };
const num = fmt((l) => new Intl.NumberFormat(l, { maximumFractionDigits: 1 }));
const clock = fmt((l) => new Intl.DateTimeFormat(l, { hour: '2-digit', minute: '2-digit' }));
const short = fmt((l) => new Intl.DateTimeFormat(l, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }));
const full = fmt((l) => new Intl.DateTimeFormat(l, { dateStyle: 'medium', timeStyle: 'short' }));
export const number = (n) => num().format(n);
export const longDate = (ms) => full().format(ms);
export const today = () => new Date().setHours(0, 0, 0, 0);
export const when = (ms) => (ms >= today() ? t('time.today', clock().format(ms)) : new Date(ms).getFullYear() === new Date().getFullYear() ? short().format(ms) : longDate(ms));
export function size(b) {
  const i = b >= 2 ** 30 ? 3 : b >= 2 ** 20 ? 2 : 1;
  return `${number(b / 1024 ** i)} ${['', 'KB', 'MB', 'GB'][i]}`;
}
export function duration(s) {
  s = Math.floor(s);
  const two = (n) => String(n).padStart(2, '0');
  return `${s >= 3600 ? `${Math.floor(s / 3600)}:` : ''}${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
}
export const ext = (it) => it.name.split('.').pop().toUpperCase();

/* ---- elements ---- */
export function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props ?? {})) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = v;
    else if (k === 'value' || k === 'checked' || k === 'muted') el[k] = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  el.append(...kids.flat(9).filter((k) => k != null && k !== false));
  return el;
}
/* Outline icons on a 24 px grid, one stroke width (shapes after Lucide, ISC licence). */
const ICONS = {
  home: '<path d="M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-7H9v7H4a1 1 0 0 1-1-1z"/>',
  image: '<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21"/>',
  video: '<path d="m16 13 5.2 3.5a.5.5 0 0 0 .8-.4V7.9a.5.5 0 0 0-.8-.4L16 11"/><rect x="2" y="6" width="14" height="12" rx="2"/>',
  pen: '<path d="M17 3a2.8 2.8 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5z"/><path d="m15 5 4 4"/>',
  sliders: '<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M2 14h4M10 8h4M18 16h4"/>',
  help: '<circle cx="12" cy="12" r="10"/><path d="M9.1 9a3 3 0 0 1 5.8 1c0 2-3 3-3 3M12 17h.01"/>',
  region: '<path d="M5 3a2 2 0 0 0-2 2M19 3a2 2 0 0 1 2 2M21 19a2 2 0 0 1-2 2M5 21a2 2 0 0 1-2-2M9 3h1M9 21h1M14 3h1M14 21h1M3 9v1M21 9v1M3 14v1M21 14v1"/>',
  window: '<rect x="2" y="4" width="20" height="16" rx="2"/><path d="M2 9h20M6 6.5h.01M9 6.5h.01"/>',
  monitor: '<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8M12 17v4"/>',
  full: '<path d="M8 3H5a2 2 0 0 0-2 2v3M21 8V5a2 2 0 0 0-2-2h-3M3 16v3a2 2 0 0 0 2 2h3M16 21h3a2 2 0 0 0 2-2v-3"/>',
  ocr: '<path d="M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3M8 9h8M12 9v7"/>',
  scroll: '<path d="M12 3v18M8 17l4 4 4-4M4 3h16"/>',
  camera: '<path d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3z"/><circle cx="12" cy="13" r="3"/>',
  micoff: '<path d="m2 2 20 20M15 9.3V5a3 3 0 0 0-5.7-1.3M9 9v3a3 3 0 0 0 5.1 2.1M19 10v2a7 7 0 0 1-.6 2.8M5 10v2a7 7 0 0 0 12 5M12 19v3"/>',
  mic: '<path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z"/><path d="M19 10v2a7 7 0 0 1-14 0v-2M12 19v3"/>',
  speaker: '<path d="M11 5 6 9H2v6h4l5 4zM15.5 8.5a5 5 0 0 1 0 7M19 5a10 10 0 0 1 0 14"/>',
  webcam: '<circle cx="12" cy="10" r="8"/><circle cx="12" cy="10" r="3"/><path d="M7 22h10M12 18v4"/>',
  click: '<path d="m9 9 5 12 1.8-5.2L21 14zM7.2 2.2 8 5.1M5.1 8l-2.9-.8M14 4.1 12 6M6 12l-1.900 2"/>',
  search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
  grid: '<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/>',
  list: '<path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"/>',
  folder: '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.900a2 2 0 0 1-1.700-.9l-.8-1.200A2 2 0 0 0 7.900 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2z"/>',
  copy: '<rect x="8" y="8" width="14" height="14" rx="2"/><path d="M4 16a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2"/>',
  link: '<path d="M10 13a5 5 0 0 0 7.500.500l3-3a5 5 0 0 0-7-7l-1.700 1.700M14 11a5 5 0 0 0-7.500-.500l-3 3a5 5 0 0 0 7 7l1.700-1.700"/>',
  unlink: '<path d="m18.800 12.200 1.700-1.700a5 5 0 0 0-7-7l-1.700 1.700M5.200 11.800l-1.700 1.700a5 5 0 0 0 7 7l1.700-1.700M8 2v3M2 8h3M16 19v3M19 16h3"/>',
  save: '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3"/>',
  share: '<path d="M4 12v8a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-8M16 6l-4-4-4 4M12 2v13"/>',
  trash: '<path d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2M10 11v6M14 11v6"/>',
  play: '<path d="M6 3.500v17l14-8.500z"/>',
  pause: '<rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/>',
  stop: '<rect x="5" y="5" width="14" height="14" rx="2"/>',
  text: '<path d="M4 7V4h16v3M9 20h6M12 4v16"/>',
  rename: '<path d="M5 4h1a3 3 0 0 1 3 3 3 3 0 0 1 3-3h1M13 20h-1a3 3 0 0 1-3-3 3 3 0 0 1-3 3H5M9 7v10M5 16H4a2 2 0 0 1-2-2v-4a2 2 0 0 1 2-2h1M13 8h7a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2h-7"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  x: '<path d="M18 6 6 18M6 6l12 12"/>',
  alert: '<path d="m21.700 18-8-14a2 2 0 0 0-3.500 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.700-3M12 9v4M12 17h.01"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4M12 8h.01"/>',
  chevron: '<path d="m9 18 6-6-6-6"/>',
  cursor: '<path d="m4 4 7.100 17 2.500-7.400L21 11.100z"/>',
  crop: '<path d="M6 2v14a2 2 0 0 0 2 2h14M18 22V8a2 2 0 0 0-2-2H2"/>',
  cut: '<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M20 4 8.100 15.900M14.500 14.500 20 20M8.100 8.100 12 12"/>',
  resize: '<path d="M21 3 3 21M21 3h-6M21 3v6M3 21h6M3 21v-6"/>',
  arrow: '<path d="M5 19 19 5M9 5h10v10"/>',
  line: '<path d="M5 19 19 5"/>',
  rect: '<rect x="3" y="5" width="18" height="14" rx="1"/>',
  ellipse: '<ellipse cx="12" cy="12" rx="10" ry="7"/>',
  draw: '<path d="M3 17c3-9 6-12 8-11s-3 9-1 10 4-6 6-5 0 5 5 4"/>',
  blur: '<path d="M12 3s7 6.500 7 11.500a7 7 0 0 1-14 0C5 9.500 12 3 12 3z"/>',
  pixel: '<rect x="3" y="3" width="18" height="18" rx="1"/><path d="M3 9h18M3 15h18M9 3v18M15 3v18"/>',
  mark: '<path d="m9 11-6 6v3h9l3-3M22 12l-4.600 4.600a2 2 0 0 1-2.800 0l-5.200-5.200a2 2 0 0 1 0-2.800L14 4"/>',
  number: '<circle cx="12" cy="12" r="9"/><path d="M10.500 9.500 12.500 8v8"/>',
  undo: '<path d="M3 7v6h6"/><path d="M21 17a9 9 0 0 0-15-6.700L3 13"/>',
  redo: '<path d="M21 7v6h-6"/><path d="M3 17a9 9 0 0 1 15-6.700L21 13"/>',
  back: '<path d="M19 12H5M12 19l-7-7 7-7"/>',
  minus: '<path d="M5 12h14"/>',
  plus: '<path d="M5 12h14M12 5v14"/>',
  spin: '<path d="M21 12a9 9 0 1 1-6.200-8.600"/>',
};
function svg(viewBox, body, cls) {
  const el = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  el.setAttribute('viewBox', viewBox);
  el.setAttribute('aria-hidden', 'true');
  if (cls) el.setAttribute('class', cls);
  el.innerHTML = body;
  return el;
}
export const icon = (name) => svg('0 0 24 24', ICONS[name], 'icon');
/* The mark: four shutter blades around an opening, one of them moving. */
export const logo = () => svg('40 40 176 176', '<g fill="currentColor"><path opacity=".5" d="M40 40h104v48H40z"/><path d="M168 40h48v104h-48zM112 168h104v48H112zM40 112h48v104H40z"/></g>');

/* "Ctrl+Alt+S" as keys */
export function keys(combo) {
  const names = { Super: 'Win', Delete: 'Del', Escape: 'Esc' };
  return h('kbd', null, combo.split('+').map((k) => h('i', null, names[k] ?? k)));
}

export function btn({ label, icon: ic, kind = '', tip, key, onclick, ...rest }) {
  return h('button', { type: 'button', class: `btn ${kind}${label ? '' : ' square'}`, 'aria-label': label ? null : tip, 'data-tip': tip, 'data-key': key, onclick, ...rest }, ic && icon(ic), label);
}
/* Runs `work` with the button locked; errors become a toast. */
export function busy(button, work) {
  return async () => {
    if (button.disabled) return;
    button.disabled = true;
    try { await work(); } catch (e) { toast(e, 'err'); }
    button.disabled = false;
  };
}
export function select(options, value, onchange, props) {
  const el = h('select', { ...props, onchange: () => onchange(el.value) }, options.map(([v, label]) => h('option', { value: v }, label)));
  el.value = String(value);
  return el;
}
export const toggle = (on, onchange, label) => h('input', { type: 'checkbox', role: 'switch', class: 'switch', checked: on, 'aria-label': label, onchange: (e) => onchange(e.target.checked) });
/* One choice out of a few: one tab stop, arrow keys move it. `items` are [value, label, icon]. */
export function choice(items, value, onchange, { cls = 'seg', item = '', label, only } = {}) {
  const root = h('div', { class: cls, role: 'radiogroup', 'aria-label': label });
  const all = items.map(([v, text, ic]) => h('button', { type: 'button', role: 'radio', class: item, 'aria-label': only ? text : null, 'data-tip': only ? text : null, onclick: () => pick(v, true) }, ic && icon(ic), !only && h('span', { class: 'ell' }, text)));
  function pick(v, tell) {
    all.forEach((b, i) => {
      const on = items[i][0] === v;
      b.setAttribute('aria-checked', on);
      b.tabIndex = on ? 0 : -1;
    });
    if (tell) onchange(v);
  }
  root.addEventListener('keydown', (e) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    e.stopPropagation();
    const next = all[(all.indexOf(document.activeElement) + step + all.length) % all.length];
    next.focus();
    next.click();
  });
  pick(value);
  root.append(...all);
  return root;
}
export const empty = (ic, title, text, action) => h('div', { class: 'empty' }, icon(ic), h('b', null, title), text && h('p', null, text), action);
export const loading = () => h('div', { class: 'loading', role: 'status', 'aria-label': t('ui.loading') }, icon('spin'));

/* ---- floating things ---- */
const toasts = h('div', { class: 'toasts', 'aria-live': 'polite' });
export function toast(text, kind = 'ok') {
  const el = h('div', { class: `toast ${kind}`, role: kind === 'err' ? 'alert' : 'status' }, icon(kind === 'err' ? 'alert' : 'check'), String(text));
  while (toasts.children.length > 2) toasts.firstChild.remove();
  toasts.append(el);
  setTimeout(() => el.remove(), kind === 'err' ? 8000 : 2600);
}

let closeMenu = null;
/* items: {label, icon, key, danger, run} or null for a line */
export function menu(x, y, items) {
  closeMenu?.();
  const back = document.activeElement;
  const el = h('div', { class: 'menu', role: 'menu' }, items.map((i) => (i ? h('button', { type: 'button', role: 'menuitem', class: i.danger ? 'danger' : '', onclick: () => { closeMenu(); i.run(); } }, icon(i.icon), h('span', null, i.label), i.key && keys(i.key)) : h('hr'))));
  document.body.append(el);
  el.style.left = `${Math.min(x, innerWidth - el.offsetWidth - 8)}px`;
  el.style.top = `${Math.min(y, innerHeight - el.offsetHeight - 8)}px`;
  const out = (e) => { if (!el.contains(e.target)) closeMenu(); };
  closeMenu = () => {
    el.remove();
    removeEventListener('pointerdown', out, true);
    removeEventListener('blur', closeMenu);
    closeMenu = null;
    back?.focus?.();
  };
  addEventListener('pointerdown', out, true);
  addEventListener('blur', closeMenu);
  const all = [...el.querySelectorAll('button')];
  all[0].focus();
  el.addEventListener('keydown', (e) => {
    e.stopPropagation();
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) { e.preventDefault(); all[(all.indexOf(document.activeElement) + step + all.length) % all.length].focus(); }
    else if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); closeMenu(); }
  });
}

/* Resolves to the text (with `input`), true, or the value of `extra`; null when closed. */
export function dialog({ title, text, input, ok, danger, extra }) {
  return new Promise((done) => {
    const field = input != null && h('input', { type: 'text', value: input, spellcheck: 'false', 'aria-label': title });
    const el = h('dialog', { 'aria-label': title }, h('form', { method: 'dialog', onsubmit: (e) => { e.preventDefault(); finish(field ? field.value.trim() || null : true); } },
      h('h2', null, title), text && h('p', null, text), field,
      h('div', { class: 'row' },
        btn({ label: t('ui.cancel'), kind: 'ghost', onclick: () => finish(null) }),
        extra && btn({ label: extra, onclick: () => finish('extra') }),
        h('button', { class: `btn ${danger ? 'danger' : 'primary'}`, type: 'submit' }, ok))));
    const finish = (v) => { el.remove(); done(v); };
    el.addEventListener('close', () => finish(null));
    el.addEventListener('keydown', (e) => e.stopPropagation());
    document.body.append(el);
    el.showModal();
    if (field) { field.focus(); field.select(); } else el.querySelector('[type=submit]').focus();
  });
}

/* Tooltips for everything with data-tip, after a short rest of the mouse or on keyboard focus. */
export function setup() {
  document.body.append(toasts);
  let tip = null, wait = 0;
  const hide = () => { clearTimeout(wait); tip?.remove(); tip = null; };
  const show = (el) => {
    hide();
    if (!el.isConnected) return;
    tip = h('div', { class: 'tip', role: 'tooltip' }, el.dataset.tip, el.dataset.key && keys(el.dataset.key));
    document.body.append(tip);
    const r = el.getBoundingClientRect();
    const below = r.bottom + 6 + tip.offsetHeight < innerHeight;
    tip.style.left = `${Math.max(6, Math.min(r.left + r.width / 2 - tip.offsetWidth / 2, innerWidth - tip.offsetWidth - 6))}px`;
    tip.style.top = `${below ? r.bottom + 6 : r.top - tip.offsetHeight - 6}px`;
  };
  document.addEventListener('mouseover', (e) => {
    const el = e.target.closest?.('[data-tip]');
    hide();
    if (el) wait = setTimeout(show, 450, el);
  });
  document.addEventListener('focusin', (e) => { if (e.target.matches?.('[data-tip]:focus-visible')) show(e.target); });
  for (const ev of ['focusout', 'pointerdown', 'scroll']) document.addEventListener(ev, hide, true);
}

/* ---- state shared by the pages ---- */
export const app = { cfg: null, lib: null, error: null, go: null, back: null, edit: null, update: { step: '' }, onUpdate: null };
/* Changes settings right away. Returns false (and says why) when the app refuses. */
export async function save(patch) {
  try {
    const bad = await invoke('save_settings', { settings: { ...app.cfg.settings, ...patch } });
    app.cfg = await invoke('get_settings');
    bad.forEach((b) => toast(b, 'err'));
    return true;
  } catch (e) {
    toast(e, 'err');
    return false;
  }
}
export const prefs = {
  get: (k, d) => localStorage.getItem(k) ?? d,
  set: (k, v) => localStorage.setItem(k, v),
};
