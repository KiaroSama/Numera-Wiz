"use client";

import React, { useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight, RotateCcw } from "lucide-react";
import { drawScope, gradeToFfmpegFilters } from "@/lib/demoCanvas";
import { useStudio } from "@/lib/store";
import type { ColorGrade, ScopeMode } from "@/lib/types";

export function VideoScopesView({ scene }: { scene: string }) {
  const s = useStudio();
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) {
      return;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      return;
    }
    const raf = window.requestAnimationFrame(() => {
      drawScope(ctx, canvas.width, canvas.height, s.scopeMode, scene, s.grade, s.clampSignal);
    });
    return () => window.cancelAnimationFrame(raf);
  }, [scene, s.clampSignal, s.grade, s.scopeMode]);

  return (
    <div
      className="flex min-h-0 flex-1 flex-col gap-2 p-2"
      style={{ backgroundColor: "var(--nw-canvas)" }}
    >
      <div className="flex items-center justify-between gap-2 text-[11px]">
        <div className="flex items-center gap-1">
          {(
            [
              ["rgb_parade", "RGB Parade"],
              ["waveform", "Waveform"],
              ["histogram", "Histogram"],
              ["vectorscope", "Vectorscope"],
            ] as Array<[ScopeMode, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => s.setScopeMode(id)}
              className="cursor-pointer rounded px-2 py-0.5 hover:bg-[var(--nw-hover)]"
              style={{
                backgroundColor: s.scopeMode === id ? "var(--nw-accent)" : "var(--nw-surface-2)",
                color: s.scopeMode === id ? "#ffffff" : "var(--nw-text)",
              }}
            >
              {label}
            </button>
          ))}
        </div>

        <label
          className="flex cursor-pointer items-center gap-1.5"
          style={{ color: "var(--nw-muted)" }}
        >
          <input
            type="checkbox"
            checked={s.clampSignal}
            onChange={(e) => s.setClampSignal(e.target.checked)}
            className="cursor-pointer accent-[var(--nw-accent)]"
          />
          Clamp Signal
        </label>
      </div>

      <div
        className="flex min-h-0 flex-1 items-center justify-center rounded border p-2"
        style={{ borderColor: "var(--nw-border)", backgroundColor: "#06080c" }}
      >
        <canvas
          ref={canvasRef}
          width={560}
          height={280}
          aria-label={`Live ${s.scopeMode} video scope`}
          className="h-full w-full object-contain"
        />
      </div>
    </div>
  );
}

interface SliderRowProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (v: number) => void;
}

function SliderRow({ label, value, min, max, step = 1, onChange }: SliderRowProps) {
  return (
    <label className="flex items-center gap-2 text-[11px]">
      <span className="w-[82px] shrink-0" style={{ color: "var(--nw-muted)" }}>
        {label}
      </span>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        className="h-1 flex-1 cursor-pointer accent-[var(--nw-accent)]"
      />
      <span className="w-10 text-right font-mono" style={{ color: "var(--nw-text)" }}>
        {value.toFixed(step < 1 ? 1 : 0)}
      </span>
    </label>
  );
}

export function ColorGradingPanel() {
  const s = useStudio();
  const [openSections, setOpenSections] = useState<Record<string, boolean>>({
    basic: true,
    creative: false,
    curves: false,
    wheels: false,
    hsl: false,
    vignette: false,
  });

  const toggle = (k: string) => setOpenSections((prev) => ({ ...prev, [k]: !prev[k] }));
  const setField = <K extends keyof ColorGrade>(key: K, val: ColorGrade[K]) => {
    s.updateGrade({ [key]: val });
  };
  const filters = gradeToFfmpegFilters(s.grade);

  const sectionHead = (id: string, title: string) => (
    <button
      type="button"
      onClick={() => toggle(id)}
      className="flex w-full cursor-pointer items-center justify-between border-b py-1.5 text-left text-[12px] font-medium hover:bg-[var(--nw-hover)]"
      style={{ borderColor: "var(--nw-border)", color: "var(--nw-text)" }}
    >
      <span>{title}</span>
      {openSections[id] ? (
        <ChevronDown className="h-3.5 w-3.5" />
      ) : (
        <ChevronRight className="h-3.5 w-3.5" />
      )}
    </button>
  );

  return (
    <div className="space-y-2 text-[12px]">
      <div className="flex items-center justify-between">
        <label className="flex cursor-pointer items-center gap-1.5 text-[11px]">
          <input
            type="checkbox"
            checked={s.grade.enabled}
            onChange={(e) => setField("enabled", e.target.checked)}
            className="cursor-pointer accent-[var(--nw-accent)]"
          />
          Enable Grade
        </label>
        <button
          type="button"
          onClick={s.resetGrade}
          className="flex cursor-pointer items-center gap-1 rounded px-2 py-0.5 text-[11px] hover:bg-[var(--nw-hover)]"
          style={{ color: "var(--nw-muted)" }}
        >
          <RotateCcw className="h-3 w-3" />
          Reset
        </button>
      </div>

      <div>
        {sectionHead("basic", "Basic Correction")}
        {openSections.basic ? (
          <div className="space-y-1.5 py-2">
            <SliderRow
              label="Temperature"
              value={s.grade.temperature}
              min={-100}
              max={100}
              onChange={(v) => setField("temperature", v)}
            />
            <SliderRow
              label="Tint"
              value={s.grade.tint}
              min={-100}
              max={100}
              onChange={(v) => setField("tint", v)}
            />
            <SliderRow
              label="Exposure"
              value={s.grade.exposure}
              min={-4}
              max={4}
              step={0.1}
              onChange={(v) => setField("exposure", v)}
            />
            <SliderRow
              label="Contrast"
              value={s.grade.contrast}
              min={-100}
              max={100}
              onChange={(v) => setField("contrast", v)}
            />
            <SliderRow
              label="Highlights"
              value={s.grade.highlights}
              min={-100}
              max={100}
              onChange={(v) => setField("highlights", v)}
            />
            <SliderRow
              label="Shadows"
              value={s.grade.shadows}
              min={-100}
              max={100}
              onChange={(v) => setField("shadows", v)}
            />
            <SliderRow
              label="Whites"
              value={s.grade.whites}
              min={-100}
              max={100}
              onChange={(v) => setField("whites", v)}
            />
            <SliderRow
              label="Blacks"
              value={s.grade.blacks}
              min={-100}
              max={100}
              onChange={(v) => setField("blacks", v)}
            />
            <SliderRow
              label="Saturation"
              value={s.grade.saturation}
              min={0}
              max={200}
              onChange={(v) => setField("saturation", v)}
            />
          </div>
        ) : null}
      </div>

      <div>
        {sectionHead("creative", "Creative")}
        {openSections.creative ? (
          <div className="space-y-1.5 py-2">
            <SliderRow
              label="Faded Film"
              value={s.grade.fadedFilm}
              min={0}
              max={100}
              onChange={(v) => setField("fadedFilm", v)}
            />
            <SliderRow
              label="Sharpen"
              value={s.grade.sharpen}
              min={-100}
              max={100}
              onChange={(v) => setField("sharpen", v)}
            />
            <SliderRow
              label="Vibrance"
              value={s.grade.vibrance}
              min={-100}
              max={100}
              onChange={(v) => setField("vibrance", v)}
            />
          </div>
        ) : null}
      </div>

      <div>
        {sectionHead("curves", "Curves")}
        {openSections.curves ? (
          <div className="space-y-1.5 py-2">
            <SliderRow
              label="Gamma"
              value={s.grade.gamma}
              min={0.3}
              max={2.5}
              step={0.1}
              onChange={(v) => setField("gamma", v)}
            />
          </div>
        ) : null}
      </div>

      <div>
        {sectionHead("wheels", "Color Wheels & Match")}
        {openSections.wheels ? (
          <p className="py-2 text-[11px]" style={{ color: "var(--nw-muted)" }}>
            Balanced Shadows / Midtones / Highlights tints synced to the live WGSL shader.
          </p>
        ) : null}
      </div>

      <div>
        {sectionHead("hsl", "HSL Secondary")}
        {openSections.hsl ? (
          <p className="py-2 text-[11px]" style={{ color: "var(--nw-muted)" }}>
            Target hue isolation is lowered directly into FFmpeg hue/selectivecolor filters.
          </p>
        ) : null}
      </div>

      <div>
        {sectionHead("vignette", "Vignette")}
        {openSections.vignette ? (
          <div className="space-y-1.5 py-2">
            <SliderRow
              label="Amount"
              value={s.grade.vignetteAmount}
              min={-5}
              max={5}
              step={0.1}
              onChange={(v) => setField("vignetteAmount", v)}
            />
            <SliderRow
              label="Midpoint"
              value={s.grade.vignetteMidpoint}
              min={0}
              max={100}
              onChange={(v) => setField("vignetteMidpoint", v)}
            />
          </div>
        ) : null}
      </div>

      <div
        className="rounded border p-2 font-mono text-[10px]"
        style={{
          backgroundColor: "var(--nw-canvas)",
          borderColor: "var(--nw-border)",
          color: "var(--nw-muted)",
        }}
      >
        <div className="mb-0.5 font-sans text-[11px]" style={{ color: "var(--nw-text)" }}>
          FFmpeg Filter Preview
        </div>
        {filters.length > 0 ? filters.join(", ") : "null (neutral)"}
      </div>
    </div>
  );
}
