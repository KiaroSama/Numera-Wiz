import type { ColorGrade, DisplayMode, ScopeMode } from "./types";

export const DEFAULT_GRADE: ColorGrade = {
  enabled: true,
  inputLut: "None",
  temperature: 0,
  tint: 0,
  exposure: 0,
  contrast: 0,
  highlights: 0,
  shadows: 0,
  whites: 0,
  blacks: 0,
  saturation: 100,
  fadedFilm: 0,
  sharpen: 0,
  vibrance: 0,
  gamma: 1,
  shadowsTint: [0, 0, 0],
  midtonesTint: [0, 0, 0],
  highlightsTint: [0, 0, 0],
  vignetteAmount: 0,
  vignetteMidpoint: 50,
};

export function gradeToFfmpegFilters(g: ColorGrade): Array<string> {
  if (!g.enabled) {
    return [];
  }
  const out: Array<string> = [];
  const contrast = Math.max(0.1, Math.min(3, 1 + g.contrast / 100));
  const brightness = Math.max(-1, Math.min(1, g.exposure * 0.12 + g.fadedFilm * 0.0015));
  const saturation = Math.max(0, Math.min(3, g.saturation / 100));
  const gamma = Math.max(0.2, Math.min(3, g.gamma));
  if (
    Math.abs(contrast - 1) > 0.005 ||
    Math.abs(brightness) > 0.005 ||
    Math.abs(saturation - 1) > 0.005 ||
    Math.abs(gamma - 1) > 0.005
  ) {
    out.push(
      `eq=contrast=${contrast.toFixed(3)}:brightness=${brightness.toFixed(3)}:saturation=${saturation.toFixed(3)}:gamma=${gamma.toFixed(3)}`,
    );
  }
  if (Math.abs(g.vibrance) > 0.5) {
    out.push(`vibrance=intensity=${Math.max(-2, Math.min(2, g.vibrance / 100)).toFixed(3)}`);
  }
  if (Math.abs(g.sharpen) > 0.5) {
    out.push(`unsharp=5:5:${Math.max(-2, Math.min(5, g.sharpen / 50)).toFixed(3)}:5:5:0.0`);
  }
  if (Math.abs(g.vignetteAmount) > 0.05) {
    const mode = g.vignetteAmount > 0 ? "forward" : "backward";
    const angle = Math.max(0.1, Math.min(1.5, 0.2 + Math.abs(g.vignetteAmount) * 0.25));
    out.push(`vignette=angle=${angle.toFixed(3)}:mode=${mode}`);
  }
  return out;
}

let cachedImageData: ImageData | null = null;
let cachedScopeCanvas: HTMLCanvasElement | null = null;
const histR = new Uint32Array(64);
const histG = new Uint32Array(64);
const histB = new Uint32Array(64);

function getImageDataBuffer(ctx: CanvasRenderingContext2D, w: number, h: number): ImageData {
  if (!cachedImageData || cachedImageData.width !== w || cachedImageData.height !== h) {
    cachedImageData = ctx.createImageData(w, h);
  }
  return cachedImageData;
}

function getScopeCanvas(sw: number, sh: number): HTMLCanvasElement {
  if (!cachedScopeCanvas) {
    cachedScopeCanvas = document.createElement("canvas");
  }
  if (cachedScopeCanvas.width !== sw || cachedScopeCanvas.height !== sh) {
    cachedScopeCanvas.width = sw;
    cachedScopeCanvas.height = sh;
  }
  return cachedScopeCanvas;
}

export function drawDemoScene(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  scene: string,
  timeSec: number,
  grade: ColorGrade,
  displayMode: DisplayMode,
): void {
  const img = getImageDataBuffer(ctx, w, h);
  const data = img.data;
  const invW = 1 / Math.max(1, w);
  const invH = 1 / Math.max(1, h);
  const expGain = grade.enabled ? Math.pow(2, grade.exposure) : 1;
  const contrast = grade.enabled ? 1 + grade.contrast / 100 : 1;
  const sat = grade.enabled ? grade.saturation / 100 : 1;
  const temp = grade.enabled ? grade.temperature / 400 : 0;
  const tint = grade.enabled ? grade.tint / 400 : 0;
  const gammaInv = grade.enabled ? 1 / Math.max(0.2, Math.min(3, grade.gamma)) : 1;
  const hasGamma = Math.abs(gammaInv - 1) > 0.001;
  const vigAmt = grade.enabled ? grade.vignetteAmount / 5 : 0;
  const hasVig = Math.abs(vigAmt) > 0.005;
  const isDefaultSunset =
    scene !== "aurora" &&
    scene !== "city_night" &&
    scene !== "desert_dunes" &&
    scene !== "misty_forest" &&
    scene !== "neon_loop";
  let idx = 0;

  for (let y = 0; y < h; y += 1) {
    const v = y * invH;
    const isSky = v < 0.56;
    let skyR = 0;
    let skyG = 0;
    let skyB = 0;
    let sunDy = 0;
    let waveGain = 0;
    let invReflW = 0;
    if (isDefaultSunset) {
      if (isSky) {
        const k = v / 0.56;
        skyR = 0.14 + 0.72 * Math.pow(k, 2.2);
        skyG = 0.08 + 0.36 * Math.pow(k, 2.8);
        skyB = 0.28 + 0.12 * (1 - k) - 0.1 * k;
        sunDy = v - 0.475;
      } else {
        const k = (v - 0.56) / 0.44;
        const wave = (Math.sin(v * 90 - timeSec * 2) * 0.5 + 0.5) * (0.35 + k * 0.65);
        skyR = 0.28 * (1 - k) + 0.06 * k;
        skyG = 0.14 * (1 - k) + 0.05 * k;
        skyB = 0.22 * (1 - k) + 0.16 * k;
        waveGain = 0.4 + 0.6 * wave;
        invReflW = 1 / (0.025 + k * 0.12);
      }
    }
    const cityLitY = Math.sin(v * 50) > 0.65;
    const mist = scene === "misty_forest" ? Math.pow(v, 1.5) * 0.55 : 0;
    const neonG = scene === "neon_loop" ? (Math.cos(v * 8 - timeSec * 1.2) * 0.5 + 0.5) * 0.85 : 0;
    const vy = v - 0.5;
    const vy2 = vy * vy;

    for (let x = 0; x < w; x += 1) {
      const u = x * invW;
      let r: number;
      let g: number;
      let b: number;

      if (isDefaultSunset) {
        if (isSky) {
          const dx = (u - 0.5) * 1.78;
          const d2 = dx * dx + sunDy * sunDy;
          if (d2 < 0.006084) {
            r = 1;
            g = 0.94;
            b = 0.8;
          } else if (d2 < 0.06925) {
            const d = Math.sqrt(d2);
            const glow = Math.pow(1 - d * 3.8, 2.4);
            r = skyR + glow * 0.45;
            g = skyG + glow * 0.38;
            b = skyB + glow * 0.18;
          } else {
            r = skyR;
            g = skyG;
            b = skyB;
          }
        } else {
          const rx = (u - 0.5) * invReflW;
          const refl = Math.exp(-(rx * rx)) * waveGain;
          r = skyR + refl * 0.78;
          g = skyG + refl * 0.48;
          b = skyB + refl * 0.28;
        }
      } else if (scene === "aurora") {
        const band = Math.abs(Math.sin(u * 5 + timeSec * 0.6) * 0.15 + 0.42 - v);
        const glow = Math.exp(-band * 12);
        r = 0.04 + glow * 0.1;
        g = 0.08 + glow * 0.82;
        b = 0.18 + glow * 0.58;
      } else if (scene === "city_night") {
        const skyline = Math.max(
          0.4,
          Math.min(0.82, 0.62 + Math.sin(Math.floor(u * 19) * 1.7) * 0.14),
        );
        if (v > skyline) {
          const lit = cityLitY && Math.sin(u * 80) > 0.75 ? 1 : 0;
          r = 0.05 + lit * 0.9;
          g = 0.06 + lit * 0.72;
          b = 0.12 + lit * 0.35;
        } else {
          r = 0.04 + v * 0.1;
          g = 0.05 + v * 0.08;
          b = 0.16 + v * 0.14;
        }
      } else if (scene === "desert_dunes") {
        const dune = 0.52 + Math.sin(u * 4.5 + timeSec * 0.15) * 0.08;
        if (v < dune) {
          r = 0.32 + v * 0.55;
          g = 0.48 + v * 0.35;
          b = 0.76 - v * 0.25;
        } else {
          const shade = Math.max(0.45, Math.min(1, 1 - (v - dune) * 1.3));
          r = 0.86 * shade;
          g = 0.56 * shade;
          b = 0.3 * shade;
        }
      } else if (scene === "misty_forest") {
        const trunk = Math.abs(Math.sin(u * 28)) > 0.9 ? 1 : 0;
        r = 0.16 + mist * 0.5 - trunk * 0.12;
        g = 0.28 + mist * 0.55 - trunk * 0.18;
        b = 0.26 + mist * 0.58 - trunk * 0.14;
      } else {
        r = Math.sin(u * 8 + timeSec) * 0.5 + 0.5;
        g = neonG;
        b = Math.sin((u + v) * 6 + timeSec * 0.8) * 0.5 + 0.5;
      }

      r = (r * expGain + temp - 0.5) * contrast + 0.5;
      g = (g * expGain + tint - 0.5) * contrast + 0.5;
      b = (b * expGain - temp - 0.5) * contrast + 0.5;
      const luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
      r = luma + (r - luma) * sat;
      g = luma + (g - luma) * sat;
      b = luma + (b - luma) * sat;

      if (hasVig) {
        const ux = u - 0.5;
        const d = Math.sqrt(ux * ux + vy2);
        const edge = Math.max(0, Math.min(1, (d - 0.35) * 2.2));
        const factor = Math.max(0, Math.min(1.4, 1 - edge * vigAmt * 0.75));
        r *= factor;
        g *= factor;
        b *= factor;
      }

      const rc = r < 0 ? 0 : r > 1 ? 1 : r;
      const gc = g < 0 ? 0 : g > 1 ? 1 : g;
      const bc = b < 0 ? 0 : b > 1 ? 1 : b;
      const pr = Math.round((hasGamma ? Math.pow(rc, gammaInv) : rc) * 255);
      const pg = Math.round((hasGamma ? Math.pow(gc, gammaInv) : gc) * 255);
      const pb = Math.round((hasGamma ? Math.pow(bc, gammaInv) : bc) * 255);

      if (displayMode === "red") {
        data[idx] = pr;
        data[idx + 1] = pr;
        data[idx + 2] = pr;
      } else if (displayMode === "green") {
        data[idx] = pg;
        data[idx + 1] = pg;
        data[idx + 2] = pg;
      } else if (displayMode === "blue") {
        data[idx] = pb;
        data[idx + 1] = pb;
        data[idx + 2] = pb;
      } else if (displayMode === "alpha") {
        data[idx] = 255;
        data[idx + 1] = 255;
        data[idx + 2] = 255;
      } else {
        data[idx] = pr;
        data[idx + 1] = pg;
        data[idx + 2] = pb;
      }
      data[idx + 3] = 255;
      idx += 4;
    }
  }
  ctx.putImageData(img, 0, 0);
}

export function drawScope(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  mode: ScopeMode,
  scene: string,
  grade: ColorGrade,
  clampSignal: boolean,
): void {
  const sw = 96;
  const sh = 54;
  const off = getScopeCanvas(sw, sh);
  const octx = off.getContext("2d");
  if (!octx) {
    return;
  }
  drawDemoScene(octx, sw, sh, scene, 4.25, grade, "composite");
  const px = octx.getImageData(0, 0, sw, sh).data;

  ctx.fillStyle = "#08080a";
  ctx.fillRect(0, 0, w, h);

  // Graticule lines
  ctx.strokeStyle = "rgba(255,255,255,0.08)";
  ctx.lineWidth = 1;
  for (let i = 0; i <= 4; i += 1) {
    const gy = Math.round((h - 16) * (i / 4)) + 8;
    ctx.beginPath();
    ctx.moveTo(24, gy);
    ctx.lineTo(w - 6, gy);
    ctx.stroke();
    ctx.fillStyle = "rgba(255,255,255,0.35)";
    ctx.font = "10px monospace";
    ctx.fillText(String(100 - i * 25), 2, gy + 3);
  }

  const plotX = 26;
  const plotW = Math.max(10, w - 34);
  const plotH = Math.max(10, h - 18);

  if (mode === "rgb_parade") {
    const segW = plotW / 3;
    const channels = [
      { offset: 0, color: "#ef4444", base: plotX },
      { offset: 1, color: "#22c55e", base: plotX + segW },
      { offset: 2, color: "#3b82f6", base: plotX + segW * 2 },
    ];
    for (const ch of channels) {
      ctx.fillStyle = ch.color;
      for (let x = 0; x < sw; x += 1) {
        let min = 255;
        let max = 0;
        for (let y = 0; y < sh; y += 2) {
          let v = px[(y * sw + x) * 4 + ch.offset] ?? 0;
          if (clampSignal) {
            v = Math.max(16, Math.min(235, v));
          }
          if (v < min) {
            min = v;
          }
          if (v > max) {
            max = v;
          }
        }
        const bx = ch.base + (x / sw) * (segW - 4);
        const yTop = 8 + (1 - max / 255) * plotH;
        const yBot = 8 + (1 - min / 255) * plotH;
        ctx.fillRect(bx, yTop, Math.max(1, segW / sw), Math.max(1, yBot - yTop));
      }
    }
  } else if (mode === "waveform") {
    ctx.fillStyle = "rgba(56,189,248,0.85)";
    for (let x = 0; x < sw; x += 1) {
      let min = 255;
      let max = 0;
      for (let y = 0; y < sh; y += 2) {
        const i = (y * sw + x) * 4;
        const luma = 0.2126 * (px[i] ?? 0) + 0.7152 * (px[i + 1] ?? 0) + 0.0722 * (px[i + 2] ?? 0);
        if (luma < min) {
          min = luma;
        }
        if (luma > max) {
          max = luma;
        }
      }
      const bx = plotX + (x / sw) * plotW;
      const yTop = 8 + (1 - max / 255) * plotH;
      const yBot = 8 + (1 - min / 255) * plotH;
      ctx.fillRect(bx, yTop, Math.max(2, plotW / sw), Math.max(1, yBot - yTop));
    }
  } else if (mode === "histogram") {
    const bins = 64;
    histR.fill(0);
    histG.fill(0);
    histB.fill(0);
    for (let i = 0; i < px.length; i += 4) {
      const rBin = (px[i] ?? 0) >> 2;
      const gBin = (px[i + 1] ?? 0) >> 2;
      const bBin = (px[i + 2] ?? 0) >> 2;
      histR[rBin] = (histR[rBin] ?? 0) + 1;
      histG[gBin] = (histG[gBin] ?? 0) + 1;
      histB[bBin] = (histB[bBin] ?? 0) + 1;
    }
    let peak = 1;
    for (let b = 0; b < bins; b += 1) {
      const rv = histR[b] ?? 0;
      const gv = histG[b] ?? 0;
      const bv = histB[b] ?? 0;
      if (rv > peak) {
        peak = rv;
      }
      if (gv > peak) {
        peak = gv;
      }
      if (bv > peak) {
        peak = bv;
      }
    }
    const series = [
      { arr: histR, color: "rgba(239,68,68,0.55)" },
      { arr: histG, color: "rgba(34,197,94,0.55)" },
      { arr: histB, color: "rgba(59,130,246,0.55)" },
    ];
    const barW = Math.max(2, plotW / bins);
    const invPeak = plotH / peak;
    for (const s of series) {
      ctx.fillStyle = s.color;
      for (let b = 0; b < bins; b += 1) {
        const bh = (s.arr[b] ?? 0) * invPeak;
        const bx = plotX + (b / bins) * plotW;
        ctx.fillRect(bx, 8 + plotH - bh, barW, bh);
      }
    }
  } else {
    const cx = plotX + plotW / 2;
    const cy = 8 + plotH / 2;
    const rad = Math.min(plotW, plotH) * 0.44;
    ctx.strokeStyle = "rgba(255,255,255,0.2)";
    ctx.beginPath();
    ctx.arc(cx, cy, rad, 0, Math.PI * 2);
    ctx.stroke();
    ctx.fillStyle = "rgba(56,189,248,0.65)";
    for (let i = 0; i < px.length; i += 16) {
      const r = px[i] ?? 0;
      const g = px[i + 1] ?? 0;
      const b = px[i + 2] ?? 0;
      const cb = (-0.1146 * r - 0.3854 * g + 0.5 * b) / 128;
      const cr = (0.5 * r - 0.4542 * g - 0.0458 * b) / 128;
      ctx.fillRect(cx + cb * rad, cy - cr * rad, 2, 2);
    }
  }
}
