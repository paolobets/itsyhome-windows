//! La shell di Windows: mettere nel Cestino e riprendere da lì.
//!
//! Pagine ufficiali, lette il 30 e 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/…):
//! - `IFileOperation` (nn-shobjidl_core-ifileoperation): «can only be applied in a single-threaded apartment».
//! - `SetOperationFlags` (nf-shobjidl_core-ifileoperation-setoperationflags): `FOFX_RECYCLEONDELETE`, da Windows 8, «send it
//!   to the Recycle Bin rather than permanently deleting it»; `FOFX_EARLYFAILURE` con `FOF_NOERRORUI` ferma tutto al primo
//!   errore; `FOF_NOCONFIRMATION` «respond with Yes to All for any dialog box»: anche a «eliminare per sempre?», ed è per
//!   questo che servono `cestino::posto` e il veto qui sotto; `FOF_NO_CONNECTED_ELEMENTS` «only move the specified files»:
//!   senza, una pagina `.html` si porterebbe dietro la sua cartella; `FOF_RENAMEONCOLLISION` dà un altro nome se quello
//!   c'è già, invece di coprirlo.
//! - `PreDeleteItem` (nf-shobjidl_core-ifileoperationprogresssink-predeleteitem): con un errore «the delete operation and all
//!   subsequent operations […] are canceled».
//! - `TRANSFER_SOURCE_FLAGS` (ne-shobjidl_core-_transfer_source_flags): `TSF_DELETE_RECYCLE_IF_POSSIBLE`, «recycle on file
//!   delete, if possible»; `TSF_OVERWRITE_EXIST`. **Che il primo manchi quando il file verrebbe eliminato non è scritto**:
//!   lo provano solo le prove «GIRA».
//! - `PostDeleteItem` (nf-shobjidl_core-ifileoperationprogresssink-postdeleteitem): `psiNewlyCreated` è l'elemento nel
//!   Cestino; «if the item was fully deleted, this value is NULL».
//! - `MoveItem` (nf-shobjidl_core-ifileoperation-moveitem) e `PostMoveItem`: il nome dato «might not be the name that you
//!   asked for, given collisions and other naming rules».
//! - `PerformOperations` (nf-shobjidl_core-ifileoperation-performoperations): può riuscire anche se si è annullato tutto,
//!   quindi conta ciò che ha visto chi ascolta.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use disco::sistema;
use disco_protocollo::azioni::Motivo;
use windows::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, E_ABORT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
    COPYENGINE_E_RECYCLE_BIN_NOT_FOUND, COPYENGINE_E_RECYCLE_FORCE_NUKE, COPYENGINE_E_RECYCLE_PATH_TOO_LONG, COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
    COPYENGINE_E_RECYCLE_UNKNOWN_ERROR, COPYENGINE_E_SHARING_VIOLATION_DEST, COPYENGINE_E_SHARING_VIOLATION_SRC, FILEOPERATION_FLAGS,
    FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_NO_CONNECTED_ELEMENTS, FOF_RENAMEONCOLLISION, FOF_SILENT,
    SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE, TSF_OVERWRITE_EXIST,
};
use windows_core::{implement, Ref, Result as Com, HRESULT, HSTRING, PCWSTR};

use crate::controlli::filo;

/// Ciò che si chiede alla shell: nelle prove è finta. Tutte e due danno il posto dove il file è finito; chi chiama
/// controlla.
pub(crate) trait Shell {
    fn cestina(&self, p: &Path) -> Result<PathBuf, Motivo>;
    fn rimetti(&self, da: &Path, a: &Path) -> Result<PathBuf, Motivo>;
}

pub(crate) struct ShellVera;

impl Shell for ShellVera {
    fn cestina(&self, p: &Path) -> Result<PathBuf, Motivo> {
        let opzioni = FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NO_CONNECTED_ELEMENTS;
        // SAFETY: oggetti COM vivi per tutta la chiamata, sul thread che li ha creati.
        esegui(p, opzioni, Mossa::Cestina, |op, chi, ascolta| unsafe { op.DeleteItem(chi, ascolta) })
    }

    fn rimetti(&self, da: &Path, a: &Path) -> Result<PathBuf, Motivo> {
        let (Some(cartella), Some(nome)) = (a.parent(), a.file_name()) else { return Err(Motivo::NonRiuscito) };
        let opzioni = FOFX_EARLYFAILURE | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NO_CONNECTED_ELEMENTS | FOF_RENAMEONCOLLISION;
        esegui(da, opzioni, Mossa::Rimetti, |op, chi, ascolta| {
            let cartella = elemento(cartella)?;
            // SAFETY: come sopra; il nome finisce con uno zero e la shell se lo copia.
            unsafe { op.MoveItem(chi, &cartella, &HSTRING::from(nome), ascolta) }
        })
    }
}

/// COM su questo thread, finché serve.
struct Appartamento;

impl Appartamento {
    fn entra() -> Com<Self> {
        // SAFETY: nessun puntatore; ogni entrata riuscita ha la sua uscita in `drop`.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().map(|()| Self)
    }
}

impl Drop for Appartamento {
    fn drop(&mut self) {
        // SAFETY: chi esiste è entrato.
        unsafe { CoUninitialize() }
    }
}

fn elemento(p: &Path) -> Com<IShellItem> {
    // SAFETY: il testo finisce con uno zero.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(p), None) }
}

fn posto_di(e: &IShellItem) -> Option<PathBuf> {
    // SAFETY: il testo dato da Windows finisce con uno zero; si copia e poi si libera, una volta sola.
    unsafe {
        let testo = e.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let copia = testo.to_hstring();
        CoTaskMemFree(Some(testo.0 as _));
        Some(PathBuf::from(copia.to_os_string()))
    }
}

/// Un'operazione su un file solo. Dice ciò che ha visto chi ascolta, non ciò che la shell risponde.
fn esegui(
    p: &Path,
    opzioni: FILEOPERATION_FLAGS,
    mossa: Mossa,
    dichiara: impl FnOnce(&IFileOperation, &IShellItem, &IFileOperationProgressSink) -> Com<()>,
) -> Result<PathBuf, Motivo> {
    let identita = filo(p).ok().and_then(|f| sistema::identita(&f)).ok_or(Motivo::NonRiuscito)?;
    // Prima degli oggetti COM: si lascia per ultimo.
    let _com = Appartamento::entra().map_err(|e| motivo_di(e.code()))?;
    let visto = Rc::new(Cell::new(None));
    let ascolta: IFileOperationProgressSink = Ascolta { mossa, atteso: p.to_path_buf(), identita, visto: visto.clone() }.into();
    // SAFETY: oggetti COM usati solo su questo thread, dentro il suo appartamento.
    let esito = (|| unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(opzioni)?;
        dichiara(&op, &elemento(p)?, &ascolta)?;
        op.PerformOperations()
    })();
    visto.take().unwrap_or(Err(esito.err().map_or(Motivo::NonRiuscito, |e| motivo_di(e.code()))))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mossa {
    Cestina,
    Rimetti,
}

/// Il veto e il racconto dell'operazione.
#[implement(IFileOperationProgressSink)]
struct Ascolta {
    mossa: Mossa,
    atteso: PathBuf,
    identita: (u64, u64),
    visto: Rc<Cell<Option<Result<PathBuf, Motivo>>>>,
}

impl Ascolta {
    /// Ferma tutto, e resta il motivo.
    fn veto(&self, m: Motivo) -> Com<()> {
        self.visto.set(Some(Err(m)));
        Err(E_ABORT.into())
    }

    /// Prima che la shell tocchi un elemento: dev'essere la mossa chiesta, e proprio il file controllato.
    fn prima(&self, mossa: Mossa, chi: Ref<'_, IShellItem>) -> Com<()> {
        let lui = chi.as_ref().and_then(posto_di).is_some_and(|p| p == self.atteso) && filo(&self.atteso).ok().and_then(|f| sistema::identita(&f)) == Some(self.identita);
        if mossa == self.mossa && lui { Ok(()) } else { self.veto(Motivo::NonRiuscito) }
    }

    fn dopo(&self, esito: HRESULT, nuovo: Ref<'_, IShellItem>, se_manca: Motivo) -> Com<()> {
        self.visto.set(Some(match esito.ok() {
            Err(e) => Err(motivo_di(e.code())),
            Ok(()) => nuovo.as_ref().and_then(posto_di).ok_or(se_manca),
        }));
        Ok(())
    }
}

/// Se la shell può mettere nel Cestino: con `if possible`, senza questo segno eliminerebbe.
fn nel_cestino_se_si_puo(flag: u32) -> bool {
    flag & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Ascolta_Impl {
    fn StartOperations(&self) -> Com<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Com<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Com<()> {
        self.veto(Motivo::NonRiuscito)
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Com<()> {
        Ok(())
    }
    fn PreMoveItem(&self, flag: u32, chi: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Com<()> {
        if flag & TSF_OVERWRITE_EXIST.0 as u32 != 0 {
            return self.veto(Motivo::EsisteGia);
        }
        self.prima(Mossa::Rimetti, chi)
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, esito: HRESULT, nuovo: Ref<IShellItem>) -> Com<()> {
        self.dopo(esito, nuovo, Motivo::NonRiuscito)
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Com<()> {
        self.veto(Motivo::NonRiuscito)
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Com<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flag: u32, chi: Ref<IShellItem>) -> Com<()> {
        if !nel_cestino_se_si_puo(flag) {
            return self.veto(Motivo::SenzaCestino);
        }
        self.prima(Mossa::Cestina, chi)
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, esito: HRESULT, nuovo: Ref<IShellItem>) -> Com<()> {
        self.dopo(esito, nuovo, Motivo::EliminatoPerSempre)
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Com<()> {
        self.veto(Motivo::NonRiuscito)
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Com<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Com<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Com<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Com<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Com<()> {
        Ok(())
    }
}

fn motivo_di(e: HRESULT) -> Motivo {
    if [ERROR_SHARING_VIOLATION.to_hresult(), ERROR_LOCK_VIOLATION.to_hresult(), COPYENGINE_E_SHARING_VIOLATION_SRC, COPYENGINE_E_SHARING_VIOLATION_DEST].contains(&e) {
        return Motivo::InUso;
    }
    let cestino = [
        COPYENGINE_E_RECYCLE_BIN_NOT_FOUND,
        COPYENGINE_E_RECYCLE_FORCE_NUKE,
        COPYENGINE_E_RECYCLE_PATH_TOO_LONG,
        COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
        COPYENGINE_E_RECYCLE_UNKNOWN_ERROR,
    ];
    if cestino.contains(&e) { Motivo::SenzaCestino } else { Motivo::NonRiuscito }
}
