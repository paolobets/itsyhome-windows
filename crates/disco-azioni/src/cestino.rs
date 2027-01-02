//! Se nel Cestino c'è posto, e dov'è finito davvero un file dato alla shell.
//!
//! **Perché si guarda prima.** Microsoft dice che con `FOF_WANTNUKEWARNING` la shell avvisa quando sta per eliminare per
//! sempre (vedi `shell`), ma è una finestra, e chi risponde può dire di sì. E a Cestino pieno Windows toglie per
//! sempre i file più vecchi. Quindi si rifiuta se il Cestino è spento, se non se ne sa abbastanza, o se il file non ci sta
//! insieme a ciò che contiene già. Ciò che si legge qui può solo far dire di no. Lo stesso conto si rifà dentro il veto della
//! shell, un istante prima della mossa; se sbagliano tutti e due, Windows chiede alla persona invece di eliminare.
//!
//! **Quella finestra può restare aperta per sempre**: la shell si aspetta al più [`ATTESA_SHELL`]. Poi si esce solo col file in
//! mano, aperto senza condividere l'eliminazione: un «Sì» in ritardo non lo può più eliminare. Se non si riesce a prenderlo la
//! shell lo sta forse muovendo, e uscire la taglierebbe a metà: si continua ad aspettarla.
//!
//! **Intanto qualcuno può salvarlo o rinominarlo**: la shell lavora per nome, e un «Sì» eliminerebbe ciò che ha preso il suo
//! posto, mai controllato. Lo si guarda ogni [`FRA_LE_PROVE`]; se è successo si tiene subito ciò che c'è con quel nome, e il
//! nostro dov'è, e si esce come alla scadenza.
//!
//! Pagine ufficiali, lette il 30 e 31/12/2026 (https://learn.microsoft.com/en-us/…):
//! - `SHQueryRecycleBinW` (windows/win32/api/shellapi/nf-shellapi-shqueryrecyclebinw): quanto contiene il Cestino di
//!   un'unità.
//! - `NoRecycleFiles` (windows/client-management/mdm/policy-csp-admx-windowsexplorer): il criterio «Do not move deleted
//!   files to the Recycle Bin», in `Software\Microsoft\Windows\CurrentVersion\Policies\Explorer`. È dell'utente; si guarda
//!   anche in HKLM.
//! - `RecycleBinSize`, nella stessa pagina: il criterio «Maximum allowed Recycle Bin size», «limits the percentage of a
//!   volume's disk space that can be used to store deleted files», per tutti i volumi e nella stessa chiave. **Il nome del
//!   valore nel registro non è nella tabella della pagina**: `RecycleBinSize`, `REG_DWORD` da 0 a 100, lo dà una risposta su
//!   Microsoft Q&A (answers/questions/433924/change-recycle-bin-size-for-other-users, letta il 31/12/2026). Può solo
//!   abbassare il limite.
//! - «Managing the Recycle bin with Redirected Folders» (archive/blogs/askds/…, blog di Microsoft): `NukeOnDelete`, 1 =
//!   elimina, e `MaxCapacity`, in MB, sotto `HKCU\…\Explorer\BitBucket\KnownFolder\{GUID}`; le cartelle spostate altrove
//!   hanno un Cestino loro. Cambiarle «is officially unsupported»: qui si leggono soltanto. Quelle di un volume stanno in
//!   `BitBucket\Volume\{GUID}`: non è scritto in nessuna pagina di Microsoft. Fra tutte vale la più stretta.
//! - `GetVolumeNameForVolumeMountPointW` e `GetDiskFreeSpaceExW` (windows/win32/api/fileapi/…): il GUID del volume, con la
//!   barra finale nella domanda, e quanto è grande.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use disco::perimetro::componenti;
use disco::sistema;
use disco_protocollo::azioni::Motivo;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, GENERIC_READ};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE};
use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD};
use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
use windows_core::{HSTRING, PWSTR};

use crate::controlli::{altrove, apri, dove_sta, eliminato, filo, misura_adesso, riapri, rifiuto, Ambiente, Preso, Rifiuto};
use crate::luogo;
use crate::shell::{Atteso, Esito, Fallita, Mossa, Risposta};
use crate::sposta::rinomina;

pub(crate) const BITBUCKET: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket";
const CRITERI: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
const MB: u64 = 1 << 20;

/// Quanto si aspetta la shell, a ogni chiamata per cestinare: il tempo di leggere la finestra di Windows e rispondere.
pub(crate) const ATTESA_SHELL: Duration = Duration::from_secs(120);
/// Mentre si aspetta la shell, ogni quanto si guarda il file; scaduta, ogni quanto si riprova a riprenderlo.
const FRA_LE_PROVE: Duration = Duration::from_millis(200);
/// Col file scambiato e tutto già tenuto, quanto si aspetta ancora la risposta, guardando sempre se nasce altro: se la shell ha appena eliminato il nostro, e al
/// suo posto ne è nato un altro, lo sta dicendo.
const ULTIMA: Duration = Duration::from_secs(2);

/// Non si è potuto sapere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NonSiSa;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ramo {
    Utente,
    Macchina,
}

/// Ciò che si legge del Cestino: nelle prove è finto, perché su un PC vero non si guarda.
pub(crate) trait Letture {
    /// Un numero del registro; `Ok(None)` = non c'è.
    fn numero(&self, ramo: Ramo, chiave: &str, nome: &str) -> Result<Option<u32>, NonSiSa>;
    /// Le chiavi dentro una chiave dell'utente; nessuna se la chiave non c'è.
    fn sottochiavi(&self, chiave: &str) -> Result<Vec<String>, NonSiSa>;
    /// Il GUID del volume di un'unità, con le graffe.
    fn guid(&self, unita: &Path) -> Result<String, NonSiSa>;
    /// Quanto è grande il volume, in byte.
    fn grandezza(&self, unita: &Path) -> Result<u64, NonSiSa>;
    /// Quanto contiene il Cestino dell'unità, in byte.
    fn contenuto(&self, unita: &Path) -> Result<u64, NonSiSa>;
}

/// Se il Cestino del disco del file ha posto per lui senza buttare via altro.
pub(crate) fn posto(l: &dyn Letture, p: &Path, byte: u64) -> Result<(), Motivo> {
    match ci_sta(l, p, byte) {
        Ok(Some(true)) => Ok(()),
        Ok(Some(false)) => Err(Motivo::CestinoPieno),
        Ok(None) | Err(NonSiSa) => Err(Motivo::SenzaCestino),
    }
}

/// [`posto`], col Cestino di questo PC.
pub(crate) fn posto_vero(p: &Path, byte: u64) -> Result<(), Motivo> {
    posto(&LettureVere, p, byte)
}

/// `None` = spento.
fn ci_sta(l: &dyn Letture, p: &Path, byte: u64) -> Result<Option<bool>, NonSiSa> {
    let unita = p.ancestors().last().ok_or(NonSiSa)?;
    for ramo in [Ramo::Utente, Ramo::Macchina] {
        if l.numero(ramo, CRITERI, "NoRecycleFiles")?.is_some_and(|n| n != 0) {
            return Ok(None);
        }
    }
    let del_volume = format!(r"{BITBUCKET}\Volume\{}", l.guid(unita)?);
    let note = format!(r"{BITBUCKET}\KnownFolder");
    let mut chiavi = vec![BITBUCKET.to_owned(), del_volume.clone()];
    chiavi.extend(l.sottochiavi(&note)?.into_iter().map(|c| format!(r"{note}\{c}")));
    let mut capienza = None;
    for chiave in &chiavi {
        if l.numero(Ramo::Utente, chiave, "NukeOnDelete")?.is_some_and(|n| n != 0) {
            return Ok(None);
        }
        if let Some(mb) = l.numero(Ramo::Utente, chiave, "MaxCapacity")? {
            capienza = Some(capienza.map_or(mb, |c: u32| c.min(mb)));
        }
    }
    let mut capienza = capienza.map(|mb| u64::from(mb) * MB);
    if l.numero(Ramo::Utente, &del_volume, "MaxCapacity")?.is_none() {
        // Mai configurato: di serie è almeno il 5 % del volume.
        let di_serie = l.grandezza(unita)? / 20;
        capienza = Some(capienza.map_or(di_serie, |c| c.min(di_serie)));
    }
    for ramo in [Ramo::Utente, Ramo::Macchina] {
        if let Some(percento) = l.numero(ramo, CRITERI, "RecycleBinSize")? {
            let percento = Some(u64::from(percento)).filter(|n| *n <= 100).ok_or(NonSiSa)?;
            let massimo = l.grandezza(unita)? / 100 * percento;
            capienza = Some(capienza.map_or(massimo, |c| c.min(massimo)));
        }
    }
    // Arrotondato in su: sul disco occupa un po' di più, e il Cestino ci mette accanto le sue note.
    let serve = byte.checked_next_multiple_of(MB).and_then(|b| b.checked_add(l.contenuto(unita).ok()?)).ok_or(NonSiSa)?;
    Ok(Some(capienza.is_some_and(|c| serve <= c)))
}

pub(crate) struct LettureVere;

/// Un nome che non si legge non si può cercare: la sua chiave sembrerebbe vuota.
fn nome_di_chiave(nome: &[u16]) -> Result<String, NonSiSa> {
    String::from_utf16(nome).map_err(|_| NonSiSa)
}

impl Letture for LettureVere {
    fn numero(&self, ramo: Ramo, chiave: &str, nome: &str) -> Result<Option<u32>, NonSiSa> {
        let radice = if ramo == Ramo::Utente { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE };
        let (mut numero, mut misura) = (0u32, 4u32);
        // SAFETY: i testi finiscono con uno zero; `numero` è scrivibile per i quattro byte dichiarati in `misura`.
        let esito = unsafe {
            RegGetValueW(radice, &HSTRING::from(chiave), &HSTRING::from(nome), RRF_RT_REG_DWORD, None, Some((&raw mut numero).cast()), Some(&mut misura))
        };
        match esito {
            ERROR_SUCCESS => Ok(Some(numero)),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
            _ => Err(NonSiSa),
        }
    }

    fn sottochiavi(&self, chiave: &str) -> Result<Vec<String>, NonSiSa> {
        let mut aperta = HKEY::default();
        // SAFETY: il testo finisce con uno zero e `aperta` è scrivibile.
        match unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(chiave), None, KEY_READ, &mut aperta) } {
            ERROR_SUCCESS => {}
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => return Ok(Vec::new()),
            _ => return Err(NonSiSa),
        }
        let mut nomi = Vec::new();
        let esito = loop {
            // Il nome di una chiave ha al più 255 caratteri.
            let (mut nome, mut lungo) = ([0u16; 256], 256u32);
            // SAFETY: `aperta` è una chiave aperta qui; `nome` è scrivibile per i posti dichiarati in `lungo`.
            match unsafe { RegEnumKeyExW(aperta, nomi.len() as u32, Some(PWSTR(nome.as_mut_ptr())), &mut lungo, None, None, None, None) } {
                ERROR_SUCCESS => match nome_di_chiave(&nome[..lungo as usize]) {
                    Ok(n) => nomi.push(n),
                    Err(e) => break Err(e),
                },
                ERROR_NO_MORE_ITEMS => break Ok(nomi),
                _ => break Err(NonSiSa),
            }
        };
        // SAFETY: aperta qui sopra, e chiusa una volta sola.
        let _ = unsafe { RegCloseKey(aperta) };
        esito
    }

    fn guid(&self, unita: &Path) -> Result<String, NonSiSa> {
        luogo::guid(unita).ok_or(NonSiSa)
    }

    fn grandezza(&self, unita: &Path) -> Result<u64, NonSiSa> {
        let mut tutto = 0;
        // SAFETY: il testo finisce con uno zero e `tutto` è scrivibile.
        unsafe { GetDiskFreeSpaceExW(&HSTRING::from(unita), None, Some(&mut tutto), None) }.map_err(|_| NonSiSa)?;
        Ok(tutto)
    }

    fn contenuto(&self, unita: &Path) -> Result<u64, NonSiSa> {
        let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        // SAFETY: il testo finisce con uno zero; `info` dichiara la sua misura.
        unsafe { SHQueryRecycleBinW(&HSTRING::from(unita), &mut info) }.map_err(|_| NonSiSa)?;
        u64::try_from(info.i64Size).map_err(|_| NonSiSa)
    }
}

/// Com'è finita l'attesa della shell.
pub(crate) enum Detto {
    InTempo(Esito),
    /// Dopo la scadenza, mentre non si riusciva a riprendere il file; o chi doveva rispondere non c'è più.
    Tardi(Esito),
    /// La shell può essere ancora ferma, ma ciò che poteva eliminare è tenuto. Dice com'è il nostro.
    Tenuto(Rifiuto),
}

/// Dov'è finito il nostro file, se non ce l'ha portato la shell.
enum Scambiato {
    /// Non c'è più, e con quel nome ce n'è un altro: un programma ha salvato.
    Sostituito,
    /// Rinominato o spostato, e non nel Cestino.
    Altrove(PathBuf),
}

/// `None` = è al suo posto, o nel Cestino, o non si sa: la shell può starlo muovendo.
fn scambiato(preso: &Preso, nel_cestino: &dyn Fn(&Path) -> bool) -> Option<Scambiato> {
    let era = &preso.com_era.percorso;
    if eliminato(&preso.filo) {
        return un_altro_in(era, preso.stato.identita).then_some(Scambiato::Sostituito);
    }
    dove_sta(&preso.filo).filter(|ora| ora != era && !nel_cestino(ora)).map(Scambiato::Altrove)
}

fn chi_c_e(p: &Path) -> Option<(u64, u64)> {
    filo(p).ok().and_then(|f| sistema::identita(&f))
}

fn un_altro_in(p: &Path, nostro: (u64, u64)) -> bool {
    chi_c_e(p).is_some_and(|i| i != nostro)
}

/// Aspetta la shell al più `limite`, e meno se intanto il file è stato [`scambiato`]. Poi vale ciò che arriva prima: ciò che si è
/// ripreso, che va a `tieni` e non si lascia più fino all'uscita, o la risposta.
pub(crate) fn aspetta(risposta: &dyn Risposta, limite: Duration, preso: &Preso, nel_cestino: &dyn Fn(&Path) -> bool, tieni: &dyn Fn(File)) -> Detto {
    let nessuno = || Detto::Tardi(Err(Motivo::NonRiuscito.into()));
    let era = &preso.com_era.percorso;
    let mut resta = limite;
    let mut scaduta = false;
    // Ciò che c'è al posto del nostro, già tenuto mentre si prova a tenere anche il nostro.
    let mut al_suo_posto = None;
    loop {
        let quanto = if scaduta { FRA_LE_PROVE } else { resta.min(FRA_LE_PROVE) };
        match risposta.entro(quanto) {
            Ok(esito) if scaduta => return Detto::Tardi(esito),
            Ok(esito) => return Detto::InTempo(esito),
            Err(RecvTimeoutError::Disconnected) => return nessuno(),
            Err(RecvTimeoutError::Timeout) => resta = resta.saturating_sub(quanto),
        }
        scaduta |= resta.is_zero();
        let Some(come) = scambiato(preso, nel_cestino) else {
            al_suo_posto = None;
            if let Some(file) = scaduta.then(|| riprendi(preso, era)).flatten() {
                tieni(file);
                // Può aver risposto proprio adesso: se l'abbiamo fermata noi si sa di più.
                return Detto::Tenuto(match risposta.entro(Duration::ZERO) {
                    Ok(Err(Fallita { motivo, veto: true })) => motivo.into(),
                    _ => Motivo::SenzaRisposta.into(),
                });
            }
            continue;
        };
        if al_suo_posto.is_none() {
            let Ok(c_e) = fermo_se_c_e(era) else { continue };
            al_suo_posto = c_e;
        }
        let nostro = match &come {
            // Era un altro, e non c'è più nemmeno lui.
            Scambiato::Sostituito if al_suo_posto.is_none() => continue,
            Scambiato::Sostituito => None,
            Scambiato::Altrove(ora) => match riprendi(preso, ora) {
                Some(file) => Some(file),
                None => continue,
            },
        };
        let mut tenuto_li = al_suo_posto.is_some();
        al_suo_posto.into_iter().chain(nostro).for_each(tieni);
        let mut resta = ULTIMA;
        loop {
            match risposta.entro(FRA_LE_PROVE) {
                Ok(esito) => return Detto::Tardi(esito),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => resta = resta.saturating_sub(FRA_LE_PROVE),
            }
            // Chi salva in due passi può mettere il nuovo solo adesso. Se c'è e non si riesce a tenerlo non si esce.
            if !tenuto_li {
                match fermo_se_c_e(era) {
                    Ok(Some(file)) => {
                        tieni(file);
                        tenuto_li = true;
                    }
                    Ok(None) => {}
                    Err(_) => continue,
                }
            }
            if resta.is_zero() {
                break;
            }
        }
        return Detto::Tenuto(match come {
            Scambiato::Sostituito => Motivo::Sostituito.into(),
            Scambiato::Altrove(_) => rifiuto(&preso.filo, era, Motivo::SenzaRisposta),
        });
    }
}

/// [`fermo`], o `None` se con quel nome non c'è niente. Un errore vuol dire che qualcosa c'è, e non si riesce a tenerlo.
fn fermo_se_c_e(p: &Path) -> io::Result<Option<File>> {
    match fermo(p) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Apre ciò che ha quel nome, anche una cartella, in modo che nessuno lo possa eliminare né spostare. Scriverlo invece si può:
/// qui non conta, e chi lo sta già scrivendo impedirebbe di tenerlo.
fn fermo(p: &Path) -> io::Result<File> {
    let opzioni = FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    apri(p, GENERIC_READ.0, FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0, opzioni.0)
}

/// Il nostro file, [`fermo`], se è ancora lui e sta in `dove`. Se la shell lo ha già aperto per muoverlo non riesce.
fn riprendi(preso: &Preso, dove: &Path) -> Option<File> {
    let file = fermo(dove).ok()?;
    let lui = sistema::identita(&file) == Some(preso.stato.identita) && !eliminato(&file) && dove_sta(&file).as_deref() == Some(dove);
    lui.then_some(file)
}

/// Dà alla shell un file [allentato](Preso::allenta) e dice dov'è finito, guardando il file e non ciò che la shell racconta.
/// Se la shell non sopporta che sia aperto si chiude, si ricontrolla tutto e si riprova una volta. Mai dopo un veto nostro, un
/// «No» della persona ([`Motivo::SenzaRisposta`]) o una scadenza: comparirebbe un'altra finestra.
/// `arrivato` dice se un posto è quello voluto.
pub(crate) fn con_la_shell(
    preso: &mut Preso,
    mossa: Mossa,
    chiama: &dyn Fn(&Preso, &Atteso) -> Detto,
    arrivato: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, Rifiuto> {
    let atteso = preso.atteso();
    let era = preso.com_era.percorso.clone();
    let mut detto = chiama(preso, &atteso);
    let si_riprova = matches!(detto, Detto::InTempo(Err(Fallita { motivo: Motivo::InUso | Motivo::NonRiuscito, veto: false })));
    if si_riprova && !eliminato(&preso.filo) && dove_sta(&preso.filo).as_ref() == Some(&era) {
        preso.lascia().map_err(|m| rifiuto(&preso.filo, &era, m))?;
        detto = chiama(preso, &atteso);
    }
    let esito = match detto {
        Detto::InTempo(esito) | Detto::Tardi(esito) => esito,
        // È in mano: non c'è altro da guardare.
        Detto::Tenuto(rifiuto) => return Err(rifiuto),
    };
    // Prima il nostro file, e poi il racconto: la shell può indicarne un altro. Il nome deve portare proprio a lui.
    let ora = dove_sta(&preso.filo).filter(|_| !eliminato(&preso.filo));
    if let Some(ora) = ora.as_ref().filter(|ora| **ora != era && arrivato(ora) && chi_c_e(ora) == Some(atteso.identita)) {
        return Ok(ora.clone());
    }
    let motivo = esito.as_ref().err().map(|f| f.motivo);
    if ora.as_ref() == Some(&era) {
        // È ancora qui: la shell non può averlo eliminato.
        return Err(motivo.filter(|m| *m != Motivo::EliminatoPerSempre).unwrap_or(Motivo::NonRiuscito).into());
    }
    // Il nostro non è più al suo posto e non è arrivato: fra il veto e la mossa può esserci stato un altro file con quel nome.
    if let (Mossa::Cestina, Ok(dove)) = (mossa, &esito) {
        // Nel Cestino i nomi li dà la shell: se lì c'è un altro, è quello che ha tolto. Rimettendo invece può indicare un file
        // che c'era già.
        if let Some(f) = filo(dove).ok().filter(|f| arrivato(dove) && sistema::identita(f).is_some_and(|i| i != atteso.identita)) {
            return Err(altrove(&f, dove.clone(), Motivo::Cambiato));
        }
    }
    // Fermata da noi o dalla persona, o «in uso», che è la versione nuova tenuta da noi; e con quel nome c'è un altro file. Se
    // non c'è niente no: qualche codice del «No» è ambiguo, e sulla sola parola della shell un'eliminazione non si scarta.
    // Nemmeno `NonRiuscito` basta: può voler dire «non si sa».
    let fermata = matches!(esito, Err(Fallita { veto: true, .. } | Fallita { motivo: Motivo::SenzaRisposta | Motivo::InUso, .. }));
    if fermata && eliminato(&preso.filo) && un_altro_in(&era, atteso.identita) {
        return Err(Motivo::Sostituito.into());
    }
    // Se la shell dice di aver eliminato, qui ha eliminato davvero qualcosa: il motivo resta quello, anche se il nostro c'è.
    Err(rifiuto(&preso.filo, &era, motivo.unwrap_or(Motivo::NonRiuscito)))
}

/// Dopo la mossa riapre il file nel posto nuovo e rilegge il contenuto: mentre la shell lo muoveva qualcuno può averlo
/// scritto. Se è cambiato, e `indietro`, lo rimette dov'era, mai sopra un altro. Un rifiuto dice dove si trova.
pub(crate) fn riguarda(preso: &Preso, ora: &Path, indietro: bool) -> Result<(), Rifiuto> {
    let era = &preso.com_era.percorso;
    let file = riapri(ora).map_err(|_| rifiuto(&preso.filo, era, Motivo::NonRiuscito))?;
    if sistema::identita(&file) != Some(preso.stato.identita) {
        return Err(rifiuto(&preso.filo, era, Motivo::NonRiuscito));
    }
    match misura_adesso(&file, ora) {
        Ok((_, i)) if i == preso.impronta => return Ok(()),
        Ok(_) | Err(Motivo::Cambiato) => {}
        Err(_) => return Err(rifiuto(&file, era, Motivo::NonRiuscito)),
    }
    if indietro {
        // Riuscito o no, lo dice il posto dove sta.
        let _ = rinomina(&file, era);
    }
    Err(rifiuto(&file, era, Motivo::Cambiato))
}

pub(crate) fn nel_cestino(a: &Ambiente, p: &Path) -> bool {
    componenti(p).is_some_and(|c| (a.nel_cestino)(&c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const GUID: &str = "{guid-inventato}";
    const GB: u64 = 1 << 30;

    /// Un registro e un Cestino inventati.
    struct Finte {
        numeri: HashMap<(bool, String), Result<Option<u32>, NonSiSa>>,
        note: Result<Vec<String>, NonSiSa>,
        guid: Result<String, NonSiSa>,
        grandezza: Result<u64, NonSiSa>,
        contenuto: Result<u64, NonSiSa>,
        unita: RefCell<Vec<PathBuf>>,
    }

    impl Finte {
        fn nuove() -> Self {
            Self { numeri: HashMap::new(), note: Ok(vec![]), guid: Ok(GUID.into()), grandezza: Ok(100 * GB), contenuto: Ok(0), unita: RefCell::default() }
        }

        fn con(mut self, ramo: Ramo, dove: &str, n: Result<Option<u32>, NonSiSa>) -> Self {
            self.numeri.insert((ramo == Ramo::Utente, dove.into()), n);
            self
        }

        fn volume(self, nome: &str, n: u32) -> Self {
            self.con(Ramo::Utente, &format!(r"{BITBUCKET}\Volume\{GUID}\{nome}"), Ok(Some(n)))
        }

        fn nota(mut self, nome: &str, n: u32) -> Self {
            self.note = Ok(vec!["{altra}".into(), "{nota}".into()]);
            self.con(Ramo::Utente, &format!(r"{BITBUCKET}\KnownFolder\{{nota}}\{nome}"), Ok(Some(n)))
        }

        fn posto(&self, byte: u64) -> Result<(), Motivo> {
            posto(self, Path::new(r"C:\a\b"), byte)
        }
    }

    impl Letture for Finte {
        fn numero(&self, ramo: Ramo, chiave: &str, nome: &str) -> Result<Option<u32>, NonSiSa> {
            self.numeri.get(&(ramo == Ramo::Utente, format!(r"{chiave}\{nome}"))).copied().unwrap_or(Ok(None))
        }
        fn sottochiavi(&self, chiave: &str) -> Result<Vec<String>, NonSiSa> {
            assert_eq!(chiave, format!(r"{BITBUCKET}\KnownFolder"));
            self.note.clone()
        }
        fn guid(&self, unita: &Path) -> Result<String, NonSiSa> {
            self.unita.borrow_mut().push(unita.into());
            self.guid.clone()
        }
        fn grandezza(&self, unita: &Path) -> Result<u64, NonSiSa> {
            self.unita.borrow_mut().push(unita.into());
            self.grandezza
        }
        fn contenuto(&self, unita: &Path) -> Result<u64, NonSiSa> {
            self.unita.borrow_mut().push(unita.into());
            self.contenuto
        }
    }

    const SENZA: Result<(), Motivo> = Err(Motivo::SenzaCestino);
    const PIENO: Result<(), Motivo> = Err(Motivo::CestinoPieno);

    #[test]
    fn cestino_spento() {
        assert_eq!(Finte::nuove().posto(1), Ok(()));
        assert_eq!(Finte::nuove().volume("NukeOnDelete", 1).posto(1), SENZA);
        assert_eq!(Finte::nuove().volume("NukeOnDelete", 0).posto(1), Ok(()));
        assert_eq!(Finte::nuove().nota("NukeOnDelete", 1).posto(1), SENZA);
        assert_eq!(Finte::nuove().con(Ramo::Utente, &format!(r"{BITBUCKET}\NukeOnDelete"), Ok(Some(1))).posto(1), SENZA);
        for ramo in [Ramo::Utente, Ramo::Macchina] {
            let criterio = format!(r"{CRITERI}\NoRecycleFiles");
            assert_eq!(Finte::nuove().con(ramo, &criterio, Ok(Some(1))).posto(1), SENZA);
            assert_eq!(Finte::nuove().con(ramo, &criterio, Ok(Some(0))).posto(1), Ok(()));
        }
    }

    /// Ogni lettura che non riesce, da sola, basta a rifiutare.
    #[test]
    fn se_non_si_sa_si_rifiuta() {
        let volume = format!(r"{BITBUCKET}\Volume\{GUID}");
        for (ramo, dove) in [
            (Ramo::Utente, format!(r"{CRITERI}\NoRecycleFiles")),
            (Ramo::Macchina, format!(r"{CRITERI}\NoRecycleFiles")),
            (Ramo::Utente, format!(r"{volume}\NukeOnDelete")),
            (Ramo::Utente, format!(r"{volume}\MaxCapacity")),
        ] {
            assert_eq!(Finte::nuove().con(ramo, &dove, Err(NonSiSa)).posto(1), SENZA, "{dove}");
        }
        assert_eq!(Finte { note: Err(NonSiSa), ..Finte::nuove() }.posto(1), SENZA);
        assert_eq!(Finte { guid: Err(NonSiSa), ..Finte::nuove() }.posto(1), SENZA);
        assert_eq!(Finte { grandezza: Err(NonSiSa), ..Finte::nuove() }.posto(1), SENZA);
        assert_eq!(Finte { contenuto: Err(NonSiSa), ..Finte::nuove() }.posto(1), SENZA);
        assert_eq!(Finte::nuove().posto(u64::MAX), SENZA);
    }

    #[test]
    fn cestino_pieno() {
        // Di serie il 5 % di 100 GB.
        assert_eq!((Finte::nuove().posto(5 * GB), Finte::nuove().posto(5 * GB + 1)), (Ok(()), PIENO));
        let con = |contenuto| Finte { contenuto: Ok(contenuto), ..Finte::nuove() }.volume("MaxCapacity", 1024);
        assert_eq!((con(0).posto(GB), con(0).posto(GB + 1), con(1).posto(GB), con(GB).posto(0)), (Ok(()), PIENO, PIENO, Ok(())));
        assert_eq!((con(GB - MB).posto(1), con(GB - MB + 1).posto(1)), (Ok(()), PIENO));
        assert_eq!(Finte::nuove().volume("MaxCapacity", 0).posto(1), PIENO);
        // Vale la capienza più stretta.
        assert_eq!(con(0).nota("MaxCapacity", 10).posto(11 * MB), PIENO);
        assert_eq!(Finte::nuove().nota("MaxCapacity", 1 << 20).posto(6 * GB), PIENO);
    }

    /// Il criterio di Windows sulla misura può solo stringere, in tutti e due i rami.
    #[test]
    fn criterio_sulla_misura() {
        let dove = format!(r"{CRITERI}\RecycleBinSize");
        for ramo in [Ramo::Utente, Ramo::Macchina] {
            let con = |n| Finte::nuove().con(ramo, &dove, n);
            assert_eq!((con(Ok(Some(1))).posto(GB), con(Ok(Some(1))).posto(GB + 1)), (Ok(()), PIENO));
            assert_eq!((con(Ok(Some(100))).posto(5 * GB), con(Ok(Some(100))).posto(5 * GB + 1)), (Ok(()), PIENO));
            assert_eq!(con(Ok(Some(1))).volume("MaxCapacity", 10 * 1024).posto(GB + 1), PIENO);
            assert_eq!(con(Ok(Some(50))).volume("MaxCapacity", 1).posto(2 * MB), PIENO);
            assert_eq!(con(Ok(Some(0))).posto(1), PIENO);
            for illeggibile in [Ok(Some(101)), Ok(Some(u32::MAX)), Err(NonSiSa)] {
                assert_eq!(con(illeggibile).posto(1), SENZA);
            }
        }
        // Di due vale il più basso.
        let due = |u, m| Finte::nuove().con(Ramo::Utente, &dove, Ok(Some(u))).con(Ramo::Macchina, &dove, Ok(Some(m)));
        assert_eq!((due(1, 3).posto(2 * GB), due(3, 1).posto(2 * GB), due(3, 2).posto(2 * GB)), (PIENO, PIENO, Ok(())));
    }

    #[test]
    fn nome_di_chiave_non_leggibile() {
        assert_eq!(nome_di_chiave(&[0x7B, 0x61, 0x7D]), Ok("{a}".into()));
        assert_eq!(nome_di_chiave(&[0x7B, 0xD800, 0x7D]), Err(NonSiSa));
    }

    #[test]
    fn si_guarda_il_disco_del_file() {
        let l = Finte::nuove();
        posto(&l, Path::new(r"D:\a\b\c"), 1).unwrap();
        assert!(l.unita.take().iter().all(|u| u == Path::new(r"D:\")));
    }
}
