import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as api from "../api";
import type { T } from "../lib/i18n";
import { FileIcon } from "../lib/icons";

export function YoutubeDownloadDialog({
  initialUrl = "",
  onClose,
  onDone,
  t,
}: {
  initialUrl?: string;
  onClose: () => void;
  onDone: (message: string, kind?: "ok" | "err") => void;
  t: T;
}) {
  const [url, setUrl] = useState(initialUrl);
  const [mode, setMode] = useState<"video" | "audio">("video");
  const [quality, setQuality] = useState("best");
  const [folder, setFolder] = useState("");
  const [tools, setTools] = useState<api.YoutubeToolStatus | null>(null);
  const [progress, setProgress] = useState<api.YoutubeProgress | null>(null);
  const [busy, setBusy] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    void Promise.all([api.youtubeToolStatus(), api.youtubeDefaultFolder()])
      .then(([status, defaultFolder]) => {
        if (active) {
          setTools(status);
          setFolder(defaultFolder);
        }
      })
      .catch((e) => { if (active) setError(e instanceof Error ? e.message : String(e)); });
    void listen<api.YoutubeProgress>("youtube:progress", (event) => {
      if (active) setProgress(event.payload);
    }).then((stop) => {
      if (active) unlisten = stop;
      else stop();
    }).catch((e) => {
      if (active) setError(e instanceof Error ? e.message : String(e));
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const chooseFolder = async () => {
    try {
      const selected = await api.youtubePickFolder();
      if (selected) setFolder(selected);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const installTools = async () => {
    if (installing || !tools?.winget) return;
    setInstalling(true);
    setError(null);
    setProgress({ percent: null, downloaded: 0, total: 0, speed: t("Preparing dependency installation…"), eta: "", state: "installing" });
    try {
      const installed = await api.youtubeInstallTools(mode === "audio" || quality === "best");
      setTools(installed);
      setProgress({ percent: 100, downloaded: 0, total: 0, speed: t("Dependencies installed"), eta: "", state: "ready" });
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      setError(message);
      void api.youtubeToolStatus().then(setTools).catch(() => {});
    } finally {
      setInstalling(false);
    }
  };

  const start = async () => {
    if (!url.trim() || !folder || busy) return;
    setBusy(true);
    setError(null);
    setProgress({ percent: 0, downloaded: 0, total: 0, speed: "", eta: "", state: "starting" });
    try {
      const path = await api.youtubeDownload(url.trim(), mode, quality, folder);
      onDone(t("YouTube download finished: {path}", { path }), "ok");
      onClose();
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      if (message.toLowerCase().includes("cancelled by user")) {
        setProgress({ percent: null, downloaded: 0, total: 0, speed: "", eta: "", state: "cancelled" });
        onDone(t("YouTube download cancelled"), "ok");
      } else {
        setError(message);
        onDone(t("YouTube download failed: {msg}", { msg: message }), "err");
      }
    } finally {
      setBusy(false);
    }
  };

  const cancelDownload = async () => {
    if (!busy || cancelling) return;
    setCancelling(true);
    try {
      const cancelled = await api.youtubeCancelDownload();
      if (cancelled) onClose();
      else setError(t("No active download to cancel"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setCancelling(false);
    }
  };

  const pct = progress?.percent == null ? null : Math.max(0, Math.min(100, progress.percent));
  const needsFfmpeg = mode === "audio" || quality === "best";
  const missingRequiredTools = !tools?.ytDlp || !tools?.deno || (needsFfmpeg && !tools?.ffmpeg);

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && !busy && !installing && onClose()}>
      <div className="yt-dialog" role="dialog" aria-label={t("Download from YouTube")}>
        <div className="yt-head">
          <span className="yt-glyph"><FileIcon size={17} /></span>
          <div>
            <div className="yt-title">{t("Download from YouTube")}</div>
            <div className="yt-sub">{t("Save a video or audio track to your computer")}</div>
          </div>
        </div>

        <label className="yt-label" htmlFor="yt-url">{t("YouTube URL")}</label>
        <input id="yt-url" className="yt-input" autoFocus value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://www.youtube.com/watch?v=…" disabled={busy} />

        <div className="yt-options">
          <div className="yt-field">
            <label className="yt-label">{t("Download as")}</label>
            <select className="yt-select" value={mode} onChange={(e) => setMode(e.target.value as "video" | "audio")} disabled={busy}>
              <option value="video">{t("Video (MP4 when possible)")}</option>
              <option value="audio">{t("Audio (MP3)")}</option>
            </select>
          </div>
          {mode === "video" && <div className="yt-field">
            <label className="yt-label">{t("Maximum resolution")}</label>
            <select className="yt-select" value={quality} onChange={(e) => setQuality(e.target.value)} disabled={busy}>
              <option value="best">{t("Best available")}</option>
              <option value="1080">1080p</option>
              <option value="720">720p</option>
              <option value="480">480p</option>
              <option value="360">360p</option>
            </select>
          </div>}
        </div>

        <div className="yt-folder-row">
          <div className="yt-folder" title={folder || t("No folder selected")}>{folder || t("Choose where to save")}</div>
          <button type="button" className="btn" onClick={() => void chooseFolder()} disabled={busy || installing}>{t("Browse…")}</button>
        </div>

        {tools && missingRequiredTools && (
          <div className="yt-deps">
            <strong>{t("Required tools not found")}</strong>
            <div>{!tools.ytDlp && <span>yt-dlp · </span>}{!tools.deno && <span>Deno 2.3+ · </span>}{needsFfmpeg && !tools.ffmpeg && <span>FFmpeg</span>}</div>
            {tools.winget ? <div>{t("Install the missing dependencies here. Rayclip uses Windows Package Manager and asks for no extra setup.")}</div> : <div>{t("WinGet is not available. Install the tools manually and add them to PATH, or place the executables in this folder:")}</div>}
            {!tools.winget && <code className="yt-path">{tools.toolsDir}</code>}
            {tools.winget && <button type="button" className="btn primary" onClick={() => void installTools()} disabled={installing || busy}>{installing ? t("Installing dependencies…") : t("Install dependencies")}</button>}
            <div className="yt-links">
              {!tools.ytDlp && <button type="button" onClick={() => void api.openUrl("https://github.com/yt-dlp/yt-dlp/releases/latest")}>yt-dlp</button>}
              {!tools.deno && <button type="button" onClick={() => void api.openUrl("https://deno.com/" )}>Deno</button>}
              {needsFfmpeg && !tools.ffmpeg && <button type="button" onClick={() => void api.openUrl("https://ffmpeg.org/download.html")}>FFmpeg</button>}
            </div>
          </div>
        )}

        {progress && <div className="yt-progress">
          <div className="yt-progress-meta"><span>{progress.state === "finished" ? t("Finished") : progress.state === "cancelled" ? t("Cancelled") : installing ? t("Installing dependencies…") : busy ? t("Downloading…") : t("Ready")}</span><span>{pct == null ? "" : `${pct.toFixed(1)}%`}</span></div>
          <div className="yt-progress-track"><div style={{ width: `${pct ?? 0}%` }} /></div>
          <div className="yt-progress-foot">{progress.speed}{progress.eta ? ` · ${t("ETA {time}", { time: progress.eta })}` : ""}</div>
        </div>}

        {error && <div className="yt-error">{error}</div>}
        <div className="yt-note">{t("Only download videos you have permission to save. YouTube restrictions still apply.")}</div>
        <div className="yt-foot">
            <button type="button" className="btn" onClick={() => busy ? void cancelDownload() : !installing && onClose()} disabled={cancelling || installing}>{installing ? t("Installing dependencies…") : busy ? (cancelling ? t("Cancelling…") : t("Cancel download")) : t("Cancel")}</button>
          <button type="button" className="btn primary" onClick={() => void start()} disabled={busy || installing || !url.trim() || !folder || !tools?.ytDlp || !tools?.deno || (needsFfmpeg && !tools?.ffmpeg)}>{busy ? t("Downloading…") : t("Download")}</button>
        </div>
      </div>
    </div>
  );
}
