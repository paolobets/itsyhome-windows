//! Se nel Cestino c'è posto, e dov'è finito davvero un file dato alla shell.
//!
//! **Perché si guarda prima.** Nessuna pagina di Microsoft garantisce che la shell avvisi quando sta per eliminare per
//! sempre (vedi `shell`), e a Cestino pieno Windows toglie per sempre i file più vecchi. Quindi si rifiuta se il Cestino è
//! spento, se non se ne sa abbastanza, o se il file non ci sta insieme a ciò che contiene già. Ciò che si legge qui può
//! solo far dire di no.
//!
//! Pagine ufficiali, lette il 30 e 31/12/2026 (https://learn.microsoft.com/en-us/…):
//! - `SHQueryRecycleBinW` (windows/win32/api/shellapi/nf-shellapi-shqueryrecyclebinw): quanto contiene il Cestino di
//!   un'unità.
//! - `NoRecycleFiles` (windows/client-management/mdm/policy-csp-admx-windowsexplorer): il criterio «Do not move deleted
//!   files to the Recycle Bin», in `Software\Microsoft\Windows\CurrentVersion\Policies\Explorer`. È dell'utente; si guarda
//!   anche in HKLM.
//! - «Managing the Recycle bin with Redirected Folders» (archive/blogs/askds/…, blog di Microsoft): `NukeOnDelete`, 1 =
//!   elimina, e `MaxCapacity`, in MB, sotto `HKCU\…\Explorer\BitBucket\KnownFolder\{GUID}`; le cartelle spostate altrove
//!   hanno un Cestino loro. Cambiarle «is officially unsupported»: qui si leggono soltanto. Quelle di un volume stanno in
//!   `BitBucket\Volume\{GUID}`: non è scritto in nessuna pagina di Microsoft. Fra tutte vale la più stretta.
//! - `GetVolumeNameForVolumeMountPointW` e `GetDiskFreeSpaceExW` (windows/win32/api/fileapi/…): il GUID del volume, con la
//!   barra finale nella domanda, e quanto è grande.

use std::path::{Path, PathBuf};

use disco::perimetro::componenti;
use disco::sistema;
use disco_protocollo::azioni::Motivo;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW};
use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD};
use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
use windows_core::{HSTRING, PWSTR};

use crate::controlli::{dove_sta, eliminato, filo, Ambiente, Preso};

pub(crate) const BITBUCKET: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket";
const CRITERI: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
const MB: u64 = 1 << 20;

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
    // Arrotondato in su: sul disco occupa un po' di più, e il Cestino ci mette accanto le sue note.
    let serve = byte.checked_next_multiple_of(MB).and_then(|b| b.checked_add(l.contenuto(unita).ok()?)).ok_or(NonSiSa)?;
    Ok(Some(capienza.is_some_and(|c| serve <= c)))
}

pub(crate) struct LettureVere;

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
                ERROR_SUCCESS => nomi.push(String::from_utf16_lossy(&nome[..lungo as usize])),
                ERROR_NO_MORE_ITEMS => break Ok(nomi),
                _ => break Err(NonSiSa),
            }
        };
        // SAFETY: aperta qui sopra, e chiusa una volta sola.
        let _ = unsafe { RegCloseKey(aperta) };
        esito
    }

    fn guid(&self, unita: &Path) -> Result<String, NonSiSa> {
        let mut nome = [0u16; 64];
        // SAFETY: il testo finisce con uno zero; `nome` porta con sé la sua misura.
        unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(unita), &mut nome) }.map_err(|_| NonSiSa)?;
        let testo = String::from_utf16_lossy(&nome);
        let da = testo.find('{').ok_or(NonSiSa)?;
        let a = testo.find('}').filter(|a| *a > da).ok_or(NonSiSa)?;
        Ok(testo[da..=a].to_owned())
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

/// Dà alla shell un file [allentato](Preso::allenta) e dice dov'è finito, guardando il file e non ciò che la shell racconta.
/// Se la shell non sopporta che sia aperto si chiude, si ricontrolla tutto e si riprova una volta. `arrivato` dice se un
/// posto è quello voluto.
pub(crate) fn con_la_shell(
    preso: &mut Preso,
    chiama: &dyn Fn() -> Result<PathBuf, Motivo>,
    arrivato: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, Motivo> {
    let mut esito = chiama();
    if matches!(esito, Err(Motivo::InUso | Motivo::NonRiuscito)) && !eliminato(&preso.filo) && dove_sta(&preso.filo).as_ref() == Some(&preso.com_era.percorso) {
        preso.lascia()?;
        esito = chiama();
    }
    if eliminato(&preso.filo) {
        return Err(Motivo::EliminatoPerSempre);
    }
    let ora = dove_sta(&preso.filo).ok_or(Motivo::NonRiuscito)?;
    if ora == preso.com_era.percorso {
        // La shell non può aver eliminato ciò che è ancora qui.
        return Err(esito.err().filter(|m| *m != Motivo::EliminatoPerSempre).unwrap_or(Motivo::NonRiuscito));
    }
    // Anche se la shell ha detto un errore: conta dov'è. Il nome deve portare proprio a questo file.
    let lui = arrivato(&ora) && filo(&ora).ok().and_then(|f| sistema::identita(&f)) == Some(preso.stato.identita);
    if lui { Ok(ora) } else { Err(Motivo::NonRiuscito) }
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

    #[test]
    fn si_guarda_il_disco_del_file() {
        let l = Finte::nuove();
        posto(&l, Path::new(r"D:\a\b\c"), 1).unwrap();
        assert!(l.unita.take().iter().all(|u| u == Path::new(r"D:\")));
    }
}
