import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Icon } from "../../ui/Icon";
import { Dialog } from "../../ui/kit";
import { mbps } from "./format";
import type { SpeedProgress, SpeedResult } from "./model";

const R = 90;
const CX = 110;
const CY = 106;
const SWEEP = 240;
const LENGTH = (R * SWEEP * Math.PI) / 180;

function at(deg: number): [number, number] {
  const a = (deg * Math.PI) / 180;
  return [CX + R * Math.cos(a), CY + R * Math.sin(a)];
}

/** Where on the dial: a log scale, so 5 and 500 Mbps both read well. */
function fraction(v: number): number {
  return Math.min(1, Math.log10(1 + Math.max(0, v)) / Math.log10(1 + 1000));
}

const STAGE_WORDS: Record<string, string> = {
  ping: "Measuring the ping",
  down: "Testing the download",
  up: "Testing the upload",
  done: "Done",
};

/**
 * How fast the phone's internet is on this computer. The phone fetches and
 * sends the test's data, and this computer times it, so the number is the
 * whole way: the internet to the phone and the phone to this computer.
 */
export function SpeedTest({ open, phoneName, onClose }: { open: boolean; phoneName: string; onClose: () => void }) {
  const [progress, setProgress] = useState<SpeedProgress | null>(null);
  const [result, setResult] = useState<SpeedResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [downSoFar, setDownSoFar] = useState<number | null>(null);
  const closeBtn = useRef<HTMLButtonElement>(null);

  const run = useCallback(() => {
    setRunning(true);
    setResult(null);
    setError(null);
    setDownSoFar(null);
    setProgress({ stage: "ping", mbps: 0, progress: 0 });
    invoke<SpeedResult>("net_speed_test")
      .then(setResult)
      .catch((e) => setError(String(e)))
      .finally(() => setRunning(false));
  }, []);

  useEffect(() => {
    if (!open) return;
    const un = listen<SpeedProgress>("net:speed", ({ payload }) => {
      setProgress(payload);
      if (payload.stage === "down") setDownSoFar(payload.mbps);
    });
    run();
    return () => {
      un.then((f) => f());
    };
  }, [open, run]);

  const stage = result ? "done" : (progress?.stage ?? "ping");
  const value = result ? result.downMbps : stage === "down" || stage === "up" ? (progress?.mbps ?? 0) : 0;
  const f = fraction(value);
  const [x0, y0] = at(150);
  const [x1, y1] = at(150 + SWEEP);
  const arc = `M${x0.toFixed(2)},${y0.toFixed(2)} A${R},${R} 0 1 1 ${x1.toFixed(2)},${y1.toFixed(2)}`;

  return (
    <Dialog
      open={open}
      title="Speed test"
      onDismiss={() => {
        if (!running) onClose();
      }}
      initialFocus={closeBtn}
      actions={
        <>
          <button type="button" className="btn btn-secondary" onClick={run} disabled={running}>
            <Icon name="refresh" size={14} />
            Test again
          </button>
          <button ref={closeBtn} type="button" className="btn btn-primary" onClick={onClose} disabled={running}>
            {running ? "Testing…" : "Done"}
          </button>
        </>
      }
    >
      <div className="net-gauge" aria-live="polite">
        <svg viewBox="0 0 220 165" aria-hidden="true">
          <defs>
            <linearGradient id="net-gauge-grad" x1="0" y1="0" x2="1" y2="0">
              <stop offset="0" stopColor="#4fe0c8" />
              <stop offset="1" stopColor="var(--accent)" />
            </linearGradient>
          </defs>
          <path className="net-gauge-track" d={arc} />
          <path
            className="net-gauge-fill"
            d={arc}
            style={{ strokeDasharray: LENGTH, strokeDashoffset: LENGTH * (1 - f) }}
          />
        </svg>
        <div className="net-gauge-read">
          <span className="net-gauge-value">{mbps(value)}</span>
          <span className="text-[12px] font-semibold text-[var(--ink-3)]">Mbps</span>
          <span className="mt-1.5 flex items-center gap-1.5 text-[12px] text-[var(--ink-2)]">
            {running && <span className="spinner !h-3 !w-3" aria-hidden="true" />}
            {error ? "The test stopped" : result ? "Download" : STAGE_WORDS[stage]}
          </span>
        </div>
      </div>
      <div className="mt-3 grid grid-cols-3 gap-2 text-center">
        {[
          { label: "Download", value: result ? mbps(result.downMbps) : downSoFar != null && stage !== "down" ? mbps(downSoFar) : "…", unit: "Mbps", icon: "arrowDown" as const },
          { label: "Upload", value: result ? (result.upMbps > 0 ? mbps(result.upMbps) : "–") : "…", unit: "Mbps", icon: "arrowUp" as const },
          { label: "Ping", value: result?.pingMs != null ? String(result.pingMs) : result ? "–" : "…", unit: "ms", icon: "activity" as const },
        ].map((t) => (
          <div key={t.label} className="card px-2 py-2.5">
            <p className="flex items-center justify-center gap-1 text-[11px] font-semibold text-[var(--ink-3)]">
              <Icon name={t.icon} size={12} />
              {t.label}
            </p>
            <p className="mt-0.5 text-[17px] font-[650] tabular-nums text-[var(--ink-1)]">
              {t.value}
              <span className="net-unit !text-[11px]">{t.unit}</span>
            </p>
          </div>
        ))}
      </div>
      {error && (
        <div className="callout callout-bad mt-3">
          <Icon name="alert" size={16} />
          <span>{error}</span>
        </div>
      )}
      <p className="dialog-note">
        {result
          ? `The test used ${result.usedMb.toFixed(0)} MB of ${phoneName}'s data.`
          : `The test uses up to 40 MB of ${phoneName}'s data, from Cloudflare's speed test.`}
      </p>
    </Dialog>
  );
}
