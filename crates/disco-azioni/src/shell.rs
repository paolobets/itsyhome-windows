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
//! - `ReplaceFileW` (../winbase/nf-winbase-replacefilew), il modo in cui molti programmi salvano: apre il file da sostituire
//!   condividendo tutto, e «the resulting file has the same file ID as the replacement file». Con lo stesso nome c'è allora
//!   un altro file, mai controllato: lo riconosce [`giudica`].
//! - `MoveItem` (nf-shobjidl_core-ifileoperation-moveitem) e `PostMoveItem`: il nome dato «might not be the name that you
//!   asked for, given collisions and other naming rules».
//! - `PerformOperations` (nf-shobjidl_core-ifileoperation-performoperations): può riuscire anche se si è annullato tutto,
//!   quindi conta ciò che ha visto chi ascolta.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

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
    fn cestina(&self, p: &Path, atteso: &Atteso) -> Result<PathBuf, Fallita>;
    fn rimetti(&self, da: &Path, a: &Path, atteso: &Atteso) -> Result<PathBuf, Fallita>;
}

/// Il file controllato, come dev'essere ancora quando la shell sta per toccarlo. La shell lavora per percorso, e con quel
/// nome può esserci ormai un altro file: per questo arriva da chi ha controllato, e non si rilegge mai dal percorso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Atteso {
    pub identita: (u64, u64),
    pub byte: u64,
    pub modificato: SystemTime,
}

impl Atteso {
    /// Ciò che c'è adesso con quel nome. `None` = non si sa.
    pub fn adesso(p: &Path) -> Option<Self> {
        let f = filo(p).ok()?;
        let m = f.metadata().ok()?;
        Some(Self { identita: sistema::identita(&f)?, byte: m.len(), modificato: m.modified().ok()? })
    }
}

/// Perché la shell non ha fatto la mossa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fallita {
    pub motivo: Motivo,
    /// L'abbiamo fermata noi: non si riprova.
    pub veto: bool,
}

impl From<Motivo> for Fallita {
    fn from(motivo: Motivo) -> Self {
        Self { motivo, veto: false }
    }
}

pub(crate) struct ShellVera;

impl Shell for ShellVera {
    fn cestina(&self, p: &Path, atteso: &Atteso) -> Result<PathBuf, Fallita> {
        let opzioni = FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NO_CONNECTED_ELEMENTS;
        // SAFETY: oggetti COM vivi per tutta la chiamata, sul thread che li ha creati.
        esegui(p, atteso, opzioni, Mossa::Cestina, |op, chi, ascolta| unsafe { op.DeleteItem(chi, ascolta) })
    }

    fn rimetti(&self, da: &Path, a: &Path, atteso: &Atteso) -> Result<PathBuf, Fallita> {
        let (Some(cartella), Some(nome)) = (a.parent(), a.file_name()) else { return Err(Motivo::NonRiuscito.into()) };
        let opzioni = FOFX_EARLYFAILURE | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NO_CONNECTED_ELEMENTS | FOF_RENAMEONCOLLISION;
        esegui(da, atteso, opzioni, Mossa::Rimetti, |op, chi, ascolta| {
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
    atteso: &Atteso,
    opzioni: FILEOPERATION_FLAGS,
    mossa: Mossa,
    dichiara: impl FnOnce(&IFileOperation, &IShellItem, &IFileOperationProgressSink) -> Com<()>,
) -> Result<PathBuf, Fallita> {
    // Prima degli oggetti COM: si lascia per ultimo.
    let _com = Appartamento::entra().map_err(|e| motivo_di(e.code()))?;
    let racconto = Rc::new(Racconto::default());
    let ascolta: IFileOperationProgressSink = Ascolta { mossa, percorso: p.to_path_buf(), atteso: *atteso, racconto: racconto.clone() }.into();
    // SAFETY: oggetti COM usati solo su questo thread, dentro il suo appartamento.
    let esito = (|| unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(opzioni)?;
        dichiara(&op, &elemento(p)?, &ascolta)?;
        op.PerformOperations()
    })();
    racconto.0.take().unwrap_or_else(|| Err(esito.err().map_or(Motivo::NonRiuscito, |e| motivo_di(e.code())).into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mossa {
    Cestina,
    Rimetti,
}

/// Il veto: la shell può toccare un elemento solo se è la mossa chiesta, se non elimina e non copre, e se al percorso
/// controllato c'è ancora il file controllato, uguale. `visto` è l'elemento della shell; `ce` ciò che c'è adesso.
pub(crate) fn giudica(
    (chiesta, vista): (Mossa, Mossa),
    flag: u32,
    (percorso, atteso): (&Path, &Atteso),
    (visto, ce): (Option<&Path>, Option<Atteso>),
) -> Result<(), Motivo> {
    if vista == Mossa::Cestina && flag & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
        return Err(Motivo::SenzaCestino);
    }
    if vista == Mossa::Rimetti && flag & TSF_OVERWRITE_EXIST.0 as u32 != 0 {
        return Err(Motivo::EsisteGia);
    }
    if vista != chiesta || visto != Some(percorso) {
        return Err(Motivo::NonRiuscito);
    }
    match ce {
        Some(ce) if ce == *atteso => Ok(()),
        Some(_) => Err(Motivo::Cambiato),
        None => Err(Motivo::NonRiuscito),
    }
}

/// Com'è andata, secondo chi ascolta. Dopo un veto non cambia più.
#[derive(Default)]
struct Racconto(RefCell<Option<Result<PathBuf, Fallita>>>);

impl Racconto {
    fn veto(&self, motivo: Motivo) {
        self.segna(Err(Fallita { motivo, veto: true }));
    }

    fn dopo(&self, esito: Result<PathBuf, Motivo>) {
        self.segna(esito.map_err(Fallita::from));
    }

    fn segna(&self, esito: Result<PathBuf, Fallita>) {
        let mut detto = self.0.borrow_mut();
        if !matches!(*detto, Some(Err(Fallita { veto: true, .. }))) {
            *detto = Some(esito);
        }
    }
}

/// Il veto e il racconto dell'operazione.
///
/// Non `Agile`: contiene un `Rc`, e COM lo deve chiamare solo sul thread che lo ha creato.
#[implement(IFileOperationProgressSink, Agile = false)]
struct Ascolta {
    mossa: Mossa,
    percorso: PathBuf,
    atteso: Atteso,
    racconto: Rc<Racconto>,
}

impl Ascolta {
    /// Ferma tutto, e resta il motivo.
    fn veto(&self, m: Motivo) -> Com<()> {
        self.racconto.veto(m);
        Err(E_ABORT.into())
    }

    /// Prima che la shell tocchi un elemento.
    fn prima(&self, mossa: Mossa, flag: u32, chi: Ref<'_, IShellItem>) -> Com<()> {
        let visto = chi.as_ref().and_then(posto_di);
        let ce = Atteso::adesso(&self.percorso);
        giudica((self.mossa, mossa), flag, (&self.percorso, &self.atteso), (visto.as_deref(), ce)).or_else(|m| self.veto(m))
    }

    fn dopo(&self, esito: HRESULT, nuovo: Ref<'_, IShellItem>, se_manca: Motivo) -> Com<()> {
        self.racconto.dopo(match esito.ok() {
            Err(e) => Err(motivo_di(e.code())),
            Ok(()) => nuovo.as_ref().and_then(posto_di).ok_or(se_manca),
        });
        Ok(())
    }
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
        self.prima(Mossa::Rimetti, flag, chi)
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
        self.prima(Mossa::Cestina, flag, chi)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const SI: u32 = TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32;
    const SOPRA: u32 = TSF_OVERWRITE_EXIST.0 as u32;

    #[test]
    fn veto() {
        use Mossa::{Cestina, Rimetti};
        let atteso = Atteso { identita: (1, 2), byte: 3, modificato: SystemTime::UNIX_EPOCH };
        let (p, altro) = (Path::new(r"C:\a\b"), Path::new(r"C:\a\c"));
        let con = |mosse, flag, visto, ce| giudica(mosse, flag, (p, &atteso), (visto, ce));
        for (mossa, flag) in [(Cestina, SI), (Rimetti, 0)] {
            let lui = (mossa, mossa);
            assert_eq!(con(lui, flag, Some(p), Some(atteso)), Ok(()));
            assert_eq!(con(lui, flag, Some(altro), Some(atteso)), Err(Motivo::NonRiuscito));
            assert_eq!(con(lui, flag, None, Some(atteso)), Err(Motivo::NonRiuscito));
            assert_eq!(con(lui, flag, Some(p), None), Err(Motivo::NonRiuscito));
            // Un altro file con lo stesso nome, o lo stesso file scritto.
            for ce in [
                Atteso { identita: (1, 3), ..atteso },
                Atteso { identita: (0, 2), ..atteso },
                Atteso { byte: 4, ..atteso },
                Atteso { modificato: atteso.modificato + Duration::from_nanos(100), ..atteso },
            ] {
                assert_eq!(con(lui, flag, Some(p), Some(ce)), Err(Motivo::Cambiato));
            }
        }
        assert_eq!(con((Cestina, Cestina), !SI, Some(p), Some(atteso)), Err(Motivo::SenzaCestino));
        assert_eq!(con((Rimetti, Rimetti), SOPRA, Some(p), Some(atteso)), Err(Motivo::EsisteGia));
        for mosse in [(Cestina, Rimetti), (Rimetti, Cestina)] {
            assert_eq!(con(mosse, SI, Some(p), Some(atteso)), Err(Motivo::NonRiuscito));
        }
    }

    /// Ciò che arriva dopo un veto non lo cambia, nemmeno un altro veto.
    #[test]
    fn il_veto_resta() {
        let r = Racconto::default();
        r.dopo(Err(Motivo::InUso));
        r.veto(Motivo::SenzaCestino);
        r.dopo(Err(Motivo::NonRiuscito));
        r.dopo(Ok("x".into()));
        r.veto(Motivo::NonRiuscito);
        assert_eq!(r.0.take(), Some(Err(Fallita { motivo: Motivo::SenzaCestino, veto: true })));
        r.dopo(Err(Motivo::InUso));
        r.dopo(Ok("x".into()));
        assert_eq!(r.0.take(), Some(Ok("x".into())));
    }
}
