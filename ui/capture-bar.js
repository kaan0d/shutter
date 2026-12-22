/* Control bar of a running recording: bottom centre of the screen, can be dragged elsewhere. */
import { btn, duration, h, here, icon, invoke, loadLang, size, t } from './js/core.js';

const time = h('span', { class: 'time', role: 'timer' }, '00:00');
const state = h('span', { class: 'state', role: 'status' });
const limit = h('span', { class: 'dim' });
const bytes = h('span', { class: 'dim' });
const src = h('span', { class: 'src' });
let st = null, at = 0;
const paint = () => { if (st) time.textContent = duration(st.secs + (st.paused ? 0 : (performance.now() - at) / 1000)); };

await loadLang((await invoke('get_settings')).lang);
const pause = btn({ icon: 'pause', kind: 'small ghost', tip: t('rec.pause'), onclick: async () => {
  pause.disabled = true;
  await invoke('capture_pause').catch(() => {});
  setTimeout(sync, 300);
} });
const bar = h('div', { class: 'card rec', role: 'region', 'aria-label': t('rec.on') }, h('i', { class: 'dot' }), state, h('span', null, time, limit), bytes, src, pause,
  btn({ label: t('rec.stop'), icon: 'stop', kind: 'small primary', onclick: () => invoke('capture_stop') }),
  btn({ icon: 'trash', kind: 'small ghost', tip: t('rec.discard'), onclick: discard }));
document.body.append(bar);
bar.addEventListener('pointerdown', (e) => { if (e.button === 0 && !e.target.closest('button')) here().startDragging(); });

/* a second click within three seconds throws the recording away */
let armed = 0;
function discard(e) {
  const b = e.currentTarget;
  if (armed) return void invoke('capture_cancel');
  state.textContent = t('rec.sure');
  bytes.hidden = true;
  b.classList.add('danger');
  armed = setTimeout(() => { armed = 0; b.classList.remove('danger'); show(); }, 3000);
}
function show() {
  limit.textContent = ` / ${duration(st.limit)}`;
  bytes.textContent = size(st.bytes);
  bytes.hidden = !!armed; // the question needs the room
  if (!armed) state.textContent = t(st.paused ? 'rec.paused' : 'rec.on');
  bar.classList.toggle('paused', st.paused);
  pause.replaceChildren(icon(st.paused ? 'play' : 'pause'));
  pause.setAttribute('aria-label', t(st.paused ? 'rec.resume' : 'rec.pause'));
  pause.title = t(st.paused ? 'rec.resume' : 'rec.pause');
  pause.disabled = false;
}
async function sync() {
  const s = await invoke('capture_status').catch(() => null);
  if (!s) return; // the bar closes when the recording ends
  if (!st) src.append(...[['mic', 'mic', 'rec.mic'], ['system', 'speaker', 'rec.system'], ['webcam', 'webcam', 'rec.webcam']].filter(([k]) => s[k]).map(([, ic, key]) => h('span', { title: t(key), role: 'img', 'aria-label': t(key) }, icon(ic))));
  st = s;
  at = performance.now();
  show();
  paint();
}
sync();
setInterval(sync, 1500);
setInterval(paint, 250);
