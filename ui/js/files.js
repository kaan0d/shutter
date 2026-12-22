/* What can be done with a capture, the same everywhere; and how one is drawn. */
import { app, btn, dialog, duration, h, icon, invoke, menu, number, src, t, toast } from './core.js';

const attempt = async (work, done) => {
  try {
    if ((await work()) !== false && done) toast(t(done));
  } catch (e) { toast(e, 'err'); }
};
export const canLink = (it) => {
  const s = app.cfg.settings;
  return !!(it.link || (s.upload_on && s.upload_url && (it.video ? s.upload_videos : s.upload_shots)));
};
export const canEdit = (it) => !it.video;
export const isGif = (it) => it.name.toLowerCase().endsWith('.gif');
export const canTrim = (it) => it.video && !isGif(it);
export const act = {
  open: (it) => attempt(() => invoke('open_path', { path: it.path })),
  reveal: (it) => attempt(() => invoke('reveal', { path: it.path })),
  copy: (it) => attempt(() => invoke('copy_path', { path: it.path }), it.video ? 'done.copied_file' : 'done.copied'),
  text: (it) => attempt(() => invoke('copy_text', { path: it.path }), 'done.text'),
  save: (it) => attempt(() => invoke('save_as', { path: it.path }), 'done.saved'),
  link: (it) => attempt(async () => { if (!it.link) toast(t('share.sending')); await invoke('upload_path', { path: it.path }); }, 'done.link'),
  async unlink(it) {
    if (await dialog({ title: t('share.remove'), text: it.link ?? it.name, ok: t('share.remove_go'), danger: true })) await attempt(() => invoke('upload_remove', { path: it.path }), 'done.unlinked');
  },
  share: (it) => attempt(() => invoke('share_path', { path: it.path })),
  edit: (it) => app.edit(it.path),
  trim: async (it) => { const i = await info(it); i ? trim(it, i.secs) : toast(t('err.trim'), 'err'); },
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
    const shared = items.some((it) => it.shared);
    const yes = await dialog({ title: one ? t('del.one') : t('del.many', items.length), text: shared ? t('del.shared') : one ? items[0].name : t('del.hint'), ok: t(shared ? 'del.both' : 'act.delete'), extra: shared && t('del.here'), danger: true });
    if (!yes) return;
    await attempt(async () => { for (const it of items) await invoke('delete_path', { path: it.path, server: shared && yes !== 'extra' }); }, 'done.deleted');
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
    canTrim(it) && { icon: 'cut', label: t('act.trim'), run: () => act.trim(it) },
    { icon: 'copy', label: t('act.copy'), key: 'Ctrl+C', run: () => act.copy(it) },
    canEdit(it) && { icon: 'ocr', label: t('act.text'), run: () => act.text(it) },
    canLink(it) && { icon: 'link', label: t(it.link ? 'act.copy_link' : 'act.link'), run: () => act.link(it) },
    it.shared && { icon: 'unlink', label: t('share.remove_go'), run: () => act.unlink(it) },
    { icon: 'save', label: t('act.save_as'), run: () => act.save(it) },
    { icon: 'share', label: t('act.share'), run: () => act.share(it) },
    null,
    { icon: 'folder', label: t('act.reveal'), run: () => act.reveal(it) },
    { icon: 'rename', label: t('act.rename'), key: 'F2', run: () => act.rename(it) },
    { icon: 'trash', label: t('act.delete'), key: 'Delete', danger: true, run: () => act.remove([it]) },
  ].filter((i) => i === null || i));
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

/* Start and end of a video; the part between them becomes a new file. */
function trim(it, secs) {
  const at = [0, secs];
  const exact = (s) => `${duration(s)}.${Math.floor((s % 1) * 10)}`;
  const video = h('video', { src: src(it), preload: 'auto', onclick: () => play() });
  const part = h('i'), time = h('span', { class: 'num soft fill', 'aria-live': 'polite' });
  const range = (n, key) => h('input', { type: 'range', min: 0, max: secs, step: 0.1, value: at[n], 'aria-label': t(key), oninput: (e) => {
    const v = n && e.target.value >= secs - 0.1 ? secs : Number(e.target.value);
    at[n] = n ? Math.max(v, at[0] + 0.1) : Math.max(0, Math.min(v, at[1] - 0.1));
    e.target.value = at[n];
    video.pause();
    video.currentTime = at[n];
    draw();
  } });
  const ends = [range(0, 'trim.start'), range(1, 'trim.end')];
  const go = btn({ icon: 'play', tip: t('act.play'), onclick: () => play() });
  const save = h('button', { class: 'btn primary', type: 'submit' }, t('trim.save'));
  const draw = () => {
    part.style.left = `${(at[0] / secs) * 100}%`;
    part.style.right = `${100 - (at[1] / secs) * 100}%`;
    time.textContent = `${exact(at[0])} – ${exact(at[1])}  ·  ${t('unit.sec', number(at[1] - at[0]))}`;
    ends.forEach((e, n) => e.setAttribute('aria-valuetext', exact(at[n])));
  };
  function play() {
    if (!video.paused) return video.pause();
    if (video.currentTime < at[0] || video.currentTime >= at[1] - 0.05) video.currentTime = at[0];
    video.play();
  }
  // timeupdate comes only four times a second
  const watch = () => { if (video.currentTime >= at[1]) video.pause(); if (!video.paused) requestAnimationFrame(watch); };
  for (const ev of ['play', 'pause']) video.addEventListener(ev, () => { go.replaceChildren(icon(video.paused ? 'play' : 'pause')); watch(); });
  let busy = false;
  const el = h('dialog', { class: 'trim', 'aria-label': t('act.trim'), oncancel: (e) => { if (busy) e.preventDefault(); }, onclose: () => el.remove(), onkeydown: (e) => e.stopPropagation() },
    h('form', { method: 'dialog', onsubmit: async (e) => {
      e.preventDefault();
      busy = true;
      video.pause();
      el.querySelectorAll('button,input').forEach((b) => { b.disabled = true; });
      save.replaceChildren(icon('spin'), t('trim.saving'));
      await attempt(() => invoke('trim_video', { path: it.path, start: at[0], end: at[1] }), 'done.trimmed');
      el.close();
    } },
      h('h2', null, t('act.trim')), video,
      h('div', { class: 'ends' }, part, ends),
      h('div', { class: 'row' }, go, time, btn({ label: t('ui.cancel'), kind: 'ghost', onclick: () => el.close() }), save)));
  draw();
  document.body.append(el);
  el.showModal();
  ends[0].focus();
}
