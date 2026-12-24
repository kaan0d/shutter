// node docs/art/make.mjs [folder]: makes the pictures of the guides. Shows the real pages of ui/ with
// example files, and the drawings of pictures.html, in a hidden Edge.
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { basename, extname, join } from 'node:path';

const root = join(import.meta.dirname, '..', '..'), out = process.argv[2] ?? join(root, 'docs', 'pictures');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(out, { recursive: true });

const shots = {}; // pictures made on the way, for use in others
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.png': 'image/png' };
const web = createServer((q, a) => {
  const p = new URL(q.url, 'http://x').pathname;
  try {
    const body = p.startsWith('/shot/') ? shots[basename(p)] : readFileSync(join(root, p.startsWith('/art/') ? 'docs' : 'ui', p));
    a.writeHead(200, { 'content-type': types[extname(p)] }).end(body);
  } catch { a.writeHead(404).end(); }
});
await new Promise((r) => web.listen(0, '127.0.0.1', r));
const site = `http://127.0.0.1:${web.address().port}`;

/* Stands in for the app behind the pages. */
const time = new Date(2026, 5, 12, 18, 40).getTime();
const item = (name, w, h, bytes, i, shared) => ({ name, path: name, video: false, time: time - i * 3600e3, bytes, w, h, link: shared ? 'https://ss.example.com/k7Qm2xVb9TaZ.png' : null, shared });
const settings = { shot_dir: null, shot_name: 'ss', shot_format: 'png', jpg_quality: 90, video_dir: null, video_name: 'video', video_quality: 'medium', fps: 30, cursor: true, max_minutes: 10, copy_shot: false, notify: true, shot_key: 'Ctrl+Alt+S', video_key: 'Ctrl+Alt+R', full_key: '', window_key: '', scroll_key: '', text_key: '', again_key: '', pause_key: '', print_any: true, print_skip: [], lang: 'en', autostart: false, auto_update: true, close_to_tray: true, shot_mode: 'region', video_mode: 'region', delay: 0, max_height: 0, mic: false, system_audio: false, webcam: false, clicks: false, show_bar: false, video_format: 'mp4', upload_on: true, upload_shots: true, upload_videos: true, upload_url: 'https://ss.example.com', upload_header: 'Authorization', upload_link: 'url', upload_auto: false, upload_auto_video: false };
const answers = {
  get_settings: { settings, defaults: settings, shot_default: '', video_default: '', lang: 'en', version: '0.3.0', ffmpeg: true, upload_key: true },
  library: { items: [item('mountains.png', 1200, 700, 32074, 0, true), item('trip-to-lisbon.png', 1200, 700, 39709, 1), item('route-map.png', 1200, 700, 24112, 2), item('visitors.png', 1200, 700, 8352, 3)], free: 2e11 },
  update_state: { step: 'none' },
  toast_data: { kind: 'ok', title: 'Link copied', body: 'mountains.png', path: 'mountains.png', video: false, link: true, auto: false, saved: true, lang: 'en', ms: 1e9 },
};
const app = `window.__TAURI__ = (() => {
  const answers = ${JSON.stringify(answers)}, off = async () => () => {};
  const win = new Proxy({}, { get: (_, k) => (k === 'then' ? undefined : /^(is|on|listen)/.test(k) ? async () => (/^is/.test(k) ? false : () => {}) : async () => null) });
  return { core: { invoke: async (c) => structuredClone(answers[c] ?? null), convertFileSrc: (p) => '/art/' + p }, event: { listen: off, emit: off }, webviewWindow: { getCurrentWebviewWindow: () => win }, window: { getCurrentWindow: () => win } };
})();`;

const port = 9455, edge = spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${mkdtempSync(join(tmpdir(), 'art-'))}`, '--no-first-run', '--inprivate', '--disable-sync', '--hide-scrollbars', 'about:blank'], { stdio: 'ignore' });
process.on('exit', () => edge.kill());
let page;
for (let i = 0; !page && i < 50; i++) { await sleep(200); page = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json()).then((l) => l.find((x) => x.type === 'page'), () => null); }
const ws = new WebSocket(page.webSocketDebuggerUrl), wait = new Map();
await new Promise((r) => { ws.onopen = r; });
let id = 0;
ws.onmessage = (m) => { const d = JSON.parse(m.data); wait.get(d.id)?.(d); if (d.method === 'Runtime.exceptionThrown') console.log('page error:', d.params.exceptionDetails.exception?.description); };
const send = (method, params = {}) => new Promise((r) => { wait.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
const run = async (js) => { const r = await send('Runtime.evaluate', { expression: js, awaitPromise: true, returnByValue: true }); if (r.result.exceptionDetails) throw new Error(js + '\n' + r.result.exceptionDetails.exception.description); return r.result.result.value; };
const open = async (path, width, height) => { await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 2, mobile: false }); await send('Page.navigate', { url: site + path }); await sleep(900); };
const save = async (name, clip) => {
  const r = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true, clip: { ...clip, scale: 1 } });
  shots[name + '.png'] = Buffer.from(r.result.data, 'base64');
  if (name !== 'panel-plain') writeFileSync(join(out, name + '.png'), shots[name + '.png']); // only part of a cover
};
/* Numbers or a ring on elements of a real page. */
const mark = (list) => run(`(() => { for (const [find, label, dx = 0] of ${JSON.stringify(list)}) {
  const r = (0, eval)(find).getBoundingClientRect(), m = document.createElement('div');
  m.textContent = label;
  m.style.cssText = label ? 'position:fixed;z-index:99;display:grid;place-items:center;width:26px;height:26px;border-radius:50%;background:#ffcf8a;color:#1c1d20;font:700 14px/1 var(--font);left:' + (r.left - 38 + dx) + 'px;top:' + (r.top + r.height / 2 - 13) + 'px'
    : 'position:fixed;z-index:99;border:2.5px solid #ffcf8a;border-radius:9px;left:' + (r.left - 4) + 'px;top:' + (r.top - 4) + 'px;width:' + (r.width + 8) + 'px;height:' + (r.height + 8) + 'px';
  (document.querySelector('dialog[open]') ?? document.body).append(m); } })()`);

await send('Runtime.enable'); await send('Page.enable');
await send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } });
await send('Page.addScriptToEvaluateOnNewDocument', { source: app });

await open('/toast.html', 380, 300);
await save('panel-plain', { x: 0, y: 0, width: 380, height: 300 });
await run(`document.querySelector('.top b').textContent = 'Screenshot saved'`);
await mark([[`[...document.querySelectorAll('.acts button')].find((b) => b.title === 'Upload and copy link')`, '']]);
await save('panel', { x: 0, y: 0, width: 380, height: 300 });

await open('/index.html', 1080, 580);
await save('home', { x: 0, y: 0, width: 1080, height: 580 });

await open('/index.html', 960, 640);
await run(`[...document.querySelectorAll('nav button')].find((b) => b.textContent === 'Settings').click()`); await sleep(400);
await run(`[...document.querySelectorAll('[role=tab]')].find((b) => b.textContent === 'Sharing').click()`); await sleep(500);
await mark([[`document.querySelector('[aria-label="Share with a link"]')`, '1'], [`document.querySelector('[aria-label="Server address"]')`, '2'], [`document.querySelector('[aria-label="Secret key"]')`, '3'], [`[...document.querySelectorAll('button')].find((b) => b.textContent === 'Test')`, '4']]);
await save('sharing', { x: 0, y: 0, width: 960, height: 610 });

await open('/index.html', 960, 440);
await run(`[...document.querySelectorAll('nav button')].find((b) => b.textContent === 'Captures').click()`); await sleep(900);
const at = await run(`(() => { const r = document.querySelector('[role=option]').getBoundingClientRect(); return [r.left + 150, r.top + 20]; })()`);
await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: at[0], y: at[1], button: 'right', clickCount: 1 });
await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: at[0], y: at[1], button: 'right', clickCount: 1 }); await sleep(400);
await mark([[`[...document.querySelectorAll('button')].find((b) => b.textContent.includes('Remove from server'))`, '']]);
await save('remove', { x: 0, y: 0, width: 960, height: 440 });

await open('/art/pictures.html', 1240, 900);
for (const f of await run(`[...document.querySelectorAll('figure')].map((f) => { const r = f.getBoundingClientRect(); return { id: f.id, x: r.x + scrollX, y: r.y + scrollY, width: r.width, height: r.height }; })`)) {
  const { id: name, ...clip } = f;
  await save(name, clip);
}
await send('Browser.close'); web.close(); process.exit(0);
