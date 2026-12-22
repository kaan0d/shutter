// Draws the pictures of the OCR measuring set from src-tauri/testdata/ocr/cases.json.
// Half are drawn by Edge (web text), half by GDI with ClearType (classic Windows programs).
// Usage: node scripts/ocr-set.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const dir = fileURLToPath(new URL('../src-tauri/testdata/ocr/', import.meta.url));
const cases = JSON.parse(readFileSync(dir + 'cases.json', 'utf8'));
const EDGE = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', PORT = 9444, PAD = 8;

// tabs become columns, equally wide for both renderers
for (const c of cases) {
  c.rows = c.text.split('\n').map((l) => l.split('\t'));
  c.cols = c.rows[0].map((_, i) => Math.ceil(Math.max(...c.rows.map((r) => (r[i] ?? '').length)) * c.size * 0.62 + 24));
}

async function web(list) {
  const profile = mkdtempSync(join(tmpdir(), 'ocr-set-'));
  const edge = spawn(EDGE, ['--headless=new', `--remote-debugging-port=${PORT}`, `--user-data-dir=${profile}`, '--no-first-run', '--force-device-scale-factor=1', 'about:blank'], { stdio: 'ignore' });
  const gone = new Promise((r) => edge.on('exit', r));
  let page;
  for (let i = 0; i < 50 && !page; i++) {
    await new Promise((r) => setTimeout(r, 200));
    page = await fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json()).then((l) => l.find((p) => p.type === 'page')).catch(() => null);
  }
  if (!page) { edge.kill(); throw new Error('Edge did not start'); }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r) => { ws.onopen = r; });
  let id = 0;
  const wait = new Map();
  ws.onmessage = (m) => { const d = JSON.parse(m.data); wait.get(d.id)?.(d.result); };
  const send = (method, params = {}) => new Promise((r) => { wait.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
  const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');
  for (const c of list) {
    const lines = c.rows.map((r) => `<div>${r.map((t, i) => (r.length > 1 ? `<span style="display:inline-block;width:${c.cols[i]}px">${esc(t)}</span>` : esc(t))).join('') || '&nbsp;'}</div>`).join('');
    const html = `<body style="margin:0;background:${c.bg}"><div id="c" style="width:max-content;padding:${PAD}px;white-space:pre;color:${c.fg};background:${c.bg};font:${c.size}px/1.45 '${c.font}'">${lines}</div>`;
    const { result } = await send('Runtime.evaluate', { returnByValue: true, awaitPromise: true, expression: `document.documentElement.innerHTML=${JSON.stringify(html)};document.fonts.ready.then(()=>{const r=c.getBoundingClientRect();return [Math.ceil(r.width),Math.ceil(r.height)]})` });
    const [width, height] = result.value;
    const { data } = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true, clip: { x: 0, y: 0, width, height, scale: 1 } });
    writeFileSync(`${dir}${c.id}.png`, Buffer.from(data, 'base64'));
  }
  send('Browser.close');
  await gone;
  // Edge's helpers write for a moment after it has closed
  for (let i = 0; i < 20; i++) {
    try { rmSync(profile, { recursive: true, force: true }); return; } catch { await new Promise((r) => setTimeout(r, 300)); }
  }
  console.warn(`left behind: ${profile}`);
}

function gdi(list) {
  const script = `
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$in=[IO.StreamReader]::new([Console]::OpenStandardInput(),[Text.Encoding]::UTF8).ReadToEnd() | ConvertFrom-Json
$flags=[Windows.Forms.TextFormatFlags]'NoPadding,NoPrefix,SingleLine'
$big=New-Object Drawing.Size 9999,9999
foreach($c in $in){
  $font=New-Object Drawing.Font($c.font,[single]$c.size,[Drawing.FontStyle]::Regular,[Drawing.GraphicsUnit]::Pixel)
  $step=[int][Math]::Ceiling($font.GetHeight()*1.1); $w=0
  foreach($r in $c.rows){ $x=0; for($i=0;$i -lt $r.Count;$i++){ if($r.Count -gt 1){$x+=$c.cols[$i]}else{$x=[Windows.Forms.TextRenderer]::MeasureText($r[$i],$font,$big,$flags).Width} }; if($x -gt $w){$w=$x} }
  $bmp=New-Object Drawing.Bitmap(($w+${2 * PAD}),($step*$c.rows.Count+${2 * PAD}),[Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $g=[Drawing.Graphics]::FromImage($bmp); $bg=[Drawing.ColorTranslator]::FromHtml($c.bg); $fg=[Drawing.ColorTranslator]::FromHtml($c.fg); $g.Clear($bg)
  $g.TextRenderingHint=[Drawing.Text.TextRenderingHint]::ClearTypeGridFit; $y=${PAD}
  foreach($r in $c.rows){ $x=${PAD}; for($i=0;$i -lt $r.Count;$i++){ [Windows.Forms.TextRenderer]::DrawText($g,$r[$i],$font,(New-Object Drawing.Point $x,$y),$fg,$bg,$flags); $x+=$c.cols[$i] }; $y+=$step }
  $g.Dispose(); $bmp.Save($c.out,[Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}`;
  const input = JSON.stringify(list.map((c) => ({ ...c, out: `${dir}${c.id}.png` })));
  const r = spawnSync('powershell', ['-NoProfile', '-EncodedCommand', Buffer.from(script, 'utf16le').toString('base64')], { input });
  if (r.status) throw new Error(r.stderr.toString());
}

gdi(cases.filter((c) => c.gdi));
await web(cases.filter((c) => !c.gdi));
console.log(`${cases.length} pictures`);
