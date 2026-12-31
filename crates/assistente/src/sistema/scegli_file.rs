//! La scelta di un file (H3, Task 4, D7: quello del client di Google) o di una cartella (I2, Task 9: Impostazioni › Disco) con la
//! finestra di Windows. `IFileOpenDialog` blocca chi lo mostra e vuole COM a thread singolo: sta su un thread suo,
//! e il ponte lo vede solo come [`ScegliFile`], così i test non aprono nessuna finestra.
//!
//! La finestra non ha una madre (`Show(None)`), quindi può aprirsi dietro le Impostazioni. Con una madre
//! di un altro thread Windows unisce le code dei messaggi dei due thread: una cartella di rete che non
//! risponde, aperta qui, fermerebbe anche tutta isola.
//!
//! Fonti, lette il 26/12/2026:
//! - https://learn.microsoft.com/windows/win32/shell/common-file-dialog: `CoCreateInstance` di
//!   `FileOpenDialog`, opzioni, filtri, `Show`, `GetResult`;
//! - https://learn.microsoft.com/windows/win32/api/shobjidl_core/ne-shobjidl_core-_fileopendialogoptions, riletta il
//!   31/12/2026: `FOS_PICKFOLDERS` «Present an Open dialog that offers a choice of folders rather than files»;
//!   `FOS_FORCEFILESYSTEM`: solo ciò che ha un percorso nel file system.

use std::path::PathBuf;

/// Mostra la scelta e richiama, sul thread della scelta (dove si può leggere il file), col
/// file scelto; `None` se si annulla o se la finestra non si apre.
pub type ScegliFile = dyn Fn(Box<dyn FnOnce(Option<PathBuf>) + Send>);

/// La finestra vera. Se il thread non nasce, `fatto` si butta senza chiamarlo.
#[cfg(windows)]
pub fn scegli_json(fatto: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
    let _ = std::thread::Builder::new().name("scegli-file".into()).spawn(move || fatto(chiedi(false)));
}

/// Lo stesso, per una cartella.
#[cfg(windows)]
pub fn scegli_cartella(fatto: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
    let _ = std::thread::Builder::new().name("scegli-cartella".into()).spawn(move || fatto(chiedi(true)));
}

#[cfg(windows)]
fn chiedi(cartella: bool) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    // SAFETY: il thread è appena nato ed è solo nostro; ogni inizializzazione riuscita si bilancia qui
    // sotto, quando gli oggetti COM di `dialogo` sono già stati rilasciati.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().ok()?;
    let scelto = dialogo(cartella).ok();
    // SAFETY: bilancia il `CoInitializeEx` riuscito qui sopra, sullo stesso thread.
    unsafe { CoUninitialize() };
    scelto
}

/// Un errore vale come «annullato»: «Annulla» stesso arriva come errore di `Show`.
#[cfg(windows)]
fn dialogo(cartella: bool) -> windows::core::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::core::w;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    let filtri = [COMDLG_FILTERSPEC { pszName: w!("File JSON"), pszSpec: w!("*.json") }];
    // SAFETY: COM è inizializzato su questo thread (`chiedi`). Le stringhe sono costanti e il filtro vive
    // fino al ritorno di `SetFileTypes`, che lo copia. `percorso` è una stringa di Windows terminata da
    // zero e nostra: si copia prima di liberarla, una volta sola.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let opzioni = d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT;
        if cartella {
            d.SetTitle(w!("Scegli una cartella"))?;
            d.SetOptions(opzioni | FOS_PICKFOLDERS)?;
        } else {
            d.SetTitle(w!("Scegli il file del client"))?;
            d.SetFileTypes(&filtri)?;
            d.SetOptions(opzioni | FOS_FILEMUSTEXIST)?;
        }
        d.Show(None)?;
        let percorso = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let scelto = PathBuf::from(std::ffi::OsString::from_wide(percorso.as_wide()));
        CoTaskMemFree(Some(percorso.as_ptr().cast()));
        Ok(scelto)
    }
}
