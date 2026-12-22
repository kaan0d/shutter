/* What can be done with a capture, the same everywhere; and how one is drawn. */
import { app, dialog, duration, h, icon, invoke, menu, src, t, toast } from './core.js';

const attempt = async (work, done) => {
  try {
    if ((await work()) !== false && done) toast(t(done));
  } catch (e) { toast(e, 'err'); }
};
export const canEdit = (it) => !it.video;
export const act = {
  open: (it) => attempt(() => invoke('open_path', { path: it.path })),
  reveal: (it) => attempt(() => invoke('reveal', { path: it.path })),
  copy: (it) => attempt(() => invoke('copy_path', { path: it.path }), it.video ? 'done.copied_file' : 'done.copied'),
  text: (it) => attempt(() => invoke('copy_text', { path: it.path }), 'done.text'),
  save: (it) => attempt(() => invoke('save_as', { path: it.path }), 'done.saved'),
  share: (it) => attempt(() => invoke('share_path', { path: it.path })),
  edit: (it) => app.edit(it.path),
  async rename(it) {
    const dot = it.name.lastIndexOf('.');
    const name = await dialog({ title: t('act.rename'), input: it.name.slice(0, dot), ok: t('act.rename') });
    if (!name || name === it.name.slice(0, dot)) return null;
    let to = null;
    await attempt(async () => { to = await invoke('rename_path', { path: it.path, name }); });
    return to;
  },
  async remove(items) {
    const one = items.length === 1;
    const yes = await dialog({ title: one ? t('del.one') : t('del.many', items.length), text: one ? items[0].name : t('del.hint'), ok: t('act.delete'), danger: true });
    if (!yes) return;
    await attempt(async () => { for (const it of items) await invoke('delete_path', { path: it.path }); }, 'done.deleted');
    app.reload();
  },
};

export function fileMenu(e, it) {
  e.preventDefault();
  const r = e.currentTarget.getBoundingClientRect();
  const [x, y] = e.clientX || e.clientY ? [e.clientX, e.clientY] : [r.left + 24, r.top + 24]; // menu key
  menu(x, y, [
    { icon: it.video ? 'play' : 'image', label: t(it.video ? 'act.play' : 'act.open'), key: 'Enter', run: () => act.open(it) },
    canEdit(it) && { icon: 'pen', label: t('act.edit'), key: 'Ctrl+E', run: () => act.edit(it) },
    { icon: 'copy', label: t('act.copy'), key: 'Ctrl+C', run: () => act.copy(it) },
    canEdit(it) && { icon: 'ocr', label: t('act.text'), run: () => act.text(it) },
    { icon: 'save', label: t('act.save_as'), run: () => act.save(it) },
    { icon: 'share', label: t('act.share'), run: () => act.share(it) },
    null,
    { icon: 'folder', label: t('act.reveal'), run: () => act.reveal(it) },
    { icon: 'rename', label: t('act.rename'), key: 'F2', run: () => act.rename(it) },
    { icon: 'trash', label: t('act.delete'), key: 'Delete', danger: true, run: () => act.remove([it]) },
  ].filter((i) => i !== false));
}

/* The keys a selected file answers to; true when `e` was one. */
export function fileKey(e, items) {
  const it = items[0];
  const run = { Enter: () => act.open(it), F2: () => act.rename(it), Delete: () => act.remove(items) }[e.key]
    ?? (e.ctrlKey && { KeyC: () => act.copy(it), KeyE: () => canEdit(it) && act.edit(it) }[e.code]);
  if (!run) return false;
  e.preventDefault();
  run();
  return true;
}

/* Pictures and first frames load when they come into view. */
const seen = new IntersectionObserver((all) => {
  for (const e of all) {
    if (!e.isIntersecting) continue;
    seen.unobserve(e.target);
    e.target.load();
  }
}, { rootMargin: '300px' });
export const isGif = (it) => it.name.toLowerCase().endsWith('.gif');
export function thumb(it, onInfo) {
  const el = h('div', { class: 'thumb' }, icon(it.video ? 'video' : 'image'));
  el.load = () => {
    if (it.video && !isGif(it)) {
      el.append(h('video', { muted: true, preload: 'metadata', src: `${src(it)}#t=0.1`, tabindex: '-1', 'aria-hidden': 'true' }));
    } else {
      const img = h('img', { alt: '', decoding: 'async', src: src(it), onerror: () => img.remove() });
      el.append(img);
    }
    if (it.video) {
      info(it).then((i) => {
        if (!i) return;
        el.append(h('span', { class: 'badge' }, duration(i.secs)));
        onInfo?.(i);
      });
    }
  };
  seen.observe(el);
  return el;
}
export const info = (it) => invoke('probe', { path: it.path }).catch(() => null);
export const pixels = (w, hgt) => (w ? `${w} × ${hgt}` : '');
