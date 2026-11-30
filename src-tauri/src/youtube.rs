//! Integração opcional com yt-dlp para baixar vídeos do YouTube.
//! O executável e o runtime JS são ferramentas externas: o Rayclip não os
//! redistribui nem tenta contornar autenticação, DRM ou restrições do site.

use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

static DOWNLOAD_PID: AtomicU32 = AtomicU32::new(0);
static DOWNLOAD_CANCELLED: AtomicBool = AtomicBool::new(false);
static DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);
static DOWNLOAD_LOCK: Mutex<()> = Mutex::new(());
const MAX_PROCESS_LINE_BYTES: usize = 4096;
const MAX_CAPTURED_OUTPUT_BYTES: usize = 32 * 1024;
const WINGET_INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Lê uma linha inteira drenando o restante mesmo quando excede o limite.
/// Evita `BufRead::lines()` alocar uma linha arbitrariamente grande de stdout.
fn read_line_limited<R: BufRead>(reader: &mut R, limit: usize) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::with_capacity(limit.min(256));
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok((!line.is_empty()).then_some(line));
        }
        let count = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |index| index + 1);
        let remaining = limit.saturating_sub(line.len());
        line.extend_from_slice(&available[..count.min(remaining)]);
        let ended = available[count - 1] == b'\n';
        reader.consume(count);
        if ended {
            return Ok(Some(line));
        }
    }
}

fn read_capped_output<R: Read>(mut reader: R, limit: usize) -> Vec<u8> {
    let mut captured = Vec::with_capacity(limit.min(4096));
    let mut buffer = [0u8; 4096];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let remaining = limit.saturating_sub(captured.len());
                captured.extend_from_slice(&buffer[..count.min(remaining)]);
            }
        }
    }
    captured
}

struct DownloadGuard;

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOAD_PID.store(0, Ordering::SeqCst);
        DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Cancela a operação ativa e toda a árvore de processos (incluindo FFmpeg).
/// Retorna `false` quando não há download em execução.
pub fn cancel_download() -> Result<bool, String> {
    if !DOWNLOAD_ACTIVE.load(Ordering::SeqCst) {
        return Ok(false);
    }
    DOWNLOAD_CANCELLED.store(true, Ordering::SeqCst);
    let pid = DOWNLOAD_PID.load(Ordering::SeqCst);
    if pid == 0 {
        // Ainda está validando ferramentas ou preparando os argumentos; o
        // worker verifica a flag antes/depois de criar o processo externo.
        return Ok(true);
    }
    terminate_process_tree(pid)
}

fn terminate_process_tree(pid: u32) -> Result<bool, String> {
    let mut command = Command::new("taskkill");
    command.args(["/PID", &pid.to_string(), "/T", "/F"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command
        .output()
        .map_err(|e| format!("Could not cancel download: {e}"))?;
    if output.status.success() {
        Ok(true)
    } else if DOWNLOAD_PID.load(Ordering::SeqCst) == 0 {
        Ok(false)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub yt_dlp: bool,
    pub deno: bool,
    pub ffmpeg: bool,
    pub winget: bool,
    pub tools_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub percent: Option<f64>,
    pub downloaded: u64,
    pub total: u64,
    pub speed: String,
    pub eta: String,
    pub state: String,
}

fn find_exe(name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    // WinGet registra aliases portáteis aqui; o PATH do processo do Rayclip
    // pode continuar antigo mesmo depois de uma instalação feita pelo app.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let candidate = PathBuf::from(local)
            .join("Microsoft/WinGet/Links")
            .join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_winget_package_exe(package_id: &str, exe_name: &str) -> Option<PathBuf> {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<String, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    let cached = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(exe_name)
        .cloned();
    if let Some(path) = cached {
        if path.is_file() {
            return Some(path);
        }
        cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(exe_name);
    }
    let local = std::env::var_os("LOCALAPPDATA")?;
    let packages = PathBuf::from(local).join("Microsoft/WinGet/Packages");
    let entries = std::fs::read_dir(packages).ok()?;
    let mut visited = 0usize;
    for entry in entries.flatten() {
        let folder = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !folder.starts_with(&format!("{}_", package_id.to_ascii_lowercase())) {
            continue;
        }
        let mut pending = vec![(entry.path(), 0_u8)];
        while let Some((dir, depth)) = pending.pop() {
            if visited >= 4096 {
                return None;
            }
            let children = match std::fs::read_dir(&dir) {
                Ok(children) => children,
                Err(_) => continue,
            };
            for child in children.flatten() {
                visited += 1;
                if visited > 4096 {
                    return None;
                }
                let path = child.path();
                if path
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(exe_name))
                    && path.is_file()
                {
                    cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(exe_name.to_string(), path.clone());
                    return Some(path);
                }
                if depth < 5 && path.is_dir() {
                    pending.push((path, depth + 1));
                }
            }
        }
    }
    None
}

fn find_tool(app: &AppHandle, name: &str) -> Option<PathBuf> {
    if let Some(path) = find_exe(name) {
        return Some(path);
    }
    let package_id = match name {
        "yt-dlp.exe" => "yt-dlp.yt-dlp",
        "deno.exe" => "DenoLand.Deno",
        "ffmpeg.exe" => "yt-dlp.FFmpeg",
        _ => return None,
    };
    if let Some(path) = find_winget_package_exe(package_id, name) {
        return Some(path);
    }
    let local = app.path().app_data_dir().ok()?.join("tools").join(name);
    local.is_file().then_some(local)
}

fn deno_is_compatible(path: &Path) -> bool {
    let mut command = Command::new(path);
    command.arg("--version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    };
    let reader = std::thread::spawn(move || read_capped_output(stdout, 4096));
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                // Deno pode iniciar subprocessos que herdam stdout; matar só
                // o pai deixaria o leitor preso esperando o handle fechar.
                let _ = terminate_process_tree(child.id());
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let stdout = String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned();
    if !status.is_some_and(|status| status.success()) {
        return false;
    }
    let Some(version) = stdout
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
    else {
        return false;
    };
    let mut parts = version.split('.');
    let major = parts
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    major > 2 || (major == 2 && minor >= 3)
}

pub fn status(app: &AppHandle) -> ToolStatus {
    let tools_dir = app
        .path()
        .app_data_dir()
        .map(|p| p.join("tools"))
        .unwrap_or_default();
    let _ = std::fs::create_dir_all(&tools_dir);
    let yt = find_tool(app, "yt-dlp.exe");
    let deno = find_tool(app, "deno.exe").or_else(|| {
        yt.as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.join("deno.exe"))
            .filter(|p| p.is_file())
    });
    ToolStatus {
        yt_dlp: yt.is_some(),
        deno: deno.as_ref().is_some_and(|path| deno_is_compatible(path)),
        ffmpeg: find_tool(app, "ffmpeg.exe").is_some()
            || yt
                .as_ref()
                .and_then(|p| p.parent())
                .map(|p| p.join("ffmpeg.exe"))
                .is_some_and(|p| p.is_file()),
        winget: find_exe("winget.exe").is_some(),
        tools_dir: tools_dir.to_string_lossy().to_string(),
    }
}

pub fn install_tools(app: AppHandle, include_ffmpeg: bool) -> Result<ToolStatus, String> {
    let before = status(&app);
    let winget = find_exe("winget.exe").ok_or_else(|| {
        "WinGet (App Installer) is not available on this Windows installation.".to_string()
    })?;
    let missing = [
        ("yt-dlp", "yt-dlp.yt-dlp", before.yt_dlp),
        ("Deno", "DenoLand.Deno", before.deno),
        ("FFmpeg", "yt-dlp.FFmpeg", before.ffmpeg || !include_ffmpeg),
    ];
    for (label, package, installed) in missing {
        if installed {
            continue;
        }
        let _ = app.emit(
            "youtube:progress",
            DownloadProgress {
                percent: None,
                downloaded: 0,
                total: 0,
                speed: format!("Installing {label}…"),
                eta: String::new(),
                state: "installing".into(),
            },
        );
        let mut install = Command::new(&winget);
        install.args([
            "install",
            "--exact",
            "--id",
            package,
            "--source",
            "winget",
            "--silent",
            "--accept-package-agreements",
            "--accept-source-agreements",
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            install.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        install.stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = install
            .spawn()
            .map_err(|e| format!("Could not start WinGet to install {label}: {e}"))?;
        let deadline = Instant::now() + WINGET_INSTALL_TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(250));
                }
                _ => {
                    let _ = terminate_process_tree(child.id());
                    let _ = child.wait();
                    return Err(format!(
                        "WinGet timed out while installing {label} (15 minute limit)."
                    ));
                }
            }
        };
        if !status.success() {
            return Err(format!(
                "WinGet could not install {label} (exit code {:?}).",
                status.code()
            ));
        }
    }
    let after = status(&app);
    if !after.yt_dlp || !after.deno || (include_ffmpeg && !after.ffmpeg) {
        return Err(format!(
            "Installation finished, but some tools are still unavailable. yt-dlp: {}, Deno: {}, FFmpeg: {}. Try reopening Rayclip.",
            after.yt_dlp, after.deno, after.ffmpeg
        ));
    }
    let _ = app.emit(
        "youtube:progress",
        DownloadProgress {
            percent: Some(100.0),
            downloaded: 0,
            total: 0,
            speed: String::new(),
            eta: String::new(),
            state: "ready".into(),
        },
    );
    Ok(after)
}

pub fn validate_youtube_url(raw: &str) -> Result<String, String> {
    let url = url::Url::parse(raw.trim()).map_err(|_| "Enter a valid YouTube URL".to_string())?;
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    if !matches!(
        host.as_str(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be"
    ) {
        return Err("Only YouTube video links are supported".into());
    }
    if url.scheme() != "https" && url.scheme() != "http" {
        return Err("Only http(s) YouTube links are supported".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("YouTube URLs must not contain embedded credentials".into());
    }
    Ok(url.to_string())
}

fn progress_line(line: &str) -> Option<DownloadProgress> {
    let line = line.trim();
    let rest = line.strip_prefix("PROGRESS|")?;
    let mut fields = rest.splitn(5, '|');
    let percent_raw = fields.next().unwrap_or("").trim().trim_end_matches('%');
    let downloaded = fields.next().unwrap_or("").trim().parse().unwrap_or(0);
    let total = fields.next().unwrap_or("").trim().parse().unwrap_or(0);
    let speed = fields.next().unwrap_or("").trim().to_string();
    let eta = fields.next().unwrap_or("").trim().to_string();
    Some(DownloadProgress {
        percent: percent_raw
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite()),
        downloaded,
        total,
        speed,
        eta,
        state: "downloading".into(),
    })
}

pub fn download(
    app: AppHandle,
    raw_url: String,
    mode: String,
    quality: String,
    folder: String,
) -> Result<String, String> {
    let _download_guard = DOWNLOAD_LOCK
        .try_lock()
        .map_err(|_| "A YouTube download is already running.".to_string())?;
    DOWNLOAD_CANCELLED.store(false, Ordering::SeqCst);
    DOWNLOAD_ACTIVE.store(true, Ordering::SeqCst);
    let _active_guard = DownloadGuard;
    let url = validate_youtube_url(&raw_url)?;
    let yt = find_tool(&app, "yt-dlp.exe").ok_or_else(|| {
        "yt-dlp is not installed. Install the official Windows executable and add it to PATH."
            .to_string()
    })?;
    let deno = find_tool(&app, "deno.exe").or_else(|| {
        yt.parent().map(|p| p.join("deno.exe")).filter(|p| p.is_file())
    }).ok_or_else(|| {
        "Deno 2.3 or newer is required by yt-dlp for full YouTube support. Install Deno and add it to PATH.".to_string()
    })?;
    if !deno_is_compatible(&deno) {
        return Err(
            "Deno 2.3 or newer is required. Use Install dependencies to update Deno.".into(),
        );
    }
    let dir = Path::new(&folder);
    if !dir.is_dir() {
        return Err("Choose an existing download folder".into());
    }
    let quality = match quality.as_str() {
        "best" => "best",
        "1080" => "1080",
        "720" => "720",
        "480" => "480",
        "360" => "360",
        _ => return Err("Invalid video quality".into()),
    };
    if mode != "video" && mode != "audio" {
        return Err("Invalid download format".into());
    }
    let ffmpeg = find_tool(&app, "ffmpeg.exe").or_else(|| {
        yt.parent()
            .map(|p| p.join("ffmpeg.exe"))
            .filter(|p| p.is_file())
    });
    if mode == "audio" && ffmpeg.is_none() {
        return Err("FFmpeg is required to convert YouTube audio to MP3. Install FFmpeg and add it to PATH.".into());
    }

    let mut cmd = Command::new(yt);
    cmd.arg("--no-playlist")
        .arg("--newline")
        .arg("--no-colors")
        .arg("--remote-components").arg("ejs:github")
        .arg("--js-runtimes").arg(format!("deno:{}", deno.display()))
        .arg("--paths").arg(format!("home={}", dir.display()))
        .arg("--output").arg("%(title).180B [%(id)s].%(ext)s")
        .arg("--progress-template")
        .arg("download:PROGRESS|%(progress._percent_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes_estimate)s|%(progress._speed_str)s|%(progress._eta_str)s")
        .arg("--print").arg("after_move:filepath")
        .arg("--no-warnings");

    if let Some(ref ffmpeg) = ffmpeg {
        if let Some(parent) = ffmpeg.parent() {
            cmd.arg("--ffmpeg-location").arg(parent);
        }
    }
    if mode == "audio" {
        cmd.arg("--extract-audio")
            .arg("--audio-format")
            .arg("mp3")
            .arg("--audio-quality")
            .arg("0");
    } else {
        let cap = if quality == "best" {
            None
        } else {
            Some(quality)
        };
        let selector = if ffmpeg.is_some() {
            match cap {
                Some(h) => format!("bestvideo[height<={h}]+bestaudio/best[height<={h}]"),
                None => "bestvideo+bestaudio/best".into(),
            }
        } else {
            match cap {
                Some(h) => format!("best[height<={h}][ext=mp4]/best[height<={h}]"),
                None => "best[ext=mp4]/best".into(),
            }
        };
        cmd.arg("--format").arg(selector);
        if ffmpeg.is_some() {
            cmd.arg("--merge-output-format").arg("mp4");
        }
    }
    cmd.arg("--")
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
        return Err("Download cancelled by user.".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start yt-dlp: {e}"))?;
    DOWNLOAD_PID.store(child.id(), Ordering::SeqCst);
    if DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
        let _ = terminate_process_tree(child.id());
        let _ = child.wait();
        return Err("Download cancelled by user.".into());
    }
    let stdout_app = app.clone();
    let stdout_reader = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            let mut reader = BufReader::new(out);
            let mut output = std::collections::VecDeque::new();
            let mut captured_bytes = 0usize;
            while let Ok(Some(bytes)) = read_line_limited(&mut reader, MAX_PROCESS_LINE_BYTES) {
                let line = String::from_utf8_lossy(&bytes);
                if let Some(progress) = progress_line(&line) {
                    let _ = stdout_app.emit("youtube:progress", progress);
                } else if !line.trim().is_empty() {
                    let line = line.trim().to_string();
                    captured_bytes = captured_bytes.saturating_add(line.len());
                    output.push_back(line);
                    while output.len() > 16 || captured_bytes > MAX_CAPTURED_OUTPUT_BYTES {
                        if let Some(removed) = output.pop_front() {
                            captured_bytes = captured_bytes.saturating_sub(removed.len());
                        } else {
                            break;
                        }
                    }
                }
            }
            output.into_iter().collect::<Vec<_>>().join("\n")
        })
    });
    let stderr = child.stderr.take().ok_or("Could not read yt-dlp output")?;
    let mut errors = Vec::new();
    let mut stderr_reader = BufReader::new(stderr);
    while let Ok(Some(bytes)) = read_line_limited(&mut stderr_reader, MAX_PROCESS_LINE_BYTES) {
        let line = String::from_utf8_lossy(&bytes);
        if let Some(progress) = progress_line(&line) {
            let _ = app.emit("youtube:progress", progress);
        } else if line.starts_with("ERROR:") {
            errors.push(line.into_owned());
            if errors.len() > 8 {
                errors.remove(0);
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let stdout = stdout_reader
        .map(|reader| reader.join().unwrap_or_default())
        .unwrap_or_default();
    if DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
        let _ = app.emit(
            "youtube:progress",
            DownloadProgress {
                percent: None,
                downloaded: 0,
                total: 0,
                speed: String::new(),
                eta: String::new(),
                state: "cancelled".into(),
            },
        );
        return Err("Download cancelled by user.".into());
    }
    if !status.success() {
        let detail = errors.join("\n");
        let detail = if detail.is_empty() {
            format!("yt-dlp exited with code {:?}", status.code())
        } else {
            detail
        };
        let _ = app.emit(
            "youtube:progress",
            DownloadProgress {
                percent: None,
                downloaded: 0,
                total: 0,
                speed: String::new(),
                eta: String::new(),
                state: "error".into(),
            },
        );
        return Err(detail);
    }
    let result = stdout
        .lines()
        .last()
        .unwrap_or(folder.as_str())
        .trim()
        .to_string();
    let _ = app.emit(
        "youtube:progress",
        DownloadProgress {
            percent: Some(100.0),
            downloaded: 0,
            total: 0,
            speed: String::new(),
            eta: String::new(),
            state: "finished".into(),
        },
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn stdout_de_processo_tem_limite_sem_deixar_pipe_por_drenar() {
        let mut reader = BufReader::new(Cursor::new(
            b"linha muito longa que sera truncada\nsegunda\n",
        ));
        let first = read_line_limited(&mut reader, 8).unwrap().unwrap();
        assert_eq!(first, b"linha mu");
        let second = read_line_limited(&mut reader, 32).unwrap().unwrap();
        assert_eq!(second, b"segunda\n");
        assert!(read_line_limited(&mut reader, 32).unwrap().is_none());
    }

    #[test]
    fn saida_de_versao_deno_e_limitada() {
        let bytes = vec![b'x'; 100_000];
        assert_eq!(read_capped_output(Cursor::new(bytes), 4096).len(), 4096);
    }

    #[test]
    fn aceita_apenas_urls_do_youtube() {
        assert!(validate_youtube_url("https://youtu.be/dQw4w9WgXcQ").is_ok());
        assert!(validate_youtube_url("https://www.youtube.com/watch?v=abc").is_ok());
        assert!(validate_youtube_url("https://example.com/video").is_err());
        assert!(validate_youtube_url("javascript:alert(1)").is_err());
        assert!(validate_youtube_url("https://user:pass@youtube.com/watch?v=abc").is_err());
    }

    #[test]
    fn interpreta_progresso() {
        let p = progress_line("PROGRESS| 42.5%|425|1000|1.2MiB/s|00:10").unwrap();
        assert_eq!(p.percent, Some(42.5));
        assert_eq!(p.downloaded, 425);
        assert_eq!(p.total, 1000);
        assert_eq!(p.eta, "00:10");
    }

    #[cfg(windows)]
    #[test]
    fn cancelamento_encerra_processo_externo() {
        let mut child = Command::new("cmd")
            .args(["/C", "ping", "127.0.0.1", "-n", "15"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(terminate_process_tree(child.id()).unwrap());
        assert!(!child.wait().unwrap().success());
    }
}
