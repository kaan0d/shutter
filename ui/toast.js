/* Notification, or the panel after a capture: preview and the usual next steps. It goes away by
   itself, but not while the mouse is over it. */
import { btn, h, here, icon, invoke, loadLang, src, t } from './js/core.js';

const close = () => invoke('toast_close').catch(() => {});
let d = null, left = 0, over = false, busy = false, ready, written;
const saved = new Promise((done) => { ready = done; }); // the file is on the disk

const x = () => btn({ icon: 'x', tip: t('ui.close'), kind: 'small ghost', onclick: close });
const words = (d) => h('div', { class: 'words' }, h('b', null, d.title), d.body && h('span', null, d.body));
function panel() {
  const it = { path: d.path, time: Date.now() };
  const top = h('div', { class: 'top', role: 'status' }, icon('check'), words(d), x());
  const media = d.video && !/\.gif$/i.test(d.path) ? h('video', { src: `${src(it)}#t=0.1`, muted: true, preload: 'metadata' }) : h('img', { alt: '' });
  if (!d.video) saved.then(() => { media.src = src(it); });
  // `done` is the text that replaces the title; without one the panel closes
  const run = (cmd, done) => async () => {
    left = d.ms;
    busy = cmd === 'upload_path'; // stays open until the link is there
    if (busy) top.querySelector('b').textContent = t('share.sending');
    try {
      await saved;
      const res = await invoke(cmd, { path: d.path, server: true });
      if (res === false) return;
      if (!done) return close();
      top.querySelector('b').textContent = t(done);
    } catch (e) {
      top.replaceChildren(icon('alert'), words({ title: t('toast.error'), body: String(e) }), x());
      card.classList.add('err');
    }
    busy = false;
  };
  const act = (ic, tip, cmd, done) => btn({ icon: ic, tip: t(tip), title: t(tip), onclick: run(cmd, done) });
  const card = h('div', { class: 'card shot ok' }, top,
    h('button', { type: 'button', class: 'view', 'aria-label': t('act.open'), title: t('act.open'), onclick: run('open_path') }, media),
    h('div', { class: 'acts' },
      d.video ? btn({ label: t('act.play'), icon: 'play', kind: 'primary wide', onclick: run('open_path') }) : btn({ label: t('act.edit'), icon: 'pen', kind: 'primary wide', onclick: run('open_editor') }),
      act('copy', 'act.copy', 'copy_path', d.video ? 'done.copied_file' : 'done.copied'), d.video ? !/\.gif$/i.test(d.path) && act('cut', 'act.trim', 'open_editor') : act('ocr', 'act.text', 'copy_text', 'done.text'), d.link && act('link', 'act.link', 'upload_path', 'done.link'), act('save', 'act.save_as', 'save_as', 'done.saved'), act('share', 'act.share', 'share_path'), act('folder', 'act.reveal', 'reveal'), act('trash', 'act.delete', 'delete_path')));
  if (d.link && d.auto) run('upload_path', 'done.link')();
  return card;
}
let lang;
const use = async (l) => { if (l !== lang) await loadLang(lang = l); };
/* The page waits in a hidden window until there is something to show. */
async function show(data) {
  if (d || !data) return;
  d = data;
  left = d.ms;
  if (d.saved || written === d.path) ready();
  await use(d.lang);
  document.body.append(d.path ? panel() : h('div', { class: `card note ${d.kind}`, role: d.kind === 'err' ? 'alert' : 'status' }, icon(d.kind === 'err' ? 'alert' : 'info'), words(d), x()));
  document.documentElement.addEventListener('pointerenter', () => { over = true; });
  document.documentElement.addEventListener('pointerleave', () => { over = false; left = Math.max(left, 2500); });
  setInterval(() => { if (!over && !busy && (left -= 250) <= 0) close(); }, 250);
}
await here().listen('saved', ({ payload }) => { written = payload; if (payload === d?.path) ready(); });
await use((await invoke('get_settings')).lang);
await here().listen('toast', (e) => show(e.payload));
show(await invoke('toast_data').catch(() => null));
