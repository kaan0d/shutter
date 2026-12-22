'use strict';
/* Notification card: asks the app what to show, shows it, closes on click or by the app's timer. */
const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
(async () => {
  let d = null;
  try { d = await invoke('toast_data'); } catch { /* app is closing */ }
  if (!d) return;
  const card = $('card');
  $('t').textContent = d.title;
  $('b').textContent = d.body;
  if (d.path) {
    // the capture itself is the picture
    const url = T.core.convertFileSrc(d.path);
    const el = document.createElement(d.video ? 'video' : 'img');
    if (d.video) { el.muted = true; el.preload = 'metadata'; el.src = `${url}#t=0.1`; } else el.src = url;
    $('lead').append(el);
    card.classList.add('link');
    card.onclick = () => { invoke('open_path', { path: d.path }).catch(() => {}); invoke('toast_close').catch(() => {}); };
  }
  $('x').onclick = (e) => { e.stopPropagation(); invoke('toast_close').catch(() => {}); };
  card.hidden = false;
})();
