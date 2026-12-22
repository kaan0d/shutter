/* Help and about: the shortcuts in use, short answers, version. */
import { app, h, icon, keys, t } from './core.js';
import { about, KEYS } from './settings.js';

export function help() {
  const s = app.cfg.settings;
  const line = (label, combo) => h('div', null, h('span', null, label), combo ? keys(combo) : h('span', { class: 'muted' }, t('key.off')));
  const local = [['home.shot', 'Ctrl+N'], ['home.record', 'Ctrl+Shift+N'], ['help.pages', 'Ctrl+1…6'], ['lib.search', 'Ctrl+F'], ['act.open', 'Enter'], ['act.edit', 'Ctrl+E'], ['act.copy', 'Ctrl+C'], ['act.rename', 'F2'], ['act.delete', 'Delete'], ['edit.undo', 'Ctrl+Z'], ['edit.redo', 'Ctrl+Y'], ['edit.save', 'Ctrl+S'], ['edit.copy_file', 'Ctrl+Shift+S'], ['help.pan', 'Space'], ['help.zoom', 'Ctrl+0']];
  const part = (title, ...rest) => h('div', { class: 'group' }, h('h2', null, title), rest);
  return { el: h('section', { class: 'scroll' }, h('div', { class: 'page narrow' }, about(),
    part(t('help.global'), h('div', { class: 'keys' }, KEYS.map((k) => line(t(`key.${k}`), s[k])))),
    part(t('help.local'), h('div', { class: 'keys' }, local.map(([k, c]) => line(t(k), c)))),
    part(t('help.answers'), ['pick', 'pause', 'scroll', 'sound', 'tray', 'edit'].map((q) => h('details', { class: 'q' }, h('summary', null, icon('chevron'), t(`q.${q}`)), h('p', null, t(`q.${q}_a`))))))) };
}
