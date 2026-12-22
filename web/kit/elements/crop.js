// A picture in a square frame that the user moves and zooms until the frame shows what is wanted,
// as for a profile picture. Nothing leaves the page: the result is pixels.
import { Light, define, fire, plain } from '../core/dom.js';
import './field.js';

const MOST = 8; // times larger than the whole picture in the frame
const VIEW = 512; // pixels of the frame's own drawing, whatever its size on the page

export class Crop extends Light {
  static observedAttributes = ['size', 'shape', 'label', 'disabled', 'demo'];
  #canvas = null;
  #slider = null;
  #none = null;
  #image = null; // an ImageBitmap or a canvas
  #zoom = 1; // 1: the whole picture is in the frame
  #at = [0, 0]; // the point of the picture in the middle of the frame, in its pixels
  #drag = null;

  make() {
    this.innerHTML = '<span class="ak-crf"><canvas class="ak-crv" tabindex="0" role="img"></canvas><span class="ak-cre">No picture</span></span><ak-slider class="ak-crz" label="Zoom" min="1" max="8" step="0.01" value="1" no-value></ak-slider>';
    this.#canvas = this.querySelector('canvas');
    this.#canvas.width = this.#canvas.height = VIEW;
    this.#slider = this.querySelector('ak-slider');
    this.#none = this.querySelector('.ak-cre');
    this.#slider.addEventListener('input', (e) => { e.stopPropagation(); this.#set(this.#slider.value, this.#at, true); });
    this.#slider.addEventListener('change', (e) => e.stopPropagation());
    const c = this.#canvas;
    c.addEventListener('pointerdown', (e) => {
      if (!this.#image || this.disabled) return;
      c.setPointerCapture(e.pointerId);
      this.#drag = { x: e.clientX, y: e.clientY, at: [...this.#at] };
    });
    c.addEventListener('pointermove', (e) => {
      if (!this.#drag) return;
      const by = VIEW / (c.clientWidth || VIEW) / this.#scale();
      this.#set(this.#zoom, [this.#drag.at[0] - (e.clientX - this.#drag.x) * by, this.#drag.at[1] - (e.clientY - this.#drag.y) * by], true);
    });
    for (const name of ['pointerup', 'pointercancel']) c.addEventListener(name, () => { this.#drag = null; });
    c.addEventListener('wheel', (e) => {
      if (!this.#image || this.disabled) return;
      e.preventDefault();
      this.#set(this.#zoom * Math.exp(-e.deltaY * 0.0015), this.#at, true);
    }, { passive: false });
    c.addEventListener('keydown', (e) => {
      if (!this.#image || this.disabled) return;
      const step = (VIEW / this.#scale()) * 0.05;
      const move = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
      if (move) this.#set(this.#zoom, [this.#at[0] + move[0], this.#at[1] + move[1]], true);
      else if (e.key === '+' || e.key === '=') this.#set(this.#zoom * 1.1, this.#at, true);
      else if (e.key === '-') this.#set(this.#zoom / 1.1, this.#at, true);
      else return;
      e.preventDefault();
    });
    this.update();
    if (this.hasAttribute('demo')) this.#show(sample());
  }

  update(name) {
    if (!this.#canvas) return;
    const label = this.getAttribute('label') || 'Picture';
    this.#canvas.setAttribute('aria-label', this.#image ? `${label}. Drag to move it, the wheel or the slider to zoom.` : `${label}. No picture`);
    this.#slider.toggleAttribute('disabled', !this.#image || this.disabled);
    this.#none.hidden = !!this.#image;
    if (name === 'demo' && this.hasAttribute('demo') && !this.#image) this.#show(sample());
  }

  /** Pixels of the frame's drawing for one pixel of the picture. */
  #scale(zoom = this.#zoom) {
    return (VIEW / Math.max(this.#image.width, this.#image.height)) * zoom;
  }

  /** Takes a zoom and a middle, kept inside what makes sense, and draws. */
  #set(zoom, at, tell) {
    if (!this.#image) return;
    const i = this.#image;
    this.#zoom = Math.max(1, Math.min(MOST, Number(zoom) || 1));
    const half = VIEW / this.#scale() / 2;
    // A side that fills the frame stays filled; one that does not is held in the middle.
    const keep = (v, size) => (size <= half * 2 ? size / 2 : Math.max(half, Math.min(size - half, v)));
    this.#at = [keep(at[0], i.width), keep(at[1], i.height)];
    if (Math.abs(this.#slider.value - this.#zoom) > 0.005) this.#slider.value = Math.round(this.#zoom * 100) / 100;
    this.#draw(this.#canvas, VIEW);
    if (tell) fire(this, 'change', { zoom: this.#zoom, x: this.#at[0] / i.width, y: this.#at[1] / i.height });
  }

  #draw(canvas, side) {
    const g = canvas.getContext('2d');
    g.clearRect(0, 0, side, side);
    if (!this.#image) return;
    const s = this.#scale() * (side / VIEW);
    g.imageSmoothingQuality = 'high';
    g.drawImage(this.#image, side / 2 - this.#at[0] * s, side / 2 - this.#at[1] * s, this.#image.width * s, this.#image.height * s);
  }

  #show(image) {
    this.#image = image;
    this.update();
    if (!image) return this.#draw(this.#canvas, VIEW);
    // To begin with the frame is filled: the shorter side fits.
    this.#set(Math.max(image.width, image.height) / Math.min(image.width, image.height), [image.width / 2, image.height / 2], false);
  }

  /** Shows a picture file. Rejects with a sentence when the browser cannot read it as a picture. */
  async load(file) {
    let image;
    try {
      image = await createImageBitmap(file, { imageOrientation: 'from-image' });
    } catch {
      throw new Error('This file is not a picture the browser can read');
    }
    if (!image.width || !image.height) throw new Error('This picture is empty');
    this.#show(image);
    fire(this, 'loaded', { width: image.width, height: image.height });
    return { width: image.width, height: image.height };
  }

  /** Takes the picture away. */
  clear() { this.#show(null); }

  /** What the frame shows, as ImageData of `size` x `size` pixels (the attribute when left out). null without a picture. */
  picture(size) {
    if (!this.#image) return null;
    const side = Math.max(1, Math.round(Number(size) || this.size));
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = side;
    this.#draw(canvas, side);
    return canvas.getContext('2d').getImageData(0, 0, side, side);
  }

  /** How many pixels of the picture one pixel of the result stands for: above 1 the result is sharp, below it is stretched. */
  get detail() {
    return this.#image ? VIEW / this.#scale() / this.size : 0;
  }

  get size() { return Number(this.getAttribute('size')) || 256; }
  set size(n) { this.setAttribute('size', String(n)); }
  get zoom() { return this.#zoom; }
  set zoom(z) { this.#set(z, this.#at, false); }
  get natural() { return this.#image ? { width: this.#image.width, height: this.#image.height } : null; }
  get empty() { return !this.#image; }
  get disabled() { return this.hasAttribute('disabled'); }
  set disabled(on) { this.toggleAttribute('disabled', !!on); }

  static describe = {
    ...plain,
    tag: 'ak-crop',
    purpose: 'A picture in a square frame that the user moves and zooms until the frame shows what is wanted, as for a profile picture. The result is pixels of a fixed size, so an app needs no picture decoder. A picture with clear parts keeps them.',
    attributes: [
      { name: 'size', type: 'number', default: '256', description: 'The side of the result in pixels.' },
      { name: 'shape', type: '"square" | "round"', default: 'square', description: 'How the frame looks. The result is always square.' },
      { name: 'label', type: 'string', description: 'What the picture is, for screen readers.' },
      { name: 'disabled', type: 'boolean', description: 'It cannot be moved or zoomed.' },
      { name: 'demo', type: 'boolean', description: 'Shows a drawn picture, for the gallery and for a page that is tried without files.' },
    ],
    properties: [
      { name: 'zoom', type: 'number', description: '1 shows the whole picture, 8 is the most.' },
      { name: 'natural', type: '{ width, height } | null', readonly: true, description: 'The size of the picture that was loaded.' },
      { name: 'detail', type: 'number', readonly: true, description: 'Pixels of the picture for one pixel of the result. Below 1 the result is stretched and looks soft.' },
      { name: 'empty', type: 'boolean', readonly: true, description: 'No picture is loaded.' },
      { name: 'disabled', type: 'boolean', description: 'Whether it can be used.' },
    ],
    methods: [
      { name: 'load(file)', description: 'Shows a picture from a File or Blob and answers its size. Rejects with a sentence when it is not a picture the browser can read.' },
      { name: 'picture(size)', description: 'What the frame shows, as ImageData (red, green, blue, cover for every pixel). null without a picture.' },
      { name: 'clear()', description: 'Takes the picture away.' },
    ],
    events: [
      { name: 'loaded', detail: '{ width, height }', description: 'A picture was read.' },
      { name: 'change', detail: '{ zoom, x, y }', description: 'The user moved or zoomed. x and y are the middle of the frame in fractions of the picture.' },
    ],
    states: ['without a picture', 'a picture that fills the frame', 'zoomed in', 'the whole of a wide picture', 'round frame', 'disabled'],
    keyboard: 'Tab reaches the frame, then the zoom. In the frame the arrow keys move the picture, plus and minus zoom.',
    example: '<ak-crop size="256" label="Your picture"></ak-crop>',
  };
}

/** A drawn picture, wider than high, for the demo. */
function sample() {
  const canvas = document.createElement('canvas');
  [canvas.width, canvas.height] = [640, 400];
  const g = canvas.getContext('2d');
  const sky = g.createLinearGradient(0, 0, 0, 400);
  sky.addColorStop(0, '#5aa9e6');
  sky.addColorStop(1, '#ffe7b3');
  g.fillStyle = sky;
  g.fillRect(0, 0, 640, 400);
  g.fillStyle = '#ffcc33';
  g.beginPath();
  g.arc(320, 190, 110, 0, Math.PI * 2);
  g.fill();
  g.fillStyle = '#40260f';
  for (const x of [280, 360]) { g.beginPath(); g.ellipse(x, 160, 12, 18, 0, 0, Math.PI * 2); g.fill(); }
  g.lineWidth = 10;
  g.strokeStyle = '#40260f';
  g.beginPath();
  g.arc(320, 200, 60, 0.15 * Math.PI, 0.85 * Math.PI);
  g.stroke();
  g.fillStyle = '#3d8b40';
  g.fillRect(0, 340, 640, 60);
  return canvas;
}

define('ak-crop', Crop);
