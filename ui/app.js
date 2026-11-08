'use strict';
/* Main window: pick Ekran görüntüsü / Video, a delay, press Yeni; below, the latest captures. */
const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
const store = {
  get: (k, d) => { try { return localStorage.getItem(k) ?? d; } catch { return d; } },
  set: (k, v) => { try { localStorage.setItem(k, v); } catch { /* private window */ } },
};
let video = store.get('mode', 'shot') === 'video';

function mode(v) {
  video = v;
  store.set('mode', v ? 'video' : 'shot');
  $('m-shot').setAttribute('aria-checked', String(!v));
  $('m-video').setAttribute('aria-checked', String(v));
}
$('m-shot').onclick = () => mode(false);
$('m-video').onclick = () => mode(true);
let delay = Number(store.get('delay', '0'));
function setDelay(v) {
  delay = v;
  store.set('delay', String(v));
  for (const c of document.querySelectorAll('#delay .chip')) c.setAttribute('aria-checked', String(Number(c.dataset.v) === v));
}
for (const c of document.querySelectorAll('#delay .chip')) c.onclick = () => setDelay(Number(c.dataset.v));
setDelay(delay);
let turn = 0; // the logo's blades quarter-turn on every capture: the same shape, the accent blade moves on
$('new').onclick = () => {
  turn += 90;
  $('new').querySelector('.blades').style.transform = `rotate(${turn}deg)`;
  invoke('new_capture', { video, delay }).catch(() => {});
};
$('folder').onclick = () => invoke('open_dir', { video }).catch(() => {});
mode(video);

const ICON = {
  shot: '<svg viewBox="0 0 20 20"><rect x="3" y="4" width="14" height="12" rx="2"/><circle cx="7.5" cy="8.5" r="1.3"/><path d="m4 15 4.2-4 3 2.6 2.3-2 3.5 3.4"/></svg>',
  video: '<svg viewBox="0 0 20 20"><rect x="2.5" y="5" width="10.5" height="10" rx="2"/><path d="m13 9 4.5-2.5v7L13 11"/></svg>',
  folder: '<svg viewBox="0 0 20 20"><path d="M2.5 6A1.5 1.5 0 0 1 4 4.5h3.2l1.6 1.8H16A1.5 1.5 0 0 1 17.5 7.8v6.7A1.5 1.5 0 0 1 16 16H4a1.5 1.5 0 0 1-1.5-1.5z"/></svg>',
  trash: '<svg viewBox="0 0 20 20"><path d="M4 6h12M8 6V4h4v2M5.5 6l.7 10h7.6l.7-10M8.5 9v4.5M11.5 9v4.5"/></svg>',
  check: '<svg viewBox="0 0 20 20"><path d="m4.5 10.5 3.6 3.6 7.4-8"/></svg>',
};
// a picture shows itself; a video shows its first frame; the icon stays until it has loaded
function thumb(box, it) {
  const url = window.__TAURI__.core.convertFileSrc(it.path);
  const el = document.createElement(it.video ? 'video' : 'img');
  if (it.video) { el.muted = true; el.preload = 'metadata'; el.src = `${url}#t=0.1`; el.onloadeddata = () => show(); }
  else { el.decoding = 'async'; el.src = url; el.onload = () => show(); }
  const show = () => { box.querySelector('svg')?.remove(); box.prepend(el); };
}
function ago(s) {
  if (s < 60) return 'az önce';
  if (s < 3600) return `${Math.floor(s / 60)} dk önce`;
  if (s < 86400) return `${Math.floor(s / 3600)} sa önce`;
  return `${Math.floor(s / 86400)} gün önce`;
}
function size(b) {
  return b >= 1 << 20 ? `${(b / (1 << 20)).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`;
}
let first = true; // the tiles rise only on the first paint, not on every refocus
async function refresh() {
  let items = [];
  try { items = await invoke('recent'); } catch { /* backend not ready */ }
  $('empty').hidden = items.length > 0;
  $('count').textContent = items.length ? String(items.length).padStart(2, '0') : '';
  const ul = $('list');
  ul.classList.toggle('in', first && items.length > 0);
  first = false;
  ul.textContent = '';
  items.forEach((it, i) => {
    const li = document.createElement('li');
    li.className = 'tile';
    li.tabIndex = 0;
    li.style.setProperty('--i', Math.min(i, 12));
    li.innerHTML = `<div class="th">${ICON[it.video ? 'video' : 'shot']}<span class="tag"></span><div class="acts"><button type="button" class="rv rev" aria-label="Klasörde göster" title="Klasörde göster">${ICON.folder}</button><button type="button" class="rv del" aria-label="Sil" title="Sil">${ICON.trash}</button></div></div><div><div class="nm"></div><div class="sub"></div></div>`;
    thumb(li.querySelector('.th'), it);
    li.querySelector('.tag').textContent = it.name.split('.').pop().toUpperCase();
    li.querySelector('.nm').textContent = it.name;
    li.querySelector('.sub').textContent = `${ago(it.age)} · ${size(it.bytes)}`;
    const open = () => invoke('open_path', { path: it.path }).catch(() => {});
    li.onclick = open;
    li.onkeydown = (e) => { if (e.key === 'Enter') open(); };
    li.querySelector('.rev').onclick = (e) => { e.stopPropagation(); invoke('reveal', { path: it.path }).catch(() => {}); };
    const del = li.querySelector('.del');
    let armed = 0;
    del.onclick = async (e) => {
      e.stopPropagation();
      if (!armed) { // second click within 3 s confirms
        del.innerHTML = ICON.check;
        del.title = del.ariaLabel = 'Emin misin?';
        del.classList.add('armed');
        armed = setTimeout(() => { armed = 0; del.innerHTML = ICON.trash; del.title = del.ariaLabel = 'Sil'; del.classList.remove('armed'); }, 3000);
        return;
      }
      clearTimeout(armed);
      try { await invoke('delete_path', { path: it.path }); } catch { /* shown again by the refresh */ }
      refresh();
    };
    ul.append(li);
  });
}
refresh();
// the window comes back after a capture: reload the list then
addEventListener('focus', refresh);
document.addEventListener('visibilitychange', () => { if (!document.hidden) refresh(); });
addEventListener('keydown', (e) => { if (e.key === 'n' && e.ctrlKey) $('new').click(); });

/* ---- settings ---- */
let cfg = null; // what the backend has
let defaults = { shot: '', video: '' };
const view = (set) => {
  $('v-main').hidden = set;
  $('v-set').hidden = !set;
  $('foot').hidden = set;
  $('gear').hidden = set;
};
function foot() {
  for (const [id, k] of [['f-shot', 'shot_key'], ['f-video', 'video_key']]) {
    $(id).hidden = !cfg[k];
    $(id).querySelector('kbd').textContent = cfg[k];
  }
  for (const [id, k] of [['k-shot', 'shot_key'], ['k-video', 'video_key']]) {
    $(id).hidden = !cfg[k];
    $(id).textContent = cfg[k];
  }
}
function msg(t, err) {
  $('msg').textContent = t;
  $('msg').className = err ? 'err' : '';
}
function fill() {
  $('shot-dir').value = cfg.shot_dir || defaults.shot;
  $('shot-name').value = cfg.shot_name;
  $('shot-fmt').value = cfg.shot_format;
  $('jpg-q').value = cfg.jpg_quality;
  $('video-dir').value = cfg.video_dir || defaults.video;
  $('video-name').value = cfg.video_name;
  $('vq').value = cfg.video_quality;
  $('fps').value = String(cfg.fps);
  $('max').value = cfg.max_minutes;
  $('cursor').checked = cfg.cursor;
  $('copy').checked = cfg.copy_shot;
  $('notify').checked = cfg.notify;
  $('key-shot').value = cfg.shot_key;
  $('key-video').value = cfg.video_key;
  msg('');
  sync();
}
function sync() {
  const jpg = $('shot-fmt').value === 'jpg';
  $('jpg-row').hidden = !jpg;
  $('jpg-out').textContent = $('jpg-q').value;
  preview('shot', jpg ? 'jpg' : 'png');
  preview('video', 'mp4');
}
async function preview(k, ext) {
  try { $(`${k}-prev`).textContent = 'Örnek: ' + await invoke('preview_name', { template: $(`${k}-name`).value, ext }); } catch { /* ignore */ }
}
function collect() {
  const dir = (id, def) => (($(id).value.trim() === def || !$(id).value.trim()) ? null : $(id).value.trim());
  return {
    ...cfg,
    shot_dir: dir('shot-dir', defaults.shot),
    shot_name: $('shot-name').value,
    shot_format: $('shot-fmt').value,
    jpg_quality: Number($('jpg-q').value),
    video_dir: dir('video-dir', defaults.video),
    video_name: $('video-name').value,
    video_quality: $('vq').value,
    fps: Number($('fps').value),
    max_minutes: Number($('max').value) || 10,
    cursor: $('cursor').checked,
    copy_shot: $('copy').checked,
    notify: $('notify').checked,
    shot_key: $('key-shot').value,
    video_key: $('key-video').value,
  };
}
async function load() {
  const f = await invoke('get_settings');
  cfg = f.settings;
  defaults = { shot: f.shot_default, video: f.video_default };
  foot();
}
async function openSet() {
  try { await load(); } catch (e) { return msg(String(e), true); }
  fill();
  view(true);
}
async function closeSet() {
  invoke('set_hotkeys', { on: true }).catch(() => {});
  view(false);
  refresh();
}
$('gear').onclick = openSet;
$('back').onclick = $('cancel-set').onclick = closeSet;
for (const id of ['shot-name', 'video-name']) $(id).oninput = sync;
$('shot-fmt').onchange = sync;
$('jpg-q').oninput = sync;
for (const k of ['shot', 'video']) {
  $(`${k}-pick`).onclick = async () => {
    const d = await invoke('pick_dir', { start: $(`${k}-dir`).value }).catch(() => null);
    if (d) $(`${k}-dir`).value = d;
  };
  $(`${k}-reset`).onclick = () => { $(`${k}-dir`).value = defaults[k]; };
}
$('save').onclick = async () => {
  try {
    const warn = await invoke('save_settings', { settings: collect() });
    await load();
    foot();
    if (warn.length) return msg('Kaydedildi. Kısayol sorunu: ' + warn.join('; '), true);
    msg('Kaydedildi');
  } catch (e) {
    msg(String(e), true);
  }
};

/* key boxes: press the combination; Backspace clears */
function combo(e) {
  const c = e.code;
  let key = null;
  if (/^Key[A-Z]$/.test(c)) key = c.slice(3);
  else if (/^Digit\d$/.test(c)) key = c.slice(5);
  else if (/^F\d{1,2}$/.test(c)) key = c;
  else if (c === 'Space') key = 'Space';
  if (!key) return null;
  const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Super'].filter(Boolean);
  if (!mods.length && !/^F\d/.test(key)) return null;
  return [...mods, key].join('+');
}
for (const id of ['key-shot', 'key-video']) {
  const el = $(id);
  el.onfocus = () => invoke('set_hotkeys', { on: false }).catch(() => {});
  el.onblur = () => invoke('set_hotkeys', { on: true }).catch(() => {});
  el.onkeydown = (e) => {
    if (e.key === 'Tab') return;
    e.preventDefault();
    if (e.key === 'Backspace' || e.key === 'Delete') el.value = '';
    else { const k = combo(e); if (k) el.value = k; }
  };
}
for (const b of document.querySelectorAll('[data-clear]')) b.onclick = () => { $(b.dataset.clear).value = ''; };
load().catch(() => {});
