/* Picker: one of these covers each screen. It offers a region, a window, this screen, all
   screens, a scrolling page or the text in a region, and tells the app what was chosen. Esc is the app's own shortcut
   while a picker is open. */
import { btn, choice, h, here, icon, invoke, loadLang, t } from './js/core.js';

const mon = Number(here().label.split('-').pop()) || 0;
// css px: a click is not a box. An area can be any size; only where a click picks a window must a
// shaky one not count as a box.
const least = () => (kind === 'scroll' ? 8 : Number.EPSILON);
const KINDS = ['region', 'window', 'monitor', 'full', 'scroll', 'text'];
const SHOT_ONLY = ['scroll', 'text'];
const box = h('div', { id: 'box', hidden: true });
const dims = h('div', { id: 'dims', hidden: true });
const lines = [h('i', { class: 'cross v', hidden: true }), h('i', { class: 'cross h', hidden: true })];
const kinds = h('div', { class: 'kinds', hidden: true });
document.body.append(box, dims, ...lines, kinds);
let data = null, kind = 'region', from = null, sel = null, over = null, hint = null, go = null, sent = false;

const whole = () => ({ x: 0, y: 0, w: innerWidth, h: innerHeight });
function draw(r, label) {
  box.hidden = dims.hidden = !r;
  document.body.classList.toggle('has-box', !!r);
  if (!r) return;
  // the size in real pixels, under the box, or inside when it touches the bottom of the screen
  dims.textContent = label ?? `${Math.round(r.w * devicePixelRatio)} × ${Math.round(r.h * devicePixelRatio)}`;
  Object.assign(box.style, { left: `${r.x}px`, top: `${r.y}px`, width: `${r.w}px`, height: `${r.h}px` });
  dims.style.left = `${Math.max(4, r.x)}px`;
  dims.style.top = `${r.y + r.h + 36 > innerHeight ? r.y + r.h - 34 : r.y + r.h + 8}px`;
}
function between(a, b) {
  const x = Math.max(0, Math.min(a.x, b.x)), y = Math.max(0, Math.min(a.y, b.y));
  return { x, y, w: Math.min(innerWidth, Math.max(a.x, b.x)) - x, h: Math.min(innerHeight, Math.max(a.y, b.y)) - y };
}
function windowAt(e) {
  const k = innerWidth / data.width; // the app speaks real pixels
  const w = data.windows.find((i) => e.clientX >= i.x * k && e.clientX < (i.x + i.w) * k && e.clientY >= i.y * k && e.clientY < (i.y + i.h) * k);
  return w && { id: w.id, title: w.title, ...between({ x: w.x * k, y: w.y * k }, { x: (w.x + w.w) * k, y: (w.y + w.h) * k }) };
}
async function pick(r, { window = null, as = kind } = {}) {
  if (sent) return;
  sent = true;
  try {
    await invoke('capture_pick', { pick: { monitor: mon, kind: as, window, x: r.x, y: r.y, w: r.w, h: r.h, innerW: innerWidth } });
  } catch (e) {
    sent = false; sel = null;
    draw(null);
    say(String(e), true);
  }
}
const say = (text, bad) => { hint.textContent = text; hint.className = bad ? 'bad' : ''; };
function setKind(k) {
  kind = k; sel = over = from = null;
  draw(null);
  go.hidden = true;
  lines.forEach((l) => { l.hidden = true; });
  document.body.classList.toggle('pick', k === 'window' || k === 'monitor');
  say(t(`pick.${k}`));
  if (k === 'full') pick(whole());
}

async function open() {
  data = await invoke('picker_data', { monitor: mon });
  if (!data) return;
  if (data.frozen) {
    const px = new Uint8ClampedArray(await invoke('picker_frozen', { monitor: mon }));
    if (!px.length) return; // cancelled meanwhile
    const c = h('canvas', { width: data.width, height: px.length / 4 / data.width, 'aria-hidden': 'true' });
    c.getContext('2d').putImageData(new ImageData(px, data.width), 0, 0);
    document.body.prepend(c);
  }
  await loadLang((await invoke('get_settings')).lang);
  const offered = KINDS.filter((k) => !data.video || !SHOT_ONLY.includes(k));
  hint = h('p', { role: 'status' });
  go = btn({ label: t('pick.record'), kind: 'small primary', onclick: () => sel && pick(sel) });
  kinds.replaceChildren(hint, h('div', null,
    choice(offered.map((k) => [k, t(`mode.${k}`), k === 'text' ? 'ocr' : k]), data.kind, setKind, { cls: 'modes', item: 'btn small ghost', label: t('home.shot_source') }),
    go, h('i', { class: 'sep' }), btn({ icon: 'x', tip: t('ui.cancel'), kind: 'small ghost', onclick: () => invoke('capture_abort_select') })));
  kinds.hidden = false;
  setKind(data.kind);
}

addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || !data || kinds.contains(e.target)) return;
  if (kind === 'monitor') return pick(whole());
  if (kind === 'window') return over && pick(over, { window: over.id });
  from = { x: e.clientX, y: e.clientY };
  sel = null;
  go.hidden = true;
  document.body.setPointerCapture(e.pointerId);
});
addEventListener('pointermove', (e) => {
  if (!data) return;
  if (from) {
    const r = between(from, { x: e.clientX, y: e.clientY });
    if (r.w >= least() || r.h >= least()) draw(r);
    return;
  }
  const mine = kinds.contains(e.target);
  if (kind === 'monitor') draw(whole(), t('mode.monitor'));
  else if (kind === 'window' || kind === 'scroll') {
    over = mine ? null : windowAt(e);
    draw(over, over?.title);
  }
  const cross = (kind === 'region' || kind === 'text') && !sel && !mine;
  lines.forEach((l) => { l.hidden = !cross; });
  lines[0].style.left = `${e.clientX}px`;
  lines[1].style.top = `${e.clientY}px`;
});
addEventListener('pointerup', (e) => {
  if (!from) return;
  const r = between(from, { x: e.clientX, y: e.clientY });
  from = null;
  lines.forEach((l) => { l.hidden = true; });
  if (r.w < least() || r.h < least()) {
    if (kind === 'scroll' && over) return pick(over, { window: over.id });
    return draw(null);
  }
  draw(r);
  if (!data.video) return pick(r);
  sel = r; // a recording starts only when it is confirmed
  go.hidden = false;
  say(t('pick.confirm'));
});
document.addEventListener('pointerleave', () => { if (!from && !sel) { draw(null); lines.forEach((l) => { l.hidden = true; }); } });
addEventListener('contextmenu', (e) => {
  e.preventDefault();
  if (data) pick(whole(), { as: 'monitor' });
});
addEventListener('keydown', (e) => {
  if (!data) return;
  if (e.key === 'Enter' && !e.target.closest('button')) return pick(sel ?? whole(), { as: sel ? kind : 'monitor' });
  const k = KINDS[Number(e.key) - 1];
  if (k && !(data.video && SHOT_ONLY.includes(k))) kinds.querySelectorAll('[role=radio]')[Number(e.key) - 1].click();
});
here().listen('picker', open);
open();
