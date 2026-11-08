'use strict';
/* Main window: pick Ekran görüntüsü / Video, a delay, press Yeni; below, the latest captures. */
const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
const store = {
  get: (k, d) => { try { return localStorage.getItem(k) ?? d; } catch { return d; } },
  set: (k, v) => { try { localStorage.setItem(k, v); } catch { /* private window */ } },
};
let video = store.get('mode', 'shot') === 'video';
// an error the page cannot show itself comes back as the app's notification card
const bad = (e) => invoke('report_error', { msg: String(e) }).catch(() => {});

// radio groups: one tab stop, the arrow keys move the choice
function radios(root, sel) {
  const els = [...root.querySelectorAll(sel)];
  root.addEventListener('keydown', (e) => {
    const i = els.indexOf(document.activeElement);
    const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (i < 0 || !d) return;
    e.preventDefault();
    const n = els[(i + d + els.length) % els.length];
    n.focus();
    n.click();
  });
  return () => els.forEach((b) => { b.tabIndex = b.getAttribute('aria-checked') === 'true' ? 0 : -1; });
}
const syncModes = radios(document.querySelector('.modes'), '.mode');
const syncDelay = radios($('delay'), '.chip');

function mode(v) {
  video = v;
  store.set('mode', v ? 'video' : 'shot');
  $('m-shot').setAttribute('aria-checked', String(!v));
  $('m-video').setAttribute('aria-checked', String(v));
  syncModes();
}
$('m-shot').onclick = () => mode(false);
$('m-video').onclick = () => mode(true);
let delay = Number(store.get('delay', '0'));
function setDelay(v) {
  delay = v;
  store.set('delay', String(v));
  for (const c of document.querySelectorAll('#delay .chip')) c.setAttribute('aria-checked', String(Number(c.dataset.v) === v));
  syncDelay();
}
for (const c of document.querySelectorAll('#delay .chip')) c.onclick = () => setDelay(Number(c.dataset.v));
setDelay(delay);
let turn = 0; // the logo's blades quarter-turn on every capture: the same shape, the accent blade moves on
$('new').onclick = () => {
  turn += 90;
  $('new').querySelector('.blades').style.transform = `rotate(${turn}deg)`;
  invoke('new_capture', { video, delay }).catch(bad);
};
$('folder').onclick = () => invoke('open_dir', { video }).catch(bad);
mode(video);

const ICON = {
  shot: '<svg viewBox="0 0 20 20"><path d="M3 7V4.5A1.5 1.5 0 0 1 4.5 3H7M13 3h2.5A1.5 1.5 0 0 1 17 4.5V7M17 13v2.5a1.5 1.5 0 0 1-1.5 1.5H13M7 17H4.5A1.5 1.5 0 0 1 3 15.5V13"/><circle cx="10" cy="10" r="2.2"/></svg>',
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
  if (s < 60) return 'şimdi';
  if (s < 3600) return `${Math.floor(s / 60)} dk`;
  if (s < 86400) return `${Math.floor(s / 3600)} sa`;
  return `${Math.floor(s / 86400)} gün`;
}
function size(b) {
  return b >= 1 << 20 ? `${(b / (1 << 20)).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`;
}
let first = true; // the tiles rise only on the first paint, not on every refocus
let sig = ''; // what the list shows now; an unchanged folder keeps its tiles (no reload of every picture)
const mid = (s) => (s.length > 24 ? `${s.slice(0, 14)}…${s.slice(-8)}` : s); // the end of a name tells captures apart
const info = (it) => `${it.name.split('.').pop().toUpperCase()} · ${ago(it.age)} · ${size(it.bytes)}`;
function empty(err) {
  const e = $('empty');
  e.hidden = false;
  e.classList.toggle('err', !!err);
  e.title = e.ariaLabel = err || 'Henüz kayıt yok';
  $('empty-k').hidden = !!err;
  $('empty-msg').hidden = !err;
  $('empty-msg').textContent = err || '';
}
async function refresh() {
  let items;
  try { items = await invoke('recent'); } catch (e) {
    // an unreadable folder is not an empty one
    $('list').textContent = '';
    $('count').textContent = '';
    sig = '';
    return empty(String(e));
  }
  $('count').textContent = items.length ? (items.length >= 20 ? '20+' : String(items.length).padStart(2, '0')) : '';
  if (!items.length) { $('list').textContent = ''; sig = ''; return empty(null); }
  $('empty').hidden = true;
  const ul = $('list');
  const key = items.map((it) => `${it.path}:${it.bytes}`).join('|');
  if (key === sig) { // same files: only the "x min ago" text moves
    [...ul.children].forEach((li, i) => { li.querySelector('.sub').textContent = info(items[i]); });
    return;
  }
  sig = key;
  ul.classList.toggle('in', first);
  first = false;
  ul.textContent = '';
  items.forEach((it, i) => {
    const li = document.createElement('li');
    li.className = 'tile';
    li.tabIndex = 0;
    li.title = it.name;
    li.style.setProperty('--i', Math.min(i, 12));
    li.innerHTML = `<div class="th">${ICON[it.video ? 'video' : 'shot']}<div class="acts"><button type="button" class="rv rev" aria-label="Klasörde göster" title="Klasörde göster">${ICON.folder}</button><button type="button" class="rv del" aria-label="Sil" title="Sil">${ICON.trash}</button></div></div><div><div class="nm"></div><div class="sub"></div></div>`;
    thumb(li.querySelector('.th'), it);
    li.querySelector('.nm').textContent = mid(it.name);
    li.querySelector('.sub').textContent = info(it);
    const open = () => invoke('open_path', { path: it.path }).catch(bad);
    li.onclick = open;
    li.onkeydown = (e) => {
      if (e.target !== li) return; // Enter on the buttons inside is theirs
      if (e.key === 'Enter') return open();
      const cols = getComputedStyle(ul).gridTemplateColumns.split(' ').length;
      const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols }[e.key];
      const to = step && ul.children[i + step];
      if (to) { e.preventDefault(); to.focus(); }
    };
    li.querySelector('.rev').onclick = (e) => { e.stopPropagation(); invoke('reveal', { path: it.path }).catch(bad); };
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
      armed = 0;
      del.disabled = true; // a second click while the file goes to the bin does nothing
      try { await invoke('delete_path', { path: it.path }); } catch (err) { bad(err); }
      refresh();
    };
    ul.append(li);
  });
}
refresh();
// the window comes back after a capture: reload the list then
addEventListener('focus', refresh);
document.addEventListener('visibilitychange', () => { if (!document.hidden) refresh(); });
addEventListener('keydown', (e) => {
  const inSettings = !$('v-set').hidden;
  if (e.key === 'n' && e.ctrlKey && !inSettings) $('new').click();
  else if (e.key === 'Escape' && inSettings) tryClose();
});

/* ---- settings ---- */
let cfg = null; // what the backend has
let snap = ''; // the form as it was opened or last saved
let leaving = 0; // set for 4 s after a first "leave" with unsaved changes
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
  snap = JSON.stringify(collect());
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
  try { await load(); } catch (e) { return bad(e); }
  fill();
  view(true);
}
async function closeSet() {
  invoke('set_hotkeys', { on: true }).catch(() => {});
  view(false);
  refresh();
}
$('gear').onclick = openSet;
function tryClose() {
  if (JSON.stringify(collect()) !== snap && !leaving) { // first press warns, the second leaves
    msg('Kaydedilmemiş değişiklik var. Çıkmak için tekrar bas.', true);
    leaving = setTimeout(() => { leaving = 0; msg(''); }, 4000);
    return;
  }
  clearTimeout(leaving);
  leaving = 0;
  closeSet();
}
$('back').onclick = $('cancel-set').onclick = tryClose;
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
    snap = JSON.stringify(collect());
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
function dup() { // the same combination in both boxes: say so before saving
  const a = $('key-shot'), b = $('key-video');
  const same = !!a.value && a.value.toLowerCase() === b.value.toLowerCase();
  a.classList.toggle('bad', same);
  b.classList.toggle('bad', same);
  if (same) msg('İki kısayol aynı olamaz', true);
}
for (const id of ['key-shot', 'key-video']) {
  const el = $(id);
  let prev = '';
  el.onfocus = () => { prev = el.value; invoke('set_hotkeys', { on: false }).catch(() => {}); };
  el.onblur = () => invoke('set_hotkeys', { on: true }).catch(() => {});
  el.onkeydown = (e) => {
    if (e.key === 'Tab') return;
    e.preventDefault();
    if (e.key === 'Escape') { e.stopPropagation(); el.value = prev; el.blur(); } // back to what it was
    else if (e.key === 'Backspace' || e.key === 'Delete') el.value = '';
    else {
      const k = combo(e);
      if (k) el.value = k;
      else msg('Ctrl, Alt, Shift veya Win ile bir harf, rakam ya da F tuşu', true);
    }
    dup();
  };
}
for (const b of document.querySelectorAll('[data-clear]')) b.onclick = () => { $(b.dataset.clear).value = ''; dup(); };
load().catch(() => {});
