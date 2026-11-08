'use strict';
/* Notification card: asks the app what to show, shows it, closes on click or by the app's timer. */
const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
const ICON = {
  ok: '<svg viewBox="0 0 20 20"><path d="m4.5 10.5 3.6 3.6 7.4-8"/></svg>',
  err: '<svg viewBox="0 0 20 20"><path d="M10 4.5v6M10 14.2v.3"/><path d="M8.5 3.7 2.8 14a1.7 1.7 0 0 0 1.5 2.5h11.4a1.7 1.7 0 0 0 1.5-2.5L11.5 3.7a1.7 1.7 0 0 0-3 0z"/></svg>',
  info: '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="7"/><path d="M10 9v4.5M10 6.6v.3"/></svg>',
};
(async () => {
  let d = null;
  try { d = await invoke('toast_data'); } catch { /* app is closing */ }
  if (!d) return;
  const card = $('card');
  card.classList.add(d.kind);
  $('t').textContent = d.title;
  $('b').textContent = d.body;
  const lead = $('lead');
  if (d.path) {
    // the capture itself is the picture; a small tick says it was saved
    const url = T.core.convertFileSrc(d.path);
    const el = document.createElement(d.video ? 'video' : 'img');
    if (d.video) { el.muted = true; el.preload = 'metadata'; el.src = `${url}#t=0.1`; } else el.src = url;
    lead.append(el);
    lead.insertAdjacentHTML('beforeend', `<span class="badge">${ICON.ok}</span>`);
    card.classList.add('link');
    card.onclick = () => { invoke('open_path', { path: d.path }).catch(() => {}); invoke('toast_close').catch(() => {}); };
  } else {
    lead.classList.add('plain');
    lead.innerHTML = ICON[d.kind] || ICON.info;
  }
  $('x').onclick = (e) => { e.stopPropagation(); invoke('toast_close').catch(() => {}); };
  $('prog').style.animationDuration = `${d.ms}ms`;
  card.hidden = false;
})();
