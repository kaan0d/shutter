'use strict';
/* Area picker: one of these covers each screen. Drag a box, Enter records it, Esc cancels,
   right click takes the whole screen. The app turns the box into desktop pixels. */
const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const box = document.getElementById('box');
const hint = document.getElementById('hint');
const dims = document.getElementById('dims');
// window labels are capture-sel-<screen index>
const mon = Number(((T && T.window && T.window.getCurrentWindow().label) || '').split('-').pop()) || 0;
const MIN = 8; // css px: a click is not a box
let from = null; // drag start
let sel = null; // {x, y, w, h} once a box exists

function draw(r) {
  box.hidden = !r;
  dims.hidden = !r;
  document.body.classList.toggle('has-box', !!r);
  if (!r) return;
  // size in real pixels, under the box (inside it when the box touches the screen bottom)
  dims.textContent = `${Math.round(r.w * devicePixelRatio)} × ${Math.round(r.h * devicePixelRatio)}`;
  dims.style.left = r.x + 'px';
  dims.style.top = (r.y + r.h + 36 > innerHeight ? r.y + r.h - 30 : r.y + r.h + 10) + 'px';
  box.style.left = r.x + 'px';
  box.style.top = r.y + 'px';
  box.style.width = r.w + 'px';
  box.style.height = r.h + 'px';
}

function rect(a, b) {
  const x = Math.max(0, Math.min(a.x, b.x)), y = Math.max(0, Math.min(a.y, b.y));
  const x2 = Math.min(innerWidth, Math.max(a.x, b.x)), y2 = Math.min(innerHeight, Math.max(a.y, b.y));
  return { x, y, w: x2 - x, h: y2 - y };
}

async function pick(r) {
  try {
    await invoke('capture_pick', { monitor: mon, x: r.x, y: r.y, w: r.w, h: r.h, innerW: innerWidth });
  } catch (e) {
    sel = null;
    draw(null);
    hint.textContent = String(e);
  }
}

addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  from = { x: e.clientX, y: e.clientY };
  sel = null;
  draw(null);
  document.body.setPointerCapture(e.pointerId);
});
addEventListener('pointermove', (e) => {
  if (!from) return;
  draw(rect(from, { x: e.clientX, y: e.clientY }));
});
addEventListener('pointerup', (e) => {
  if (!from) return;
  const r = rect(from, { x: e.clientX, y: e.clientY });
  from = null;
  if (r.w < MIN || r.h < MIN) return draw(null);
  sel = r;
  draw(r);
  hint.textContent = 'Enter: onayla · Esc: iptal';
});
addEventListener('contextmenu', (e) => {
  e.preventDefault();
  pick({ x: 0, y: 0, w: innerWidth, h: innerHeight });
});
addEventListener('keydown', (e) => {
  // Esc is the app's global shortcut while a picker is open; a second handler here would fire twice
  if (e.key === 'Enter') pick(sel || { x: 0, y: 0, w: innerWidth, h: innerHeight });
});

