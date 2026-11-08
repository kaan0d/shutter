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
$('delay').value = store.get('delay', '0');
$('delay').onchange = () => store.set('delay', $('delay').value);
$('new').onclick = () => invoke('new_capture', { video, delay: Number($('delay').value) }).catch(() => {});
$('folder').onclick = () => invoke('open_dir', { video }).catch(() => {});
mode(video);

const ICON = {
  shot: '<svg viewBox="0 0 20 20"><path d="M3 7a2 2 0 0 1 2-2h1.5l1-1.5h5l1 1.5H15a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><circle cx="10" cy="10.5" r="3"/></svg>',
  video: '<svg viewBox="0 0 20 20"><rect x="2.5" y="5" width="10.5" height="10" rx="2"/><path d="m13 9 4.5-2.5v7L13 11"/></svg>',
};
// a picture shows itself; a video shows its first frame; the icon stays until it has loaded
function thumb(box, it) {
  const url = window.__TAURI__.core.convertFileSrc(it.path);
  const el = document.createElement(it.video ? 'video' : 'img');
  if (it.video) { el.muted = true; el.preload = 'metadata'; el.src = `${url}#t=0.1`; el.onloadeddata = () => show(); }
  else { el.decoding = 'async'; el.src = url; el.onload = () => show(); }
  const show = () => { box.textContent = ''; box.classList.add('thumb'); box.append(el); };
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
async function refresh() {
  let items = [];
  try { items = await invoke('recent'); } catch { /* backend not ready */ }
  $('empty').hidden = items.length > 0;
  const ul = $('list');
  ul.textContent = '';
  for (const it of items) {
    const li = document.createElement('li');
    li.className = 'item';
    li.tabIndex = 0;
    li.innerHTML = `<span class="ic">${ICON[it.video ? 'video' : 'shot']}</span><span class="tx"><div class="nm"></div><div class="sub"></div></span><button type="button" class="rv">Klasörde göster</button><button type="button" class="rv del">Sil</button>`;
    thumb(li.querySelector('.ic'), it);
    li.querySelector('.nm').textContent = it.name;
    li.querySelector('.sub').textContent = `${ago(it.age)} · ${size(it.bytes)}`;
    const open = () => invoke('open_path', { path: it.path }).catch(() => {});
    li.onclick = open;
    li.onkeydown = (e) => { if (e.key === 'Enter') open(); };
    li.querySelector('.rv').onclick = (e) => { e.stopPropagation(); invoke('reveal', { path: it.path }).catch(() => {}); };
    const del = li.querySelector('.del');
    let armed = 0;
    del.onclick = async (e) => {
      e.stopPropagation();
      if (!armed) { // second click within 3 s confirms
        del.textContent = 'Emin misin?';
        del.classList.add('armed');
        armed = setTimeout(() => { armed = 0; del.textContent = 'Sil'; del.classList.remove('armed'); }, 3000);
        return;
      }
      clearTimeout(armed);
      try { await invoke('delete_path', { path: it.path }); } catch { /* shown again by the refresh */ }
      refresh();
    };
    ul.append(li);
  }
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
  document.querySelector('.tools').classList.toggle('off', set);
};
function foot() {
  for (const [id, k] of [['f-shot', 'shot_key'], ['f-video', 'video_key']]) {
    $(id).hidden = !cfg[k];
    $(id).querySelector('kbd').textContent = cfg[k];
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
