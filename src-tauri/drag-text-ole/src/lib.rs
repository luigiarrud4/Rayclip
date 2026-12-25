//! Native text drag source isolated from the application's newer Windows
//! bindings. The Tauri drag plugin currently depends on windows 0.52 too.

#[cfg(windows)]
pub fn drag_text(text: &str) -> Result<bool, String> {
    use std::mem::ManuallyDrop;
    use windows::core::{implement, HRESULT};
    use windows::Win32::Foundation::{
        BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
    };
    use windows::Win32::System::Com::{
        IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, DROPEFFECT,
        DROPEFFECT_COPY,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::SHCreateDataObject;

    #[implement(IDropSource)]
    struct TextDropSource;

    impl IDropSource_Impl for TextDropSource {
        fn QueryContinueDrag(
            &self,
            escape_pressed: BOOL,
            key_state: MODIFIERKEYS_FLAGS,
        ) -> HRESULT {
            if escape_pressed.as_bool() {
                DRAGDROP_S_CANCEL
            } else if (key_state & MK_LBUTTON) == MODIFIERKEYS_FLAGS(0) {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }

        fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    struct OleGuard;
    impl Drop for OleGuard {
        fn drop(&mut self) {
            unsafe { OleUninitialize() };
        }
    }

    if text.len() > 200_000 {
        return Err("texto grande demais para arrastar".into());
    }

    unsafe {
        OleInitialize(None).map_err(|e| format!("OLE initialize: {e}"))?;
        let _ole = OleGuard;

        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = utf16.len() * std::mem::size_of::<u16>();
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes)
            .map_err(|e| format!("CF_UNICODETEXT allocation: {e}"))?;
        let target = GlobalLock(memory);
        if target.is_null() {
            let _ = windows::Win32::Foundation::GlobalFree(memory);
            return Err("CF_UNICODETEXT lock failed".into());
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), target.cast::<u16>(), utf16.len());
        let _ = GlobalUnlock(memory);

        let data: IDataObject = match SHCreateDataObject(None, None, None::<&IDataObject>) {
            Ok(data) => data,
            Err(e) => {
                let _ = windows::Win32::Foundation::GlobalFree(memory);
                return Err(format!("OLE data object: {e}"));
            }
        };
        let format = FORMATETC {
            cfFormat: windows::Win32::System::Ole::CF_UNICODETEXT.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: ManuallyDrop::new(None),
        };
        if let Err(e) = data.SetData(&format, &medium, true) {
            let _ = windows::Win32::Foundation::GlobalFree(memory);
            return Err(format!("publish CF_UNICODETEXT: {e}"));
        }

        let source: IDropSource = TextDropSource.into();
        let mut effect = DROPEFFECT::default();
        let result = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        if result == DRAGDROP_S_DROP {
            Ok(true)
        } else if result == DRAGDROP_S_CANCEL {
            Ok(false)
        } else {
            result
                .ok()
                .map(|_| false)
                .map_err(|e| format!("DoDragDrop: {e}"))
        }
    }
}

/// Monta o payload Unicode de `CF_HDROP` para um arquivo local.
/// `DROPFILES` tem 20 bytes no Windows; `pFiles` aponta para a lista UTF-16
/// terminada por dois NULs e `fWide=TRUE` sinaliza caminhos Unicode.
fn hdrop_payload(paths: &[&str]) -> Result<Vec<u8>, String> {
    if paths.is_empty()
        || paths
            .iter()
            .any(|path| path.is_empty() || path.contains('\0'))
    {
        return Err("lista de caminhos inválida para CF_HDROP".into());
    }
    // Cada caminho termina em NUL; a lista inteira termina em NUL adicional.
    let wide: Vec<u16> = paths
        .iter()
        .flat_map(|path| path.encode_utf16().chain(std::iter::once(0)))
        .chain(std::iter::once(0))
        .collect();
    let mut payload = vec![0u8; 20 + wide.len() * 2];
    payload[0..4].copy_from_slice(&20u32.to_le_bytes()); // DROPFILES.pFiles
    payload[16..20].copy_from_slice(&1u32.to_le_bytes()); // DROPFILES.fWide = TRUE
    for (i, unit) in wide.iter().enumerate() {
        let offset = 20 + i * 2;
        payload[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
    }
    Ok(payload)
}

/// Diagnóstico independente do logger do aplicativo (Release normalmente
/// mantém `RAYCLIP_LOG` desligado). Não grava bytes da imagem, só metadados OLE.
#[cfg(windows)]
pub fn drag_diagnostic(message: &str) {
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("rayclip-drag.log"))
    {
        let _ = writeln!(file, "{message}");
    }
}

/// Texto no formato do "Copiar como caminho" do Windows: cada caminho entre
/// aspas, um por linha (`\r\n`).
fn caminhos_como_texto(paths: &[&str]) -> String {
    if paths.len() > 1 {
        paths
            .iter()
            .map(|p| format!("\"{p}\""))
            .collect::<Vec<_>>()
            .join("\r\n")
    } else {
        format!("\"{}\"", paths.first().copied().unwrap_or(""))
    }
}

/// Arrasta arquivos/pastas pelo OLE publicando `CF_HDROP` **e**
/// `CF_UNICODETEXT` (os caminhos entre aspas). O texto extra é o que permite
/// soltar em terminais/consoles e campos de texto, que recusam `CF_HDROP`.
#[cfg(windows)]
pub fn drag_paths(paths: &[&str]) -> Result<DragImageOutcome, String> {
    use std::mem::ManuallyDrop;
    use windows::core::{implement, HRESULT};
    use windows::Win32::Foundation::{
        BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
    };
    use windows::Win32::System::Com::{
        IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, DROPEFFECT,
        DROPEFFECT_COPY,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::SHCreateDataObject;

    #[implement(IDropSource)]
    struct PathsDropSource;
    impl IDropSource_Impl for PathsDropSource {
        fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
            if escape.as_bool() {
                DRAGDROP_S_CANCEL
            } else if (keys & MK_LBUTTON) == MODIFIERKEYS_FLAGS(0) {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }
        fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }
    struct OleGuard;
    impl Drop for OleGuard {
        fn drop(&mut self) {
            unsafe { OleUninitialize() };
        }
    }

    if paths.is_empty() {
        return Err("nenhum caminho para arrastar".into());
    }
    let hdrop = hdrop_payload(paths)?;
    let texto_clip = caminhos_como_texto(paths);
    let texto_utf16: Vec<u16> = texto_clip
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let texto_bytes: Vec<u8> = texto_utf16.iter().flat_map(|u| u.to_le_bytes()).collect();

    unsafe {
        OleInitialize(None).map_err(|e| format!("OLE initialize: {e}"))?;
        let _ole = OleGuard;
        drag_diagnostic(&format!(
            "begin paths={} all_exist={}",
            paths.len(),
            paths.iter().all(|p| std::path::Path::new(p).is_file())
        ));
        let data: IDataObject = SHCreateDataObject(None, None, None::<&IDataObject>)
            .map_err(|e| format!("OLE data object: {e}"))?;
        for (format_id, payload) in [
            (15u16, hdrop.as_slice()),       // CF_HDROP
            (13u16, texto_bytes.as_slice()), // CF_UNICODETEXT
        ] {
            let memory = GlobalAlloc(GMEM_MOVEABLE, payload.len())
                .map_err(|e| format!("path format allocation: {e}"))?;
            let target = GlobalLock(memory);
            if target.is_null() {
                let _ = windows::Win32::Foundation::GlobalFree(memory);
                return Err("path format lock failed".into());
            }
            std::ptr::copy_nonoverlapping(payload.as_ptr(), target.cast::<u8>(), payload.len());
            let _ = GlobalUnlock(memory);
            let fmt = FORMATETC {
                cfFormat: format_id,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let medium = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: memory },
                pUnkForRelease: ManuallyDrop::new(None),
            };
            if let Err(e) = data.SetData(&fmt, &medium, true) {
                let _ = windows::Win32::Foundation::GlobalFree(memory);
                drag_diagnostic(&format!("SetData format={format_id} failed: {e}"));
                return Err(format!("publish path format {format_id}: {e}"));
            }
            let query = data.QueryGetData(&fmt);
            drag_diagnostic(&format!("format={} QueryGetData=0x{:08X}", format_id, query.0 as u32));
        }
        let source: IDropSource = PathsDropSource.into();
        let mut effect = DROPEFFECT::default();
        let result = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        drag_diagnostic(&format!(
            "DoDragDrop paths hr=0x{:08X} effect=0x{:08X} dropped={} cancelled={}",
            result.0 as u32,
            effect.0,
            result == DRAGDROP_S_DROP,
            result == DRAGDROP_S_CANCEL
        ));
        if result == DRAGDROP_S_DROP && effect.0 != 0 {
            Ok(DragImageOutcome::Accepted)
        } else if result == DRAGDROP_S_DROP {
            Ok(DragImageOutcome::DroppedWithoutEffect)
        } else if result == DRAGDROP_S_CANCEL {
            Ok(DragImageOutcome::Cancelled)
        } else {
            result
                .ok()
                .map(|_| DragImageOutcome::Cancelled)
                .map_err(|e| format!("DoDragDrop paths: {e}"))
        }
    }
}

/// Arrasta imagem pelo OLE oferecendo simultaneamente um arquivo (`CF_HDROP`)
/// e os formatos de pixels (`CF_DIB`, `CF_DIBV5`, PNG). Alguns alvos, incluindo
/// versões do Paint, preferem receber um arquivo para abrir; outros pedem os
/// pixels diretamente. O IDataObject deve permitir ambos os contratos.
#[cfg(windows)]
pub enum DragImageOutcome {
    Accepted,
    Cancelled,
    DroppedWithoutEffect,
}

#[cfg(windows)]
pub fn drag_image(bytes: &[u8], file_path: &str) -> Result<DragImageOutcome, String> {
    drag_images(&[(bytes, file_path)])
}

/// Arrasta várias imagens como uma seleção: `CF_HDROP` contém todos os
/// arquivos e os formatos de pixels representam a primeira imagem para alvos
/// que preferem receber bitmap diretamente.
#[cfg(windows)]
pub fn drag_images(items: &[(&[u8], &str)]) -> Result<DragImageOutcome, String> {
    use std::mem::ManuallyDrop;
    use windows::core::{implement, HRESULT};
    use windows::Win32::Foundation::{
        BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
    };
    use windows::Win32::System::Com::{
        IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, DROPEFFECT,
        DROPEFFECT_COPY,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::SHCreateDataObject;

    #[implement(IDropSource)]
    struct ImageDropSource;
    impl IDropSource_Impl for ImageDropSource {
        fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
            if escape.as_bool() {
                DRAGDROP_S_CANCEL
            } else if (keys & MK_LBUTTON) == MODIFIERKEYS_FLAGS(0) {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }
        fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }
    struct OleGuard;
    impl Drop for OleGuard {
        fn drop(&mut self) {
            unsafe { OleUninitialize() };
        }
    }

    let (bytes, _) = items
        .first()
        .copied()
        .ok_or_else(|| "nenhuma imagem para arrastar".to_string())?;
    if items
        .iter()
        .any(|(image, _)| image.is_empty() || image.len() > 64 * 1024 * 1024)
    {
        return Err("imagem inválida ou grande demais para arrastar".into());
    }
    let paths: Vec<&str> = items.iter().map(|(_, path)| *path).collect();
    let hdrop = hdrop_payload(&paths)?;
    // Também publica os caminhos como texto (CF_UNICODETEXT): terminais e
    // campos de texto recusam CF_HDROP e mostram o cursor de bloqueado.
    let texto_clip = caminhos_como_texto(&paths);
    let texto_utf16: Vec<u16> = texto_clip
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let texto_bytes: Vec<u8> = texto_utf16.iter().flat_map(|u| u.to_le_bytes()).collect();
    let decoded = image::load_from_memory(bytes).map_err(|e| format!("decode image: {e}"))?;
    let (w, h) = image::GenericImageView::dimensions(&decoded);
    if w == 0 || h == 0 || (w as u64) * (h as u64) > 9_000_000 {
        return Err("dimensões da imagem excedem o limite seguro".into());
    }
    let rgba = decoded.to_rgba8();
    let mut png = Vec::new();
    decoded
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("encode PNG drag format: {e}"))?;
    let mut dib = Vec::with_capacity(40 + rgba.len());
    let mut header = [0u8; 40];
    header[0..4].copy_from_slice(&40u32.to_le_bytes());
    header[4..8].copy_from_slice(&(w as i32).to_le_bytes());
    header[8..12].copy_from_slice(&(h as i32).to_le_bytes());
    header[12..14].copy_from_slice(&1u16.to_le_bytes());
    header[14..16].copy_from_slice(&32u16.to_le_bytes());
    header[16..20].copy_from_slice(&0u32.to_le_bytes()); // BI_RGB
    header[20..24].copy_from_slice(&(rgba.len() as u32).to_le_bytes());
    dib.extend_from_slice(&header);
    for row in rgba.rows().rev() {
        for px in row {
            dib.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }

    unsafe {
        OleInitialize(None).map_err(|e| format!("OLE initialize: {e}"))?;
        let _ole = OleGuard;
        drag_diagnostic(&format!(
            "begin bytes={} dimensions={}x{} all_paths_exist={} path_count={}",
            bytes.len(),
            w,
            h,
            paths
                .iter()
                .all(|path| std::path::Path::new(path).is_file()),
            paths.len()
        ));
        let data: IDataObject = SHCreateDataObject(None, None, None::<&IDataObject>)
            .map_err(|e| format!("OLE data object: {e}"))?;
        let png_name: Vec<u16> = "PNG".encode_utf16().chain(std::iter::once(0)).collect();
        let png_format = windows::Win32::System::DataExchange::RegisterClipboardFormatW(
            windows::core::PCWSTR(png_name.as_ptr()),
        );
        let mut dibv5 = Vec::with_capacity(124 + rgba.len());
        let mut v5 = [0u8; 124];
        v5[0..4].copy_from_slice(&124u32.to_le_bytes());
        v5[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        v5[8..12].copy_from_slice(&(h as i32).to_le_bytes());
        v5[12..14].copy_from_slice(&1u16.to_le_bytes());
        v5[14..16].copy_from_slice(&32u16.to_le_bytes());
        v5[16..20].copy_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
        v5[20..24].copy_from_slice(&(rgba.len() as u32).to_le_bytes());
        v5[40..44].copy_from_slice(&0x00FF0000u32.to_le_bytes());
        v5[44..48].copy_from_slice(&0x0000FF00u32.to_le_bytes());
        v5[48..52].copy_from_slice(&0x000000FFu32.to_le_bytes());
        v5[52..56].copy_from_slice(&0xFF000000u32.to_le_bytes());
        v5[56..60].copy_from_slice(&0x73524742u32.to_le_bytes());
        dibv5.extend_from_slice(&v5);
        dibv5.extend_from_slice(&dib[40..]);
        for (format_id, payload) in [
            (15u16, hdrop.as_slice()), // CF_HDROP: caminho do arquivo
            (13u16, texto_bytes.as_slice()), // CF_UNICODETEXT: caminhos entre aspas
            (8u16, dib.as_slice()),
            (17u16, dibv5.as_slice()),
            (png_format as u16, png.as_slice()),
        ] {
            if format_id == 0 {
                continue;
            }
            let memory = GlobalAlloc(GMEM_MOVEABLE, payload.len())
                .map_err(|e| format!("image format allocation: {e}"))?;
            let target = GlobalLock(memory);
            if target.is_null() {
                let _ = windows::Win32::Foundation::GlobalFree(memory);
                return Err("image format lock failed".into());
            }
            std::ptr::copy_nonoverlapping(payload.as_ptr(), target.cast::<u8>(), payload.len());
            let _ = GlobalUnlock(memory);
            let fmt = FORMATETC {
                cfFormat: format_id,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let medium = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: memory },
                pUnkForRelease: ManuallyDrop::new(None),
            };
            if let Err(e) = data.SetData(&fmt, &medium, true) {
                let _ = windows::Win32::Foundation::GlobalFree(memory);
                drag_diagnostic(&format!("SetData format={format_id} failed: {e}"));
                return Err(format!("publish image format {format_id}: {e}"));
            }
            let query = data.QueryGetData(&fmt);
            drag_diagnostic(&format!(
                "format={} QueryGetData=0x{:08X}",
                format_id, query.0 as u32
            ));
        }
        let source: IDropSource = ImageDropSource.into();
        let mut effect = DROPEFFECT::default();
        let result = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        drag_diagnostic(&format!(
            "DoDragDrop hr=0x{:08X} effect=0x{:08X} dropped={} cancelled={}",
            result.0 as u32,
            effect.0,
            result == DRAGDROP_S_DROP,
            result == DRAGDROP_S_CANCEL
        ));
        if result == DRAGDROP_S_DROP && effect.0 != 0 {
            Ok(DragImageOutcome::Accepted)
        } else if result == DRAGDROP_S_DROP {
            Ok(DragImageOutcome::DroppedWithoutEffect)
        } else if result == DRAGDROP_S_CANCEL {
            Ok(DragImageOutcome::Cancelled)
        } else {
            result
                .ok()
                .map(|_| DragImageOutcome::Cancelled)
                .map_err(|e| format!("DoDragDrop image: {e}"))
        }
    }
}

#[cfg(not(windows))]
pub fn drag_text(_text: &str) -> Result<bool, String> {
    Err("arrasto OLE textual disponível somente no Windows".into())
}

#[cfg(not(windows))]
pub enum DragImageOutcome {
    Accepted,
    Cancelled,
    DroppedWithoutEffect,
}

#[cfg(not(windows))]
pub fn drag_image(_bytes: &[u8], _file_path: &str) -> Result<DragImageOutcome, String> {
    Err("arrasto OLE de imagem disponível somente no Windows".into())
}

#[cfg(not(windows))]
pub fn drag_images(_items: &[(&[u8], &str)]) -> Result<DragImageOutcome, String> {
    Err("arrasto OLE de imagem disponível somente no Windows".into())
}

#[cfg(test)]
mod tests {
    use super::hdrop_payload;

    #[test]
    fn hdrop_usa_caminho_unicode_e_lista_duplamente_terminada() {
        // Caminho sintético Unicode: o teste não depende do nome de usuário
        // nem de uma pasta que exista na máquina onde a suíte roda.
        let path = r"C:\Users\Usuário\Pictures\foto.png";
        let payload = hdrop_payload(&[path]).unwrap();
        assert_eq!(u32::from_le_bytes(payload[0..4].try_into().unwrap()), 20);
        assert_eq!(u32::from_le_bytes(payload[16..20].try_into().unwrap()), 1);
        let units: Vec<u16> = payload[20..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let end = units.iter().position(|unit| *unit == 0).unwrap();
        assert_eq!(String::from_utf16(&units[..end]).unwrap(), path);
        assert_eq!(&units[end..], &[0, 0]);
    }

    #[test]
    fn hdrop_recusa_caminho_vazio_ou_com_nul() {
        assert!(hdrop_payload(&[]).is_err());
        assert!(hdrop_payload(&[""]).is_err());
        assert!(hdrop_payload(&["C:\\foto\0.png"]).is_err());
    }

    #[test]
    fn hdrop_preserva_varios_caminhos_na_mesma_lista() {
        let paths = [r"C:\Imagens\um.png", r"D:\Fotos\dois.jpg"];
        let payload = hdrop_payload(&paths).unwrap();
        let units: Vec<u16> = payload[20..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let split: Vec<&[u16]> = units.split(|unit| *unit == 0).collect();
        assert_eq!(String::from_utf16(split[0]).unwrap(), paths[0]);
        assert_eq!(String::from_utf16(split[1]).unwrap(), paths[1]);
        assert!(split[2].is_empty());
    }
}
