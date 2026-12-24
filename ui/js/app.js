/* Window frame, navigation, the running recording, and the keys that work everywhere. */
import { app, btn, duration, h, here, icon, invoke, loadLang, logo, prefs, setup, t, toast } from './core.js';
import { dashboard } from './dashboard.js';
import { act } from './files.js';
import { library } from './library.js';
import { editor } from './editor.js';
import { settings } from './settings.js';
import { help } from './help.js';

const PAGES = [
  ['home', 'home', dashboard],
  ['captures', 'image', () => library(false)],
  ['recordings', 'video', () => library(true)],
  ['editor', 'pen', editor],
  ['settings', 'sliders', settings],
  ['help', 'help', help],
];
let name = 'home';
let page = null;
let root = null; // <main>
const nav = {};

app.go = (to, arg) => {
  if (!root) return;
  if (to !== name) app.back = name;
  name = to;
  for (const [id] of PAGES) nav[id].toggleAttribute('aria-current', id === to);
  nav[to].setAttribute('aria-current', 'page');
  page = PAGES.find(([id]) => id === to)[2](arg);
  root.replaceChildren(page.el);
};
app.edit = (path) => app.go('editor', path);

let sig = '';
export async function reload() {
  try {
    const lib = await invoke('library');
    const now = JSON.stringify(lib.items);
    app.lib = lib;
    app.error = null;
    if (now === sig) return; // same files: keep selection, scroll position and players
    sig = now;
  } catch (e) {
    app.error = String(e);
    app.lib = { items: [], free: null };
    sig = '';
  }
  page?.refresh?.();
}
app.reload = reload;

/* ---- a running recording ---- */
const live = h('div', { class: 'live', hidden: true, role: 'region' });
let status = null, at = 0, timer = 0;
async function sync() {
  const st = await invoke('capture_status').catch(() => null);
  at = performance.now();
  clearTimeout(timer);
  const same = status && st && status.paused === st.paused;
  status = st;
  live.hidden = !st;
  if (!st) return live.replaceChildren();
  if (!same || !live.children.length) {
    live.setAttribute('aria-label', t('rec.on'));
    live.classList.toggle('paused', st.paused);
    const src = [['mic', 'mic', 'rec.mic'], ['system', 'speaker', 'rec.system'], ['webcam', 'webcam', 'rec.webcam']].filter(([k]) => st[k]);
    live.replaceChildren(
      h('div', { class: 'rec' }, h('i', { class: 'dot' }), t(st.paused ? 'rec.paused' : 'rec.on')),
      h('span', { class: 'num time', role: 'timer' }),
      h('div', { class: 'src' }, src.map(([, ic, key]) => h('span', { 'data-tip': t(key), 'aria-label': t(key), role: 'img' }, icon(ic)))),
      btn({ label: t(st.paused ? 'rec.resume' : 'rec.pause'), icon: st.paused ? 'play' : 'pause', kind: 'small', onclick: () => invoke('capture_pause').then(() => setTimeout(sync, 700)) }),
      btn({ label: t('rec.stop'), icon: 'stop', kind: 'small primary', onclick: () => invoke('capture_stop') }),
    );
  }
  tick();
  timer = setTimeout(sync, 2000);
}
function tick() {
  const el = live.querySelector('.time');
  if (el && status) el.textContent = duration(status.secs + (status.paused ? 0 : (performance.now() - at) / 1000));
}
setInterval(tick, 500);

/* ---- a new version ---- */
const fresh = h('button', { type: 'button', class: 'fresh', hidden: true, onclick: () => invoke('update_install').catch((e) => toast(e, 'err')) });
function update(u) {
  app.update = u;
  fresh.hidden = u.step !== 'ready';
  fresh.replaceChildren(icon('save'), h('span', null, t('setup.go_update')));
  fresh.dataset.tip = `${t('update.ready', u.version)}. ${t('update.install')}`;
  fresh.setAttribute('aria-label', t('update.install'));
  app.onUpdate?.(u);
}

/* ---- frame ---- */
function shell() {
  const win = here();
  const glyph = (d) => { const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); s.setAttribute('viewBox', '0 0 10 10'); s.setAttribute('aria-hidden', 'true'); s.innerHTML = `<path d="${d}"/>`; return s; };
  const wc = (key, d, run, cls) => h('button', { type: 'button', class: cls, 'aria-label': t(key), 'data-tip': t(key), onclick: run }, glyph(d));
  const big = wc('win.max', 'M.5.5h9v9h-9z', () => win.toggleMaximize());
  const fit = async () => {
    const on = await win.isMaximized();
    big.replaceChildren(glyph(on ? 'M2.5 2.5v-2h7v7h-2M.5 2.5h7v7h-7z' : 'M.5.5h9v9h-9z'));
    big.dataset.tip = t(on ? 'win.restore' : 'win.max');
    big.setAttribute('aria-label', big.dataset.tip);
  };
  fit();
  shell.unsize?.();
  win.onResized(fit).then((un) => { shell.unsize = un; });
  const items = PAGES.map(([id, ic], i) => (nav[id] = h('button', { type: 'button', 'aria-label': t(`nav.${id}`), 'data-tip': t(`nav.${id}`), 'data-key': `Ctrl+${i + 1}`, onclick: () => app.go(id) }, icon(ic), h('span', null, t(`nav.${id}`)))));
  root = h('main');
  document.querySelectorAll('body>header,body>.live,body>main').forEach((e) => e.remove());
  document.body.prepend(
    h('header', { class: 'bar', 'data-tauri-drag-region': true },
      h('div', { class: 'brand' }, logo(), h('span', null, 'Shutter')),
      h('nav', { 'aria-label': t('nav.label') }, items),
      h('div', { class: 'gap', 'data-tauri-drag-region': true }),
      fresh,
      h('div', { class: 'wc' }, wc('win.min', 'M0 5.5h10', () => win.minimize()), big, wc('win.close', 'm.5.5 9 9M9.5.5l-9 9', () => win.close(), 'close'))),
    live, root);
}

export function look() {
  document.body.classList.toggle('calm', prefs.get('calm') === '1');
  document.body.classList.toggle('nohints', prefs.get('hints') === '0');
}

addEventListener('keydown', (e) => {
  if (document.querySelector('dialog[open]')) return;
  const typing = e.target.matches('input:not([type=checkbox],[type=range]),textarea,select,.keybox');
  if (e.ctrlKey && !e.altKey && e.key >= '1' && e.key <= String(PAGES.length)) { e.preventDefault(); return app.go(PAGES[e.key - 1][0]); }
  if (e.ctrlKey && !e.altKey && e.code === 'KeyN') { e.preventDefault(); return void start(e.shiftKey); }
  // reload, print and the browser's find have no place in an app
  if (e.key === 'F5' || (e.ctrlKey && ['KeyR', 'KeyP', 'KeyG', 'KeyJ', 'KeyU'].includes(e.code))) return e.preventDefault();
  if (e.ctrlKey && e.code === 'KeyF') e.preventDefault();
  page?.key?.(e, typing);
});
addEventListener('contextmenu', (e) => { if (!e.target.matches('input,textarea')) e.preventDefault(); });
addEventListener('focus', () => { reload(); sync(); });
export const start = (video, kind = '') => invoke('new_capture', { video, kind }).catch((e) => toast(e, 'err'));
app.start = start;

async function boot() {
  app.cfg = await invoke('get_settings');
  await loadLang(app.cfg.lang);
  look();
  app.update = await invoke('update_state');
  shell();
  update(app.update);
  setup();
  app.go('home');
  reload();
  sync();
  const win = here();
  win.listen('changed', () => { reload(); sync(); });
  win.listen('update', (e) => update(e.payload));
  win.listen('edit', ({ payload: path }) => (/\.(mp4|webm)$/i.test(path) ? act.trim({ path, time: Date.now() }) : app.edit(path)));
  win.listen('settings', async () => {
    const old = app.cfg.lang;
    app.cfg = await invoke('get_settings');
    if (app.cfg.lang === old) return;
    await loadLang(app.cfg.lang);
    shell();
    update(app.update);
    status = null;
    sync();
    app.go(name);
  });
}
boot().catch((e) => { document.body.textContent = String(e); });
