/* A ring that opens at every click; the app moves the window to the mouse. */
import { h, here } from './js/core.js';

const ring = h('i');
document.body.append(ring);
here().listen('click', () => {
  ring.classList.remove('go');
  void ring.offsetWidth; // starts the animation again
  ring.classList.add('go');
});
