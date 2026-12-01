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
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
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

#[cfg(not(windows))]
pub fn drag_text(_text: &str) -> Result<bool, String> {
    Err("arrasto OLE textual disponível somente no Windows".into())
}
