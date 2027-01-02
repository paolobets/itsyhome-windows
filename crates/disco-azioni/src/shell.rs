//! La shell di Windows: mettere nel Cestino e riprendere da lì.
//!
//! **Tre difese, perché una sola non basta.** Il veto che guarda soltanto `TSF_DELETE_RECYCLE_IF_POSSIBLE` lasciava passare un
//! file più grande della capienza del Cestino: quel segno c'è lo stesso, e la shell lo elimina per sempre (visto su GitHub
//! Actions con `MaxCapacity=1`). Quindi: `cestino::posto` prima di chiamare la shell; di nuovo `posto` dentro il veto, a ogni
//! chiamata; e l'avviso di Windows, `FOF_WANTNUKEWARNING`, se i nostri due controlli sbagliano.
//!
//! Pagine ufficiali, lette il 30 e 31/12/2026 e il 2/1/2027 (https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/…):
//! - `IFileOperation` (nn-shobjidl_core-ifileoperation): «can only be applied in a single-threaded apartment».
//! - `SetOperationFlags` (nf-shobjidl_core-ifileoperation-setoperationflags): `FOFX_RECYCLEONDELETE`, da Windows 8, «send it
//!   to the Recycle Bin rather than permanently deleting it»; `FOFX_EARLYFAILURE` con `FOF_NOERRORUI` ferma tutto al primo
//!   errore; `FOF_NOCONFIRMATION` «respond with Yes to All for any dialog box»: anche a «eliminare per sempre?»;
//!   `FOF_WANTNUKEWARNING` «send a warning if a file or folder is being destroyed during a delete operation rather than
//!   recycled. This flag partially overrides FOF_NOCONFIRMATION»: è una finestra, e la shell aspetta la risposta; `FOF_NO_CONNECTED_ELEMENTS` «only move the specified files»:
//!   senza, una pagina `.html` si porterebbe dietro la sua cartella; `FOF_RENAMEONCOLLISION` dà un altro nome se quello
//!   c'è già, invece di coprirlo.
//! - `PreDeleteItem` (nf-shobjidl_core-ifileoperationprogresssink-predeleteitem): con un errore «the delete operation and all
//!   subsequent operations […] are canceled».
//! - `TRANSFER_SOURCE_FLAGS` (ne-shobjidl_core-_transfer_source_flags): `TSF_DELETE_RECYCLE_IF_POSSIBLE`, «recycle on file
//!   delete, if possible»; `TSF_OVERWRITE_EXIST`. Se il Cestino è spento o non c'è il primo manca, e se è troppo piccolo
//!   **c'è lo stesso**: non è scritto in nessuna pagina, l'hanno mostrato le prove «GIRA».
//! - `PostDeleteItem` (nf-shobjidl_core-ifileoperationprogresssink-postdeleteitem): `psiNewlyCreated` è l'elemento nel
//!   Cestino; «if the item was fully deleted, this value is NULL».
//! - `ReplaceFileW` (../winbase/nf-winbase-replacefilew), il modo in cui molti programmi salvano: apre il file da sostituire
//!   condividendo tutto, e «the resulting file has the same file ID as the replacement file». Con lo stesso nome c'è allora
//!   un altro file, mai controllato: lo riconosce [`giudica`].
//! - `MoveItem` (nf-shobjidl_core-ifileoperation-moveitem) e `PostMoveItem`: il nome dato «might not be the name that you
//!   asked for, given collisions and other naming rules».
//! - `PerformOperations` (nf-shobjidl_core-ifileoperation-performoperations): «if the operation was canceled by the user, this
//!   method can still return a success code», quindi conta ciò che ha visto chi ascolta; se non ha visto niente lo dice
//!   `GetAnyOperationsAborted` (nf-shobjidl_core-ifileoperation-getanyoperationsaborted), «stopped either by user action or
//!   silently by the system».
//! - I codici `COPYENGINE_E_USER_CANCELLED` e `COPYENGINE_E_CANCELLED` stanno in `windows`, da `sherrors.h`: **una pagina che dica
//!   quale arriva col «No» non c'è**. Se fosse un altro si riproverebbe una volta, con gli stessi controlli e la stessa finestra.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use disco::sistema;
use disco_protocollo::azioni::Motivo;
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, E_ABORT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
    COPYENGINE_E_CANCELLED, COPYENGINE_E_RECYCLE_BIN_NOT_FOUND, COPYENGINE_E_RECYCLE_FORCE_NUKE, COPYENGINE_E_RECYCLE_PATH_TOO_LONG,
    COPYENGINE_E_RECYCLE_SIZE_TOO_BIG, COPYENGINE_E_RECYCLE_UNKNOWN_ERROR, COPYENGINE_E_SHARING_VIOLATION_DEST, COPYENGINE_E_SHARING_VIOLATION_SRC,
    COPYENGINE_E_USER_CANCELLED, COPYENGINE_S_USER_IGNORED, FILEOPERATION_FLAGS,
    FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_NO_CONNECTED_ELEMENTS, FOF_RENAMEONCOLLISION, FOF_SILENT, FOF_WANTNUKEWARNING,
    SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE, TSF_OVERWRITE_EXIST,
};
use windows_core::{implement, Ref, Result as Com, HRESULT, HSTRING, PCWSTR};

use crate::cestino;
use crate::controlli::filo;

/// Dove la shell dice che il file è finito, o perché no. Chi chiama controlla.
pub(crate) type Esito = Result<PathBuf, Fallita>;

/// L'esito di una chiamata che può non tornare mai: con una finestra aperta la shell aspetta la persona.
pub(crate) trait Risposta {
    /// Aspetta al più `quanto`. `Disconnected` = chi doveva rispondere non c'è più.
    fn entro(&self, quanto: Duration) -> Result<Esito, RecvTimeoutError>;
}

impl Risposta for Receiver<Esito> {
    fn entro(&self, quanto: Duration) -> Result<Esito, RecvTimeoutError> {
        self.recv_timeout(quanto)
    }
}

/// Ciò che si chiede alla shell: nelle prove è finta.
pub(crate) trait Shell {
    /// Comincia e torna subito.
    fn cestina(&self, p: &Path, atteso: &Atteso) -> Box<dyn Risposta>;
    fn rimetti(&self, da: &Path, a: &Path, atteso: &Atteso) -> Esito;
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

/// Se nel Cestino del disco di un file c'è posto per tanti byte.
type Posto = fn(&Path, u64) -> Result<(), Motivo>;

pub(crate) struct ShellVera {
    posto: Posto,
}

impl ShellVera {
    pub fn nuova() -> Self {
        Self { posto: cestino::posto_vero }
    }

    /// Con un controllo del Cestino finto nel veto: solo nelle prove.
    #[cfg(test)]
    pub fn con_posto(posto: Posto) -> Self {
        Self { posto }
    }
}

fn opzioni_per_cestinare() -> FILEOPERATION_FLAGS {
    FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NO_CONNECTED_ELEMENTS
}

impl Shell for ShellVera {
    /// Su un thread suo, che nessuno aspetta di unire: se la shell si ferma, chi chiama può ancora uscire.
    fn cestina(&self, p: &Path, atteso: &Atteso) -> Box<dyn Risposta> {
        let (manda, risposta) = mpsc::channel();
        let (p, atteso, posto) = (p.to_path_buf(), *atteso, self.posto);
        let lavoro = move || {
            // SAFETY: oggetti COM vivi per tutta la chiamata, sul thread che li ha creati.
            let esito = esegui(&p, &atteso, opzioni_per_cestinare(), Mossa::Cestina, posto, |op, chi, ascolta| unsafe { op.DeleteItem(chi, ascolta) });
            let _ = manda.send(esito);
        };
        // Se non parte, `manda` cade: chi aspetta lo sa subito.
        let _ = std::thread::Builder::new().name("cestino".into()).spawn(lavoro);
        Box::new(risposta)
    }

    fn rimetti(&self, da: &Path, a: &Path, atteso: &Atteso) -> Esito {
        let (Some(cartella), Some(nome)) = (a.parent(), a.file_name()) else { return Err(Motivo::NonRiuscito.into()) };
        let opzioni = FOFX_EARLYFAILURE | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NO_CONNECTED_ELEMENTS | FOF_RENAMEONCOLLISION;
        esegui(da, atteso, opzioni, Mossa::Rimetti, self.posto, |op, chi, ascolta| {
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
    posto: Posto,
    dichiara: impl FnOnce(&IFileOperation, &IShellItem, &IFileOperationProgressSink) -> Com<()>,
) -> Esito {
    // Prima degli oggetti COM: si lascia per ultimo.
    let _com = Appartamento::entra().map_err(|e| motivo_di(e.code()))?;
    let racconto = Rc::new(Racconto::default());
    let ascolta: IFileOperationProgressSink = Ascolta { mossa, percorso: p.to_path_buf(), atteso: *atteso, posto, racconto: racconto.clone() }.into();
    // SAFETY: oggetti COM usati solo su questo thread, dentro il suo appartamento.
    let esito = (|| unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(opzioni)?;
        dichiara(&op, &elemento(p)?, &ascolta)?;
        op.PerformOperations()?;
        Ok(op.GetAnyOperationsAborted().is_ok_and(|b| b.as_bool()))
    })();
    #[cfg(test)]
    di_il_codice("operazione", esito.as_ref().map_or_else(|e: &windows_core::Error| e.code(), |_| HRESULT(0)), *esito.as_ref().unwrap_or(&false));
    racconto.0.take().unwrap_or_else(|| Err(senza_racconto(mossa, esito.map_err(|e: windows_core::Error| e.code())).into()))
}

#[cfg(test)]
pub(crate) const CODICE: &str = "CODICE DELLA SHELL";

/// Che cosa ha risposto la shell vera, per capire quale codice dà un «No». Solo nelle prove, e sono solo numeri.
#[cfg(test)]
fn di_il_codice(di_che_cosa: &str, codice: HRESULT, annullata: bool) {
    use std::io::Write;
    let _ = std::io::stderr().write_all(format!("\n{CODICE} ({di_che_cosa}): {:#010x}, annullata: {annullata}\n", codice.0).as_bytes());
}

/// Perché non è successo niente, se chi ascolta non ha visto la fine. `Ok(true)` = riuscita, ma annullata.
fn senza_racconto(mossa: Mossa, esito: Result<bool, HRESULT>) -> Motivo {
    match esito {
        Ok(true) if mossa == Mossa::Cestina => Motivo::SenzaRisposta,
        Ok(_) => Motivo::NonRiuscito,
        Err(e) if mossa == Mossa::Cestina && annullata(e) => Motivo::SenzaRisposta,
        Err(e) => motivo_di(e),
    }
}

/// La persona ha detto di no alla finestra, o l'ha chiusa. Di quale codice arrivi non c'è scritto: questi sono quelli che lo
/// dicono. Un nostro veto è già segnato, e non passa di qui.
fn annullata(e: HRESULT) -> bool {
    [COPYENGINE_E_USER_CANCELLED, COPYENGINE_E_CANCELLED, COPYENGINE_S_USER_IGNORED, ERROR_CANCELLED.to_hresult(), E_ABORT].contains(&e)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mossa {
    Cestina,
    Rimetti,
}

/// Il veto intero: [`giudica`], e per il Cestino di nuovo se c'è posto per quel file. Si rifà a ogni chiamata della shell.
pub(crate) fn vieta(
    mosse: (Mossa, Mossa),
    flag: u32,
    (percorso, atteso): (&Path, &Atteso),
    visti: (Option<&Path>, Option<Atteso>),
    posto: &dyn Fn(&Path, u64) -> Result<(), Motivo>,
) -> Result<(), Motivo> {
    giudica(mosse, flag, (percorso, atteso), visti)?;
    if mosse.0 == Mossa::Cestina { posto(percorso, atteso.byte) } else { Ok(()) }
}

/// La prima parte del veto: la shell può toccare un elemento solo se è la mossa chiesta, se non elimina e non copre, e se al percorso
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
struct Racconto(RefCell<Option<Esito>>);

impl Racconto {
    fn veto(&self, motivo: Motivo) {
        self.segna(Err(Fallita { motivo, veto: true }));
    }

    fn dopo(&self, esito: Result<PathBuf, Motivo>) {
        self.segna(esito.map_err(Fallita::from));
    }

    fn segna(&self, esito: Esito) {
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
    posto: Posto,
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
        vieta((self.mossa, mossa), flag, (&self.percorso, &self.atteso), (visto.as_deref(), ce), &self.posto).or_else(|m| self.veto(m))
    }

    fn dopo(&self, esito: HRESULT, nuovo: Ref<'_, IShellItem>, se_manca: Motivo) -> Com<()> {
        self.racconto.dopo(match esito.ok() {
            // Anche «ignorato», che è una riuscita.
            _ if self.mossa == Mossa::Cestina && annullata(esito) && nuovo.is_none() => Err(Motivo::SenzaRisposta),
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
        #[cfg(test)]
        di_il_codice("eliminare", esito, annullata(esito));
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

    /// Nel veto si rifà il conto del Cestino, per quel file e dopo il resto. Rimettendo no.
    #[test]
    fn veto_col_posto() {
        use Mossa::{Cestina, Rimetti};
        let atteso = Atteso { identita: (1, 2), byte: 3, modificato: SystemTime::UNIX_EPOCH };
        let p = Path::new(r"C:\a\b");
        for no in [Motivo::CestinoPieno, Motivo::SenzaCestino] {
            let posto = |q: &Path, byte: u64| {
                assert_eq!((q, byte), (p, 3));
                Err(no)
            };
            assert_eq!(vieta((Cestina, Cestina), SI, (p, &atteso), (Some(p), Some(atteso)), &posto), Err(no));
            assert_eq!(vieta((Rimetti, Rimetti), 0, (p, &atteso), (Some(p), Some(atteso)), &posto), Ok(()));
        }
        assert_eq!(vieta((Cestina, Cestina), SI, (p, &atteso), (Some(p), Some(atteso)), &|_, _| Ok(())), Ok(()));
        assert_eq!(vieta((Cestina, Cestina), 0, (p, &atteso), (Some(p), Some(atteso)), &|_, _| panic!("già vietato")), Err(Motivo::SenzaCestino));
    }

    #[test]
    fn windows_avvisa_se_sta_per_eliminare() {
        assert!(opzioni_per_cestinare().contains(FOF_WANTNUKEWARNING) && opzioni_per_cestinare().contains(FOFX_RECYCLEONDELETE));
    }

    /// Un «No» non è un errore da riprovare; un file in uso sì, e rimettendo non cambia niente.
    #[test]
    fn la_persona_ha_detto_di_no() {
        use Mossa::{Cestina, Rimetti};
        for e in [COPYENGINE_E_USER_CANCELLED, COPYENGINE_E_CANCELLED, ERROR_CANCELLED.to_hresult(), E_ABORT] {
            assert_eq!((senza_racconto(Cestina, Err(e)), senza_racconto(Rimetti, Err(e))), (Motivo::SenzaRisposta, Motivo::NonRiuscito));
        }
        assert_eq!((senza_racconto(Cestina, Ok(true)), senza_racconto(Cestina, Ok(false)), senza_racconto(Rimetti, Ok(true))), (Motivo::SenzaRisposta, Motivo::NonRiuscito, Motivo::NonRiuscito));
        assert_eq!(senza_racconto(Cestina, Err(COPYENGINE_E_SHARING_VIOLATION_SRC)), Motivo::InUso);
        assert_eq!(senza_racconto(Cestina, Err(COPYENGINE_E_RECYCLE_SIZE_TOO_BIG)), Motivo::SenzaCestino);
        // Ciò che si racconta alla fine di un file.
        for (mossa, esito, atteso) in [
            (Cestina, COPYENGINE_E_USER_CANCELLED, Motivo::SenzaRisposta),
            (Cestina, COPYENGINE_S_USER_IGNORED, Motivo::SenzaRisposta),
            (Cestina, HRESULT(0), Motivo::EliminatoPerSempre),
            (Cestina, COPYENGINE_E_SHARING_VIOLATION_SRC, Motivo::InUso),
            (Rimetti, COPYENGINE_E_USER_CANCELLED, Motivo::NonRiuscito),
        ] {
            let racconto = Rc::new(Racconto::default());
            let atteso_file = Atteso { identita: (1, 2), byte: 3, modificato: SystemTime::UNIX_EPOCH };
            let a = Ascolta { mossa, percorso: PathBuf::new(), atteso: atteso_file, posto: |_, _| Ok(()), racconto: racconto.clone() };
            a.dopo(esito, None::<&IShellItem>.into(), if mossa == Cestina { Motivo::EliminatoPerSempre } else { Motivo::NonRiuscito }).unwrap();
            assert_eq!(racconto.0.take(), Some(Err(atteso.into())), "{mossa:?} {esito:?}");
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
