import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as api from "../api";
import type { T } from "../lib/i18n";
import { FileIcon } from "../lib/icons";
import { Dropdown } from "./Dropdown";
import { mergeYoutubeProgress } from "../lib/youtube-progress";
import { SectionFields, sectionMs } from "./VideoSection";

const SUPPORTED_DOMAINS = [
  "youtube.com",
  "youtu.be",
  "instagram.com",
  "twitter.com",
  "x.com",
  "tiktok.com",
  "facebook.com",
  "fb.watch",
  "reddit.com",
  "redd.it",
  "twitch.tv",
  "vimeo.com",
  "dailymotion.com",
  "soundcloud.com",
  "streamable.com",
  "pinterest.com",
  "pin.it",
];

function isSupportedMediaUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw.trim());
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return false;
    if (parsed.username || parsed.password || parsed.port) return false;
    const host = parsed.hostname.toLowerCase();
    return SUPPORTED_DOMAINS.some((domain) => host === domain || host.endsWith(`.${domain}`));
  } catch {
    return false;
  }
}


function formatSizeSuffix(info?: api.YoutubeFormatSize | null): string {
  if (!info || !Number.isFinite(info.bytes) || info.bytes <= 0) return "";
  return ` · ${info.approximate ? "~" : ""}${formatBytes(info.bytes)}`;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / 1024 ** index;
  return `${value.toLocaleString(undefined, { maximumFractionDigits: index === 0 ? 0 : 1 })} ${units[index]}`;
}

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
  const [sizes, setSizes] = useState<api.YoutubeMediaSizes | null>(null);
  const [probingSizes, setProbingSizes] = useState(false);
  const [progress, setProgress] = useState<api.YoutubeProgress | null>(null);
  const [phaseTick, setPhaseTick] = useState(0);
  const [busy, setBusy] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [conflictPath, setConflictPath] = useState<string | null>(null);
  const [partial, setPartial] = useState(false);
  const [startTime, setStartTime] = useState("0.000");
  const [endTime, setEndTime] = useState("");
  const section = partial ? sectionMs(startTime, endTime) : null;

  useEffect(() => {
    if (!busy) { setPhaseTick(0); return; }
    const timer = window.setInterval(() => setPhaseTick((value) => value + 1), 1800);
    return () => window.clearInterval(timer);
  }, [busy]);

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
      if (active) setProgress((previous) => mergeYoutubeProgress(previous, event.payload));
    }).then((stop) => {
      if (active) unlisten = stop;
      else stop();
    }).catch((e) => {
      if (active) setError(e instanceof Error ? e.message : String(e));
    });
    return () => {
      active = false;
      unlisten?.();
      void api.youtubeCancelProbe().catch(() => {});
    };
  }, []);

  useEffect(() => {
    const trimmed = url.trim();
    setSizes(null);
    if (busy || installing || !tools?.ytDlp || !tools?.deno || !isSupportedMediaUrl(trimmed)) {
      setProbingSizes(false);
      void api.youtubeCancelProbe().catch(() => {});
      return;
    }
    let active = true;
    const timer = window.setTimeout(() => {
      setProbingSizes(true);
      void api.youtubeProbeSizes(trimmed)
        .then((result) => {
          if (active) setSizes(result);
        })
        .catch(() => {
          if (active) setSizes(null);
        })
        .finally(() => {
          if (active) setProbingSizes(false);
        });
    }, 450);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [url, tools?.ytDlp, tools?.deno, busy, installing]);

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

  const start = async (conflict: "ask" | "replace" | "keep" = "ask") => {
    if (!url.trim() || !folder || busy) return;
    setConflictPath(null);
    setBusy(true);
    setError(null);
    setProgress({ percent: null, downloaded: 0, total: 0, speed: "", eta: "", state: "starting" });
    try {
      const path = await api.youtubeDownload(url.trim(), mode, quality, folder, conflict, section);
      onDone(t("Media download finished: {path}", { path }), "ok");
      onClose();
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      if (message.startsWith("download-conflict|")) {
        setConflictPath(message.slice("download-conflict|".length));
        setProgress(null);
      } else if (message.toLowerCase().includes("cancelled by user")) {
        setProgress({ percent: null, downloaded: 0, total: 0, speed: "", eta: "", state: "cancelled" });
        onDone(t("Media download cancelled"), "ok");
      } else {
        setError(message);
        onDone(t("Media download failed: {msg}", { msg: message }), "err");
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

  const pct = progress?.percent != null
    ? Math.max(0, Math.min(100, progress.percent))
    : progress && progress.total > 0
      ? Math.max(0, Math.min(99.5, (progress.downloaded / progress.total) * 100))
      : null;
  const bytesLabel = progress
    ? progress.total > 0
      ? `${formatBytes(progress.downloaded)} / ${formatBytes(progress.total)}`
      : progress.downloaded > 0
        ? t("Downloaded {size}", { size: formatBytes(progress.downloaded) })
        : busy
          ? t("Waiting for download data…")
          : ""
    : "";
  const needsFfmpeg = mode === "audio" || quality === "best" || partial;
  const missingRequiredTools = !tools?.ytDlp || !tools?.deno || (needsFfmpeg && !tools?.ffmpeg);
  const preparationMessages = [
    t("Connecting to the site…"),
    t("Reading video information…"),
    t("Checking available formats…"),
    t("Preparing the download…"),
  ];
  const phaseMessage = progress?.state === "validating" ? t("Validating the link…")
    : progress?.state === "checking_tools" ? t("Checking download tools…")
      : progress?.state === "connecting" ? preparationMessages[phaseTick % preparationMessages.length]
        : progress?.state === "downloading" ? t("Receiving video data…")
          : progress?.state === "writing_file" ? t("Writing downloaded data to disk…")
            : progress?.state === "processing" ? t("Finishing and preparing the file…")
              : progress?.state === "finished" ? t("File saved successfully")
                : progress?.state === "cancelled" ? t("Download cancelled")
                  : progress?.state === "error" ? t("Download encountered an error") : "";
  const phaseLabel = progress?.state === "validating" ? t("Validating…")
    : progress?.state === "checking_tools" ? t("Checking tools…")
      : progress?.state === "connecting" ? t("Preparing…")
        : progress?.state === "downloading" ? t("Downloading…")
          : progress?.state === "writing_file" ? t("Writing file to disk…")
            : progress?.state === "processing" ? t("Processing…")
              : progress?.state === "finished" ? t("Finished")
                : progress?.state === "cancelled" ? t("Cancelled")
                  : installing ? t("Installing dependencies…") : busy ? t("Downloading…") : t("Ready");

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && !busy && !installing && !document.body.dataset.menu && onClose()}>
      <div className="yt-dialog" role="dialog" aria-label={t("Download from supported sites")}>
        <div className="yt-head">
          <span className="yt-glyph"><FileIcon size={17} /></span>
          <div>
            <div className="yt-title">{t("Download from supported sites")}</div>
            <div className="yt-sub">{t("Save a video or audio track from supported sites")}</div>
          </div>
        </div>

        <label className="yt-label" htmlFor="yt-url">{t("Video or media URL")}</label>
        <input id="yt-url" className="yt-input" autoFocus value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://www.instagram.com/reel/…" disabled={busy} />

        <div className="yt-options">
          <div className="yt-field">
            <div className="yt-label-row">
              <label className="yt-label" htmlFor="yt-mode">{t("Download as")}</label>
              {mode === "audio" && probingSizes && <span className="yt-size-hint">{t("Calculating sizes…")}</span>}
            </div>
            <Dropdown<"video" | "audio">
              id="yt-mode"
              value={mode}
              width="100%"
              disabled={busy}
              options={[
                { value: "video", label: t("Video (MP4 when possible)") },
                { value: "audio", label: `${t("Audio (MP3)")}${formatSizeSuffix(sizes?.audio)}` },
              ]}
              onChange={setMode}
            />
          </div>
          {mode === "video" && <div className="yt-field">
            <div className="yt-label-row">
              <label className="yt-label" htmlFor="yt-quality">{t("Maximum resolution")}</label>
              {probingSizes && <span className="yt-size-hint">{t("Calculating sizes…")}</span>}
            </div>
            <Dropdown<string>
              id="yt-quality"
              value={quality}
              width="100%"
              disabled={busy}
              options={[
                { value: "best", label: `${t("Best available")}${formatSizeSuffix(sizes?.video.best)}`, loading: probingSizes },
                { value: "1080", label: `1080p${formatSizeSuffix(sizes?.video["1080"])}`, loading: probingSizes },
                { value: "720", label: `720p${formatSizeSuffix(sizes?.video["720"])}`, loading: probingSizes },
                { value: "480", label: `480p${formatSizeSuffix(sizes?.video["480"])}`, loading: probingSizes },
                { value: "360", label: `360p${formatSizeSuffix(sizes?.video["360"])}`, loading: probingSizes },
              ]}
              onChange={setQuality}
            />
          </div>}
        </div>

        <label className="yt-label"><input type="checkbox" checked={partial} disabled={busy} onChange={e => setPartial(e.target.checked)} /> {t("Download only a section")}</label>
        {partial && <SectionFields start={startTime} end={endTime} setStart={setStartTime} setEnd={setEndTime} t={t} disabled={busy} />}
        {partial && !section && endTime && <div className="yt-error">{t("Enter a valid start and end time.")}</div>}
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
          <div className="yt-progress-meta"><span>{phaseLabel}</span><span>{pct == null ? (busy ? "•••" : "") : `${pct.toFixed(1)}%`}</span></div>
          <div className={`yt-progress-track yt-progress-${progress.state}`}><div className={pct == null && busy ? "yt-progress-indeterminate" : ""} style={{ width: pct == null ? (busy ? "32%" : "0%") : `${pct}%` }} /></div>
          {busy && phaseMessage && <div className="yt-progress-status" key={`${progress.state}-${phaseTick % 4}`}>{phaseMessage}</div>}
          <div className="yt-progress-foot"><span>{bytesLabel}</span><span>{[progress.speed, progress.eta ? t("ETA {time}", { time: progress.eta }) : ""].filter(Boolean).join(" · ")}</span></div>
        </div>}

        {conflictPath && <div role="alert" className="yt-conflict">
          <strong>{t("A file with this name already exists.")}</strong>
          <div style={{ overflowWrap: "anywhere" }}>{conflictPath}</div>
          <div className="yt-foot">
            <button type="button" className="btn" onClick={() => setConflictPath(null)}>{t("Cancel")}</button>
            <button type="button" className="btn" onClick={() => void start("keep")}>{t("Keep both")}</button>
            <button type="button" className="btn primary" onClick={() => void start("replace")}>{t("Replace")}</button>
          </div>
        </div>}
        {error && <div className="yt-error">{error}</div>}
        <div className="yt-note">{t("Only download media you have permission to save. Site restrictions and access requirements still apply.")}</div>
        <div className="yt-foot">
            <button type="button" className="btn" onClick={() => busy ? void cancelDownload() : !installing && onClose()} disabled={cancelling || installing}>{installing ? t("Installing dependencies…") : busy ? (cancelling ? t("Cancelling…") : t("Cancel download")) : t("Cancel")}</button>
          <button type="button" className="btn primary" onClick={() => void start()} disabled={busy || installing || (partial && !section) || !!conflictPath || !url.trim() || !folder || !tools?.ytDlp || !tools?.deno || (needsFfmpeg && !tools?.ffmpeg)}>{busy ? t("Downloading…") : t("Download")}</button>
        </div>
      </div>
    </div>
  );
}
