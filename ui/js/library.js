/* Captures and Recordings: search, sort, filter, grid or list, and a details panel. */
import { app, btn, choice, empty, ext, h, icon, invoke, longDate, loading, number, prefs, select, size, src, t, toast, today, when } from './core.js';
import { act, canEdit, canLink, canTrim, fileKey, fileMenu, info, isGif, pixels, thumb } from './files.js';

const memory = { true: {}, false: {} }; // search, sort and filter survive a visit to another page
const DAY = 86400000;

export function library(video) {
  const m = memory[video];
  m.sort ??= 'new'; m.type ??= ''; m.days ??= '0'; m.q ??= '';
  m.picked ??= new Set();
  const key = video ? 'view_videos' : 'view_shots';
  let view = prefs.get(key, 'grid');
  let shown = [];
  let anchor = null;

  const count = h('span', { class: 'muted num' });
  const box = h('div', { class: 'items' });
  const side = h('aside', { class: 'details', 'aria-label': t('lib.details') });
  const search = h('input', { type: 'search', placeholder: t('lib.search'), 'aria-label': t('lib.search'), value: m.q, spellcheck: 'false', oninput: () => { m.q = search.value; draw(); } });
  const types = video ? ['mp4', 'webm', 'gif'] : ['png', 'jpg'];
  const opt = (k, options, label) => select(options, m[k], (v) => { m[k] = v; draw(); }, { 'aria-label': label });
  const el = h('section', null,
    h('div', { class: 'tools' }, h('h1', null, t(video ? 'nav.recordings' : 'nav.captures')), count, h('span', { class: 'fill' }),
      h('div', { class: 'search' }, icon('search'), search),
      opt('type', [['', t('lib.all_types')], ...types.map((x) => [x, x.toUpperCase()])], t('lib.type')),
      opt('days', [['0', t('lib.any_time')], ['1', t('lib.today')], ['7', t('lib.week')], ['30', t('lib.month')]], t('lib.time')),
      opt('sort', ['new', 'old', 'name', 'big'].map((s) => [s, t(`sort.${s}`)]), t('lib.sort')),
      choice([['grid', t('lib.grid'), 'grid'], ['list', t('lib.list'), 'list']], view, (v) => { view = v; prefs.set(key, v); draw(); }, { only: true, label: t('lib.view') }),
      btn({ icon: 'folder', tip: t('lib.open_folder'), onclick: () => invoke('open_dir', { video }).catch((e) => toast(e, 'err')) })),
    h('div', { class: 'split' }, box, side));

  function filter() {
    const q = m.q.trim().toLocaleLowerCase();
    const from = m.days === '0' ? 0 : today() - (Number(m.days) - 1) * DAY;
    const order = { new: (a, b) => b.time - a.time, old: (a, b) => a.time - b.time, name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }), big: (a, b) => b.bytes - a.bytes }[m.sort];
    const type = (it) => ext(it).toLowerCase().replace('jpeg', 'jpg');
    return app.lib.items.filter((i) => i.video === video && (!m.type || type(i) === m.type) && i.time >= from && (!q || i.name.toLocaleLowerCase().includes(q))).sort(order);
  }

  function draw() {
    if (!app.lib) { side.hidden = true; return box.replaceChildren(loading()); }
    const all = app.lib.items.filter((i) => i.video === video).length;
    shown = filter();
    for (const p of m.picked) if (!shown.some((i) => i.path === p)) m.picked.delete(p);
    count.textContent = shown.length === all ? number(all) : `${number(shown.length)} / ${number(all)}`;
    if (app.error) box.replaceChildren(empty('alert', t('lib.unreadable'), app.error, btn({ label: t('ui.retry'), onclick: app.reload })));
    else if (!all) box.replaceChildren(empty(video ? 'video' : 'image', t(video ? 'lib.no_videos' : 'lib.no_shots'), t(video ? 'lib.no_videos_hint' : 'lib.no_shots_hint'), btn({ label: t(video ? 'home.record' : 'home.shot'), kind: 'primary', onclick: () => app.start(video) })));
    else if (!shown.length) box.replaceChildren(empty('search', t('lib.no_match'), t('lib.no_match_hint'), btn({ label: t('lib.clear'), onclick: () => { Object.assign(m, { q: '', type: '', days: '0' }); app.go(video ? 'recordings' : 'captures'); } })));
    else box.replaceChildren(h('div', { class: view === 'grid' ? 'grid' : '', role: 'listbox', 'aria-multiselectable': 'true', 'aria-label': t(video ? 'nav.recordings' : 'nav.captures') }, shown.map(view === 'grid' ? tile : line)));
    mark();
  }

  const shell = (it, cls, ...kids) => h('div', { class: cls, tabindex: '-1', role: 'option', 'aria-label': it.name, onclick: (e) => pick(it, e), ondblclick: () => act.open(it), oncontextmenu: (e) => { if (!m.picked.has(it.path)) pick(it, {}); fileMenu(e, it); } }, ...kids);
  function tile(it) {
    const meta = h('div', { class: 'meta num ell' }, [when(it.time), video ? size(it.bytes) : pixels(it.w, it.h)].filter(Boolean).join('  ·  '));
    return shell(it, 'tile', thumb(it, (i) => { meta.textContent = [when(it.time), pixels(i.w, i.h), size(it.bytes)].join('  ·  '); }), h('div', { class: 'cap' }, h('div', { class: 'name ell' }, it.name), meta));
  }
  function line(it) {
    const px = h('span', { class: 'soft num ell' }, pixels(it.w, it.h));
    const fps = video && h('span', { class: 'muted num' });
    return shell(it, `file${video ? ' vid' : ''}`, thumb(it, (i) => { px.textContent = pixels(i.w, i.h); fps.textContent = i.fps ? `${number(i.fps)} fps` : ''; }), h('span', { class: 'name ell' }, it.name), h('span', { class: 'muted' }, ext(it)), px, fps, h('span', { class: 'muted num' }, size(it.bytes)), h('span', { class: 'muted num ell' }, when(it.time)));
  }

  const cells = () => [...box.querySelectorAll('[role=option]')];
  function pick(it, e) {
    const i = shown.indexOf(it);
    if (e.shiftKey && anchor != null && shown[anchor]) {
      m.picked.clear();
      shown.slice(Math.min(anchor, i), Math.max(anchor, i) + 1).forEach((x) => m.picked.add(x.path));
    } else {
      anchor = i;
      if (e.ctrlKey) m.picked.delete(it.path) || m.picked.add(it.path);
      else { m.picked.clear(); m.picked.add(it.path); }
    }
    mark();
    cells()[i]?.focus();
  }
  function mark() {
    const all = cells();
    all.forEach((c, i) => { c.setAttribute('aria-selected', m.picked.has(shown[i].path)); c.tabIndex = -1; });
    const first = shown.findIndex((i) => m.picked.has(i.path));
    if (all.length) all[Math.max(0, first)].tabIndex = 0;
    panel(shown.filter((i) => m.picked.has(i.path)));
  }

  let paneled = '';
  function panel(items) {
    side.hidden = !items.length;
    const now = items.map((i) => i.path + i.time + (i.link ?? i.shared)).join('|');
    if (now === paneled) return; // keep a playing video
    paneled = now;
    if (items.length > 1) {
      return side.replaceChildren(h('h2', null, t('lib.selected', number(items.length))), h('p', { class: 'muted num' }, size(items.reduce((s, i) => s + i.bytes, 0))),
        h('div', { class: 'row' }, btn({ label: t('act.delete'), icon: 'trash', kind: 'danger', onclick: () => act.remove(items) }), btn({ label: t('lib.unselect'), kind: 'ghost', onclick: () => { m.picked.clear(); mark(); } })));
    }
    const it = items[0];
    if (!it) return side.replaceChildren();
    const media = it.video && !isGif(it) ? h('video', { src: src(it), controls: true, preload: 'metadata' }) : h('img', { src: src(it), alt: it.name });
    const facts = h('dl');
    const dir = it.path.slice(0, it.path.length - it.name.length - 1);
    const fill = (i) => facts.replaceChildren(...[[t('info.type'), ext(it)], [t(video ? 'info.resolution' : 'info.dimensions'), pixels(i.w, i.h)], i.secs && [t('info.length'), t('unit.sec', number(i.secs))], i.fps && [t('info.fps'), number(i.fps)], [t('info.size'), size(it.bytes)], [t('info.date'), longDate(it.time)], [t('info.place'), dir]].filter((r) => r && r[1]).flatMap(([a, b]) => [h('dt', null, a), h('dd', null, b)]));
    fill(it);
    if (it.video) info(it).then((i) => i && paneled === now && fill(i));
    const small = (ic, k, run, key) => btn({ icon: ic, tip: t(k), key, kind: 'ghost', onclick: () => run(it) });
    side.replaceChildren(h('div', { class: 'thumb' }, media), h('h2', null, it.name),
      h('div', { class: 'main-acts' },
        canEdit(it) ? btn({ label: t('act.edit'), icon: 'pen', kind: 'primary', onclick: () => act.edit(it) }) : btn({ label: t('act.play'), icon: 'play', kind: 'primary', onclick: () => act.open(it) }),
        canTrim(it) ? btn({ label: t('act.trim'), icon: 'cut', onclick: () => act.trim(it) }) : btn({ label: t('act.copy'), icon: 'copy', onclick: () => act.copy(it) })),
      h('div', { class: 'side-acts' }, canEdit(it) && small('ocr', 'act.text', act.text), canTrim(it) && small('copy', 'act.copy', act.copy), canLink(it) && small('link', it.link ? 'act.copy_link' : 'act.link', act.link), small('save', 'act.save_as', act.save), small('share', 'act.share', act.share), small('folder', 'act.reveal', act.reveal), small('rename', 'act.rename', rename, 'F2'), small('trash', 'act.delete', (i) => act.remove([i]), 'Delete')),
      facts);
  }
  async function rename(it) {
    const to = await act.rename(it);
    if (to) { m.picked.clear(); m.picked.add(to); }
  }

  draw();
  return {
    el,
    refresh: draw,
    key(e, typing) {
      if (e.ctrlKey && e.code === 'KeyF') return search.focus();
      if (typing) {
        if (e.key === 'Escape' && e.target === search) { search.value = m.q = ''; draw(); }
        return;
      }
      if (e.key === 'Escape' && m.picked.size) { m.picked.clear(); return mark(); }
      if (!shown.length || e.target.closest('button')) return;
      if (e.ctrlKey && e.code === 'KeyA') { e.preventDefault(); shown.forEach((i) => m.picked.add(i.path)); return mark(); }
      const list = box.querySelector('.grid');
      const cols = list ? getComputedStyle(list).gridTemplateColumns.split(' ').length : 1;
      const step = { ArrowRight: list ? 1 : 0, ArrowLeft: list ? -1 : 0, ArrowDown: cols, ArrowUp: -cols }[e.key];
      if (step) {
        e.preventDefault();
        const at = cells().indexOf(document.activeElement);
        const to = shown[at < 0 ? 0 : at + step];
        if (to) pick(to, { shiftKey: e.shiftKey });
        return;
      }
      const items = shown.filter((i) => m.picked.has(i.path));
      if (items.length) e.key === 'F2' ? rename(items[0]) : fileKey(e, items);
    },
  };
}
