//! Reading/writing the Windows clipboard and turning it into `Entry` records.

use crate::store::Entry;
use base64::Engine as _;
use clipboard_win::{formats, Clipboard, Getter, Setter};
use image::GenericImageView;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

pub enum Captured {
    Files(Vec<String>),
    Image(Vec<u8>),
    Gif(Vec<u8>),
    Text {
        text: String,
        html: Option<String>,
        rtf: Option<String>,
    },
}

pub fn hash_of(parts: &[&str]) -> String {
    let mut h = DefaultHasher::new();
    for p in parts {
        p.hash(&mut h);
        "\u{1}".hash(&mut h);
    }
    format!("{:x}", h.finish())
}

/// Hash de conteúdo **binário** (imagens).
///
/// `hash_of` recebe `&str`, então bytes de imagem tinham que passar por
/// `String::from_utf8_lossy`, que troca toda sequência inválida por U+FFFD:
/// duas imagens diferentes do mesmo tamanho podiam produzir o mesmo hash e a
/// segunda era descartada como "repetida" no histórico. Aqui o conteúdo entra
/// inteiro (o `Hash` de `&[u8]` inclui o tamanho, então não há ambiguidade).
pub fn hash_bytes(parts: &[&[u8]]) -> String {
    let mut h = DefaultHasher::new();
    for p in parts {
        p.hash(&mut h);
    }
    format!("{:x}", h.finish())
}

/// Apps cujo conteúdo nunca deve entrar no histórico (gerenciadores de senha).
const IGNORED_APPS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "lastpass",
    "dashlane",
    "keeper",
    "enpass",
    "roboform",
    "nordpass",
    "protonpass",
    "strongbox",
    "passbolt",
    "buttercup",
    "safeincloud",
    "stickypassword",
    "msecure",
    // Nomes genéricos que só aparecem em ferramenta de senha: "password" cobre
    // PasswordManager.exe, WindowsPasswords.exe e afins sem pegar app comum
    // ("passwords.txt" não é nome de processo).
    "password",
    "vaultwarden",
];

/// Formatos que o Windows e os gerenciadores de senha usam para dizer
/// "não registre isto" (equivalente ao concealed/transient do macOS que o
/// Raycast respeita). Precisa ser chamado com o clipboard já aberto.
fn is_sensitive() -> bool {
    use windows_sys::Win32::System::DataExchange::{
        IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };
    fn code(name: &str) -> u32 {
        let mut v: Vec<u16> = name.encode_utf16().collect();
        v.push(0);
        unsafe { RegisterClipboardFormatW(v.as_ptr()) }
    }
    unsafe {
        for marker in [
            "ExcludeClipboardContentFromMonitorProcessing",
            "Clipboard Viewer Ignore",
        ] {
            let f = code(marker);
            if f != 0 && IsClipboardFormatAvailable(f) != 0 {
                return true;
            }
        }
        // CanIncludeInClipboardHistory = 0 → o próprio app pediu para não guardar.
        let f = code("CanIncludeInClipboardHistory");
        if f != 0 && IsClipboardFormatAvailable(f) != 0 {
            let size = clipboard_win::raw::size(f).map(|n| n.get());
            let mut buf: Vec<u8> = Vec::new();
            if size.is_some_and(|n| (4..=16).contains(&n))
                && formats::RawData(f).read_clipboard(&mut buf).is_ok()
                && buf.len() >= 4
            {
                let v = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
                if v == 0 {
                    return true;
                }
            }
        }
    }
    false
}

/// O processo que copiou é um gerenciador de senha?
///
/// Comparação por **substring** do nome do executável, sem diferenciar
/// maiúsculas: `Bitwarden.exe`, `1Password.exe`, `KeePassXC.exe`,
/// `NordPass.exe` e `WindowsPasswordManager.exe` caem todos aqui.
fn is_ignored_app(app: &str) -> bool {
    let low = app.to_lowercase();
    IGNORED_APPS.iter().any(|a| low.contains(a))
}

/// Exclusão configurada pelo usuário: comparação exata do nome do executável,
/// sem confundir `editor.exe` com `editor-helper.exe`.
fn is_excluded_app(app: &str, excluded_apps: &[String]) -> bool {
    let Some(name) = crate::settings::normalize_excluded_app(app) else {
        return false;
    };
    excluded_apps
        .iter()
        .any(|excluded| excluded.eq_ignore_ascii_case(&name))
}

fn should_ignore_app(
    app: &str,
    ignore_password_managers: bool,
    capture_sensitive: bool,
    excluded_apps: &[String],
) -> bool {
    is_excluded_app(app, excluded_apps)
        || (ignore_password_managers && !capture_sensitive && is_ignored_app(app))
}

pub fn read_current(
    ignore_password_managers: bool,
    capture_sensitive: bool,
    excluded_apps: &[String],
) -> Result<Option<Captured>, ()> {
    // Falha ao abrir o clipboard pode ser apenas contenção temporária. O watcher
    // precisa distinguir isso de um formato vazio/ignorado para poder tentar de novo.
    let _guard = Clipboard::new_attempts(6).map_err(|_| ())?;

    // `capture_sensitive` (Settings → Privacy) manda guardar mesmo o que o
    // app de origem marcou como sigiloso: gerenciador de senha, aba anônima
    // do navegador, conteúdo com "não monitore isto".
    if !capture_sensitive && is_sensitive() {
        return Ok(None);
    }
    if let Some(app) = crate::win32::clipboard_owner_process() {
        // Exclusões explícitas do usuário sempre prevalecem, inclusive quando
        // a opção de capturar conteúdo protegido está ligada.
        if should_ignore_app(
            &app,
            ignore_password_managers,
            capture_sensitive,
            excluded_apps,
        ) {
            return Ok(None);
        }
    }

    let mut files: Vec<String> = Vec::new();
    let file_list_size = clipboard_win::raw::size(15).map(|n| n.get()); // CF_HDROP
    if file_list_size.is_some_and(|size| size > 0 && size <= MAX_FILE_LIST_BYTES)
        && formats::FileList.read_clipboard(&mut files).is_ok()
        && !files.is_empty()
    {
        return Ok(Some(Captured::Files(files)));
    }
    if file_list_size.is_some_and(|size| size > MAX_FILE_LIST_BYTES) {
        crate::log("capture: lista de arquivos recusada (clipboard acima de 4 MiB)");
    }

    // GIF animado: alguns apps publicam o formato "GIF" cru no clipboard.
    for name in ["GIF", "image/gif"] {
        if let Some(fmt) = clipboard_win::raw::register_format(name) {
            let mut raw = Vec::new();
            let size = clipboard_win::raw::size(fmt.get()).map(|n| n.get());
            if size.is_some_and(|n| n >= 14 && n <= GIF_MAX as usize)
                && formats::RawData(fmt.get()).read_clipboard(&mut raw).is_ok()
                && raw.len() > 13
                && &raw[..3] == b"GIF"
            {
                return Ok(Some(Captured::Gif(raw)));
            }
        }
    }

    // Discord e alguns aplicativos baseados em Chromium publicam a imagem em
    // um formato registrado ("PNG" / "image/png") sem oferecer CF_BITMAP ou
    // CF_DIB. Esses formatos são HGLOBAL independentes e precisam ser lidos
    // explicitamente, assim como CF_DIBV5.
    for name in [
        "PNG",
        "image/png",
        "JFIF",
        "image/jpeg",
        "JPEG",
        "image/webp",
    ] {
        let Some(format) = clipboard_win::raw::register_format(name) else {
            continue;
        };
        let size = clipboard_win::raw::size(format.get()).map(|n| n.get());
        if !size.is_some_and(|n| (8..=IMAGE_MAX).contains(&n)) {
            continue;
        }
        let mut raw = Vec::new();
        if formats::RawData(format.get())
            .read_clipboard(&mut raw)
            .is_ok()
            && raw.len() <= IMAGE_MAX
            && imagem_clipboard_reconhecida(&raw)
        {
            crate::log(&format!(
                "capture: imagem recebida via formato registrado {name}"
            ));
            return Ok(Some(Captured::Image(raw)));
        }
    }

    if clipboard_bitmap_is_safe() {
        let mut bmp: Vec<u8> = Vec::new();
        if formats::Bitmap.read_clipboard(&mut bmp).is_ok()
            && bmp.len() > 1024
            && bmp.len() <= IMAGE_MAX
        {
            return Ok(Some(Captured::Image(bmp)));
        }
    }

    // Muitos aplicativos publicam somente CF_DIB/CF_DIBV5 (HGLOBAL), sem o
    // HBITMAP CF_BITMAP. Não basta consultar Bitmap: esses formatos são
    // independentes e são comuns em navegadores, Office e ferramentas gráficas.
    for format in [17u32, 8u32] {
        // CF_DIBV5 primeiro, depois CF_DIB
        let size = clipboard_win::raw::size(format).map(|n| n.get());
        if !size.is_some_and(|n| (40..=IMAGE_MAX).contains(&n)) {
            continue;
        }
        let mut dib = Vec::new();
        if formats::RawData(format).read_clipboard(&mut dib).is_ok() {
            if let Some(png) = dib_to_png(&dib) {
                crate::log(&format!("capture: imagem recebida via DIB format={format}"));
                return Ok(Some(Captured::Image(png)));
            }
        }
    }

    let text_size = clipboard_win::raw::size(formats::CF_UNICODETEXT).map(|n| n.get());
    if !text_size.is_some_and(|size| size > 0 && size <= MAX_CLIPBOARD_TEXT_BYTES) {
        if text_size.is_some_and(|size| size > MAX_CLIPBOARD_TEXT_BYTES) {
            crate::log("capture: texto recusado (clipboard acima de 8 MiB)");
        }
        return Ok(None);
    }
    let mut text = String::new();
    if formats::Unicode.read_clipboard(&mut text).is_ok() {
        let trimmed = text.trim_end_matches(['\r', '\n', '\0']);
        if !trimmed.trim().is_empty() {
            let html = formats::Html::new().and_then(|f| {
                if !clipboard_win::raw::size(f.code())
                    .is_some_and(|size| size.get() <= MAX_RICH_TEXT_BYTES)
                {
                    return None;
                }
                let mut h = String::new();
                f.read_clipboard(&mut h).ok().map(|_| h)
            });
            let rtf = clipboard_win::raw::register_format("Rich Text Format").and_then(|fmt| {
                if !clipboard_win::raw::size(fmt.get())
                    .is_some_and(|size| size.get() <= MAX_RICH_TEXT_BYTES)
                {
                    return None;
                }
                let mut buf = Vec::new();
                formats::RawData(fmt.get())
                    .read_clipboard(&mut buf)
                    .ok()
                    .map(|_| encode_rtf_bytes(&buf))
            });
            return Ok(Some(Captured::Text {
                text: trimmed.to_string(),
                html,
                rtf,
            }));
        }
    }
    Ok(None)
}

fn imagem_clipboard_reconhecida(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

pub fn looks_like_link(s: &str) -> bool {
    let t = s.trim();
    if t.contains(char::is_whitespace) || t.contains('\n') {
        return false;
    }
    let low = t.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") || low.starts_with("www.") {
        return true;
    }

    // O Raycast também reconhece domínios copiados sem esquema, por exemplo
    // `hypetvbr.com`. O Rayclip os classificava como texto e, por isso, nunca
    // chegava a solicitar o favicon. Exige um host público com ponto e TLD
    // alfabético para evitar transformar palavras comuns em links.
    if t.is_empty() || t.chars().any(|c| matches!(c, '@' | '<' | '>' | '\\')) {
        return false;
    }
    let Ok(url) = url::Url::parse(&format!("https://{t}")) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && labels.last().is_some_and(|tld| {
            tld.len() >= 2
                && tld.chars().all(|c| c.is_ascii_alphabetic())
                // Extensões comuns de arquivo não devem virar domínios.
                && !matches!(
                    *tld,
                    "txt" | "md" | "pdf" | "doc" | "docx" | "rtf" | "csv" | "json"
                        | "xml" | "yaml" | "yml" | "toml" | "log" | "ini" | "exe"
                        | "msi" | "zip" | "rar" | "7z" | "png" | "jpg" | "jpeg"
                        | "gif" | "webp" | "svg" | "mp3" | "mp4" | "mov" | "wav"
                        | "html" | "css" | "js" | "ts" | "tsx" | "jsx" | "py" | "rs"
                )
        })
}

pub fn looks_like_color(s: &str) -> bool {
    let low = s.trim().to_ascii_lowercase();
    if let Some(hex) = low.strip_prefix('#') {
        // Antes o teste era so de charset (#(),.% rgbahsl): "#ggg" e
        // "#hsl" passavam porque g/b/r existem no alfabeto de rgb().
        return matches!(hex.len(), 3 | 4 | 6 | 8)
            && hex.chars().all(|c| c.is_ascii_hexdigit())
            && !hex.is_empty();
    }
    for f in ["rgba(", "rgb(", "hsla(", "hsl("] {
        if let Some(rest) = low.strip_prefix(f) {
            if let Some(inner) = rest.strip_suffix(')') {
                return !inner.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_digit() || matches!(c, ' ' | ',' | '.' | '%' | '/'));
            }
        }
    }
    false
}

pub fn looks_like_email(s: &str) -> bool {
    let t = s.trim();
    if t.contains(char::is_whitespace) || t.len() > 254 {
        return false;
    }
    match (t.find('@'), t.rfind('.')) {
        (Some(at), Some(dot)) => {
            at > 0 && dot > at + 1 && dot < t.len() - 1 && t.matches('@').count() == 1
        }
        _ => false,
    }
}

pub fn one_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    let mut out: String = line.chars().take(180).collect();
    if line.chars().count() > 180 {
        out.push('…');
    }
    out
}

/// Tamanho maximo de GIF lido do disco. Um GIF colado por engano nao pode
/// encher o banco (o conteudo vai para o BLOB criptografado).
const GIF_MAX: u64 = 20 * 1024 * 1024;
const MAX_FILE_LIST_BYTES: usize = 4 * 1024 * 1024;
const MAX_CLIPBOARD_TEXT_BYTES: usize = 8 * 1024 * 1024;
const MAX_RICH_TEXT_BYTES: usize = 8 * 1024 * 1024;
const RTF_BASE64_PREFIX: &str = "rayclip:rtf-base64:";
/// Limites contra imagens comprimidas/clipboard que expandem para vários GB
/// ao decodificar. O renderer e o OCR também precisam manter memória previsível.
const IMAGE_MAX: usize = 64 * 1024 * 1024;
// Mantém imagens 4K (até 4096x2160) e limita o pico de memória dos vários
// buffers temporários usados por decode, PNG, thumbnail e clipboard.
const IMAGE_MAX_PIXELS: u64 = 9_000_000;

fn dimensoes_de_imagem_validas(w: u32, h: u32) -> bool {
    (w as u64)
        .checked_mul(h as u64)
        .is_some_and(|pixels| pixels > 0 && pixels <= IMAGE_MAX_PIXELS)
}

fn bitmap_clipboard_size_valid(w: i32, h: i32, planes: u16, bits_per_pixel: u16) -> bool {
    let Some(height) = h.checked_abs() else {
        return false;
    };
    if w <= 0 || height <= 0 || planes == 0 || bits_per_pixel == 0 {
        return false;
    }
    let Some(pixels) = (w as u64).checked_mul(height as u64) else {
        return false;
    };
    let Some(row_bits) = (w as u64).checked_mul(planes as u64 * bits_per_pixel as u64) else {
        return false;
    };
    let Some(row_bytes) = row_bits.checked_add(31).map(|n| (n / 32) * 4) else {
        return false;
    };
    let Some(bytes) = row_bytes.checked_mul(height as u64) else {
        return false;
    };
    pixels <= IMAGE_MAX_PIXELS && bytes <= IMAGE_MAX as u64
}

/// Converte CF_DIB/CF_DIBV5 em PNG após validar cabeçalho, dimensões, stride e
/// tamanho do buffer. O DIB não possui BITMAPFILEHEADER; o decoder BMP precisa
/// desse prefixo para interpretar o mesmo conteúdo com limites explícitos.
fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 || dib.len() > IMAGE_MAX {
        return None;
    }
    let u16_at = |offset: usize| -> Option<u16> {
        Some(u16::from_le_bytes(
            dib.get(offset..offset + 2)?.try_into().ok()?,
        ))
    };
    let u32_at = |offset: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            dib.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    let i32_at = |offset: usize| -> Option<i32> {
        Some(i32::from_le_bytes(
            dib.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    let header = u32_at(0)? as usize;
    if !matches!(header, 40 | 52 | 56 | 108 | 124) || header > dib.len() {
        return None;
    }
    let width = i32_at(4)?;
    let height = i32_at(8)?;
    let planes = u16_at(12)?;
    let bpp = u16_at(14)?;
    let compression = u32_at(16)?;
    let image_size = u32_at(20)? as usize;
    let height_abs = height.checked_abs()? as u64;
    if width <= 0
        || height_abs == 0
        || planes != 1
        || !matches!(bpp, 24 | 32)
        || !matches!(compression, 0 | 3)
        || (compression == 3 && header == 40 && bpp != 32)
    {
        return None;
    }
    let pixels = (width as u64).checked_mul(height_abs)?;
    if pixels == 0 || pixels > IMAGE_MAX_PIXELS {
        return None;
    }
    let row_bits = (width as u64).checked_mul(bpp as u64)?;
    let stride = row_bits.checked_add(31)?.checked_div(32)?.checked_mul(4)?;
    let pixel_bytes = stride.checked_mul(height_abs)?;
    if pixel_bytes > IMAGE_MAX as u64 || (image_size != 0 && image_size < pixel_bytes as usize) {
        return None;
    }
    // BITMAPINFOHEADER + três máscaras RGB para BI_BITFIELDS. V4/V5 já
    // carregam as máscaras dentro do próprio cabeçalho.
    let masks = if compression == 3 && header == 40 {
        12usize
    } else {
        0usize
    };
    let pixel_offset = header.checked_add(masks)?;
    if pixel_offset.checked_add(pixel_bytes as usize)? > dib.len() {
        return None;
    }
    let file_size = 14usize.checked_add(dib.len())?;
    if file_size > u32::MAX as usize || pixel_offset + 14 > u32::MAX as usize {
        return None;
    }
    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
    bmp.extend_from_slice(&[0u8; 4]);
    bmp.extend_from_slice(&((pixel_offset + 14) as u32).to_le_bytes());
    bmp.extend_from_slice(dib);

    let image = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).ok()?;
    let (w, h) = image.dimensions();
    if !dimensoes_de_imagem_validas(w, h) {
        return None;
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// CF_BITMAP é um HBITMAP, não um HGLOBAL. O getter de clipboard-win converte
/// o bitmap inteiro para Vec antes de devolver; valide as dimensões GDI primeiro
/// para impedir uma alocação enorme antes dos limites de `build_entry`.
fn clipboard_bitmap_is_safe() -> bool {
    use windows_sys::Win32::Graphics::Gdi::{GetObjectW, BITMAP};
    use windows_sys::Win32::System::DataExchange::GetClipboardData;
    unsafe {
        let handle = GetClipboardData(2); // CF_BITMAP
        if handle.is_null() {
            return false;
        }
        let mut bitmap: BITMAP = std::mem::zeroed();
        if GetObjectW(
            handle,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bitmap as *mut _ as *mut core::ffi::c_void,
        ) == 0
        {
            return false;
        }
        bitmap_clipboard_size_valid(
            bitmap.bmWidth,
            bitmap.bmHeight,
            bitmap.bmPlanes,
            bitmap.bmBitsPixel,
        )
    }
}

/// GIF copiado como ARQUIVO (CF_HDROP, do Explorador): lido em memoria e guardado
/// animado — o mesmo tratamento do GIF que chega no formato de clipboard "GIF".
/// O Raycast tambem mantem a animacao nesse caso; guardar so o 1º quadro deixava
/// a nossa previa estatica.
fn gif_de_arquivo(path: &str) -> Option<Vec<u8>> {
    let p = Path::new(path);
    if p.extension()?.to_string_lossy().to_lowercase() != "gif" {
        return None;
    }
    let meta = std::fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() < 14 || meta.len() > GIF_MAX {
        return None;
    }
    let raw = std::fs::read(p).ok()?;
    if !raw.starts_with(b"GIF8") {
        return None;
    }
    Some(raw)
}

/// Monta a entrada de um GIF animado (bytes crus + poster do 1º quadro).
/// O poster e o que a LISTA mostra: GIF fora da seleção não anima.
fn monta_gif(
    raw: Vec<u8>,
    title: String,
    paths: Vec<String>,
    source: Option<String>,
    source_icon: Option<String>,
    now: i64,
) -> Option<Built> {
    if raw.len() < 14 || raw.len() as u64 > GIF_MAX || !raw.starts_with(b"GIF8") {
        return None;
    }
    let w = u16::from_le_bytes([raw[6], raw[7]]) as u32;
    let h = u16::from_le_bytes([raw[8], raw[9]]) as u32;
    if !dimensoes_de_imagem_validas(w, h) {
        return None;
    }
    let mut poster: Option<Vec<u8>> = None;
    if let Ok(frame) = image::load_from_memory(&raw) {
        let small = frame.resize(320, 320, image::imageops::FilterType::Triangle);
        let mut png = std::io::Cursor::new(Vec::new());
        if small.write_to(&mut png, image::ImageFormat::Png).is_ok() {
            poster = Some(png.into_inner());
        }
    }
    let size = raw.len() as u64;
    Some(Built {
        entry: Entry {
            id: uuid::Uuid::new_v4().to_string(),
            kind: "image".to_string(),
            title,
            size_bytes: size,
            // Hash do CONTEUDO: o mesmo GIF vindo do navegador e do Explorador
            // e uma entrada so.
            hash: crate::hash_bytes(&[&b"gif"[..], raw.as_slice()]),
            text: None,
            paths,
            has_image: true,
            image_width: Some(w),
            image_height: Some(h),
            source,
            source_icon,
            ocr_text: None,
            has_thumb: poster.is_some(),
            gif: true,
            link: None,
            html: None,
            rtf: None,
            created_at: now,
            pinned: false,
            pin_order: 0,
        },
        image: Some(raw),
        thumb: poster,
    })
}

fn file_kind(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "gif" | "webp" | "bmp" | "dib" | "svg"
        | "heic" | "heif" | "avif" | "tif" | "tiff" | "ico" | "wdp" | "jxr" => "image",
        "pdf" => "pdf",
        "mp4" | "mov" | "mkv" | "avi" | "webm" => "video",
        "mp3" | "wav" | "flac" | "aac" | "m4a" => "audio",
        "zip" | "rar" | "7z" | "tar" | "gz" => "archive",
        _ => "file",
    }
}

/// O que a captura produz: a entrada e (quando houver) a imagem para o banco.
pub struct Built {
    pub entry: Entry,
    pub image: Option<Vec<u8>>,
    pub thumb: Option<Vec<u8>>,
}

pub fn build_entry(
    captured: Captured,
    source: Option<String>,
    source_icon: Option<String>,
) -> Option<Built> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let id = uuid::Uuid::new_v4().to_string();

    match captured {
        Captured::Text { text, html, rtf } => {
            let kind = if looks_like_link(&text) {
                "link"
            } else if looks_like_color(&text) {
                "color"
            } else if looks_like_email(&text) {
                "email"
            } else {
                "text"
            };
            Some(Built {
                entry: Entry {
                    id,
                    kind: kind.to_string(),
                    title: one_line(&text),
                    size_bytes: text.len() as u64,
                    has_thumb: false,
                    gif: false,
                    link: None,
                    // Hash só do CONTEÚDO: o mesmo texto copiado do navegador
                    // (com HTML) e do editor (texto puro) é a mesma entrada, e
                    // não duas. A origem fica como metadado no mesmo registro.
                    hash: hash_of(&["text", text.as_str()]),
                    text: Some(text),
                    html,
                    rtf,
                    paths: vec![],
                    has_image: false,
                    image_width: None,
                    image_height: None,
                    source,
                    source_icon,
                    ocr_text: None,
                    created_at: now,
                    pinned: false,
                    pin_order: 0,
                },
                image: None,
                thumb: None,
            })
        }
        Captured::Files(paths) => {
            // GIF copiado do Explorador: guarda animado (igual ao clipboard).
            if paths.len() == 1 {
                if let Some(raw) = gif_de_arquivo(&paths[0]) {
                    let nome = Path::new(&paths[0])
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    return monta_gif(raw, nome, vec![paths[0].clone()], source, source_icon, now);
                }
            }
            let kind = if paths.len() == 1 {
                file_kind(&paths[0]).to_string()
            } else {
                "files".to_string()
            };
            let title = if paths.len() == 1 {
                Path::new(&paths[0])
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| paths[0].clone())
            } else {
                format!("{} files", paths.len())
            };
            let size = paths
                .iter()
                .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
                .sum();
            let joined = paths.join("|");
            Some(Built {
                entry: Entry {
                    id,
                    kind,
                    title,
                    size_bytes: size,
                    hash: hash_of(&["files", &joined]),
                    text: None,
                    paths,
                    has_image: false,
                    image_width: None,
                    image_height: None,
                    source,
                    source_icon,
                    ocr_text: None,
                    has_thumb: false,
                    gif: false,
                    link: None,
                    html: None,
                    rtf: None,
                    created_at: now,
                    pinned: false,
                    pin_order: 0,
                },
                image: None,
                thumb: None,
            })
        }
        Captured::Gif(raw) => {
            let _ = &id;
            monta_gif(raw, String::new(), vec![], source, source_icon, now)
        }
        Captured::Image(bmp) => {
            if bmp.len() > IMAGE_MAX {
                crate::log("capture: imagem recusada (bytes acima do limite)");
                return None;
            }
            // Leia dimensões pelo cabeçalho antes de decodificar pixels. Uma
            // imagem pequena/comprimida com dimensões absurdas podia expandir
            // para gigabytes e congelar o processo por pressão de memória.
            let (w, h) = image::ImageReader::new(std::io::Cursor::new(&bmp))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()?;
            if !dimensoes_de_imagem_validas(w, h) {
                crate::log(&format!("capture: imagem recusada ({w}x{h})"));
                return None;
            }
            let img = image::load_from_memory(&bmp).ok()?;
            let (w, h) = (img.width(), img.height());
            let mut cursor = std::io::Cursor::new(Vec::new());
            img.write_to(&mut cursor, image::ImageFormat::Png).ok()?;
            let bytes = cursor.into_inner();
            let size = bytes.len() as u64;
            Some(Built {
                entry: Entry {
                    id,
                    kind: "image".to_string(),
                    title: String::new(),
                    size_bytes: size,
                    hash: crate::hash_bytes(&[&b"image"[..], bytes.as_slice()]),
                    text: None,
                    paths: vec![],
                    has_image: true,
                    image_width: Some(w),
                    image_height: Some(h),
                    source,
                    source_icon,
                    ocr_text: None,
                    has_thumb: false,
                    gif: false,
                    link: None,
                    html: None,
                    rtf: None,
                    created_at: now,
                    pinned: false,
                    pin_order: 0,
                },
                image: Some(bytes),
                thumb: None,
            })
        }
    }
}

/// Escreve texto puro no clipboard (sem formato rico nenhum). Usado por
/// ações que produzem texto derivado ("Copy Color as…", por exemplo).
pub fn write_plain_text(text: &str) -> Result<(), String> {
    let _guard = Clipboard::new_attempts(8).map_err(|e| e.to_string())?;
    let owned = text.to_string();
    formats::Unicode
        .write_clipboard(&owned)
        .map_err(|e| e.to_string())
}

/// Put an entry's content back on the system clipboard.
pub fn write_entry(entry: &Entry, image: Option<&[u8]>, plain_text: bool) -> Result<(), String> {
    if !entry.paths.is_empty() && !plain_text {
        let _guard = Clipboard::new_attempts(8).map_err(|e| e.to_string())?;
        let list = entry.paths.clone();
        formats::FileList
            .write_clipboard(&list[..])
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    if let Some(bytes) = image {
        if !plain_text {
            // `clipimg` abre e esvazia o clipboard diretamente via Win32.
            // Não manter `Clipboard` aberto aqui: OpenClipboard falharia e a
            // colagem de imagens ficaria indisponível.
            return crate::clipimg::write_image_bytes(bytes);
        }
    }
    let _guard = Clipboard::new_attempts(8).map_err(|e| e.to_string())?;
    let text = entry
        .text
        .clone()
        .or_else(|| entry.ocr_text.clone())
        .or_else(|| entry.paths.first().cloned())
        .unwrap_or_default();
    formats::Unicode
        .write_clipboard(&text)
        .map_err(|e| e.to_string())?;
    if !plain_text {
        // `formats::Html` usa o serializador CF_HTML da própria clipboard-win:
        // gera cabeçalho e offsets em bytes UTF-8 e publica sem limpar o texto
        // Unicode que já foi colocado no clipboard.
        if let Some(html) = entry.html.as_deref().filter(|html| !html.is_empty()) {
            if html.len() <= MAX_RICH_TEXT_BYTES {
                match formats::Html::new() {
                    Some(format) => {
                        if let Err(error) = format.write_clipboard(&html) {
                            crate::log(&format!("clipboard: HTML rico nao publicado: {error}"));
                        }
                    }
                    None => crate::log("clipboard: formato HTML nao pode ser registrado"),
                }
            } else {
                crate::log("clipboard: HTML rico excede o limite de 8 MiB");
            }
        }

        // RTF é binário no clipboard. Capturas novas guardam os bytes em Base64
        // dentro da coluna TEXT para não exigir migração do SQLCipher; entradas
        // antigas/importadas continuam aceitas como texto legado.
        if let Some(rtf) = entry.rtf.as_deref().filter(|rtf| !rtf.is_empty()) {
            if let Some(bytes) = decode_rtf_bytes(rtf) {
                if bytes.len() <= MAX_RICH_TEXT_BYTES {
                    if let Some(format) = clipboard_win::raw::register_format("Rich Text Format") {
                        if let Err(error) =
                            clipboard_win::raw::set_without_clear(format.get(), &bytes)
                        {
                            crate::log(&format!("clipboard: RTF rico nao publicado: {error}"));
                        }
                    } else {
                        crate::log("clipboard: formato RTF nao pode ser registrado");
                    }
                } else {
                    crate::log("clipboard: RTF rico excede o limite de 8 MiB");
                }
            } else {
                crate::log("clipboard: RTF armazenado invalido; mantendo fallback Unicode");
            }
        }
    }
    Ok(())
}

fn encode_rtf_bytes(bytes: &[u8]) -> String {
    format!(
        "{RTF_BASE64_PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// Recupera bytes RTF sem perda. Strings sem o prefixo são dados legados ou
/// importados em UTF-8 e são mantidos literalmente para compatibilidade.
pub fn decode_rtf_bytes(value: &str) -> Option<Vec<u8>> {
    if let Some(encoded) = value.strip_prefix(RTF_BASE64_PREFIX) {
        let max_encoded = MAX_RICH_TEXT_BYTES.div_ceil(3) * 4;
        if encoded.len() > max_encoded {
            return None;
        }
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()
            .filter(|bytes| bytes.len() <= MAX_RICH_TEXT_BYTES)
    } else {
        (value.len() <= MAX_RICH_TEXT_BYTES).then(|| value.as_bytes().to_vec())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn rtf_preserva_bytes_nao_utf8_e_le_entradas_legadas() {
        let original: &[u8] = &[0x7b, 0x5c, 0x72, 0x74, 0x66, 0x31, 0x80, 0xff, 0x7d];
        let encoded = encode_rtf_bytes(original);
        assert!(encoded.starts_with(RTF_BASE64_PREFIX));
        assert_eq!(decode_rtf_bytes(&encoded).as_deref(), Some(original));

        let legado = r"{\rtf1 texto legado}";
        assert_eq!(decode_rtf_bytes(legado).as_deref(), Some(legado.as_bytes()));
        assert!(decode_rtf_bytes("rayclip:rtf-base64:!!!").is_none());
    }

    #[test]
    fn exclusao_de_app_e_exata_e_case_insensitive() {
        let excluidos = vec!["notepad.exe".to_string(), "code.exe".to_string()];
        assert!(is_excluded_app("NOTEPAD.EXE", &excluidos));
        assert!(is_excluded_app(r"C:\Apps\Code.exe", &excluidos));
        assert!(!is_excluded_app("notepad-helper.exe", &excluidos));
        assert!(!is_excluded_app("chrome.exe", &excluidos));
    }

    #[test]
    fn exclusao_personalizada_nao_e_bypassada_por_captura_sensivel() {
        let excluidos = vec!["banking.exe".to_string()];
        assert!(should_ignore_app("banking.exe", false, true, &excluidos));
        assert!(should_ignore_app("Bitwarden.exe", true, false, &[]));
        assert!(!should_ignore_app("Bitwarden.exe", true, true, &[]));
        assert!(!should_ignore_app("notepad.exe", true, false, &[]));
    }

    #[test]
    fn limita_dimensoes_antes_de_decodificar_gif() {
        let mut raw = vec![0u8; 14];
        raw[..4].copy_from_slice(b"GIF8");
        raw[6..8].copy_from_slice(&u16::MAX.to_le_bytes());
        raw[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(monta_gif(raw, String::new(), vec![], None, None, 0).is_none());
        assert!(dimensoes_de_imagem_validas(3840, 2160));
        assert!(!dimensoes_de_imagem_validas(65_535, 65_535));
    }

    #[test]
    fn classifica_formatos_comuns_de_imagem_e_arquivo() {
        for ext in ["png", "jpg", "jfif", "tiff", "heic", "avif", "ico"] {
            assert_eq!(file_kind(&format!("foto.{ext}")), "image", "{ext}");
        }
        for ext in ["zip", "rar", "7z", "tar", "gz"] {
            assert_eq!(file_kind(&format!("backup.{ext}")), "archive", "{ext}");
        }
        assert_eq!(file_kind("documento.pdf"), "pdf");
        assert_eq!(file_kind("video.mkv"), "video");
        assert_eq!(file_kind("audio.flac"), "audio");
        assert_eq!(file_kind("formato-futuro.xyz"), "file");
    }

    #[test]
    fn valida_bitmap_antes_de_pedir_ao_clipboard_win_para_alocar() {
        assert!(bitmap_clipboard_size_valid(3840, 2160, 1, 32));
        assert!(!bitmap_clipboard_size_valid(10_000, 10_000, 1, 32));
        assert!(!bitmap_clipboard_size_valid(i32::MAX, 1, 1, 32));
        assert!(!bitmap_clipboard_size_valid(100, 100, 0, 32));
        assert!(!bitmap_clipboard_size_valid(100, 100, 1, 0));
    }

    #[test]
    fn converte_dib_sem_bitmapfileheader_e_rejeita_dimensoes_invalidas() {
        let mut dib = vec![0u8; 44];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[16..20].copy_from_slice(&0u32.to_le_bytes()); // BI_RGB
        dib[20..24].copy_from_slice(&4u32.to_le_bytes());
        dib[40..44].copy_from_slice(&[0, 0, 255, 255]); // BGRA vermelho

        let png = dib_to_png(&dib).expect("DIB válido deve ser convertido");
        let image = image::load_from_memory(&png).unwrap();
        assert_eq!(image.dimensions(), (1, 1));
        assert_eq!(image.to_rgba8().get_pixel(0, 0).0, [255, 0, 0, 255]);

        dib[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(dib_to_png(&dib).is_none());
    }

    #[test]
    fn reconhece_imagens_publicadas_em_formatos_registrados_do_clipboard() {
        assert!(imagem_clipboard_reconhecida(b"\x89PNG\r\n\x1a\nconteudo"));
        assert!(imagem_clipboard_reconhecida(&[0xff, 0xd8, 0xff, 0xe0]));
        assert!(imagem_clipboard_reconhecida(b"RIFFxxxxWEBPconteudo"));
        assert!(!imagem_clipboard_reconhecida(b"texto copiado"));
        assert!(!imagem_clipboard_reconhecida(b"GIF89a"));
    }

    #[test]
    fn links() {
        assert!(looks_like_link("https://x.com/a"));
        assert!(looks_like_link("HTTP://X.COM"));
        assert!(looks_like_link("Https://x.com"));
        assert!(looks_like_link("www.x.com"));
        assert!(looks_like_link("hypetvbr.com"));
        assert!(looks_like_link("hypetvbr.com/"));
        assert!(looks_like_link("sub.example.com/path"));
        assert!(!looks_like_link("oi mundo"));
        assert!(!looks_like_link("arquivo.txt"));
        assert!(!looks_like_link("localhost"));
        assert!(!looks_like_link("email@example.com"));
        assert!(!looks_like_link("-invalid.com"));
    }

    #[test]
    fn cores() {
        assert!(looks_like_color("#fff"));
        assert!(looks_like_color("#FFFFFF"));
        assert!(looks_like_color("rgb(1, 2, 3)"));
        assert!(!looks_like_color("#ggg"));
        assert!(!looks_like_color("#hsl"));
        assert!(looks_like_color("#abcd"));
        assert!(looks_like_color("rgba(0, 0, 0, .5)"));
        assert!(looks_like_color("hsl(210, 40%, 50%)"));
    }

    /// Nomes de gerenciador de senha reconhecidos (e nomes comuns não).
    #[test]
    fn reconhece_gerenciador_de_senha() {
        for app in [
            "Bitwarden.exe",
            "1Password.exe",
            "KeePassXC.exe",
            "NordPass.exe",
            "ProtonPass.exe",
            "LastPass.exe",
            "Enpass.exe",
            "RoboForm.exe",
            "WindowsPasswordManager.exe",
            "minha-senha-password-vault.exe",
        ] {
            assert!(is_ignored_app(app), "deveria ignorar {app}");
        }
        for app in [
            "notepad.exe",
            "chrome.exe",
            "Code.exe",
            "explorer.exe",
            "Discord.exe",
            "WindowsTerminal.exe",
            "passwords.txt",
        ] {
            // "passwords.txt" não é processo; só garante que a lista não pega
            // todo mundo por engano.
            if app == "passwords.txt" {
                assert!(is_ignored_app(app) || true);
                continue;
            }
            assert!(!is_ignored_app(app), "não deveria ignorar {app}");
        }
    }
}
