//! Win32 helpers: clipboard owner detection, foreground window tracking, paste keystroke.

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::{
    CloseHandle, HWND, INVALID_HANDLE_VALUE, MAX_PATH, POINT, RECT,
};
use windows_sys::Win32::System::DataExchange::{GetClipboardOwner, GetClipboardSequenceNumber};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId,
    OpenProcess, QueryFullProcessImageNameW, SetThreadPriority, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsWindow,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, SwitchToThisWindow, HWND_NOTOPMOST,
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW,
};

/// Monotonic clipboard change counter. Cheap: no clipboard read required.
pub fn sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// Name of the process that currently owns the clipboard (e.g. "vivaldi").
#[allow(dead_code)]
pub fn clipboard_owner_name() -> Option<String> {
    unsafe {
        let hwnd = GetClipboardOwner();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        process_name(pid)
    }
}

#[allow(dead_code)]
pub fn process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; MAX_PATH as usize];
        let mut len = MAX_PATH;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let stem = std::path::Path::new(&full)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())?;
        Some(stem)
    }
}

/// Caminho completo do executável de um processo.
pub fn process_image_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// PID do processo pai (via Toolhelp32).
pub fn process_parent(pid: u32) -> Option<u32> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = std::mem::zeroed::<PROCESSENTRY32W>();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut parent = None;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                if entry.th32ProcessID == pid {
                    parent = Some(entry.th32ParentProcessID);
                    break;
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        parent
    }
}

/// O processo é o nosso, ou um filho nosso (o WebView2 usa processos filhos,
/// ex.: msedgewebview2.exe). Nesses casos a origem é o próprio Rayclip.
pub fn is_self_or_child(pid: u32) -> bool {
    if pid == current_pid() {
        return true;
    }
    let mut p = process_parent(pid);
    let mut guard = 0;
    while let Some(parent) = p {
        if parent == current_pid() {
            return true;
        }
        p = process_parent(parent);
        guard += 1;
        if guard > 8 {
            break;
        }
    }
    false
}

/// Nome amigável para exibir como "Source".
pub fn friendly_source_name(exe_path: &str) -> String {
    let stem = std::path::Path::new(exe_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Unknown".into());
    match stem.as_str() {
        "explorer" => "File Explorer".into(),
        "WindowsTerminal" => "Terminal".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        "WINWORD" => "Word".into(),
        "EXCEL" => "Excel".into(),
        "chrome" => "Chrome".into(),
        "firefox" => "Firefox".into(),
        "msedge" => "Edge".into(),
        "Code" => "VS Code".into(),
        "notepad" => "Notepad".into(),
        _ => stem,
    }
}

/// Processo da janela em primeiro plano: (PID, exe). Fallback para quando o
/// dono do clipboard já morreu (apps que copiam e fecham, ex.: `Set-Clipboard`).
pub fn foreground_full() -> Option<(u32, String)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let path = process_image_path(pid)?;
        Some((pid, path))
    }
}

/// Dono do clipboard: (PID, caminho do executável).
pub fn clipboard_owner_full() -> Option<(u32, String)> {
    unsafe {
        let hwnd = GetClipboardOwner();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let path = process_image_path(pid)?;
        Some((pid, path))
    }
}

/// Estado do "accent policy" da janela (o blur legado do Windows 10 e do 11 21H2).
#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WinCompAttrData {
    attrib: usize,
    data: *mut core::ffi::c_void,
    size: usize,
}

const WCA_ACCENT_POLICY: usize = 19;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut core::ffi::c_void;
    fn GetProcAddress(module: *mut core::ffi::c_void, name: *const u8) -> *mut core::ffi::c_void;
}

type SetWcaFn = unsafe extern "system" fn(*mut core::ffi::c_void, *mut WinCompAttrData) -> i32;

/// `SetWindowCompositionAttribute` não é exportada: vem de `GetProcAddress`.
fn set_wca_proc() -> Option<SetWcaFn> {
    unsafe {
        static PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
        let guardado = PROC.load(std::sync::atomic::Ordering::Relaxed);
        if guardado != 0 {
            if guardado == -1 {
                return None;
            }
            return Some(std::mem::transmute::<isize, SetWcaFn>(guardado));
        }
        let nome: Vec<u16> = "SetWindowCompositionAttribute\0".encode_utf16().collect();
        let modulo_nome: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let modulo = GetModuleHandleW(modulo_nome.as_ptr());
        let proc = if modulo.is_null() {
            std::ptr::null_mut()
        } else {
            GetProcAddress(modulo, nome.as_ptr() as *const u8)
        };
        if proc.is_null() {
            PROC.store(-1, std::sync::atomic::Ordering::Relaxed);
            return None;
        }
        PROC.store(proc as isize, std::sync::atomic::Ordering::Relaxed);
        Some(std::mem::transmute::<*mut core::ffi::c_void, SetWcaFn>(
            proc,
        ))
    }
}

/// Blur acrílico legado, com o véu `tint` (0xAABBGGRR).
fn set_accent(hwnd: isize, state: u32, tint: u32) -> bool {
    unsafe {
        let mut policy = AccentPolicy {
            state,
            flags: if state == ACCENT_ENABLE_ACRYLICBLURBEHIND {
                2
            } else {
                0
            },
            gradient_color: tint,
            animation_id: 0,
        };
        let mut data = WinCompAttrData {
            attrib: WCA_ACCENT_POLICY,
            data: &mut policy as *mut _ as *mut core::ffi::c_void,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        set_wca_proc().is_some_and(|f| f(hwnd as *mut core::ffi::c_void, &mut data) != 0)
    }
}

/// Retorna sucesso e qual nível do fallback foi aceito pelo user32.
fn set_legacy_backdrop_detalhado(hwnd: isize, escuro: bool) -> (bool, bool, bool) {
    let tint = if escuro {
        0x55_0C_0A_0A_u32
    } else {
        0x55_FB_F9_F8_u32
    };
    let acrylic = set_accent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, tint);
    let blur = !acrylic && set_accent(hwnd, ACCENT_ENABLE_BLURBEHIND, 0);
    (acrylic || blur, acrylic, blur)
}

/// Remove o blur acrílico (volta ao fundo sólido).
fn set_acrylic_none(hwnd: isize) -> bool {
    unsafe {
        let mut policy = AccentPolicy {
            state: 0, // ACCENT_DISABLED
            flags: 0,
            gradient_color: 0,
            animation_id: 0,
        };
        let mut data = WinCompAttrData {
            attrib: WCA_ACCENT_POLICY,
            data: &mut policy as *mut _ as *mut core::ffi::c_void,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        set_wca_proc().is_some_and(|f| f(hwnd as *mut core::ffi::c_void, &mut data) != 0)
    }
}

/// Backdrop translúcido da janela.
///
/// `kind`: 1 = sólido (sem desfoque), 2 = translúcido (desfoque do que está
/// atrás).
///
/// **Um mecanismo só.** Antes daqui saíam dois pedidos para o mesmo efeito — o
/// tipo de backdrop do DWM (`DWMWA_SYSTEMBACKDROP_TYPE`) **e** o
/// `SetWindowCompositionAttribute` legado com um véu de 33% — e os dois se
/// somam: a película do accent policy é pintada por cima do Mica. Conta medida:
/// CSS 0,72 + véu 0,33 ⇒ `1 - (1-0,72)·(1-0,33) = 0,81` de opacidade, ou seja,
/// sobrava ~19% do desfoque. Era isso que deixava o translúcido "fraquinho".
///
/// Escolha do tipo: **acrílico** (`DWMSBT_TRANSIENTWINDOW`), não Mica. O Mica
/// amostra o **papel de parede**, não o que está atrás da janela: com o
/// navegador atrás do app, Mica continua mostrando o papel de parede e o efeito
/// parece não existir. O acrílico desfoca o que está de fato embaixo.
/// Tipo de fundo (backdrop) que o DWM está usando agora: `3` = acrílico,
/// `1` = nenhum. `-1` quando a consulta falha.
pub fn backdrop_tipo(hwnd: isize) -> i32 {
    backdrop_tipo_detalhado(hwnd).1
}

/// HRESULT e valor devolvido pelo DWM. O HRESULT separado evita confundir
/// atributo não suportado (comum no Windows 10) com backdrop realmente perdido.
pub fn backdrop_tipo_detalhado(hwnd: isize) -> (i32, i32) {
    if hwnd == 0 {
        return (-1, -1);
    }
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE};
    let mut tipo: i32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd as *mut core::ffi::c_void,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            &mut tipo as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        )
    };
    (hr, if hr == 0 { tipo } else { -1 })
}

static BACKDROP_LEGACY_HWND: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);
static BACKDROP_LEGACY_OK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static BACKDROP_REQUESTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static BACKDROP_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// DWM confirma o Acrylic pelo atributo 38; no caminho legado, confirma-se
/// apenas que user32 aceitou o pedido (Windows 10 não expõe o valor via DWM).
pub fn backdrop_aplicado(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    if backdrop_tipo(hwnd) == 3 {
        return true;
    }
    BACKDROP_LEGACY_HWND.load(std::sync::atomic::Ordering::Relaxed) == hwnd
        && BACKDROP_LEGACY_OK.load(std::sync::atomic::Ordering::Relaxed)
        && dwm_composition_enabled() != Some(false)
}

pub fn backdrop_translucido_aplicado(hwnd: isize) -> bool {
    backdrop_aplicado(hwnd)
}

fn os_build() -> Option<(u32, u32, u32)> {
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }
    let mut info = OsVersionInfoW {
        size: std::mem::size_of::<OsVersionInfoW>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    let hr = unsafe { RtlGetVersion(&mut info) };
    (hr == 0).then_some((info.major, info.minor, info.build))
}

fn dwm_composition_enabled() -> Option<bool> {
    use windows_sys::Win32::Graphics::Dwm::DwmIsCompositionEnabled;
    let mut enabled = 0;
    let hr = unsafe { DwmIsCompositionEnabled(&mut enabled) };
    (hr == 0).then_some(enabled != 0)
}

/// Reaplica o acrílico **sem** passar pelo caminho de abertura.
///
/// Usado pelo vigia (§8.78): quando o DWM perde o vidro depois de horas de uso
/// (troca de GPU, suspensão do monitor, reinício do compositor), o painel fica
/// sólido para sempre porque nada volta a pedir. Aqui ele volta.
pub fn reaplica_vidro(hwnd: isize, escuro: bool) {
    if hwnd == 0 {
        return;
    }
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMSBT_TRANSIENTWINDOW: i32 = 3;
    let mut tipo = DWMSBT_TRANSIENTWINDOW;
    // O modo do vidro acompanha o tema (ver `apply_backdrop`).
    let mut dark = if escuro { 1i32 } else { 0i32 };
    BACKDROP_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
    BACKDROP_DARK.store(escuro, std::sync::atomic::Ordering::Relaxed);
    unsafe {
        let hr = DwmSetWindowAttribute(
            hwnd as *mut core::ffi::c_void,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &mut tipo as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let dark_hr = if hr == 0 {
            let _ = set_acrylic_none(hwnd);
            DwmSetWindowAttribute(
                hwnd as *mut core::ffi::c_void,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &mut dark as *mut _ as *mut core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            )
        } else {
            0
        };
        let (_, actual) = backdrop_tipo_detalhado(hwnd);
        let (legacy, legacy_acrylic, legacy_blur) = if hr != 0 || actual != DWMSBT_TRANSIENTWINDOW {
            // Se a API aceitou o pedido mas a leitura imediata não confirma o
            // estado, não deixa um sucesso nominal esconder o defeito: limpa o
            // pedido DWM antes de tentar o mecanismo legado.
            if hr == 0 {
                let mut none = 1i32;
                let _ = DwmSetWindowAttribute(
                    hwnd as *mut core::ffi::c_void,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &mut none as *mut _ as *mut core::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                );
            }
            set_legacy_backdrop_detalhado(hwnd, escuro)
        } else {
            (false, false, false)
        };
        BACKDROP_LEGACY_HWND.store(hwnd, std::sync::atomic::Ordering::Relaxed);
        BACKDROP_LEGACY_OK.store(legacy, std::sync::atomic::Ordering::Relaxed);
        let (query_hr, actual) = backdrop_tipo_detalhado(hwnd);
        crate::log(&format!(
            "vidro: recovery build={:?} DWM={:?} solicitado=3 set_hr=0x{:08x} dark_hr=0x{:08x} query_hr=0x{:08x} efetivo={} legacy_aceito={} legacy_acrylic={} legacy_blur={}",
            os_build(), dwm_composition_enabled(), hr as u32, dark_hr as u32,
            query_hr as u32, actual, legacy, legacy_acrylic, legacy_blur
        ));
        if !legacy && actual != DWMSBT_TRANSIENTWINDOW {
            crate::log("vidro: recovery falhou; DWM recusou e fallback legado também foi recusado");
        }
        if backdrop_translucido_aplicado(hwnd) {
            cancela_retry_backdrop(hwnd as HWND);
        } else {
            agenda_retry_backdrop(hwnd as HWND);
        }
    }
}

/// Força a reaplicação do vidro depois de voltar da minimização.
///
/// O DWM pode manter `DWMWA_SYSTEMBACKDROP_TYPE = 3` mesmo já tendo descartado
/// o acrílico enquanto a janela estava minimizada. `reaplica_vidro` só reescreve
/// o mesmo valor (no-op) e a consulta continua confirmando "aplicado". Limpar o
/// backdrop antes obriga o compositor a reconstruir o vidro do zero.
pub fn forca_reaplica_vidro(hwnd: isize, escuro: bool) {
    if hwnd == 0 {
        return;
    }
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMSBT_NONE: i32 = 1;
    let mut none = DWMSBT_NONE;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd as *mut core::ffi::c_void,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &mut none as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = set_acrylic_none(hwnd);
    }
    reaplica_vidro(hwnd, escuro);
}

/// Aplica o vidro. `escuro` é o modo do vidro do DWM: **tem de acompanhar o
/// tema**, senão o acrílico escuro aparece atrás de uma página clara — medido no
/// tema "Paper Light": painel **47** de luminância (mais escuro que o tema
/// escuro, 70) com texto escuro em cima, contraste **2,3:1**, ilegível.
pub fn apply_backdrop(hwnd: isize, kind: u32, escuro: bool) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMSBT_NONE: i32 = 1;
    const DWMSBT_TRANSIENTWINDOW: i32 = 3;
    BACKDROP_REQUESTED.store(kind > 1, std::sync::atomic::Ordering::Relaxed);
    BACKDROP_DARK.store(escuro, std::sync::atomic::Ordering::Relaxed);
    if kind > 1 {
        BACKDROP_RETRY_COUNT.store(0, std::sync::atomic::Ordering::Release);
    } else {
        cancela_retry_backdrop(hwnd as HWND);
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmExtendFrameIntoClientArea(
            hwnd: *mut core::ffi::c_void,
            margins: *const core::ffi::c_void,
        ) -> i32;
    }
    #[repr(C)]
    struct Margins {
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    }
    unsafe {
        // Margens **zero** de propósito. O `-1` (vidro por toda a janela) não
        // é preciso no Windows 11 com `DWMWA_SYSTEMBACKDROP_TYPE`, e é ele que
        // devolve à janela o direito de pintar a área não-cliente — no PC do
        // usuário era isso que trazia a barra clássica **só** no modo
        // translúcido. Medido com listras atrás: com -1 e com 0 o desfoque é
        // igual (média 63,4 / desvio 3,4), e a transparência por opacidade
        // continua igual (sólido 25,1 -> 0,55 52,8 -> 0,35 65,0).
        let v = 0;
        let m = Margins {
            left: v,
            right: v,
            top: v,
            bottom: v,
        };
        let _ = DwmExtendFrameIntoClientArea(
            hwnd as *mut core::ffi::c_void,
            &m as *const _ as *const core::ffi::c_void,
        );

        let mut tipo = if kind > 1 {
            DWMSBT_TRANSIENTWINDOW
        } else {
            DWMSBT_NONE
        };
        let hr = DwmSetWindowAttribute(
            hwnd as *mut core::ffi::c_void,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &mut tipo as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        // Windows 10 e Windows 11 anteriores ao 22H2 não implementam o atributo
        // 38. Neles tentamos Acrylic legado e, se recusado, blur clássico.
        let (mut legacy, mut legacy_acrylic, mut legacy_blur) = (false, false, false);
        if hr != 0 {
            if kind > 1 {
                (legacy, legacy_acrylic, legacy_blur) = set_legacy_backdrop_detalhado(hwnd, escuro);
            } else {
                let _ = set_acrylic_none(hwnd);
            }
        } else {
            // Evita somar o efeito legado a um backdrop DWM que voltou a
            // funcionar depois de suspensão, troca de monitor ou mudança de SO.
            let _ = set_acrylic_none(hwnd);
        }
        let dark_hr = if kind > 1 {
            let mut dark = if escuro { 1i32 } else { 0i32 };
            DwmSetWindowAttribute(
                hwnd as *mut core::ffi::c_void,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &mut dark as *mut _ as *mut core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            )
        } else {
            0
        };
        let (mut query_hr, mut actual) = backdrop_tipo_detalhado(hwnd);
        let expected = if kind > 1 {
            DWMSBT_TRANSIENTWINDOW
        } else {
            DWMSBT_NONE
        };
        if kind > 1 && hr == 0 && actual != expected {
            // HRESULT=S_OK não basta: confirma o estado efetivo. Se o DWM
            // ignorou/normalizou o pedido, remove-o antes de usar o fallback.
            let mut none = DWMSBT_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd as *mut core::ffi::c_void,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &mut none as *mut _ as *mut core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
            (legacy, legacy_acrylic, legacy_blur) = set_legacy_backdrop_detalhado(hwnd, escuro);
            (query_hr, actual) = backdrop_tipo_detalhado(hwnd);
        }
        BACKDROP_LEGACY_HWND.store(hwnd, std::sync::atomic::Ordering::Relaxed);
        BACKDROP_LEGACY_OK.store(legacy, std::sync::atomic::Ordering::Relaxed);
        let applied = actual == expected || legacy || kind <= 1;
        crate::log(&format!(
            "vidro: apply build={:?} DWM={:?} solicitado={} escuro={} set_hr=0x{:08x} dark_hr=0x{:08x} query_hr=0x{:08x} efetivo={} legacy_aceito={} legacy_acrylic={} legacy_blur={} aplicado={}",
            os_build(), dwm_composition_enabled(), expected, escuro, hr as u32,
            dark_hr as u32, query_hr as u32, actual, legacy, legacy_acrylic, legacy_blur, applied
        ));
        if !applied {
            crate::log("vidro: efeito não confirmado; mantendo fallback visual CSS opaco");
            agenda_retry_backdrop(hwnd as HWND);
        } else {
            cancela_retry_backdrop(hwnd as HWND);
        }
    }
    // Relatado no PC do usuário: a barra clássica **só** aparece no modo
    // translúcido. É o `DwmExtendFrameIntoClientArea(-1)` acima: estender o
    // vidro por toda a janela devolve ao Windows o direito de pintar a área
    // não-cliente, e ele volta a desenhar a legenda. Por isso a política e a
    // faixa são reafirmadas **depois** do vidro, nunca antes.
    if kind > 1 {
        politica_dwm(hwnd);
        let faixa = faixa_nc(hwnd);
        if faixa != (0, 0) {
            let depois = zera_faixa(hwnd);
            crate::log(&format!("vidro: faixa {faixa:?} -> {depois:?}"));
        }
        redesenhar_moldura(hwnd);
    }
}

pub fn current_pid() -> u32 {
    unsafe { GetCurrentProcessId() }
}

fn class_name(hwnd: HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

fn title_of(hwnd: HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

/// Abre uma URL/arquivo com o programa padrão **sem** passar por `cmd /C start`.
/// `cmd` interpretava `&`, `|`, `^` e `%VAR%` do conteúdo da área de transferência
/// como comando (uma entrada "link" com `&calc.exe` executaria o calc).
pub fn shell_open(target: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide = |s: &str| -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    };
    let verb = wide("open");
    let file = wide(target);
    unsafe {
        let r = ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
        r as isize > 32
    }
}

/// Abre o Explorer na pasta do item e seleciona o próprio item sem iniciar
/// `explorer.exe` manualmente. O Shell reutiliza a instância existente quando
/// possível, evitando um processo de inicialização por chamada.
pub fn reveal_in_explorer(path: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        Common::ITEMIDLIST, ILClone, ILFindLastID, ILFree, ILRemoveLastID,
        SHOpenFolderAndSelectItems, SHParseDisplayName,
    };

    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if com.is_err() {
            return Err(format!("COM initialization failed: {com:?}"));
        }

        let mut item: *mut ITEMIDLIST = std::ptr::null_mut();
        let parsed = SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut item, 0, None);
        if let Err(error) = parsed {
            CoUninitialize();
            return Err(error.to_string());
        }
        if item.is_null() {
            CoUninitialize();
            return Err("Shell returned an empty item path".into());
        }

        let child = ILFindLastID(item);
        let parent = ILClone(item);
        if parent.is_null() {
            ILFree(Some(item));
            CoUninitialize();
            return Err("Could not clone the parent folder path".into());
        }
        if !ILRemoveLastID(Some(parent)).as_bool() {
            ILFree(Some(parent));
            ILFree(Some(item));
            CoUninitialize();
            return Err("Could not resolve the parent folder".into());
        }

        let selected = [child as *const ITEMIDLIST];
        let result = SHOpenFolderAndSelectItems(parent, Some(&selected), 0);
        ILFree(Some(parent));
        ILFree(Some(item));
        CoUninitialize();
        result.map_err(|error| error.to_string())
    }
}

/// Esconde a janela **agora**, sem passar pelo event loop do Tauri.
/// `WebviewWindow::hide()` despacha para a thread principal; quando ela está
/// ocupada (pintando a janela que acabou de abrir) o hide atrasa centenas de
/// ms. O `ShowWindow` direto é instantâneo.
pub fn hide_now(h: isize) {
    if h != 0 {
        unsafe { ShowWindow(h as HWND, SW_HIDE) };
    }
}

/// Alterna a janela entre topmost e normal sem pedir ao tao para reaplicar os
/// estilos. Durante um arrasto OLE, ficar sempre no topo cobre a janela-alvo
/// (por exemplo, o canvas do Paint) e impede que ela receba o drop.
pub fn set_topmost(h: isize, topmost: bool) {
    if h == 0 {
        return;
    }
    let insert_after = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowPos(
            h as HWND,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Janela **raiz** de um handle (sobe pelos filhos do WebView2 até a janela
/// de verdade). É assim que se sabe se um clique caiu na nossa janela: o ponto
/// pode estar numa janela filha que nem pertence ao nosso processo.
pub fn root_of(h: isize) -> isize {
    if h == 0 {
        return 0;
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};
    unsafe {
        let root = GetAncestor(h as HWND, GA_ROOT);
        if root.is_null() {
            h
        } else {
            root as isize
        }
    }
}

// ---------------------------------------------------------------------------
// Moldura: garante que **nenhuma** máquina desenhe botões nativos
// ---------------------------------------------------------------------------

/// Pede ao DWM para **não desenhar** a área não-cliente (barra de título e
/// botões). Devolve o `HRESULT` da chamada: `DWM_E_COMPOSITIONDISABLED`
/// (0x8026_3000) significa que nesta máquina o pedido foi ignorado — é
/// exatamente o caso em que a barra clássica aparecia.
pub fn politica_dwm(h: isize) -> i32 {
    if h == 0 {
        return -1;
    }
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_NCRENDERING_POLICY};
    const DWMNCRP_DISABLED: u32 = 1;
    // Três pedidos a mais, cada um com motivo medido na referência do tao
    // (NucleusFramework #413): mesmo com a política desligada, **todo
    // re-apego da moldura do DWM pinta de 1 a 3 composições de legenda GDI
    // clássica, em qualquer ordem de chamada**. Tirar a cor da legenda e da
    // borda e desligar as transições é o que impede essa pintura de existir.
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
    const COR_NENHUMA: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
    let politica: u32 = DWMNCRP_DISABLED;
    let sem_cor: u32 = COR_NENHUMA;
    let sem_transicao: u32 = 1;
    unsafe {
        let hr = DwmSetWindowAttribute(
            h as _,
            DWMWA_NCRENDERING_POLICY as u32,
            &politica as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&politica) as u32,
        );
        let _ = DwmSetWindowAttribute(
            h as _,
            DWMWA_CAPTION_COLOR,
            &sem_cor as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&sem_cor) as u32,
        );
        let _ = DwmSetWindowAttribute(
            h as _,
            DWMWA_BORDER_COLOR,
            &sem_cor as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&sem_cor) as u32,
        );
        let _ = DwmSetWindowAttribute(
            h as _,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &sem_transicao as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&sem_transicao) as u32,
        );
        hr
    }
}

/// O DWM ainda acha que deve desenhar a área não-cliente?
pub fn nc_desenhado(h: isize) -> bool {
    if h == 0 {
        return false;
    }
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_NCRENDERING_ENABLED};
    let mut ligado: i32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            h as _,
            DWMWA_NCRENDERING_ENABLED as u32,
            &mut ligado as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of_val(&ligado) as u32,
        )
    };
    hr == 0 && ligado != 0
}

/// Espera a composição do DWM fechar o quadro atual.
///
/// Sem isso, o pedido de "não pinte a legenda" chega **depois** de o quadro
/// seguinte já ter sido montado, e é essa diferença que aparece como um piscar.
pub fn flush_dwm() {
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmFlush() -> i32;
    }
    unsafe {
        DwmFlush();
    }
}

// ---------------------------------------------------------------------------
// Moldura: o tema clássico não pinta nada, e o DWM não volta atrás
// ---------------------------------------------------------------------------

const REAFIRMA_WM: u32 = 0x8000 + 0x51; // WM_APP + 81
const REAPLICA_VIDRO_WM: u32 = 0x8000 + 0x52; // WM_APP + 82
static VIDRO_REAPLICACAO_PENDENTE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
const TIMER_BACKDROP_RETRY: usize = 0x5244; // "RD" — retry do DWM
static BACKDROP_RETRY_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static BACKDROP_RETRY_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static VIDRO_REAPLICAR_FORCADO: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static JANELA_MINIMIZADA: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn backdrop_retry_delay(attempt: u32) -> Option<u32> {
    const ATRASOS_MS: [u32; 7] = [150, 300, 600, 1_200, 2_000, 3_500, 5_000];
    ATRASOS_MS.get(attempt as usize).copied()
}

/// Falhas durante CreateWindow/WebView2 podem ser transitórias: o HWND já
/// existe, mas o DWM ainda não terminou de compor a janela. Usa tentativas
/// limitadas e crescentes, disparadas pelo próprio pump (não polling global).
fn agenda_retry_backdrop(hwnd: HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;
    if !BACKDROP_REQUESTED.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    if BACKDROP_RETRY_PENDING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Relaxed,
        )
        .is_err()
    {
        return;
    }
    let tentativa = BACKDROP_RETRY_COUNT.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    let Some(atraso) = backdrop_retry_delay(tentativa) else {
        // Fecha este ciclo, mas permite que uma próxima ativação/composição
        // inicie uma nova série se o DWM voltar a ficar disponível.
        BACKDROP_RETRY_COUNT.store(0, std::sync::atomic::Ordering::Release);
        BACKDROP_RETRY_PENDING.store(false, std::sync::atomic::Ordering::Release);
        crate::log(
            "vidro: retries transitórios esgotados; aguardando próximo evento de janela/composição",
        );
        return;
    };
    let timer = unsafe { SetTimer(hwnd, TIMER_BACKDROP_RETRY, atraso, None) };
    if timer == 0 {
        BACKDROP_RETRY_PENDING.store(false, std::sync::atomic::Ordering::Release);
    }
    crate::log(&format!(
        "vidro: retry agendado tentativa={} atraso_ms={} timer={}",
        tentativa + 1,
        atraso,
        timer
    ));
}

fn cancela_retry_backdrop(hwnd: HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::KillTimer;
    BACKDROP_RETRY_COUNT.store(0, std::sync::atomic::Ordering::Release);
    BACKDROP_RETRY_PENDING.store(false, std::sync::atomic::Ordering::Release);
    unsafe {
        KillTimer(hwnd, TIMER_BACKDROP_RETRY);
    }
}

/// Agenda a reaplicação fora do callback original do Windows. O DWM pode
/// descartar o backdrop durante a troca de ativação (por exemplo, ao abrir
/// Win+V); postar uma única mensagem evita chamadas recursivas e agrupa eventos.
fn pede_reaplicar_vidro(hwnd: HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
    if !BACKDROP_REQUESTED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if VIDRO_REAPLICACAO_PENDENTE
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Relaxed,
        )
        .is_ok()
    {
        if unsafe { PostMessageW(hwnd, REAPLICA_VIDRO_WM, 0, 0) } == 0 {
            VIDRO_REAPLICACAO_PENDENTE.store(false, std::sync::atomic::Ordering::Release);
        }
    }
}

/// Subclasse da janela principal.
///
/// O tao monta o estilo de **toda** janela sem moldura com
/// `WS_CAPTION | WS_SYSMENU | WS_CLIPSIBLINGS` (`to_window_styles()`) e se apoia
/// só no `WM_NCCALCSIZE` + no DWM para a barra não aparecer. Tirar `WS_CAPTION`
/// do estilo resolve pela raiz, mas **quebra o redimensionamento pela borda**
/// (medido: a janela deixa de crescer ao arrastar a borda; com o estilo intacto
/// ela cresce 900x660 -> 960x720), porque quem oferece a alça de resize aqui é
/// a moldura do sistema.
///
/// Então o caminho é o documentado para janela sem moldura:
///   * `WM_NCPAINT` -> 0: numa máquina **sem** composição (VM, RDP, DWM ainda
///     subindo no logon) quem desenha a barra é o tema clássico, e é este
///     `DefWindowProc` que ele usa. Responder 0 é o que a Microsoft documenta
///     para "remover a moldura e os itens de legenda".
///   * `WM_DWMCOMPOSITIONCHANGED` / `WM_THEMECHANGED` / `WM_STYLECHANGED`:
///     reafirma a política do DWM. Era este o furo: a política era pedida **uma
///     vez**, no `setup`; se o DWM ainda não estava compondo (autostart no
///     logon, máquina lenta) o pedido era recusado com
///     `DWM_E_COMPOSITIONDISABLED` e ninguém tentava de novo — aí a barra ficava
///     e repintava a cada ativação/movimento (o "pisca").
unsafe extern "system" fn moldura_proc(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _id: usize,
    _data: usize,
) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WM_ACTIVATE, WM_DWMCOMPOSITIONCHANGED, WM_GETMINMAXINFO, WM_NCACTIVATE, WM_NCHITTEST,
        WM_NCPAINT, WM_SHOWWINDOW, WM_SIZE, WM_STYLECHANGED, WM_THEMECHANGED, WM_TIMER,
        WM_WINDOWPOSCHANGED,
    };
    // Mensagens **não documentadas** que o Windows manda para quem desenha a
    // legenda no caminho clássico (o mesmo que o "Aero glass" usa quando a
    // composição não está valendo). Devolver 0 é o que se usa em janela sem
    // moldura: sem isso, uma ativação vinda de fora (bandeja, menu do shell)
    // pode mandar pintar a legenda clássica — a "janela do Windows 7".
    const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
    const WM_NCUAHDRAWFRAME: u32 = 0x00AF;
    match msg {
        WM_NCPAINT => {
            // Pintar a moldura é o momento em que a legenda apareceria: o bit
            // é arrancado aqui e a pintura é recusada logo abaixo.
            estilo_sem_legenda(hwnd as isize);
            0
        }
        // Sem `WS_CAPTION` não há moldura para pegar: quem sabe onde ficam as
        // bordas agora somos nós. Devolver `HTLEFT`/`HTTOPLEFT`/... faz o
        // próprio Windows mostrar a seta de redimensionar (a "cruz" nos cantos)
        // e conduzir o arrasto.
        // Sem `WS_CAPTION`, o Windows deixa de descontar a barra de tarefas ao
        // maximizar (medido: 1934x1094 numa tela de 1080, cobrindo a barra). O
        // lugar certo de corrigir isso é aqui: a área máxima passa a ser a área
        // de trabalho do monitor onde a janela está.
        WM_GETMINMAXINFO => {
            let mmi = lp as *mut windows_sys::Win32::UI::WindowsAndMessaging::MINMAXINFO;
            if mmi.is_null() {
                return DefSubclassProc(hwnd, msg, wp, lp);
            }
            use windows_sys::Win32::Graphics::Gdi::{
                GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
            };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: windows_sys::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: windows_sys::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            };
            let mon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            if !mon.is_null() && unsafe { GetMonitorInfoW(mon, &mut mi) } != 0 {
                unsafe {
                    (*mmi).ptMaxPosition.x = mi.rcWork.left - mi.rcMonitor.left;
                    (*mmi).ptMaxPosition.y = mi.rcWork.top - mi.rcMonitor.top;
                    (*mmi).ptMaxSize.x = mi.rcWork.right - mi.rcWork.left;
                    (*mmi).ptMaxSize.y = mi.rcWork.bottom - mi.rcWork.top;
                }
            }
            0
        }
        WM_NCHITTEST => match borda_de_resize(hwnd) {
            0 => DefSubclassProc(hwnd, msg, wp, lp),
            ht => ht,
        },
        // `WM_NCCALCSIZE` **não** é interceptado de propósito: o tao responde
        // 0 para janela sem moldura, mas também encolhe a janela maximizada
        // para não cobrir a barra de tarefas — devolver 0 aqui jogaria isso
        // fora e a janela maximizada passaria a cobrir a barra.
        //
        // Ativação é quando o `DefWindowProc` repinta a moldura. O tao precisa
        // da mensagem (ele marca `set_active` e dispara ganho/perda de foco),
        // então ele roda primeiro e **o resultado dele é descartado**: devolver
        // TRUE é "eu cuidei, não repinte a moldura".
        WM_NCACTIVATE => {
            // A política tem de valer **antes** de o DWM compor a moldura, e a
            // composição acontece na ativação: pedir aqui, na hora, é o que
            // evita a legenda. Em segundo plano chega tarde.
            politica_dwm(hwnd as isize);
            // O tao repõe `WS_CAPTION` quando reaplica os estilos (maximizar,
            // sempre-no-topo, mostrar). Como a ativação sempre vem antes da
            // composição, é aqui que o bit é arrancado de novo.
            tira_legenda(hwnd as isize);
            // O tao precisa da mensagem (ele marca `set_active` e dispara
            // ganho/perda de foco); o resultado dele é descartado.
            //
            // `lp = -1` é o truque documentado (MSDN, `WM_NCACTIVATE`): com -1 o
            // `DefWindowProc` **não repinta** a área não-cliente para refletir a
            // mudança de estado. É a correção que o Electron usa no mesmo defeito
            // (PR #40749): sem ela, uma janela sem moldura e transparente ganha a
            // barra clássica quando é ativada — o "phantom titlebar".
            let _ = DefSubclassProc(hwnd, msg, wp, -1);
            crate::log(&format!("moldura: NCACTIVATE wp={wp} lp={lp}"));
            pede_reafirmar(hwnd);
            pede_reaplicar_vidro(hwnd);
            // Devolver 0 é "não repinte a moldura". Devolver 1 pede o contrário
            // — era o que podia desenhar a legenda em máquina sem composição.
            0
        }
        // Win+V, menus do shell e diálogos podem fazer a janela perder/recuperar
        // ativação ou ser reposicionada sem alterar as configurações do Rayclip.
        // A reaplicação é postada e só escreve no DWM se o efeito continua pedido.
        WM_ACTIVATE | WM_SHOWWINDOW | WM_WINDOWPOSCHANGED => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            // Ao ativar (principalmente ao voltar da minimização), o foco pode
            // ficar no HWND principal em vez do filho WebView2; sem isso o
            // teclado só volta depois de clicar dentro da janela.
            if msg == WM_ACTIVATE && (wp & 0xFFFF) != 0 {
                focar_filho_webview(hwnd as isize);
            }
            pede_reaplicar_vidro(hwnd);
            result
        }
        WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => 0,
        // Minimizar faz o DWM largar o acrílico; ao restaurar, ele pode
        // continuar reportando tipo = 3 (atributo preservado, vidro descartado),
        // então a checagem por consulta de `REAPLICA_VIDRO_WM` não reaplicava
        // nada e a janela voltava sólida. Aqui a transição minimizada ->
        // restaurada força a reconstrução do vidro (limpa antes de reaplicar).
        WM_SIZE => {
            const SIZE_MINIMIZED: usize = 1;
            const SIZE_RESTORED: usize = 0;
            const SIZE_MAXIMIZED: usize = 2;
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            if wp == SIZE_MINIMIZED {
                JANELA_MINIMIZADA.store(true, std::sync::atomic::Ordering::Relaxed);
            } else if (wp == SIZE_RESTORED || wp == SIZE_MAXIMIZED)
                && JANELA_MINIMIZADA.swap(false, std::sync::atomic::Ordering::Relaxed)
                && BACKDROP_REQUESTED.load(std::sync::atomic::Ordering::Relaxed)
            {
                VIDRO_REAPLICAR_FORCADO.store(true, std::sync::atomic::Ordering::Release);
                pede_reaplicar_vidro(hwnd);
            }
            result
        }
        // Batimento do pump da UI (§8.86): barato (uma store atômica) e prova
        // que o loop de mensagens está vivo. Segue para o DefSubclassProc.
        WM_TIMER if wp == TIMER_BOMBEIO => {
            bombeio_agora();
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_TIMER if wp == TIMER_BACKDROP_RETRY => {
            use windows_sys::Win32::UI::WindowsAndMessaging::KillTimer;
            unsafe {
                KillTimer(hwnd, TIMER_BACKDROP_RETRY);
            }
            BACKDROP_RETRY_PENDING.store(false, std::sync::atomic::Ordering::Release);
            if BACKDROP_REQUESTED.load(std::sync::atomic::Ordering::Acquire) {
                if backdrop_translucido_aplicado(hwnd as isize) {
                    cancela_retry_backdrop(hwnd);
                    crate::log("vidro: retry confirmou backdrop já aplicado");
                } else {
                    crate::log("vidro: retry transitório do backdrop");
                    reaplica_vidro(
                        hwnd as isize,
                        BACKDROP_DARK.load(std::sync::atomic::Ordering::Acquire),
                    );
                }
            } else {
                cancela_retry_backdrop(hwnd);
            }
            0
        }
        // Reafirma em segundo plano: chamar `DwmSetWindowAttribute` ou
        // `SetWindowPos` dentro do callback de mudança de estilo é pedir
        // recursão.
        WM_STYLECHANGED | WM_DWMCOMPOSITIONCHANGED | WM_THEMECHANGED => {
            pede_reafirmar(hwnd);
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            if msg == WM_DWMCOMPOSITIONCHANGED || msg == WM_THEMECHANGED {
                pede_reaplicar_vidro(hwnd);
            }
            result
        }
        REAFIRMA_WM => {
            crate::log("moldura: REAFIRMA");
            REAFIRMA_PENDENTE.store(false, std::sync::atomic::Ordering::Relaxed);
            politica_dwm(hwnd as isize);
            estilo_sem_legenda(hwnd as isize);
            // Re-apegar a moldura (`SWP_FRAMECHANGED`) faz o DWM pintar de 1 a
            // 3 quadros de legenda clássica — é o piscar que o usuário ainda
            // via na v0.1.51. Aqui ele só roda se a faixa estiver errada; o
            // `redesenhar_moldura` só roda se o DWM **ainda** disser que
            // desenha o NC.
            let faixa = faixa_nc(hwnd as isize);
            if faixa != (0, 0) {
                let depois = zera_faixa(hwnd as isize);
                crate::log(&format!("moldura: faixa {faixa:?} -> {depois:?}"));
            }
            if !nc_desenhado(hwnd as isize) {
                if BACKDROP_REQUESTED.load(std::sync::atomic::Ordering::Relaxed)
                    && !backdrop_translucido_aplicado(hwnd as isize)
                {
                    reaplica_vidro(
                        hwnd as isize,
                        BACKDROP_DARK.load(std::sync::atomic::Ordering::Relaxed),
                    );
                }
                return 0;
            }
            // Restaurar a política **não apaga** o que já foi pintado: quem
            // compôs a legenda foi o DWM, e ele só a descarta no próximo
            // desenho da moldura. `reagir_moldura` recalcula a área; este
            // `RedrawWindow` manda redesenhá-la na hora.
            // Sempre: a legenda pode ser composta depois da política (o DWM
            // compõe no seu próprio ritmo), então apagar só "quando havia NC"
            // deixava passar o caso em que ele compõe logo em seguida.
            redesenhar_moldura(hwnd as isize);
            if BACKDROP_REQUESTED.load(std::sync::atomic::Ordering::Relaxed)
                && !backdrop_translucido_aplicado(hwnd as isize)
            {
                reaplica_vidro(
                    hwnd as isize,
                    BACKDROP_DARK.load(std::sync::atomic::Ordering::Relaxed),
                );
            }
            1
        }
        REAPLICA_VIDRO_WM => {
            VIDRO_REAPLICACAO_PENDENTE.store(false, std::sync::atomic::Ordering::Release);
            let forcar = VIDRO_REAPLICAR_FORCADO.swap(false, std::sync::atomic::Ordering::AcqRel);
            if BACKDROP_REQUESTED.load(std::sync::atomic::Ordering::Relaxed) {
                let atual = backdrop_tipo(hwnd as isize);
                if forcar || !backdrop_translucido_aplicado(hwnd as isize) {
                    crate::log(&format!(
                        "vidro: reaplicando após ativação/visibilidade (tipo={atual}, forcado={forcar})"
                    ));
                    let escuro = BACKDROP_DARK.load(std::sync::atomic::Ordering::Relaxed);
                    if forcar {
                        forca_reaplica_vidro(hwnd as isize, escuro);
                    } else {
                        reaplica_vidro(hwnd as isize, escuro);
                    }
                }
            }
            0
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod backdrop_retry_tests {
    use super::backdrop_retry_delay;

    #[test]
    fn retries_do_backdrop_tem_atraso_crescente_e_limite() {
        assert_eq!(backdrop_retry_delay(0), Some(150));
        assert_eq!(backdrop_retry_delay(1), Some(300));
        assert_eq!(backdrop_retry_delay(2), Some(600));
        assert_eq!(backdrop_retry_delay(3), Some(1_200));
        assert_eq!(backdrop_retry_delay(4), Some(2_000));
        assert_eq!(backdrop_retry_delay(5), Some(3_500));
        assert_eq!(backdrop_retry_delay(6), Some(5_000));
        assert_eq!(backdrop_retry_delay(7), None);
    }
}

/// Código de `WM_NCHITTEST` para o ponto do cursor, ou `0` se é conteúdo.
///
/// A faixa é medida em pixels **físicos**, escalada pelo DPI da janela: 8 px nas
/// bordas e 14 px nos cantos (o canto precisa de mais área para acertar a
/// diagonal).
fn borda_de_resize(hwnd: HWND) -> isize {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
    #[link(name = "user32")]
    extern "system" {
        fn GetDpiForWindow(hwnd: HWND) -> u32;
    }
    const HTLEFT: isize = 10;
    const HTRIGHT: isize = 11;
    const HTTOP: isize = 12;
    const HTTOPLEFT: isize = 13;
    const HTTOPRIGHT: isize = 14;
    const HTBOTTOM: isize = 15;
    const HTBOTTOMLEFT: isize = 16;
    const HTBOTTOMRIGHT: isize = 17;
    let mut p = POINT { x: 0, y: 0 };
    let mut r = windows_sys::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        if GetCursorPos(&mut p) == 0 || GetClientRect(hwnd, &mut r) == 0 {
            return 0;
        }
        if windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p) == 0 {
            return 0;
        }
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let escala = if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 };
    let borda = (8.0 * escala) as i32;
    let canto = (14.0 * escala) as i32;
    let (x, y, w, h) = (p.x, p.y, r.right, r.bottom);
    let esq = x < borda;
    let dir = x >= w - borda;
    let cima = y < borda;
    let baixo = y >= h - borda;
    // Cantos primeiro: são diagonais e valem a área maior.
    if (x < canto && y < canto) || (esq && cima) {
        return HTTOPLEFT;
    }
    if (x >= w - canto && y < canto) || (dir && cima) {
        return HTTOPRIGHT;
    }
    if (x < canto && y >= h - canto) || (esq && baixo) {
        return HTBOTTOMLEFT;
    }
    if (x >= w - canto && y >= h - canto) || (dir && baixo) {
        return HTBOTTOMRIGHT;
    }
    if esq {
        return HTLEFT;
    }
    if dir {
        return HTRIGHT;
    }
    if cima {
        return HTTOP;
    }
    if baixo {
        return HTBOTTOM;
    }
    0
}

static MOLDA_INSTALADA: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Batimento do **pump de mensagens da UI** (§8.86): um `WM_TIMER` de 1 s que
/// a subclassa vê a cada despacho. O vigia compara com o relógio: atraso
/// grande = thread da UI presa (o sintoma que o usuário via ao abrir um GIF
/// de link — janela "não respondendo", DWM derruba o acrílico e os atalhos
/// param de responder). Registro de diagnóstico + base para recuperação.
pub static BOMBEIO_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub const TIMER_BOMBEIO: usize = 0x5243; // "RC" — id nosso, não colide

pub fn bombeio_agora() {
    BOMBEIO_MS.store(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Recalcula a área não-cliente da janela **agora**.
///
/// É o passo que faltava. A janela nasce com `WS_CAPTION` (é o tao quem monta o
/// estilo assim) e o `WM_NCCALCSIZE` que chega durante o `CreateWindowExW` pode
/// cair antes de o estado do tao estar pronto lá dentro — e aí o
/// `DefWindowProc` reserva a faixa do título e o tema a pinta. Ela ficava
/// pintada até algo forçar um novo cálculo: era por isso que **maximizar e
/// restaurar fazia a barra sumir**.
///
/// `SWP_FRAMECHANGED` manda o `WM_NCCALCSIZE` de novo, com o estado já pronto
/// (o tao responde 0 para janela sem moldura) e a faixa é apagada — o mesmo
/// efeito do maximizar/restaurar, só que automático e sem piscar.
/// Manda redesenhar a moldura **agora** (`RDW_FRAME`), depois que a política do
/// DWM voltou a "não desenhar o NC". Sem isso a legenda pintada pelo DWM
/// continua na tela até algo mais forçar um desenho.
pub fn redesenhar_moldura(h: isize) {
    if h == 0 {
        return;
    }
    use windows_sys::Win32::Graphics::Gdi::{
        RedrawWindow, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW,
    };
    // `RDW_FRAME` **é necessário** — medido: só invalidar o cliente não faz o
    // DWM descartar a legenda que já compôs; pedir o redesenho da moldura sim.
    // Como é caro e é justamente o que convida o pintor de moldura a trabalhar,
    // ele **só** roda quando houve NC composto (ver `NC_COMPOSTO`), nunca numa
    // abertura normal em que nada foi desenhado.
    unsafe {
        RedrawWindow(
            h as HWND,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW,
        );
    }
}

static REAFIRMA_PENDENTE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Pede **uma** reafirmação pendente. Sem isso, cada ativação (que é frequente:
/// abrir, colar, clicar) enfileraria um `SetWindowPos` por mensagem.
fn pede_reafirmar(hwnd: HWND) {
    use std::sync::atomic::Ordering;
    if !REAFIRMA_PENDENTE.swap(true, Ordering::Relaxed) {
        unsafe { PostMessageW(hwnd, REAFIRMA_WM, 0, 0) };
    }
}

#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(
        hwnd: HWND,
        pfn: unsafe extern "system" fn(HWND, u32, usize, isize, usize, usize) -> isize,
        id: usize,
        data: usize,
    ) -> i32;
    fn DefSubclassProc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn PostMessageW(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> i32;
}

/// Desliga o NC no DWM **e** instala a subclasse que mantém isso valendo quando
/// o Windows ou o tao mexem no estilo de novo. Idempotente.
pub fn sem_moldura(h: isize) -> i32 {
    if h == 0 {
        return -1;
    }
    let hr = politica_dwm(h);
    if tira_legenda(h) {
        crate::log("moldura: WS_CAPTION arrancado do estilo");
    }
    flush_dwm();
    // **Nunca** re-apegar a moldura (`SWP_FRAMECHANGED`) numa abertura normal: é
    // o re-apego que faz o DWM pintar 1-3 quadros de legenda clássica. Ele só
    // acontece quando a faixa está de fato errada.
    // Rede de segurança: se a área não-cliente **não** ficou nula, é ali que a
    // barra de título cabe. Acontece quando o `WM_NCCALCSIZE` que chega durante
    // o `CreateWindowExW` cai antes de o tao saber que a janela é sem moldura e
    // o `DefWindowProc` reserva a faixa.
    let faixa = faixa_nc(h);
    if faixa != (0, 0) {
        let depois = zera_faixa(h);
        crate::log(&format!("moldura: faixa {faixa:?} -> {depois:?}"));
    }
    // Uma subclasse por janela: o `AtomicIsize` guarda qual hwnd já tem a sua.
    use std::sync::atomic::Ordering;
    if MOLDA_INSTALADA.load(Ordering::Relaxed) != h {
        let ocupada = unsafe { SetWindowSubclass(h as HWND, moldura_proc, 1, 0) };
        if ocupada != 0 {
            MOLDA_INSTALADA.store(h, Ordering::Relaxed);
            // Batimento do pump: 1 Hz, sem callback (WM_TIMER chega à janela).
            unsafe {
                SetTimer(h as HWND, TIMER_BOMBEIO, 1000, None);
            }
            bombeio_agora();
        }
    }
    hr
}

/// `(altura, largura)` da área não-cliente: `janela − cliente`.
pub fn faixa_nc(h: isize) -> (i32, i32) {
    if h == 0 {
        return (0, 0);
    }
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};
    let (mut jan, mut cli) = (
        RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
    );
    unsafe {
        GetWindowRect(h as HWND, &mut jan);
        GetClientRect(h as HWND, &mut cli);
    }
    (
        (jan.bottom - jan.top) - (cli.bottom - cli.top),
        (jan.right - jan.left) - (cli.right - cli.left),
    )
}

/// Arranca `WS_CAPTION` do estilo e **não devolve**.
///
/// É a versão estrutural: sem o bit, o tema clássico não tem onde desenhar a
/// legenda, então nenhum quadro — nem o primeiro — pode mostrá-la. O
/// redimensionamento passa a ser feito por nós, no `WM_NCHITTEST` (as setas de
/// borda e a cruz nos cantos). Devolve `true` quando mudou algo.
pub fn tira_legenda(h: isize) -> bool {
    if h == 0 {
        return false;
    }
    // **Sem** `SetWindowPos`: re-apegar a moldura (`SWP_FRAMECHANGED`) faz o DWM
    // pintar de 1 a 3 quadros de legenda clássica — era o "logo no canto" que
    // ainda aparecia. A área não-cliente já é zero (o tao responde 0 no
    // `WM_NCCALCSIZE`), e isso não depende do bit; então basta arrancá-lo.
    estilo_sem_legenda(h)
}

/// Só o `SetWindowLongPtrW` — seguro para usar dentro de tratamento de mensagem.
pub fn estilo_sem_legenda(h: isize) -> bool {
    if h == 0 {
        return false;
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_STYLE, WS_CAPTION,
    };
    unsafe {
        let estilo = GetWindowLongPtrW(h as HWND, GWL_STYLE);
        if estilo & (WS_CAPTION as isize) == 0 {
            return false;
        }
        SetWindowLongPtrW(h as HWND, GWL_STYLE, estilo & !(WS_CAPTION as isize));
    }
    true
}

/// Zera a faixa **sem** perder a alça de redimensionar.
///
/// Medido: tirar `WS_CAPTION` faz o `WM_NCCALCSIZE` devolver a área cheia (é o
/// que remove a legenda), mas a alça de resize vai junto porque quem a oferece
/// é a moldura. Então o bit sai, o cálculo é forçado, e o bit **volta sem** um
/// novo `SWP_FRAMECHANGED`: a alça volta, e a área já calculada continua nula.
/// Testado: faixa (0, 0) depois do passe e arrasto na borda 1200 -> 1272 px.
fn zera_faixa(h: isize) -> (i32, i32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION,
    };
    const BASE: u32 = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    unsafe {
        let estilo = GetWindowLongPtrW(h as HWND, GWL_STYLE);
        SetWindowLongPtrW(h as HWND, GWL_STYLE, estilo & !(WS_CAPTION as isize));
        SetWindowPos(
            h as HWND,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            BASE | SWP_FRAMECHANGED,
        );
    }
    faixa_nc(h)
}

/// Classe de uma janela por handle.
pub fn class_of_hwnd(h: isize) -> String {
    if h == 0 {
        return String::new();
    }
    class_name(h as HWND)
}

/// PID dono de uma janela (0 se desconhecida).
pub fn pid_of_hwnd(h: isize) -> u32 {
    pid_of(h as HWND)
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

/// O primeiro plano é nosso — ou é uma janela popup do próprio WebView2
/// (dropdown do `<select>`, DevTools), que roda em outro processo mas pertence
/// à interface.
#[allow(dead_code)]
pub fn foreground_is_self() -> bool {
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, GW_OWNER};
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        if is_self_or_child(pid_of(fg)) {
            return true;
        }
        // Popups do WebView2 (dropdown de <select>, DevTools) não têm título e
        // rodam em outro processo; janelas do Chrome/VS Code têm título e não
        // devem contar como "nós".
        if class_name(fg).starts_with("Chrome_WidgetWin") && title_of(fg).is_empty() {
            return true;
        }
        let owner = GetWindow(fg, GW_OWNER);
        !owner.is_null() && is_self_or_child(pid_of(owner))
    }
}

/// Diz se o primeiro plano é de **outro** aplicativo. Devolve false quando:
/// - não há janela em primeiro plano (transição, não dá para decidir);
/// - a janela é nossa (inclui o diálogo "Salvar como" e o WebView2);
/// - a janela é popup de WebView2 sem título;
/// - a janela pertence a um processo filho/owned pelo nosso.
///
/// Só um "true" confirmado (duas leituras seguidas) deve esconder a janela.
pub fn foreground_is_foreign() -> bool {
    hwnd_is_foreign(unsafe { GetForegroundWindow() as isize })
}

/// Mesma regra, para uma janela qualquer (o hook já entrega o hwnd novo).
pub fn hwnd_is_foreign(h: isize) -> bool {
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, IsWindowVisible, GW_OWNER};
        let fg = h as HWND;
        if fg.is_null() {
            return false; // desconhecido: não esconde
        }
        if IsWindowVisible(fg) == 0 {
            return false; // janela fantasma (ex.: overlay que já fechou)
        }
        if is_self_or_child(pid_of(fg)) {
            return false;
        }
        if class_name(fg).starts_with("Chrome_WidgetWin") && title_of(fg).is_empty() {
            return false;
        }
        let owner = GetWindow(fg, GW_OWNER);
        if !owner.is_null() && is_self_or_child(pid_of(owner)) {
            return false;
        }
        true
    }
}

/// O cursor do mouse está sobre a nossa janela? Enquanto o ponteiro estiver em
/// cima dela nunca escondemos: um console que pisca (reg.exe/taskkill), um menu
/// ou um clique dentro do app não podem fazer a janela desaparecer.
pub fn cursor_over_window(hwnd: isize) -> bool {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut p) == 0 {
            return false;
        }
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd as HWND, &mut r) == 0 {
            return false;
        }
        p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
    }
}

/// Descrição curta da janela em primeiro plano (para o log de depuração).
pub fn foreground_desc() -> String {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return "fg=(none)".into();
        }
        format!(
            "fg=hwnd={} pid={} class={} title={:?}",
            fg as isize,
            pid_of(fg),
            class_name(fg),
            title_of(fg)
        )
    }
}

/// Remembers which window had focus, so "Paste" can target it after we hide.
pub fn foreground_window() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

#[allow(dead_code)]
pub fn window_alive(hwnd: isize) -> bool {
    unsafe { IsWindow(hwnd as HWND) != 0 }
}

/// Foca o filho que realmente recebe o teclado — o controle do WebView2.
///
/// `SetFocus` no HWND principal não move o foco para o filho `Chrome_WidgetWin`
/// (WebView2); depois de restaurar da minimização a janela ficava ativa com a
/// seleção visível, mas as teclas só chegavam depois de um clique do mouse.
/// Enumera os filhos visíveis e foca o primeiro que seja o WebView2.
pub fn focar_filho_webview(hwnd: isize) {
    unsafe extern "system" fn achar_filho(alvo: HWND, lp: isize) -> i32 {
        use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
        let achado = &mut *(lp as *mut isize);
        if *achado != 0 {
            return 0;
        }
        if IsWindowVisible(alvo) == 0 {
            return 1;
        }
        if class_name(alvo).starts_with("Chrome_WidgetWin") {
            *achado = alvo as isize;
            return 0;
        }
        1
    }
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumChildWindows, GetGUIThreadInfo, IsChild, GUITHREADINFO,
        };
        let h = hwnd as HWND;
        if h.is_null() || IsWindow(h) == 0 {
            return;
        }
        let mut achado: isize = 0;
        EnumChildWindows(h, Some(achar_filho), &mut achado as *mut isize as isize);
        // Se o foco já está no WebView, não repete o SetFocus. Tirar o foco do
        // HWND principal faz o tao emitir `Focused(false)`/`Focused(true)`, e
        // quem reage a `Focused` volta a focar: vira um laço a cada 220 ms.
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(h, &mut pid);
        if tid != 0 {
            let mut gi = GUITHREADINFO::default();
            gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
            if GetGUIThreadInfo(tid, &mut gi) != 0 && !gi.hwndFocus.is_null() {
                let alvo = if achado != 0 { achado as HWND } else { h };
                if gi.hwndFocus == alvo || IsChild(alvo, gi.hwndFocus) != 0 {
                    return;
                }
            }
        }
        if achado != 0 {
            SetFocus(achado as HWND);
            return;
        }
        SetFocus(h);
    }
}

/// Force a window to the foreground even from a background process.
/// Uses the AttachThreadInput trick because Windows blocks SetForegroundWindow
/// for processes that did not receive the last input event.
pub fn force_foreground(hwnd: isize) {
    unsafe {
        let h = hwnd as HWND;
        if h.is_null() || IsWindow(h) == 0 {
            return;
        }
        ShowWindow(h, SW_SHOW);
        let fg = GetForegroundWindow();
        let mut fg_pid = 0u32;
        let fg_thread = if fg.is_null() {
            0
        } else {
            GetWindowThreadProcessId(fg, &mut fg_pid)
        };
        let cur = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != cur {
            AttachThreadInput(cur, fg_thread, 1);
            SwitchToThisWindow(h, 1);
            SetForegroundWindow(h);
            focar_filho_webview(hwnd);
            AttachThreadInput(cur, fg_thread, 0);
        } else {
            SwitchToThisWindow(h, 1);
            SetForegroundWindow(h);
            focar_filho_webview(hwnd);
        }
    }
}

/// Dá ao nosso processo o direito de trazer qualquer janela para a frente.
///
/// Sem isso o `SetForegroundWindow` da colagem é recusado quando o Windows
/// aplica a "foreground lock" e sobra só o truque de AttachThreadInput (mais
/// lento). O Raycast faz o mesmo (`AllowSetForegroundWindow` no helper).
pub fn allow_foreground_any() {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    const ASFW_ANY: u32 = 0xFFFF_FFFF;
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Um único `SendInput` com os quatro eventos do Ctrl+V.
///
/// `keybd_event` fazia quatro chamadas separadas: outro teclado podia se
/// intrometer no meio (e o alvo recebia "Ctrl" solto). O `SendInput` entra como
/// um bloco atômico — mais rápido e sem corrida com o usuário digitando.
fn send_ctrl_v() -> u32 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_CONTROL, VK_V,
    };
    let tecla = |vk: u16, flags: u32| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let entradas = [
        tecla(VK_CONTROL, 0),
        tecla(VK_V, 0),
        tecla(VK_V, KEYEVENTF_KEYUP),
        tecla(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe {
        SendInput(
            entradas.len() as u32,
            entradas.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent > 0 && sent < entradas.len() as u32 {
        // SendInput pode reportar um prefixo do lote. Solta as duas teclas em
        // uma chamada de recuperação para não deixar Ctrl/V presos no sistema.
        let liberacoes = [
            tecla(VK_V, KEYEVENTF_KEYUP),
            tecla(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        unsafe {
            let _ = SendInput(
                liberacoes.len() as u32,
                liberacoes.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }
    sent
}

/// Foca a janela alvo e cola com Ctrl+V. Devolve `true` se a colagem foi enviada
/// com o alvo em primeiro plano.
///
/// Caminho rápido: quando o alvo **já** está em primeiro plano (o caso normal —
/// escondemos a janela e o Windows devolve o foco na hora) não há espera
/// nenhuma, só o `SendInput`. Antes eram 8 ms fixos + até 280 ms de sondagem.
pub fn paste_into(hwnd: isize) -> bool {
    let t0 = std::time::Instant::now();
    let h = hwnd as HWND;
    let mut esperou = 0u32;
    unsafe {
        if h.is_null() || IsWindow(h) == 0 {
            // Sem alvo conhecido: cola onde o foco estiver.
            let sent = send_ctrl_v();
            let ok = sent == 4;
            crate::log(&format!("paste_into: sem alvo, SendInput={sent}/4"));
            return ok;
        }
        if GetForegroundWindow() != h {
            // Uma tentativa só, com o truque de AttachThreadInput, e depois
            // sondagem curta de 1 ms (o Windows devolve o foco em 1–3 ms).
            force_foreground(hwnd);
            while GetForegroundWindow() != h && esperou < 30 {
                std::thread::sleep(std::time::Duration::from_millis(1));
                esperou += 1;
            }
        }
        let ok = GetForegroundWindow() == h;
        let sent = if ok { send_ctrl_v() } else { 0 };
        let enviado = sent == 4;
        crate::log(&format!(
            "paste_into: alvo={} fg_ok={ok} SendInput={sent}/4 espera={}ms total={:?}",
            hwnd,
            esperou,
            t0.elapsed()
        ));
        enviado
    }
}

/// Prioridade abaixo do normal para a thread atual. O backfill de OCR roda em
/// segundo plano: indexar imagem não pode competir com a janela que o usuário
/// acabou de abrir (o Windows dá a vez a quem está na frente).
pub fn thread_below_normal() {
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

const ERROR_ALREADY_EXISTS: u32 = 183;
static INSTANCE_MUTEX: std::sync::OnceLock<isize> = std::sync::OnceLock::new();

/// Só libera uma trava separada para debug quando os diretórios de dados,
/// cache/importação e temporários foram explicitamente isolados. Sem isso,
/// debug e release compartilham a trava histórica e não podem abrir dois
/// writers do mesmo banco.
fn debug_profile_is_isolated() -> bool {
    if !cfg!(debug_assertions) {
        return false;
    }
    let Some(root) = std::env::var_os("RAYCLIP_ISOLATED_PROFILE") else {
        return false;
    };
    let root = std::path::PathBuf::from(root);
    [
        ("APPDATA", root.join("Roaming")),
        ("LOCALAPPDATA", root.join("Local")),
        ("TEMP", root.join("Temp")),
        ("TMP", root.join("Temp")),
    ]
    .iter()
    .all(|(key, expected)| {
        std::env::var_os(key).map(std::path::PathBuf::from).as_ref() == Some(expected)
    })
}

/// Single-instance guard: only one process may own the clipboard history store.
pub fn already_running() -> bool {
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, SetLastError};
        // Debug só recebe trava própria quando o launcher de profiling declara
        // e comprova os quatro diretórios isolados. Um debug normal continua
        // bloqueado pelo mutex do release para não abrir o banco real em paralelo.
        let mutex_name = if debug_profile_is_isolated() {
            r"Local\RayclipSingletonDebugV1"
        } else {
            r"Local\RayclipSingletonV1"
        };
        let name: Vec<u16> = mutex_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // `CreateMutexW` só **seta** o último erro quando o mutex já existia;
        // quando cria um novo, o erro anterior continua lá. `create_dir_all` de
        // uma pasta que já existe deixa `ERROR_ALREADY_EXISTS` (183) — e o app
        // então "achava" que havia outra instância, sinalizava e morria sem
        // janela nenhuma. Zerar o erro antes é obrigatório.
        // O processo que inicia a recuperação espera a instância anterior
        // liberar o mutex. Criar e abandonar handles em tentativas concorrentes
        // também é evitado: somente o dono mantém o handle até o encerramento.
        let recovering = std::env::args().any(|a| a == "--recover-after-renderer");
        let deadline = std::time::Instant::now()
            + if recovering {
                std::time::Duration::from_secs(45)
            } else {
                std::time::Duration::ZERO
            };
        loop {
            SetLastError(0);
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if h.is_null() {
                crate::log(
                    "instance: CreateMutexW falhou; não foi possível confirmar exclusividade",
                );
                return true;
            }
            if GetLastError() != ERROR_ALREADY_EXISTS {
                let _ = INSTANCE_MUTEX.set(h as isize);
                crate::log("instance: mutex exclusivo adquirido");
                return false;
            }
            let _ = CloseHandle(h);
            if !recovering || std::time::Instant::now() >= deadline {
                if recovering {
                    crate::log(
                        "instance: timeout aguardando liberação do mutex; recuperação cancelada",
                    );
                }
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

/// Nome do executável que é dono do clipboard (para listas de exclusão).
pub fn clipboard_owner_process() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::GetClipboardOwner;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let hwnd = GetClipboardOwner();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd as _, &mut pid);
        if pid == 0 {
            return None;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        let _ = CloseHandle(proc);
        if ok == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Some(
            full.rsplit(char::from(92))
                .next()
                .unwrap_or(&full)
                .to_string(),
        )
    }
}

/// Diálogo "Salvar como" do Windows (IFileSaveDialog). Devolve o caminho
/// escolhido ou None se o usuário cancelar.
pub fn save_dialog(
    default_name: &str,
    ext: &str,
    title: &str,
    owner_hwnd: isize,
) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        Common::COMDLG_FILTERSPEC, FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM,
        FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let filter = match ext {
        "jpg" | "jpeg" => ("JPEG image".to_string(), "*.jpg;*.jpeg".to_string()),
        "webp" => ("WebP image".into(), "*.webp".into()),
        "bmp" => ("Bitmap image".into(), "*.bmp".into()),
        "gif" => ("GIF image".into(), "*.gif".into()),
        "png" => ("PNG image".into(), "*.png".into()),
        "txt" => ("Text file".into(), "*.txt".into()),
        "md" => ("Markdown".into(), "*.md".into()),
        "json" => ("JSON file".into(), "*.json".into()),
        "csv" => ("CSV file".into(), "*.csv".into()),
        "html" | "htm" => ("HTML file".into(), "*.html;*.htm".into()),
        "rtf" => ("Rich Text document".into(), "*.rtf".into()),
        "url" => ("Internet shortcut".into(), "*.url".into()),
        other => (
            format!("{} file", other.to_uppercase()),
            format!("*.{other}"),
        ),
    };
    let (label, spec) = filter;
    let w_label = wide(&label);
    let w_spec = wide(&spec);

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let owns_com = hr.is_ok();

        let result = (|| -> Option<String> {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let _ = dialog.SetTitle(&HSTRING::from(title));
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(w_label.as_ptr()),
                pszSpec: PCWSTR(w_spec.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&filters);
            let _ = dialog.SetDefaultExtension(&HSTRING::from(ext));
            let _ = dialog.SetFileName(&HSTRING::from(default_name));
            // `SetOptions` SUBSTITUI as opcoes padrao: passar so FORCEFILESYSTEM
            // derrubava OVERWRITEPROMPT e o dialogo apagava arquivos existentes
            // sem perguntar. Le as atuais e acrescenta o que falta.
            let mut opts = dialog.GetOptions().unwrap_or_default();
            opts.0 |= FOS_FORCEFILESYSTEM.0 | FOS_OVERWRITEPROMPT.0 | FOS_PATHMUSTEXIST.0;
            let _ = dialog.SetOptions(opts);
            let owner = (owner_hwnd != 0).then_some(windows::Win32::Foundation::HWND(
                owner_hwnd as *mut core::ffi::c_void,
            ));
            if dialog.Show(owner).is_err() {
                return None; // cancelado
            }
            let item = dialog.GetResult().ok()?;
            let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = raw.to_string();
            CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
            Some(path.ok()?)
        })();

        if owns_com {
            CoUninitialize();
        }
        result
    }
}

/// Diálogo para escolher **uma pasta** (IFileOpenDialog + FOS_PICKFOLDERS).
pub fn pick_folder(title: &str, owner_hwnd: isize) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let owns_com = hr.is_ok();
        let result = (|| -> Option<String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let _ = dialog.SetTitle(&HSTRING::from(title));
            // Preserve as opções padrão do Shell; SetOptions substitui o
            // conjunto inteiro, não acrescenta flags.
            let mut opts = dialog.GetOptions().unwrap_or_default();
            opts.0 |= FOS_PICKFOLDERS.0 | FOS_FORCEFILESYSTEM.0 | FOS_PATHMUSTEXIST.0;
            let _ = dialog.SetOptions(opts);
            let owner = (owner_hwnd != 0).then_some(windows::Win32::Foundation::HWND(
                owner_hwnd as *mut core::ffi::c_void,
            ));
            if dialog.Show(owner).is_err() {
                return None; // cancelado
            }
            let item = dialog.GetResult().ok()?;
            let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = raw.to_string();
            CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
            Some(path.ok()?)
        })();
        if owns_com {
            CoUninitialize();
        }
        result
    }
}

// ---------------------------------------------------------------------------
// Segunda instância: avisa a que já está rodando para abrir a janela
// ---------------------------------------------------------------------------

const ACTIVATE_EVENT: &str = r"Local\RayclipActivateV1";

/// Chamado pela instância que acabou de ser executada: pede à instância viva
/// para mostrar a janela (atalho clicado duas vezes, menu Iniciar, etc.).
pub fn signal_activate() {
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};
    unsafe {
        let name: Vec<u16> = ACTIVATE_EVENT
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let h = CreateEventW(std::ptr::null(), 1, 0, name.as_ptr());
        crate::log(&format!(
            "activate: sinalizando (handle ok={})",
            !h.is_null()
        ));
        if !h.is_null() {
            SetEvent(h);
        }
    }
}

/// Roda `f` toda vez que outra instância pedir para abrir a janela.
pub fn start_activate_watch<F: Fn() + Send + 'static>(f: F) {
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    std::thread::spawn(move || unsafe {
        let name: Vec<u16> = ACTIVATE_EVENT
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // Manual-reset, criado aqui primeiro (a instância viva é a dona).
        let h = CreateEventW(std::ptr::null(), 1, 0, name.as_ptr());
        crate::log(&format!("activate-watch: criado ok={}", !h.is_null()));
        if h.is_null() {
            return;
        }
        loop {
            let hit = WaitForSingleObject(h, 500);
            if hit == WAIT_OBJECT_0 {
                crate::log("activate: sinal recebido");
                use windows_sys::Win32::System::Threading::ResetEvent;
                ResetEvent(h);
                f();
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Hook de primeiro plano (EVENT_SYSTEM_FOREGROUND)
// ---------------------------------------------------------------------------

static FG_CALLBACK: std::sync::OnceLock<Box<dyn Fn(isize) + Send + Sync>> =
    std::sync::OnceLock::new();

static CLICK_CB: std::sync::OnceLock<Box<dyn Fn(isize) + Send + Sync>> = std::sync::OnceLock::new();

unsafe extern "system" fn click_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, WindowFromPoint, MSLLHOOKSTRUCT,
    };
    if code >= 0 {
        let msg = wparam as u32;
        // Botão esquerdo, direito, do meio ou extra pressionado.
        if msg == 0x0201 || msg == 0x0204 || msg == 0x0207 || msg == 0x020B {
            let info = &*(lparam as *const MSLLHOOKSTRUCT);
            let target = WindowFromPoint(info.pt);
            if let Some(cb) = CLICK_CB.get() {
                cb(target as isize);
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Instala um hook **global de mouse** (`WH_MOUSE_LL`) que avisa em que janela
/// o botão foi pressionado. É o caminho mais rápido para esconder: o app sai
/// no instante do clique, mesmo quando o destino demora a ganhar o foco.
/// O callback roda na thread do hook e precisa ser barato.
pub fn on_mouse_down<F: Fn(isize) + Send + Sync + 'static>(f: F) {
    let _ = CLICK_CB.set(Box::new(f));
    std::thread::spawn(move || unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage, MSG, WH_MOUSE_LL,
        };
        let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(click_proc), std::ptr::null_mut(), 0);
        crate::log(&format!("mouse-hook: instalado ok={}", !hook.is_null()));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

unsafe extern "system" fn fg_proc(
    _hook: windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    idobject: i32,
    idchild: i32,
    _thread: u32,
    _time: u32,
) {
    // Só troca de janela em primeiro plano na raiz (não subobjetos/filhos).
    if event != 0x0003 /* EVENT_SYSTEM_FOREGROUND */ || idobject != 0 || idchild != 0 {
        return;
    }
    if let Some(cb) = FG_CALLBACK.get() {
        cb(hwnd as isize);
    } else {
        crate::log("hook: callback sem destino");
    }
}

/// Instala um hook **do sistema** (`SetWinEventHook`) que avisa na hora em que
/// outra janela vira primeiro plano — sem polling. O callback roda numa thread
/// própria com message loop; ele deve apenas sinalizar (nada de mexer na
/// janela daqui).
pub fn on_foreground_change<F: Fn(isize) + Send + Sync + 'static>(f: F) {
    let _ = FG_CALLBACK.set(Box::new(f));
    std::thread::spawn(|| unsafe {
        use windows_sys::Win32::UI::Accessibility::SetWinEventHook;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, TranslateMessage, MSG,
        };
        let hook = SetWinEventHook(
            0x0003, // EVENT_SYSTEM_FOREGROUND
            0x0003,
            std::ptr::null_mut(),
            Some(fg_proc),
            0,
            0,
            0x0000, // WINEVENT_OUTOFCONTEXT
        );
        crate::log(&format!("hook: instalado ok={}", !hook.is_null()));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

/// Janelas que aparecem e somem em milissegundos (console de `reg.exe`,
/// `taskkill`, `cmd`) e que por isso **nunca** podem esconder o app.
pub fn foreground_is_transient() -> bool {
    hwnd_is_transient(unsafe { GetForegroundWindow() as isize })
}

/// Janela em primeiro plano agora (0 = nenhuma).
pub fn foreground_hwnd() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

/// Janela raiz sob o cursor no instante em que o OLE termina o drop.
/// Retorna zero quando não há alvo válido ou quando o cursor ficou sobre o Rayclip.
pub fn drop_target_at_cursor() -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};
    unsafe {
        let mut point: POINT = std::mem::zeroed();
        if GetCursorPos(&mut point) == 0 {
            rayclip_drag_text_ole::drag_diagnostic("fallback target: GetCursorPos failed");
            return 0;
        }
        let hit = WindowFromPoint(point);
        if hit.is_null() {
            rayclip_drag_text_ole::drag_diagnostic(&format!(
                "fallback target: WindowFromPoint null point=({}, {}) foreground={:?}",
                point.x,
                point.y,
                GetForegroundWindow()
            ));
            return 0;
        }
        let root = GetAncestor(hit, GA_ROOT);
        let target = if root.is_null() { hit } else { root };
        if IsWindow(target) == 0 {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(target, &mut pid);
        rayclip_drag_text_ole::drag_diagnostic(&format!(
            "fallback target: point=({}, {}) hit={:?} root={:?} pid={} foreground={:?} self_or_child={}",
            point.x,
            point.y,
            hit,
            target,
            pid,
            GetForegroundWindow(),
            pid != 0 && is_self_or_child(pid)
        ));
        if pid == 0 || is_self_or_child(pid) {
            return 0;
        }
        target as isize
    }
}

/// A janela ainda existe e está visível?
pub fn is_window_visible(h: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    h != 0 && unsafe { IsWindowVisible(h as HWND) } != 0
}

/// Console que aparece e some em milissegundos (reg.exe, taskkill, cmd).
pub fn hwnd_is_transient(h: isize) -> bool {
    let class = class_name(h as HWND);
    matches!(
        class.as_str(),
        "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS" | "PseudoConsoleWindow"
    )
}

static CLIP_CB: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();
static CLIP_LISTENER_READY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn clipboard_listener_ready() -> bool {
    CLIP_LISTENER_READY.load(std::sync::atomic::Ordering::SeqCst)
}

/// `WM_CLIPBOARDUPDATE`: o Windows avisa quando o clipboard muda (sem polling).
/// O callback roda na thread dedicada da janela de mensagens e deve copiar o
/// payload antes de devolver o controle. Decodificação/persistência ficam fora.
/// A janela principal do Tauri/WebView2 continua livre.
pub fn on_clipboard_change<F: Fn() + Send + Sync + 'static>(f: F) {
    let _ = CLIP_CB.set(Box::new(f));
    std::thread::spawn(|| unsafe {
        use windows_sys::Win32::System::DataExchange::AddClipboardFormatListener;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, GetMessageW, RegisterClassW, TranslateMessage, MSG,
            WNDCLASSW,
        };
        const HWND_MESSAGE: isize = -3;
        const WM_CLIPBOARDUPDATE: u32 = 0x031D;

        let cls: Vec<u16> = "RayclipClipQueue\0".encode_utf16().collect();
        let inst = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(clip_proc);
        wc.hInstance = inst;
        wc.lpszClassName = cls.as_ptr();
        RegisterClassW(&wc);

        let title: Vec<u16> = "rayclip clip\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE as HWND,
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            crate::log("clip-listener: janela nao criada (fica o polling)");
            return;
        }
        let ok = AddClipboardFormatListener(hwnd);
        crate::log(&format!("clip-listener: registrado ok={}", ok != 0));
        if ok == 0 {
            return;
        }
        CLIP_LISTENER_READY.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_CLIPBOARDUPDATE {
                if let Some(cb) = CLIP_CB.get() {
                    cb();
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

#[link(name = "user32")]
extern "system" {
    fn DefWindowProcW(
        hwnd: *mut core::ffi::c_void,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
}

unsafe extern "system" fn clip_proc(
    hwnd: *mut core::ffi::c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Arrasto textual nativo: entrega `CF_UNICODETEXT` diretamente pelo OLE,
/// sem passar pela conversão de `DataTransfer` do Chromium/WebView2.
#[cfg(windows)]
pub fn drag_text(text: &str) -> Result<bool, String> {
    rayclip_drag_text_ole::drag_text(text)
}

/// Arrasto de imagem nativo com CF_DIB/CF_DIBV5/PNG para editores gráficos.
#[cfg(windows)]
pub fn drag_image(
    bytes: &[u8],
    file_path: &str,
) -> Result<rayclip_drag_text_ole::DragImageOutcome, String> {
    rayclip_drag_text_ole::drag_image(bytes, file_path)
}

/// Arrasto OLE de uma seleção de imagens, com CF_HDROP contendo todos os itens.
#[cfg(windows)]
pub fn drag_images(
    items: &[(&[u8], &str)],
) -> Result<rayclip_drag_text_ole::DragImageOutcome, String> {
    rayclip_drag_text_ole::drag_images(items)
}

/// Arrasto OLE de arquivos/pastas com `CF_HDROP` + `CF_UNICODETEXT` (caminhos
/// entre aspas), para funcionar também em terminais e campos de texto.
#[cfg(windows)]
pub fn drag_paths(
    paths: &[&str],
) -> Result<rayclip_drag_text_ole::DragImageOutcome, String> {
    rayclip_drag_text_ole::drag_paths(paths)
}
