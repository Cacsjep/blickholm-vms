// A filter for <ak-live filter="kit/components/live/filters/edges.js">: the scene as light outlines on black, so that
// what is laid over the picture stands out and nobody in it is recognised. The work is done by
// the graphics processor (WebGL) on a canvas of the filter's own; the result is drawn onto the
// canvas that is shown. settings.level (0 to 1, 0.9 without it) is how light the outlines are.
let gl = null;
let own = null;
let level = null;

const VERTEX = `attribute vec2 p; varying vec2 at; void main() { at = vec2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5); gl_Position = vec4(p, 0.0, 1.0); }`;
// Sobel: how fast the brightness changes across and down, from the eight pixels around.
const FRAGMENT = `precision mediump float; varying vec2 at; uniform sampler2D picture; uniform vec2 step; uniform float level;
float light(vec2 d) { return dot(texture2D(picture, at + d * step).rgb, vec3(0.299, 0.587, 0.114)); }
void main() {
  float a = light(vec2(-1.0, -1.0)); float b = light(vec2(0.0, -1.0)); float c = light(vec2(1.0, -1.0));
  float d = light(vec2(-1.0, 0.0)); float f = light(vec2(1.0, 0.0));
  float g = light(vec2(-1.0, 1.0)); float h = light(vec2(0.0, 1.0)); float i = light(vec2(1.0, 1.0));
  float x = (c + 2.0 * f + i) - (a + 2.0 * d + g);
  float y = (g + 2.0 * h + i) - (a + 2.0 * b + c);
  float edge = smoothstep(0.08, 0.35, length(vec2(x, y)));
  gl_FragColor = vec4(vec3(edge * level), 1.0);
}`;

function begin(width, height) {
  own = new OffscreenCanvas(width, height);
  gl = own.getContext('webgl', { alpha: false, antialias: false, preserveDrawingBuffer: false });
  if (!gl) throw new Error('This browser has no WebGL for a worker');
  const program = gl.createProgram();
  for (const [kind, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(kind);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader) || 'The shader could not be built');
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const p = gl.getAttribLocation(program, 'p');
  gl.enableVertexAttribArray(p);
  gl.vertexAttribPointer(p, 2, gl.FLOAT, false, 0, 0);
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  for (const [name, value] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, name, value);
  gl.uniform2f(gl.getUniformLocation(program, 'step'), 1 / width, 1 / height);
  level = gl.getUniformLocation(program, 'level');
  gl.viewport(0, 0, width, height);
}

export function draw(frame, paint, settings, size) {
  if (!gl || own.width !== size.width || own.height !== size.height) begin(size.width, size.height);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, frame);
  gl.uniform1f(level, Math.max(0, Math.min(1, settings?.level ?? 0.9)));
  gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  paint.drawImage(own, 0, 0);
}
