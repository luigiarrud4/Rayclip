import { useRef, useState } from "react";
import { mediaUrl } from "../lib/format";
import type { T } from "../lib/i18n";
import { cutVideo } from "../api";

export function sectionMs(start: string, end: string): [number, number] | null {
  const parse = (v: string) => /^\d+(\.\d{1,3})?$/.test(v.trim()) ? Math.round(Number(v) * 1000) : NaN;
  const a = parse(start), b = parse(end);
  return Number.isFinite(a) && Number.isFinite(b) && a < b && b <= 86400000 ? [a, b] : null;
}

export function SectionFields({ start, end, setStart, setEnd, t, disabled = false }: {
  start: string; end: string; setStart: (v: string) => void; setEnd: (v: string) => void; t: T; disabled?: boolean;
}) {
  return <div className="yt-options">
    <label className="yt-field">{t("Start (seconds)")}
      <input className="yt-input" inputMode="decimal" placeholder="0.000" value={start} onChange={e => setStart(e.target.value)} disabled={disabled} />
    </label>
    <label className="yt-field">{t("End (seconds)")}
      <input className="yt-input" inputMode="decimal" placeholder="10.000" value={end} onChange={e => setEnd(e.target.value)} disabled={disabled} />
    </label>
  </div>;
}

export function CutVideoDialog({ id, t, onClose, onDone }: {
  id: string; t: T; onClose: () => void; onDone: (msg: string, kind: "ok" | "err") => void;
}) {
  const [start, setStart] = useState("0.000");
  const [end, setEnd] = useState("");
  const [busy, setBusy] = useState(false);
  const video = useRef<HTMLVideoElement>(null);
  const [duration, setDuration] = useState(0);
  const [previewError, setPreviewError] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [position, setPosition] = useState(0);
  const [volume, setVolume] = useState(0.7);
  const [muted, setMuted] = useState(true);
  const section = sectionMs(start, end);
  const a = Math.min(duration, Math.max(0, Number(start) || 0));
  const b = Math.min(duration, Math.max(a, Number(end) || 0));
  const seek = (time: number) => {
    const el = video.current;
    if (el && Number.isFinite(el.duration)) {
      el.currentTime = Math.max(0, Math.min(time, el.duration));
      setPosition(el.currentTime);
    }
  };
  const setBoundary = (which: "start" | "end", value: number) => {
    const v = which === "start" ? Math.min(value, Math.max(0, b - .001)) : Math.max(value, a + .001);
    const clamped = Math.max(0, Math.min(duration, v));
    video.current?.pause();
    (which === "start" ? setStart : setEnd)(clamped.toFixed(3));
    seek(clamped);
  };
  const preview = () => {
    const el = video.current;
    if (!el) return;
    if (playing) { el.pause(); return; }
    if (el.currentTime < a || el.currentTime >= b) seek(a);
    void el.play().catch(() => setPreviewError(true));
  };
  const cut = async () => {
    if (!section || busy) return;
    setBusy(true);
    try {
      const path = await cutVideo(id, ...section);
      if (path) { onDone(t("Video cut saved: {path}", { path }), "ok"); onClose(); }
    } catch (e) { onDone(String(e), "err"); }
    finally { setBusy(false); }
  };
  return <div className="modal-backdrop"><div className="yt-dialog" role="dialog" aria-label={t("Cut video…")}>
    <div className="yt-title">{t("Cut video…")}</div>
    <div className="yt-sub">{t("Create a copy containing only the selected section.")}</div>
    {!previewError && <video ref={video} src={mediaUrl("video", id)} preload="metadata" muted={muted} playsInline
      style={{ width: "100%", maxHeight: 260, background: "#111", borderRadius: 6 }}
      onLoadedMetadata={e => {
        const d = e.currentTarget.duration;
        if (Number.isFinite(d) && d > 0) { setDuration(d); setEnd(d.toFixed(3)); }
        else setPreviewError(true);
      }} onError={() => setPreviewError(true)}
      onPlay={e => { e.currentTarget.volume = volume; setPlaying(true); }} onPause={() => setPlaying(false)}
      onEnded={() => setPlaying(false)}
      onTimeUpdate={e => { setPosition(e.currentTarget.currentTime); if (e.currentTarget.currentTime >= b && !e.currentTarget.paused) { e.currentTarget.pause(); seek(b); } }} />}
    {duration > 0 && !previewError && <>
      <div className="cut-timeline" style={{ "--cut-start": `${100 * a / duration}%`, "--cut-end": `${100 * b / duration}%` } as React.CSSProperties}>
        <div className="cut-track" />
        <input aria-label={t("Start (seconds)")} type="range" min={0} max={duration} step="0.001" value={a} disabled={busy} onChange={e => setBoundary("start", Number(e.target.value))} />
        <input aria-label={t("End (seconds)")} type="range" min={0} max={duration} step="0.001" value={b} disabled={busy} onChange={e => setBoundary("end", Number(e.target.value))} />
      </div>
      <div className="cut-player-controls">
        <button className="btn" disabled={busy || !section} onClick={preview} aria-label={t("Preview")}>{playing ? "❚❚" : "▶"}</button>
        <input className="cut-scrub" type="range" min={a} max={b} step="0.001" value={Math.max(a, Math.min(b, position))} disabled={busy || !section} aria-label={t("Preview")} onChange={e => seek(Number(e.target.value))} />
        <span className="cut-time">{Math.max(a, Math.min(b, position)).toFixed(3)}s</span>
        <button className="btn" aria-label={muted ? "Unmute" : "Mute"} title={muted ? "Unmute" : "Mute"} onClick={() => { if (video.current) video.current.muted = !muted; setMuted(!muted); }}>{muted ? "🔇" : "🔊"}</button>
        <input className="cut-volume" type="range" min={0} max={1} step={0.01} value={muted ? 0 : volume} aria-label="Volume" onChange={e => { const v = Number(e.target.value); setVolume(v); setMuted(v === 0); if (video.current) { video.current.volume = v; video.current.muted = v === 0; } }} />
      </div>
    </>}
    <SectionFields {...{start, end, setStart, setEnd, t}} disabled={busy} />
    {!section && end && <div className="yt-error">{t("Enter a valid start and end time.")}</div>}
    <div className="yt-foot">
      <button className="btn" disabled={busy} onClick={onClose}>{t("Cancel")}</button>
      <button className="btn primary" disabled={!section || busy} onClick={() => void cut()}>{busy ? t("Processing…") : t("Save cut…")}</button>
    </div>
  </div></div>;
}
