/* The webcam picture inside a recorded area. It can be dragged. */
import { h, invoke } from './js/core.js';

document.body.setAttribute('data-tauri-drag-region', '');
try {
  const video = h('video', { muted: true });
  video.srcObject = await navigator.mediaDevices.getUserMedia({ video: { width: 640, height: 480 } });
  document.body.append(video);
  await video.play();
  await invoke('cam_state', { ok: true });
} catch (e) {
  console.error(e);
  invoke('cam_state', { ok: false });
}
