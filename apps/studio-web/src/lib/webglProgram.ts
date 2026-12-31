import type { ColorGrade, DisplayMode } from "./types";

interface WebglState {
  gl: WebGL2RenderingContext;
  program: WebGLProgram;
  uScene: WebGLUniformLocation | null;
  uTime: WebGLUniformLocation | null;
  uExposure: WebGLUniformLocation | null;
  uContrast: WebGLUniformLocation | null;
  uSaturation: WebGLUniformLocation | null;
  uTempTint: WebGLUniformLocation | null;
  uGamma: WebGLUniformLocation | null;
  uVignette: WebGLUniformLocation | null;
  uDisplayMode: WebGLUniformLocation | null;
}

const VERT_SRC = `#version 300 es
precision highp float;
out vec2 vUv;
void main() {
  vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
  vUv = vec2((pos.x + 1.0) * 0.5, 1.0 - (pos.y + 1.0) * 0.5);
  gl_Position = vec4(pos, 0.0, 1.0);
}`;

const FRAG_SRC = `#version 300 es
precision highp float;
in vec2 vUv;
out vec4 fragColor;

uniform int uScene;
uniform float uTime;
uniform float uExposure;
uniform float uContrast;
uniform float uSaturation;
uniform vec2 uTempTint;
uniform float uGamma;
uniform float uVignette;
uniform int uDisplayMode;

vec3 renderScene(vec2 uv) {
  float u = uv.x;
  float v = uv.y;
  if (uScene == 1) {
    float band = abs(sin(u * 5.0 + uTime * 0.6) * 0.15 + 0.42 - v);
    float glow = exp(-band * 12.0);
    return vec3(0.04 + glow * 0.1, 0.08 + glow * 0.82, 0.18 + glow * 0.58);
  }
  if (uScene == 2) {
    float skyline = clamp(0.62 + sin(floor(u * 19.0) * 1.7) * 0.14, 0.4, 0.82);
    if (v > skyline) {
      float lit = (sin(v * 50.0) > 0.65 && sin(u * 80.0) > 0.75) ? 1.0 : 0.0;
      return vec3(0.05 + lit * 0.9, 0.06 + lit * 0.72, 0.12 + lit * 0.35);
    }
    return vec3(0.04 + v * 0.1, 0.05 + v * 0.08, 0.16 + v * 0.14);
  }
  if (uScene == 3) {
    float dune = 0.52 + sin(u * 4.5 + uTime * 0.15) * 0.08;
    if (v < dune) {
      return vec3(0.32 + v * 0.55, 0.48 + v * 0.35, 0.76 - v * 0.25);
    }
    float shade = clamp(1.0 - (v - dune) * 1.3, 0.45, 1.0);
    return vec3(0.86 * shade, 0.56 * shade, 0.30 * shade);
  }
  if (uScene == 4) {
    float mist = pow(max(v, 0.0), 1.5) * 0.55;
    float trunk = abs(sin(u * 28.0)) > 0.9 ? 1.0 : 0.0;
    return vec3(0.16 + mist * 0.5 - trunk * 0.12, 0.28 + mist * 0.55 - trunk * 0.18, 0.26 + mist * 0.58 - trunk * 0.14);
  }
  if (uScene == 5) {
    return vec3(
      sin(u * 8.0 + uTime) * 0.5 + 0.5,
      (cos(v * 8.0 - uTime * 1.2) * 0.5 + 0.5) * 0.85,
      sin((u + v) * 6.0 + uTime * 0.8) * 0.5 + 0.5
    );
  }
  if (v < 0.56) {
    float k = v / 0.56;
    vec3 sky = vec3(
      0.16 + 0.78 * pow(max(k, 0.0), 2.1),
      0.09 + 0.42 * pow(max(k, 0.0), 2.6),
      0.30 + 0.14 * (1.0 - k) - 0.12 * k
    );
    float cloud = sin(u * 11.0 + v * 16.0 + uTime * 0.04) * cos(u * 23.0 - v * 9.0);
    float cloudMask = smoothstep(0.28, 0.85, k) * smoothstep(0.98, 0.78, k) * smoothstep(0.1, 0.75, cloud);
    sky += vec3(0.14, 0.08, 0.04) * cloudMask;
    float dx = (u - 0.5) * 1.78;
    float dy = v - 0.465;
    float d2 = dx * dx + dy * dy;
    if (d2 < 0.0056) {
      return vec3(1.0, 0.96, 0.86);
    }
    if (d2 < 0.085) {
      float glow = pow(max(0.0, 1.0 - sqrt(d2) * 3.45), 2.2);
      sky += vec3(glow * 0.52, glow * 0.42, glow * 0.22);
    }
    return sky;
  }
  float k = (v - 0.56) / 0.44;
  float rippleA = sin(v * 115.0 - uTime * 1.8) * 0.5 + 0.5;
  float rippleB = cos(u * 52.0 + v * 210.0 + uTime * 1.1) * 0.5 + 0.5;
  float wave = (rippleA * 0.65 + rippleB * 0.35) * (0.30 + k * 0.70);
  vec3 water = vec3(
    0.26 * (1.0 - k) + 0.05 * k,
    0.13 * (1.0 - k) + 0.04 * k,
    0.22 * (1.0 - k) + 0.17 * k
  );
  float rx = (u - 0.5) / (0.022 + k * 0.11);
  float refl = exp(-(rx * rx)) * (0.35 + 0.75 * wave);
  return water + vec3(refl * 0.88, refl * 0.56, refl * 0.32);
}

void main() {
  vec3 col = renderScene(vUv);
  col = (col * uExposure + vec3(uTempTint.x, uTempTint.y, -uTempTint.x) - 0.5) * uContrast + 0.5;
  float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
  col = mix(vec3(luma), col, uSaturation);
  if (abs(uVignette) > 0.005) {
    float d = length(vUv - 0.5);
    float edge = clamp((d - 0.35) * 2.2, 0.0, 1.0);
    col *= clamp(1.0 - edge * uVignette * 0.75, 0.0, 1.4);
  }
  col = pow(clamp(col, 0.0, 1.0), vec3(uGamma));
  if (uDisplayMode == 1) {
    col = vec3(col.r);
  } else if (uDisplayMode == 2) {
    col = vec3(col.g);
  } else if (uDisplayMode == 3) {
    col = vec3(col.b);
  } else if (uDisplayMode == 4) {
    col = vec3(1.0);
  }
  fragColor = vec4(col, 1.0);
}`;

const GL_CACHE = new WeakMap<HTMLCanvasElement, WebglState | null>();

function sceneIndex(scene: string): number {
  switch (scene) {
    case "aurora": {
      return 1;
    }
    case "city_night": {
      return 2;
    }
    case "desert_dunes": {
      return 3;
    }
    case "misty_forest": {
      return 4;
    }
    case "neon_loop": {
      return 5;
    }
    default: {
      return 0;
    }
  }
}

function displayModeIndex(mode: DisplayMode): number {
  switch (mode) {
    case "red": {
      return 1;
    }
    case "green": {
      return 2;
    }
    case "blue": {
      return 3;
    }
    case "alpha": {
      return 4;
    }
    default: {
      return 0;
    }
  }
}

function compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) {
    return null;
  }
  gl.shaderSource(shader, src);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

function getWebglState(canvas: HTMLCanvasElement): WebglState | null {
  const cached = GL_CACHE.get(canvas);
  if (cached !== undefined) {
    return cached;
  }
  let gl: WebGL2RenderingContext | null;
  try {
    gl = canvas.getContext("webgl2", {
      antialias: false,
      alpha: false,
      preserveDrawingBuffer: true,
    });
  } catch {
    gl = null;
  }
  if (!gl) {
    GL_CACHE.set(canvas, null);
    return null;
  }
  const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
  if (!vs || !fs) {
    if (vs) {
      gl.deleteShader(vs);
    }
    if (fs) {
      gl.deleteShader(fs);
    }
    GL_CACHE.set(canvas, null);
    return null;
  }
  const program = gl.createProgram();
  if (!program) {
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    GL_CACHE.set(canvas, null);
    return null;
  }
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    GL_CACHE.set(canvas, null);
    return null;
  }
  const state: WebglState = {
    gl,
    program,
    uScene: gl.getUniformLocation(program, "uScene"),
    uTime: gl.getUniformLocation(program, "uTime"),
    uExposure: gl.getUniformLocation(program, "uExposure"),
    uContrast: gl.getUniformLocation(program, "uContrast"),
    uSaturation: gl.getUniformLocation(program, "uSaturation"),
    uTempTint: gl.getUniformLocation(program, "uTempTint"),
    uGamma: gl.getUniformLocation(program, "uGamma"),
    uVignette: gl.getUniformLocation(program, "uVignette"),
    uDisplayMode: gl.getUniformLocation(program, "uDisplayMode"),
  };
  GL_CACHE.set(canvas, state);
  return state;
}

export function tryRenderWebglFrame(
  canvas: HTMLCanvasElement,
  scene: string,
  timeSec: number,
  grade: ColorGrade,
  displayMode: DisplayMode,
): boolean {
  const st = getWebglState(canvas);
  if (!st) {
    return false;
  }
  const { gl, program } = st;
  if (gl.isContextLost()) {
    return false;
  }
  gl.viewport(0, 0, canvas.width, canvas.height);
  gl.useProgram(program);
  gl.uniform1i(st.uScene, sceneIndex(scene));
  gl.uniform1f(st.uTime, timeSec);
  gl.uniform1f(st.uExposure, grade.enabled ? Math.pow(2, grade.exposure) : 1);
  gl.uniform1f(st.uContrast, grade.enabled ? 1 + grade.contrast / 100 : 1);
  gl.uniform1f(st.uSaturation, grade.enabled ? grade.saturation / 100 : 1);
  gl.uniform2f(
    st.uTempTint,
    grade.enabled ? grade.temperature / 400 : 0,
    grade.enabled ? grade.tint / 400 : 0,
  );
  gl.uniform1f(st.uGamma, grade.enabled ? 1 / Math.max(0.2, Math.min(3, grade.gamma)) : 1);
  gl.uniform1f(st.uVignette, grade.enabled ? grade.vignetteAmount / 5 : 0);
  gl.uniform1i(st.uDisplayMode, displayModeIndex(displayMode));
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  return true;
}
