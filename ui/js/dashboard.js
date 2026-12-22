/* First page: start a capture, see the latest files. */
import { app, btn, choice, empty, ext, h, icon, keys, loading, number, save, select, size, t, toggle, when } from './core.js';
import { act, canEdit, fileKey, fileMenu, pixels, thumb } from './files.js';

const KINDS = [['region', 'region'], ['window', 'window'], ['monitor', 'monitor'], ['full', 'full'], ['scroll', 'scroll'], ['text', 'ocr']];

export const delays = () => [0, 3, 5, 10].map((n) => [n, n ? t('unit.sec', n) : t('delay.none')]);
export const fpsList = () => [10, 15, 30, 60].map((n) => [n, `${n} fps`]);
export const heights = () => [[0, t('res.native')], [1440, '1440p'], [1080, '1080p'], [720, '720p']];
export const qualities = () => ['low', 'medium', 'high', 'max'].map((q) => [q, t(`quality.${q}`)]);
export const formats = () => [['mp4', 'MP4'], ['webm', 'WebM'], ['gif', 'GIF']];

export function dashboard() {
  const list = h('div');
  const stats = h('span', { class: 'muted num' });
  const page = h('div', { class: 'page' }, h('div', { class: 'head' }, h('h1', null, t('home.title'))), !app.cfg.ffmpeg && notice(), actions(),
    h('div', { class: 'recent' }, h('div', { class: 'head' }, h('h2', null, t('home.recent')), h('span', { class: 'fill' }), stats), list));
  const el = h('section', { class: 'scroll' }, page);

  function refresh() {
    if (!app.lib) return list.replaceChildren(loading());
    const { items } = app.lib;
    if (app.error) return list.replaceChildren(empty('alert', t('lib.unreadable'), app.error, btn({ label: t('ui.retry'), onclick: app.reload })));
    const videos = items.filter((i) => i.video).length;
    stats.textContent = items.length ? [t('stat.shots', number(items.length - videos)), t('stat.videos', number(videos)), size(items.reduce((s, i) => s + i.bytes, 0))].join('  ·  ') : '';
    if (!items.length) return list.replaceChildren(empty('image', t('home.empty'), t('home.empty_hint')));
    list.replaceChildren(...items.slice(0, 8).map(row));
  }
  refresh();
  return { el, refresh };
}

const notice = () => h('div', { class: 'notice', role: 'alert' }, icon('alert'), h('div', null, t('home.no_ffmpeg'), ' ', h('code', null, 'scripts\\get-ffmpeg.ps1')));

function actions() {
  const s = app.cfg.settings;
  const start = (video, label, key) => h('button', { type: 'button', class: `start${video ? '' : ' main'}`, onclick: () => app.start(video) }, video ? h('i', { class: 'ring' }) : icon('region'), h('span', null, label), key && keys(key));
  const modes = (video) => choice(
    KINDS.filter(([k]) => !video || !['scroll', 'text'].includes(k)).map(([k, ic]) => [k, t(`mode.${k}`), ic]),
    video ? s.video_mode : s.shot_mode,
    (v) => save({ [video ? 'video_mode' : 'shot_mode']: v }),
    { cls: 'modes', item: 'mode', label: t(video ? 'home.video_source' : 'home.shot_source') },
  );
  const quick = (key, ic, label) => {
    const b = btn({ icon: ic, tip: label, kind: 'small', 'aria-pressed': String(s[key]), onclick: async () => {
      const on = !app.cfg.settings[key];
      if (await save({ [key]: on })) b.setAttribute('aria-pressed', on);
    } });
    return b;
  };
  const pick = (label, options, key, num) => h('label', null, label, select(options, s[key], (v) => save({ [key]: num ? Number(v) : v })));
  const more = h('div', { class: 'more', hidden: true },
    pick(t('set.fps'), fpsList(), 'fps', true), pick(t('set.quality'), qualities(), 'video_quality'),
    pick(t('set.resolution'), heights(), 'max_height', true), pick(t('set.video_format'), formats(), 'video_format'));
  const open = btn({ label: t('home.more'), kind: 'small ghost', 'aria-expanded': 'false', onclick: () => { more.hidden = !more.hidden; open.setAttribute('aria-expanded', String(!more.hidden)); } });
  return h('div', { class: 'actions' },
    h('div', { class: 'action' }, start(false, t('home.shot'), s.shot_key), modes(false),
      h('div', { class: 'under' }, h('label', { class: 'row' }, t('set.delay'), select(delays(), s.delay, (v) => save({ delay: Number(v) }))), h('span', { class: 'fill' }), h('label', { class: 'row' }, t('home.copy'), toggle(s.copy_shot, (v) => save({ copy_shot: v }), t('home.copy'))))),
    h('div', { class: 'action' }, start(true, t('home.record'), s.video_key), modes(true),
      h('div', { class: 'under' }, quick('mic', 'mic', t('rec.mic')), quick('system_audio', 'speaker', t('rec.system')), quick('webcam', 'webcam', t('rec.webcam')), quick('clicks', 'click', t('rec.clicks')), h('span', { class: 'fill' }), open), more));
}

function row(it) {
  const meta = h('span', { class: 'soft num ell' }, pixels(it.w, it.h));
  const quick = (ic, key, run) => btn({ icon: ic, tip: t(key), kind: 'small ghost', onclick: (e) => { e.stopPropagation(); run(it); } });
  const el = h('div', { class: 'file', tabindex: '0', role: 'button', 'aria-label': it.name, ondblclick: () => act.open(it), oncontextmenu: (e) => fileMenu(e, it),
    onkeydown: (e) => {
      if (e.target !== el) return;
      const to = { ArrowDown: el.nextSibling, ArrowUp: el.previousSibling }[e.key];
      if (to) { e.preventDefault(); to.focus(); } else fileKey(e, [it]);
    } },
  thumb(it, (i) => { meta.textContent = pixels(i.w, i.h); }),
  h('span', { class: 'name ell' }, it.name), h('span', { class: 'muted' }, ext(it)), meta, h('span', { class: 'muted num' }, size(it.bytes)), h('span', { class: 'muted num ell' }, when(it.time)),
  h('div', { class: 'acts' }, quick(it.video ? 'play' : 'image', it.video ? 'act.play' : 'act.open', act.open), canEdit(it) && quick('pen', 'act.edit', act.edit), quick('copy', 'act.copy', act.copy), quick('folder', 'act.reveal', act.reveal), quick('trash', 'act.delete', (i) => act.remove([i]))));
  return el;
}
