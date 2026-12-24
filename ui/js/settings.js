/* Settings: every change is applied at once. */
import { app, btn, choice, dialog, h, invoke, keys, logo, number, prefs, save, select, size, t, toast, toggle } from './core.js';
import { delays, formats, fpsList, heights, qualities } from './dashboard.js';
import { look } from './app.js';

const TABS = ['general', 'capture', 'recording', 'sharing', 'shortcuts', 'appearance', 'storage', 'about'];
export const KEYS = ['shot_key', 'full_key', 'window_key', 'scroll_key', 'again_key', 'text_key', 'video_key', 'pause_key'];
let tab = 'general';

const set = (title, hint, ...controls) => h('div', { class: 'set' }, h('div', { class: 'fill' }, h('div', null, title), hint && h('small', null, hint)), ...controls);
const group = (title, ...rows) => h('div', { class: 'group' }, title && h('h2', null, title), rows);

export function settings(first = tab) {
  const body = h('div', { class: 'page narrow', role: 'tabpanel' });
  const tabs = TABS.map((id) => h('button', { type: 'button', role: 'tab', onclick: () => show(id) }, t(`tab.${id}`)));
  const bar = h('div', { class: 'tabs', role: 'tablist', 'aria-label': t('nav.settings'), onkeydown: (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step) return;
    show(TABS[(TABS.indexOf(tab) + step + TABS.length) % TABS.length]);
    tabs[TABS.indexOf(tab)].focus();
  } }, tabs);
  const s = () => app.cfg.settings;
  /* controls bound to one setting; a refused change goes back to what is stored */
  const apply = async (patch) => { if (!(await save(patch))) show(tab); };
  const sw = (key, title, hint) => set(title, hint, toggle(s()[key], (v) => apply({ [key]: v }), title));
  const pick = (key, title, hint, options, num) => set(title, hint, select(options, s()[key], (v) => apply({ [key]: num ? Number(v) : v }), { 'aria-label': title }));
  const folder = (kind) => {
    const key = `${kind}_dir`, def = app.cfg[`${kind}_default`], now = s()[key] ?? def;
    const field = h('input', { type: 'text', class: 'path', value: now, spellcheck: 'false', 'aria-label': t(`set.${key}`), onchange: () => put(field.value.trim()) });
    const put = async (v) => { await apply({ [key]: v && v !== def ? v : null }); show(tab); };
    return set(t(`set.${key}`), null, field, btn({ icon: 'folder', tip: t('set.choose'), onclick: async () => { const d = await invoke('pick_dir', { start: now }); if (d) put(d); } }), now !== def && btn({ icon: 'undo', tip: t('set.default'), kind: 'ghost', onclick: () => put(null) }));
  };
  const template = (kind, ext) => {
    const key = `${kind}_name`, hint = h('small', null, ' ');
    const look = async () => { hint.textContent = t('set.example', await invoke('preview_name', { template: field.value, ext: ext() })); };
    const field = h('input', { type: 'text', class: 'path', value: s()[key], spellcheck: 'false', 'aria-label': t(`set.${key}`), oninput: look, onchange: () => apply({ [key]: field.value }) });
    look();
    return h('div', { class: 'set' }, h('div', { class: 'fill' }, h('div', null, t(`set.${key}`)), hint), field);
  };
  const modes = (list) => list.map((k) => [k, t(`mode.${k}`)]);

  const pages = {
    general: () => [
      group(null,
        pick('lang', t('set.lang'), null, [['auto', t('set.lang_auto')], ['en', 'English'], ['tr', 'Türkçe']]),
        sw('autostart', t('set.autostart'), t('set.autostart_hint')),
        sw('close_to_tray', t('set.tray'), t('set.tray_hint')),
        sw('notify', t('set.notify'), t('set.notify_hint')))],
    capture: () => {
      const q = h('output', { class: 'num soft' }, String(s().jpg_quality));
      return [group(null,
        pick('shot_mode', t('set.mode'), t('set.mode_hint'), modes(['region', 'window', 'monitor', 'full', 'scroll', 'text'])),
        pick('delay', t('set.delay'), t('set.delay_hint'), delays(), true),
        set(t('set.format'), t('set.format_hint'), select([['png', 'PNG'], ['jpg', 'JPG']], s().shot_format, async (v) => { await apply({ shot_format: v }); show(tab); }, { 'aria-label': t('set.format') })),
        s().shot_format === 'jpg' && set(t('set.jpg_quality'), null, h('input', { type: 'range', min: 10, max: 100, step: 5, value: s().jpg_quality, 'aria-label': t('set.jpg_quality'), oninput: (e) => { q.textContent = e.target.value; }, onchange: (e) => apply({ jpg_quality: Number(e.target.value) }) }), q),
        sw('copy_shot', t('set.copy'), t('set.copy_hint')),
        sw('cursor', t('set.cursor'), t('set.cursor_hint')))];
    },
    recording: () => [
      group(t('set.picture'),
        pick('video_mode', t('set.mode'), t('set.mode_hint'), modes(['region', 'window', 'monitor', 'full'])),
        pick('max_height', t('set.resolution'), t('set.resolution_hint'), heights(), true),
        pick('fps', t('set.fps'), t('set.fps_hint'), fpsList(), true),
        pick('video_quality', t('set.quality'), null, qualities()),
        pick('video_format', t('set.video_format'), t('set.video_format_hint'), formats()),
        pick('max_minutes', t('set.max'), t('set.max_hint'), [...new Set([1, 2, 5, 10, 15, 20, 30, s().max_minutes])].sort((a, b) => a - b).map((n) => [n, t('unit.min', n)]), true)),
      group(t('set.sound'), sw('mic', t('rec.mic'), t('set.mic_hint')), sw('system_audio', t('rec.system'), t('set.system_hint'))),
      group(t('set.extras'), sw('webcam', t('rec.webcam'), t('set.webcam_hint')), sw('clicks', t('rec.clicks'), t('set.clicks_hint')), sw('show_bar', t('set.show_bar'), t('set.show_bar_hint')))],
    sharing: () => sharing(),
    shortcuts: () => [
      group(null, ...KEYS.map(keyRow)),
      printGroup(),
      h('div', { class: 'row' }, h('span', { class: 'muted fill' }, t('key.hint')), btn({ label: t('key.reset'), onclick: async () => {
        if (!(await dialog({ title: t('key.reset'), text: t('key.reset_hint'), ok: t('key.reset') }))) return;
        await save(Object.fromEntries([...KEYS, 'print_any', 'print_skip'].map((k) => [k, app.cfg.defaults[k]])));
        show(tab);
      } }))],
    appearance: () => [
      group(null,
        set(t('look.theme'), t('look.theme_hint'), h('span', { class: 'soft' }, t('look.dark'))),
        set(t('look.view'), null, choice([['grid', t('lib.grid'), 'grid'], ['list', t('lib.list'), 'list']], prefs.get('view_shots', 'grid'), (v) => { prefs.set('view_shots', v); prefs.set('view_videos', v); }, { label: t('look.view') })),
        set(t('look.hints'), t('look.hints_hint'), toggle(prefs.get('hints') !== '0', (v) => { prefs.set('hints', v ? '1' : '0'); look(); }, t('look.hints'))),
        set(t('look.calm'), t('look.calm_hint'), toggle(prefs.get('calm') === '1', (v) => { prefs.set('calm', v ? '1' : '0'); look(); }, t('look.calm'))))],
    storage: () => {
      const items = app.lib?.items ?? [];
      const sum = (v) => items.filter((i) => i.video === v);
      const line = (v) => set(t(v ? 'nav.recordings' : 'nav.captures'), `${t('store.files', number(sum(v).length))}  ·  ${size(sum(v).reduce((a, i) => a + i.bytes, 0))}`, btn({ label: t('lib.open_folder'), onclick: () => invoke('open_dir', { video: v }).catch((e) => toast(e, 'err')) }));
      return [
        group(t('store.places'), folder('shot'), folder('video')),
        group(t('store.names'), template('shot', () => s().shot_format), template('video', () => s().video_format), h('div', { class: 'set' }, h('small', { class: 'fill' }, t('set.tokens')))),
        group(t('store.use'), line(false), line(true), app.lib?.free != null && set(t('store.free'), null, h('span', { class: 'num' }, size(app.lib.free))))];
    },
    about: () => [about(), updates(), h('div', { class: 'row' }, btn({ label: t('help.open'), icon: 'help', onclick: () => app.go('help') }))],
  };

  /* The user's own server. The key goes to the credential store and never comes back to the page. */
  function sharing() {
    const main = set(t('share.on'), t('share.intro'), toggle(s().upload_on, async (v) => { await apply({ upload_on: v }); show(tab); }, t('share.on')));
    const help = h('div', { class: 'row' }, btn({ label: t('share.help'), icon: 'help', onclick: () => invoke('open_server_help').catch((e) => toast(e, 'err')) }));
    if (!s().upload_on) return [group(null, main), help];
    const on = !!s().upload_url, has = app.cfg.upload_key;
    const line = (key, holder) => {
      const title = t(`share.${key}`);
      return set(title, t(`share.${key}_hint`), h('input', { type: 'text', class: 'path', value: s()[`upload_${key}`], placeholder: holder, spellcheck: 'false', 'aria-label': title, onchange: async (e) => { await apply({ [`upload_${key}`]: e.target.value }); show(tab); } }));
    };
    const putKey = async (key) => {
      try { await invoke('upload_key', { key }); app.cfg = await invoke('get_settings'); toast(t(key ? 'share.key_saved' : 'share.key_gone')); } catch (e) { toast(e, 'err'); }
      show(tab);
    };
    const part = (key, name) => set(t(name), t(`share.${key}_hint`), toggle(s()[`upload_${key}`], async (v) => { await apply({ [`upload_${key}`]: v }); show(tab); }, t(name)));
    const auto = (key, text) => set(t(`share.${text}`), t(`share.${text}_hint`), toggle(s()[key], async (v) => {
      if (!v || await dialog({ title: t(`share.${text}_ask`), text: t(`share.${text}_risk`), ok: t('share.auto_on') })) await apply({ [key]: v });
      show(tab);
    }, t(`share.${text}`)));
    const key = h('input', { type: 'password', class: 'path', placeholder: has ? '••••••••••••' : '', autocomplete: 'off', 'aria-label': t('share.key'), onchange: () => key.value.trim() && putKey(key.value) });
    const result = h('small', { role: 'status' }, t('share.test_hint'));
    const test = btn({ label: t('share.test'), disabled: !on, onclick: async () => {
      test.disabled = true;
      result.className = '';
      result.textContent = t('share.testing');
      try { result.textContent = t(await invoke('upload_test') ? 'share.works' : 'share.works_left'); } catch (e) { result.className = 'bad'; result.textContent = String(e); }
      test.disabled = false;
    } });
    return [
      group(null, main, line('url', 'https://ss.example.com'),
        set(t('share.key'), t(has ? 'share.key_there' : 'share.key_hint'), key, has && btn({ icon: 'x', tip: t('share.key_clear'), kind: 'ghost', onclick: () => putKey('') })),
        h('div', { class: 'set' }, h('div', { class: 'fill' }, h('div', null, t('share.test_title')), result), test)),
      group(t('share.what'), part('shots', 'nav.captures'), s().upload_shots && auto('upload_auto', 'auto'), part('videos', 'nav.recordings'), s().upload_videos && auto('upload_auto_video', 'auto_video')),
      group(t('share.other'), line('header', 'Authorization'), line('link', 'url')), help];
  }

  /* What the updater is doing, kept current while the page is open */
  function updates() {
    const text = h('small', { role: 'status' }), b = btn({ label: t('update.check'), onclick: () => {} });
    const row = h('div', { class: 'set' }, h('div', { class: 'fill' }, h('div', null, t('update.title')), text), b);
    const draw = (u) => {
      text.textContent = !u.installed ? t('update.source') : u.step === 'load' ? `${t('update.load', u.version)}  ·  ${u.percent}%` : u.step === 'ready' ? t('update.ready', u.version) : u.step === 'error' ? u.error : u.step ? t(`update.${u.step}`) : t('update.idle');
      text.className = u.step === 'error' ? 'bad' : '';
      b.replaceChildren(t(u.step === 'ready' ? 'update.install' : 'update.check'));
      b.classList.toggle('primary', u.step === 'ready');
      b.disabled = !u.installed || u.step === 'look' || u.step === 'load';
      b.onclick = () => invoke(u.step === 'ready' ? 'update_install' : 'update_check').catch((e) => toast(e, 'err'));
    };
    app.onUpdate = draw;
    draw(app.update);
    return group(null, row, sw('auto_update', t('update.auto'), t('update.auto_hint')));
  }

  /* PrintScreen with anything held, and the combinations that are left to other programs */
  function printGroup() {
    const on = s().print_any, skip = s().print_skip;
    const held = new Set();
    const put = async (list) => { await apply({ print_skip: list }); show(tab); };
    const mod = (m) => {
      const b = btn({ label: m === 'Super' ? 'Win' : m, kind: 'small', 'aria-pressed': 'false', onclick: () => {
        held.delete(m) || held.add(m);
        b.setAttribute('aria-pressed', String(held.has(m)));
      } });
      return b;
    };
    const mods = ['Ctrl', 'Alt', 'Shift', 'Super'];
    return group('PrintScreen',
      set(t('print.any'), t('print.any_hint'), toggle(on, async (v) => { await apply({ print_any: v }); show(tab); }, t('print.any'))),
      on && set(t('print.skip'), t('print.skip_hint'), h('div', { class: 'skips' }, skip.length ? skip.map((k) => h('span', { class: 'skip' }, keys(k), btn({ icon: 'x', tip: t('print.remove'), kind: 'small ghost', onclick: () => put(skip.filter((o) => o !== k)) }))) : h('span', { class: 'muted' }, t('print.none')))),
      on && set(t('print.add'), t('print.add_hint'), h('div', { class: 'skips add' }, mods.map(mod), keys('PrintScreen'), btn({ label: t('print.add_button'), kind: 'small primary', onclick: () => put([...skip, [...mods.filter((m) => held.has(m)), 'PrintScreen'].join('+')]) }))));
  }

  function keyRow(key) {
    const label = t(`key.${key}`);
    const note = h('small', null, t(`key.${key}_hint`));
    const draw = (v) => box.replaceChildren(v ? keys(v) : h('span', { class: 'muted' }, t('key.off')));
    const box = h('div', { class: 'keybox', tabindex: '0', role: 'button', 'aria-label': `${label}: ${s()[key] || t('key.off')}` });
    const say = (text) => { box.classList.toggle('wrong', !!text); note.className = text ? 'bad' : ''; note.textContent = text || t(`key.${key}_hint`); };
    const put = async (v) => {
      const twin = v && KEYS.find((k) => k !== key && s()[k].toLowerCase() === v.toLowerCase());
      if (twin) return say(t('key.twin', t(`key.${twin}`)));
      try { if (v) await invoke('check_key', { key: v }); } catch (e) { return say(String(e)); }
      say('');
      if (await save({ [key]: v })) show(tab, key);
    };
    box.addEventListener('focus', async () => { await invoke('set_hotkeys', { on: false }); if (document.activeElement === box) { box.dataset.on = ''; box.textContent = t('key.press'); } });
    box.addEventListener('blur', () => { delete box.dataset.on; draw(s()[key]); invoke('set_hotkeys', { on: true }); });
    box.addEventListener('keydown', (e) => {
      if (e.key === 'Tab') return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') return box.blur();
      if (['Control', 'Alt', 'Shift', 'Meta', 'AltGraph'].includes(e.key)) return;
      if (['Backspace', 'Delete'].includes(e.key) && !e.ctrlKey && !e.altKey) return void put('');
      const c = combo(e);
      c ? put(c) : say(t('key.invalid'));
    });
    // Windows reports PrintScreen only when it is let go
    box.addEventListener('keyup', (e) => { if (e.code === 'PrintScreen' && box.dataset.on != null) put(combo(e)); });
    draw(s()[key]);
    return h('div', { class: 'set', 'data-key-row': key }, h('div', { class: 'fill' }, h('div', null, label), note), box, btn({ icon: 'x', tip: t('key.clear'), kind: 'ghost', onclick: () => put(''), disabled: !s()[key] }));
  }

  function show(id) {
    tab = id;
    app.onUpdate = null;
    tabs.forEach((b, i) => { b.setAttribute('aria-selected', TABS[i] === id); b.tabIndex = TABS[i] === id ? 0 : -1; });
    body.replaceChildren(...pages[id]().filter(Boolean));
  }
  show(first);
  return { el: h('section', null, bar, h('div', { class: 'scroll' }, body)), refresh: () => { if (tab === 'storage' && !body.contains(document.activeElement)) show(tab); } };
}

/* A shortcut like "Ctrl+Alt+S" from a key press; null when it would get in the way of typing or
   belongs to Windows. */
function combo(e) {
  const c = e.code;
  const key = /^Key[A-Z]$/.test(c) ? c.slice(3) : /^Digit\d$/.test(c) ? c.slice(5) : /^F\d{1,2}$/.test(c) || ['Space', 'PrintScreen', 'Insert', 'Home', 'End', 'PageUp', 'PageDown'].includes(c) ? c : null;
  if (!key) return null;
  const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Super'].filter(Boolean);
  const all = [...mods, key].join('+');
  if (['Alt+F4', 'Alt+Space', 'F1', 'F12', 'Ctrl+C', 'Ctrl+V', 'Ctrl+X', 'Ctrl+Z', 'Ctrl+A', 'Ctrl+S'].includes(all) || e.metaKey) return null;
  const alone = /^F\d/.test(key) || key === 'PrintScreen';
  return alone || e.ctrlKey || e.altKey ? all : null;
}

export const about = () => h('div', { class: 'group about' }, logo(), h('div', { class: 'fill' }, h('h1', null, 'Shutter'), h('div', { class: 'muted num' }, t('about.version', app.cfg.version)), h('p', { class: 'soft' }, t('about.text'))), btn({ label: t('about.repo'), onclick: () => invoke('open_repo').catch((e) => toast(e, 'err')) }));
