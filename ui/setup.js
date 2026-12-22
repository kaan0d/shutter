/* The setup window: choices, progress, done; or the same for removing the app. */
import { btn, h, here, icon, invoke, keys, loadLang, logo, number, size, t, toggle } from './js/core.js';

const info = await invoke('setup_info');
await loadLang(info.lang);
const want = { models: true, desktop: info.desktop, autostart: info.autostart };
let settings = false;

const mark = logo();
// the mark draws three of its blades as one path; here each one lights up by itself
const joined = mark.querySelector('path:last-child');
joined.replaceWith(...joined.getAttribute('d').match(/M[^z]+z/g).map((d) => { const b = joined.cloneNode(); b.setAttribute('d', d); return b; }));
const blades = [...mark.querySelectorAll('path')];
const main = h('main', { 'aria-live': 'polite' });
const close = () => here().close();
// how many of the four blades are lit; at rest the mark looks as always
const light = (part) => blades.forEach((b, i) => { b.style.opacity = part == null ? '' : part * 4 >= i + 1 ? 1 : 0.16; });

const show = (title, text, body, ...foot) => main.replaceChildren(h('h1', null, title), h('p', null, text), ...[body].filter(Boolean), h('footer', null, h('span'), foot));
const option = (label, hint, on, change) => h('label', null, h('span', null, label, hint && h('small', null, hint)), toggle(on, change));

function ask() {
  light(null);
  const need = h('span', { class: 'num' });
  const count = () => { const n = info.base + (want.models ? info.models : 0); need.textContent = n ? t('setup.need', size(n)) : t('setup.none'); };
  show(t(info.installed ? 'setup.update' : 'setup.title'), t('setup.intro'), h('div', { class: 'opts' },
    // always part of it, so a line without a switch
    info.base > 0 && h('div', null, h('span', null, 'ffmpeg', h('small', null, t('setup.ffmpeg_hint', size(info.base)))), h('b', null, t('setup.required'))),
    info.models > 0 && option(t('setup.models'), t('setup.models_hint', size(info.models)), want.models, (v) => { want.models = v; count(); }),
    option(t('setup.desktop'), null, want.desktop, (v) => { want.desktop = v; }),
    option(t('set.autostart'), null, want.autostart, (v) => { want.autostart = v; })),
  btn({ label: t(info.installed ? 'setup.go_update' : 'setup.go'), kind: 'primary', onclick: install }));
  main.querySelector('footer span').replaceWith(need);
  count();
  main.querySelector('footer .btn').focus();
}

async function install() {
  const fill = h('i'), done = h('span', { class: 'num' }), part = h('span', { class: 'num' });
  show(t('setup.busy'), t('setup.copy'), h('div', null, h('div', { class: 'track', role: 'progressbar', 'aria-label': t('setup.busy') }, fill), h('div', { class: 'nums' }, done, part)));
  const text = main.querySelector('p');
  light(0);
  const stop = await here().listen('progress', ({ payload: p }) => {
    const at = p.total ? p.done / p.total : 0;
    text.textContent = t(p.step);
    fill.style.width = `${at * 100}%`;
    light(at);
    if (p.total) { done.textContent = `${size(p.done)} ${t('setup.of', size(p.total))}`; part.textContent = `${number(Math.floor(at * 100))}%`; }
  });
  try {
    await invoke('setup_install', want);
    light(null);
    show(t('setup.done'), '', null, btn({ label: t('ui.close'), kind: 'ghost', onclick: close }), btn({ label: t('setup.open'), kind: 'primary', onclick: () => invoke('setup_open').catch(fail) }));
    if (info.key) {
      const [a, b] = t('setup.done_hint', '\n').split('\n');
      main.querySelector('p').append(a, keys(info.key), b);
    }
    main.querySelector('.primary').focus();
  } catch (e) { fail(e, install); } finally { stop(); }
}

function fail(e, again) {
  light(null);
  show(t('setup.failed'), String(e), null, btn({ label: t('ui.close'), kind: 'ghost', onclick: close }), again && btn({ label: t('ui.retry'), kind: 'primary', onclick: again }));
  main.querySelector('p').className = 'bad';
}

function askRemove() {
  show(t('setup.remove'), t('setup.remove_hint'), h('div', { class: 'opts' }, option(t('setup.settings'), null, settings, (v) => { settings = v; })),
    btn({ label: t('ui.cancel'), kind: 'ghost', onclick: close }), btn({ label: t('setup.remove_go'), kind: 'danger', onclick: remove }));
}
async function remove() {
  show(t('setup.removing'), '');
  try {
    await invoke('setup_uninstall', { settings });
    light(0);
    show(t('setup.removed'), t('setup.remove_hint'), null, btn({ label: t('ui.close'), kind: 'primary', onclick: close }));
  } catch (e) { fail(e, remove); }
}

document.body.append(h('div', { class: 'mark', 'data-tauri-drag-region': true }, mark, h('small', { class: 'num' }, info.version)), main,
  h('button', { type: 'button', class: 'close', 'aria-label': t('ui.close'), onclick: close }, icon('x')));
addEventListener('contextmenu', (e) => e.preventDefault());
if (info.uninstall) askRemove(); else ask();
