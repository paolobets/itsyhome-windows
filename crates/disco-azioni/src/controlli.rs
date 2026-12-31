//! Tutto ciò che si ricontrolla subito prima di toccare un file. Le regole sulle cartelle sono quelle di
//! `disco::perimetro`; qui si aggiunge ciò che per leggere bastava così, e per spostare o eliminare no.
//!
//! Pagine ufficiali, lette il 30 e 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/api/…):
//! - `CreateFileW` (fileapi/nf-fileapi-createfilew): con condivisione zero l'apertura fallisce se qualcuno tiene aperto il
//!   file, e finché resta aperto «cannot be opened again»; senza `FILE_SHARE_DELETE` nessuno lo può eliminare né
//!   rinominare: «delete access allows both delete and rename operations». Chi chiede solo attributi non conta: «access
//!   requests to attributes or extended attributes are not affected by this flag».
//! - `FILE_STREAM_INFO` (winbase/ns-winbase-file_stream_info) e `GetFileInformationByHandleEx`
//!   (winbase/nf-winbase-getfileinformationbyhandleex): i flussi del file aperto, e non di quello che ha quel nome come
//!   farebbe `FindFirstStreamW`; se non ce ne sono l'errore è `ERROR_HANDLE_EOF`.
//! - «File Attribute Constants» (../fileio/file-attribute-constants): `RECALL_ON_OPEN` «only appears in directory
//!   enumeration classes». Per questo gli attributi si chiedono all'elenco della cartella, con `FindFirstFileW`
//!   (fileapi/nf-fileapi-findfirstfilew), prima di aprire: aprire potrebbe bastare a scaricare il file.

use std::ffi::c_void;
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use disco::doppioni::secondi;
use disco::impronte::{self, esadecimale, Lettura, Stato};
use disco::perimetro::{cartelle_di_sistema, componenti, risolto, Perimetro};
use disco::scorri::{nuvola_di, Attributi, AttributiVeri, Controllo, OneDrive, Recenti, Trovato};
use disco::sistema::{self, Reparse};
use disco_protocollo::azioni::{Motivo, Prova};
use disco_protocollo::{Nuvola, Richiesta, ORE_RECENTE};
use windows::Win32::Foundation::{ERROR_HANDLE_EOF, ERROR_LOCK_VIOLATION, ERROR_MORE_DATA, ERROR_SHARING_VIOLATION, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FileStandardInfo, FileStreamInfo, FindClose, FindFirstFileW, GetFileInformationByHandleEx, DELETE, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_STANDARD_INFO, WIN32_FIND_DATAW,
};
use windows_core::PCWSTR;

use crate::cestino;
use crate::shell::{Atteso, Shell, ShellVera};

const CARTELLA: u32 = 0x10;
const PUNTO_DI_ANALISI: u32 = 0x400;

/// Una domanda su un percorso, o su un file aperto.
type Domanda<T, R> = Box<dyn Fn(&T) -> R>;

/// Se nel Cestino del disco di un file c'è posto per tanti byte.
type Posto = Box<dyn Fn(&Path, u64) -> Result<(), Motivo>>;

/// Ciò che si chiede al sistema: nelle prove è finto, o ristretto alla cartella temporanea.
pub(crate) struct Ambiente {
    /// Le cartelle dove non si tocca mai niente. Se non si sa quali sono, non si tocca niente da nessuna parte.
    pub sistema: Result<Vec<PathBuf>, Motivo>,
    pub fissa: fn(&Path) -> bool,
    pub risolvi: fn(&Path) -> io::Result<PathBuf>,
    pub esiste: Domanda<Path, io::Result<bool>>,
    pub file_system: fn(&Path) -> Option<String>,
    pub attributi: Box<dyn Attributi>,
    /// Gli attributi di un file secondo l'elenco della sua cartella.
    pub nell_elenco: Domanda<Path, io::Result<u32>>,
    pub onedrive: fn() -> OneDrive,
    pub adesso: fn() -> SystemTime,
    pub volume_di_lettera: fn(&Path) -> bool,
    /// Il volume di un file aperto.
    pub volume: Domanda<File, Option<u64>>,
    /// Se un percorso diviso in componenti è dentro un Cestino.
    pub nel_cestino: fn(&[String]) -> bool,
    pub posto: Posto,
    pub shell: Box<dyn Shell>,
}

impl Ambiente {
    pub fn vero() -> Self {
        Self {
            sistema: altre_appdata(profili(), sistema::percorso_risolto).map(|altre| cartelle_di_sistema().into_iter().chain(altre).collect()),
            fissa: sistema::unita_fissa,
            risolvi: sistema::percorso_risolto,
            esiste: Box::new(sistema::esiste),
            file_system: sistema::file_system,
            attributi: Box::new(AttributiVeri),
            nell_elenco: Box::new(attributi_nell_elenco),
            onedrive: OneDrive::del_sistema,
            adesso: SystemTime::now,
            volume_di_lettera: sistema::volume_di_lettera,
            volume: Box::new(volume_del),
            nel_cestino: |c| c.len() > 3 && c[1] == "$recycle.bin",
            posto: Box::new(|p, byte| cestino::posto(&cestino::LettureVere, p, byte)),
            shell: Box::new(ShellVera),
        }
    }
}

pub(crate) fn volume_del(f: &File) -> Option<u64> {
    sistema::identita(f).map(|i| i.0)
}

/// Dove portano le `AppData` degli altri utenti, se sono state spostate altrove: lì il nome non le tradisce più. Di un
/// profilo che non si può leggere non si sa: resta il controllo di [`luogo_ammesso`]. Se non si sa quali sono i profili,
/// non si tocca niente.
pub(crate) fn altre_appdata(profili: io::Result<Vec<PathBuf>>, risolvi: impl Fn(&Path) -> io::Result<PathBuf>) -> Result<Vec<PathBuf>, Motivo> {
    let mut dove = Vec::new();
    for profilo in profili.map_err(|_| Motivo::FuoriPerimetro)? {
        let base = profilo.join("AppData");
        for cartella in [base.clone(), base.join("Local"), base.join("LocalLow"), base.join("Roaming")] {
            dove.extend(risolvi(&cartella).ok().and_then(risolto).map(|(p, _)| p));
        }
    }
    Ok(dove)
}

/// Le cartelle degli utenti di questo PC.
fn profili() -> io::Result<Vec<PathBuf>> {
    let mio = std::env::var_os("USERPROFILE").ok_or(io::ErrorKind::NotFound)?;
    fs::read_dir(Path::new(&mio).parent().ok_or(io::ErrorKind::NotFound)?)?.map(|voce| voce.map(|v| v.path())).collect()
}

/// Il testo per Windows, finito da zero e col prefisso `\\?\`: niente limite di lunghezza e niente interpretazioni. Va
/// usato solo con percorsi che `componenti` accetta.
pub(crate) fn largo(p: &Path) -> Vec<u16> {
    r"\\?\".encode_utf16().chain(p.as_os_str().encode_wide()).chain([0]).collect()
}

/// L'errore di Windows, che sta nei sedici bit bassi.
pub(crate) fn di_windows(e: &windows_core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

fn attributi_nell_elenco(p: &Path) -> io::Result<u32> {
    let nome = largo(p);
    let mut dati = WIN32_FIND_DATAW::default();
    // SAFETY: `nome` finisce con uno zero e `dati` è scrivibile; tutti e due vivono per tutta la chiamata. La maniglia
    // della ricerca si chiude subito e una volta sola.
    unsafe {
        let ricerca = FindFirstFileW(PCWSTR(nome.as_ptr()), &mut dati).map_err(|e| di_windows(&e))?;
        let _ = FindClose(ricerca);
    }
    Ok(dati.dwFileAttributes)
}

/// Ciò che la richiesta permette, chiesto adesso.
pub(crate) fn perimetro(a: &Ambiente, r: &Richiesta) -> Result<Perimetro, Motivo> {
    Perimetro::nuovo(r, a.sistema.as_ref().map_err(|m| *m)?, a.fissa, a.risolvi, &*a.esiste, a.file_system).map_err(|_| Motivo::FuoriPerimetro)
}

/// Le cartelle dove leggere era un rischio accettato e agire no: un repository git, anche bare, in qualunque cartella
/// sopra; un disco montato in una cartella; la `AppData` di qualcuno, spostata e senza più il suo nome. Se non si può
/// sapere, no.
fn luogo_ammesso(a: &Ambiente, cartella: &Path) -> Result<(), Motivo> {
    let puo_esserci = |p: PathBuf| !matches!((a.esiste)(&p), Ok(false));
    let tutti = |c: &Path, nomi: [&str; 3]| nomi.into_iter().all(|n| puo_esserci(c.join(n)));
    let vietata = |c: &Path| puo_esserci(c.join(".git")) || tutti(c, ["HEAD", "objects", "refs"]) || tutti(c, ["Local", "LocalLow", "Roaming"]);
    if !(a.volume_di_lettera)(cartella) || cartella.ancestors().any(vietata) {
        return Err(Motivo::FuoriPerimetro);
    }
    Ok(())
}

fn nuvola(a: &Ambiente, p: &Perimetro, cartella: &Path) -> Nuvola {
    nuvola_di(p, &(a.onedrive)(), &*a.attributi, cartella)
}

pub(crate) fn da_errore(e: &io::Error) -> Motivo {
    match e.raw_os_error().map(|n| n as u32) {
        Some(n) if n == ERROR_SHARING_VIOLATION.0 || n == ERROR_LOCK_VIOLATION.0 => Motivo::InUso,
        _ if e.kind() == io::ErrorKind::NotFound => Motivo::Sparito,
        _ => Motivo::NonRiuscito,
    }
}

fn da_lettura(l: Lettura) -> Motivo {
    if l == Lettura::Cambiato { Motivo::Cambiato } else { Motivo::NonRiuscito }
}

pub(crate) fn apri(p: &Path, accesso: u32, condivide: u32, opzioni: u32) -> io::Result<File> {
    File::options().access_mode(accesso).share_mode(condivide).custom_flags(opzioni).open(p)
}

/// Il file o la cartella di quel nome, un collegamento compreso, senza poterne leggere il contenuto. Non è d'intralcio a
/// nessuno, e resta attaccato al file anche se cambia nome.
pub(crate) fn filo(p: &Path) -> io::Result<File> {
    let tutto = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;
    apri(p, FILE_READ_ATTRIBUTES.0, tutto, (FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
}

/// Come si tiene aperto il file mentre lo si controlla.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presa {
    /// Nessun altro lo può aprire: se qualcuno lo tiene già aperto, anche solo per leggere, non si tocca.
    Cestino,
    /// Lo stesso, e lo si può rinominare da qui.
    Sposta,
    /// Gli altri lo possono leggere, e basta. Può avere più nomi e stare nel cloud, se il contenuto è già sul disco.
    Resta,
}

/// Perché un file si rifiuta, e dov'è se si era già mosso.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) struct Rifiuto {
    pub motivo: Motivo,
    /// Pieno solo se non è più dov'era e il posto si conosce.
    pub ora_in: Option<PathBuf>,
    /// Dimensione e impronta di ciò che c'è in `ora_in`, se si è potuto rileggere.
    pub misura: Option<(u64, String)>,
    /// Non si sa più dov'è.
    pub perso: bool,
}

impl From<Motivo> for Rifiuto {
    fn from(motivo: Motivo) -> Self {
        Self { motivo, ora_in: None, misura: None, perso: false }
    }
}

/// Il rifiuto di un file aperto che stava in `era`: dice dov'è adesso, e che contenuto ha se non è più lì. Se intanto è stato
/// eliminato, il motivo è quello.
pub(crate) fn rifiuto(f: &File, era: &Path, motivo: Motivo) -> Rifiuto {
    if eliminato(f) {
        return Motivo::EliminatoPerSempre.into();
    }
    match dove_sta(f) {
        Some(ora) if ora == era => motivo.into(),
        Some(ora) => altrove(f, ora, motivo),
        None => Rifiuto { perso: true, ..motivo.into() },
    }
}

/// Il rifiuto che indica un file aperto, in `ora`. Da `f` si legge se si può: chi lo tiene in esclusiva non lo potrebbe
/// riaprire; un filo invece non legge, e lo si riapre controllando che sia lui.
pub(crate) fn altrove(f: &File, ora: PathBuf, motivo: Motivo) -> Rifiuto {
    let riaperto = || riapri_per_leggere(&ora).ok().filter(|r| sistema::identita(r).is_some_and(|i| sistema::identita(f) == Some(i)));
    let misura = misura_adesso(f, &ora).ok().or_else(|| misura_adesso(&riaperto()?, &ora).ok());
    Rifiuto { motivo, ora_in: Some(ora), misura, perso: false }
}

/// Riapre nel posto nuovo un file appena mosso, in modo che nessuno lo possa scrivere e lo si possa ancora rinominare.
/// Appena arriva un antivirus può tenerlo per un attimo: si aspetta al più due secondi.
pub(crate) fn riapri(p: &Path) -> Result<File, Motivo> {
    aspetta_e_apri(p, GENERIC_READ.0 | DELETE.0, FILE_SHARE_READ.0)
}

fn aspetta_e_apri(p: &Path, accesso: u32, condivide: u32) -> Result<File, Motivo> {
    let fino = Instant::now() + Duration::from_secs(2);
    loop {
        match apri(p, accesso, condivide, (FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OPEN_REPARSE_POINT).0).map_err(|e| da_errore(&e)) {
            Err(Motivo::InUso) if Instant::now() < fino => std::thread::sleep(Duration::from_millis(50)),
            esito => return esito,
        }
    }
}

/// Riapre un file che può essere di un altro programma, solo per leggerlo: nessuno lo può scrivere, ma chi lo possiede lo
/// può rinominare ed eliminare.
fn riapri_per_leggere(p: &Path) -> Result<File, Motivo> {
    aspetta_e_apri(p, GENERIC_READ.0, FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
}

/// Un file controllato e tenuto aperto.
pub(crate) struct Preso {
    pub file: File,
    /// Lo segue ovunque vada.
    pub filo: File,
    pub com_era: Trovato,
    pub stato: Stato,
    /// Riletta adesso, 64 cifre esadecimali.
    pub impronta: String,
}

impl Preso {
    /// Se non è cambiato niente dall'ultimo controllo: identità, dimensione, date e posto.
    pub fn ancora_lui(&self) -> Result<(), Motivo> {
        impronte::ancora_lui(&self.file, &self.com_era, self.stato).map_err(da_lettura)
    }

    /// Ciò che la shell deve ritrovare quando sta per toccarlo.
    pub fn atteso(&self) -> Atteso {
        Atteso { identita: self.stato.identita, byte: self.com_era.byte, modificato: self.com_era.modificato }
    }

    /// Lascia il file libero di essere spostato da altri, ma non scritto, e ricontrolla che sia ancora lui.
    pub fn allenta(&mut self) -> Result<(), Motivo> {
        self.lascia()?;
        let condivide = FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0;
        self.file = apri(&self.com_era.percorso, GENERIC_READ.0, condivide, FILE_FLAG_OPEN_NO_RECALL.0).map_err(|e| da_errore(&e))?;
        self.ancora_lui()
    }

    /// Non lo tiene più, se non col filo, e ricontrolla che sia ancora lui.
    pub fn lascia(&mut self) -> Result<(), Motivo> {
        self.file = self.filo.try_clone().map_err(|e| da_errore(&e))?;
        self.ancora_lui()
    }
}

/// Non si ferma e non aspetta.
pub(crate) struct Sempre;

impl Controllo for Sempre {
    fn prosegui(&self) -> bool {
        true
    }
}

/// Un file aperto, prima di guardare se è quello giusto.
struct Aperto<'a> {
    percorso: &'a Path,
    file: File,
    filo: File,
    byte: u64,
    modificato: SystemTime,
}

/// Apre un file normale, col contenuto sul disco, che sta proprio dove dice `percorso`.
fn prendi<'a>(a: &Ambiente, percorso: &'a Path, presa: Presa, non_lui: Option<(u64, u64)>) -> Result<Aperto<'a>, Motivo> {
    let attributi = (a.nell_elenco)(percorso).map_err(|e| da_errore(&e))?;
    if attributi & CARTELLA != 0 {
        return Err(Motivo::Cambiato);
    }
    if sistema::solo_cloud(attributi) {
        return Err(Motivo::NelCloud);
    }
    if attributi & PUNTO_DI_ANALISI != 0 {
        match a.attributi.reparse(percorso) {
            Ok(Reparse::Nessuno) => {}
            Ok(Reparse::Cloud) if presa == Presa::Resta => {}
            Ok(Reparse::Cloud) => return Err(Motivo::NelCloud),
            _ => return Err(Motivo::FuoriPerimetro),
        }
    }
    let filo = filo(percorso).map_err(|e| da_errore(&e))?;
    let identita = sistema::identita(&filo).ok_or(Motivo::NonRiuscito)?;
    if non_lui == Some(identita) {
        return Err(Motivo::StessoFile);
    }
    if presa != Presa::Resta {
        match sistema::nomi_della(&filo) {
            Some(1) => {}
            Some(_) => return Err(Motivo::StessoFile),
            None => return Err(Motivo::NonRiuscito),
        }
    }
    // Lettera per lettera: in una cartella che distingue le maiuscole `a` e `A` sono due file.
    if dove_sta(&filo).as_deref() != Some(percorso) {
        return Err(Motivo::FuoriPerimetro);
    }
    let (accesso, condivide) = match presa {
        Presa::Cestino => (GENERIC_READ.0, 0),
        Presa::Sposta => (GENERIC_READ.0 | DELETE.0, 0),
        Presa::Resta => (GENERIC_READ.0, FILE_SHARE_READ.0),
    };
    let file = apri(percorso, accesso, condivide, FILE_FLAG_OPEN_NO_RECALL.0).map_err(|e| da_errore(&e))?;
    if sistema::identita(&file) != Some(identita) {
        return Err(Motivo::Cambiato);
    }
    let m = file.metadata().map_err(|e| da_errore(&e))?;
    let modificato = m.modified().map_err(|e| da_errore(&e))?;
    Ok(Aperto { percorso, file, filo, byte: m.len(), modificato })
}

/// Legge tutto il file e ne calcola l'impronta, senza passare dall'indice del motore.
fn leggi(aperto: Aperto<'_>, nuvola: Nuvola) -> Result<Preso, Motivo> {
    let Aperto { percorso, file, filo, byte, modificato } = aperto;
    let com_era = Trovato { percorso: percorso.to_path_buf(), byte, modificato, nuvola, nascosto: false };
    let (stato, impronta) = impronta_di(&file, &com_era)?;
    Ok(Preso { file, filo, com_era, stato, impronta })
}

/// Dimensione e impronta di un file riaperto in `p`, com'è adesso.
pub(crate) fn misura_adesso(file: &File, p: &Path) -> Result<(u64, String), Motivo> {
    let m = file.metadata().map_err(|e| da_errore(&e))?;
    let modificato = m.modified().map_err(|e| da_errore(&e))?;
    let t = Trovato { percorso: p.to_path_buf(), byte: m.len(), modificato, nuvola: Nuvola::NonSiSa, nascosto: false };
    impronta_di(file, &t).map(|(_, i)| (t.byte, i))
}

/// L'impronta di tutto il file aperto, riletta adesso.
fn impronta_di(file: &File, t: &Trovato) -> Result<(Stato, String), Motivo> {
    let stato = impronte::controlla(file, t).map_err(da_lettura)?;
    match impronte::intero_della(file, t, stato, &Sempre) {
        Some(Lettura::Fatta(i)) => Ok((stato, esadecimale(&i))),
        Some(l) => Err(da_lettura(l)),
        None => Err(Motivo::NonRiuscito),
    }
}

/// Un file di un lotto, coi controlli del brief nel loro ordine. `non_lui` è l'identità del file che resta.
pub(crate) fn prendi_provato(a: &Ambiente, r: &Richiesta, prova: &Prova, presa: Presa, non_lui: Option<(u64, u64)>) -> Result<Preso, Motivo> {
    let percorso = Path::new(&prova.percorso);
    let cartella = percorso.parent().filter(|_| componenti(percorso).is_some()).ok_or(Motivo::FuoriPerimetro)?;
    let p = perimetro(a, r)?;
    if !p.cartella_ammessa(cartella) || !p.cartella_ammessa(percorso) {
        return Err(Motivo::FuoriPerimetro);
    }
    luogo_ammesso(a, cartella)?;
    let aperto = prendi(a, percorso, presa, non_lui)?;
    if Recenti::nuovi((a.adesso)(), r.ore_recente).almeno(ORE_RECENTE).comprende(aperto.modificato) {
        return Err(Motivo::Recente);
    }
    let nuvola = nuvola(a, &p, cartella);
    if !(nuvola == Nuvola::No || nuvola == Nuvola::Si && presa == Presa::Resta) {
        return Err(Motivo::NelCloud);
    }
    if aperto.byte != prova.byte || secondi(aperto.modificato) != prova.modificato {
        return Err(Motivo::Cambiato);
    }
    if presa != Presa::Resta {
        solo_flussi_noti(&aperto.file)?;
    }
    let preso = leggi(aperto, nuvola)?;
    if prova.impronta.as_ref().is_some_and(|i| *i != preso.impronta) {
        return Err(Motivo::Cambiato);
    }
    Ok(preso)
}

/// Un file da rimettere a posto: conta che il contenuto sia quello, non da quanto non si tocca.
pub(crate) fn prendi_da_rimettere(a: &Ambiente, percorso: &Path, byte: u64, impronta: &str, nel_cestino: bool, r: &Richiesta) -> Result<Preso, Motivo> {
    let c = componenti(percorso).ok_or(Motivo::FuoriPerimetro)?;
    let cartella = percorso.parent().ok_or(Motivo::FuoriPerimetro)?;
    if (a.nel_cestino)(&c) != nel_cestino {
        return Err(Motivo::FuoriPerimetro);
    }
    let presa = if nel_cestino {
        // Del Cestino si guarda solo che stia su un disco del PC, non montato altrove.
        if !(a.fissa)(cartella) || !(a.volume_di_lettera)(cartella) {
            return Err(Motivo::FuoriPerimetro);
        }
        Presa::Cestino
    } else {
        if !arrivo(a, r, cartella)?.mancano.is_empty() {
            return Err(Motivo::Sparito);
        }
        Presa::Sposta
    };
    let aperto = prendi(a, percorso, presa, None)?;
    if aperto.byte != byte {
        return Err(Motivo::Cambiato);
    }
    let preso = leggi(aperto, Nuvola::No)?;
    if preso.impronta != impronta { Err(Motivo::Cambiato) } else { Ok(preso) }
}

/// Una cartella dove si può mettere un file.
pub(crate) struct Arrivo {
    /// La più profonda che c'è già.
    pub esistente: PathBuf,
    /// Quelle da creare, dalla più esterna.
    pub mancano: Vec<PathBuf>,
}

/// Controlla una cartella d'arrivo coi divieti di una radice, più il cloud. Della richiesta contano le escluse e le
/// cartelle nel cloud. Non crea niente.
pub(crate) fn arrivo(a: &Ambiente, r: &Richiesta, dove: &Path) -> Result<Arrivo, Motivo> {
    let fuori = Motivo::FuoriPerimetro;
    let scritta = componenti(dove).ok_or(fuori)?;
    // Una `.git` nuova farebbe un repository di ciò che le sta intorno.
    if scritta.iter().any(|n| n == ".git") {
        return Err(fuori);
    }
    // Prima l'unità: cercare una cartella in rete sveglierebbe chi sta in rete.
    if (a.nel_cestino)(&scritta) || !(a.fissa)(dove.ancestors().last().ok_or(fuori)?) {
        return Err(fuori);
    }
    let mut mancano = Vec::new();
    let mut esistente = None;
    for c in dove.ancestors() {
        match (a.esiste)(c) {
            Ok(true) => {
                esistente = Some(c);
                break;
            }
            Ok(false) => mancano.push(c.to_path_buf()),
            Err(_) => return Err(Motivo::NonRiuscito),
        }
    }
    mancano.reverse();
    let esistente = esistente.ok_or(fuori)?;
    let testo = esistente.to_str().ok_or(fuori)?.to_owned();
    let p = perimetro(a, &Richiesta { radici: vec![testo], scaricati: Vec::new(), ..r.clone() })?;
    // Scritta per dove porta davvero, e niente di ciò che manca vietato per nome.
    let vera = p.radici().first().and_then(|v| componenti(v));
    if vera != componenti(esistente) || !p.cartella_ammessa(dove) {
        return Err(fuori);
    }
    luogo_ammesso(a, esistente)?;
    if nuvola(a, &p, esistente) != Nuvola::No {
        return Err(Motivo::NelCloud);
    }
    Ok(Arrivo { esistente: esistente.to_path_buf(), mancano })
}

/// Dove sta adesso il file aperto, senza `\\?\`. `None` se non c'è più, o se il posto non ha un nome normale.
pub(crate) fn dove_sta(f: &File) -> Option<PathBuf> {
    sistema::percorso_della(f, Path::new("")).ok().and_then(risolto).map(|(p, _)| p)
}

fn maniglia(f: &File) -> HANDLE {
    HANDLE(f.as_raw_handle())
}

/// Se il file aperto è stato eliminato, o lo sarà appena si chiude.
pub(crate) fn eliminato(f: &File) -> bool {
    let mut info = FILE_STANDARD_INFO::default();
    // SAFETY: `f` è aperto per tutta la chiamata; `info` è la struttura che `FileStandardInfo` riempie, con la sua misura.
    let letta = unsafe { GetFileInformationByHandleEx(maniglia(f), FileStandardInfo, (&raw mut info).cast(), size_of::<FILE_STANDARD_INFO>() as u32) };
    letta.is_ok() && (info.DeletePending || info.NumberOfLinks == 0)
}

/// Passa solo un file col contenuto e, al più, il segno che Windows mette ai file scaricati.
fn solo_flussi_noti(f: &File) -> Result<(), Motivo> {
    // Parole da otto byte: la struttura vuole quell'allineamento.
    let mut dati = vec![0u64; 512];
    loop {
        let misura = u32::try_from(dati.len() * 8).map_err(|_| Motivo::FlussiNascosti)?;
        // SAFETY: `f` è aperto per tutta la chiamata; `dati` è scrivibile per `misura` byte e allineato a otto.
        match unsafe { GetFileInformationByHandleEx(maniglia(f), FileStreamInfo, dati.as_mut_ptr().cast::<c_void>(), misura) } {
            Ok(()) => break,
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => dati.resize(dati.len() * 2, 0),
            Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => return Ok(()),
            Err(_) => return Err(Motivo::NonRiuscito),
        }
    }
    let byte: Vec<u8> = dati.iter().flat_map(|n| n.to_ne_bytes()).collect();
    if nomi_dei_flussi(&byte).ok_or(Motivo::NonRiuscito)?.iter().all(|n| n == "::$DATA" || n.eq_ignore_ascii_case(":Zone.Identifier:$DATA")) {
        Ok(())
    } else {
        Err(Motivo::FlussiNascosti)
    }
}

/// I nomi in un elenco di `FILE_STREAM_INFO`. `None` se è rovinato.
fn nomi_dei_flussi(byte: &[u8]) -> Option<Vec<String>> {
    /// Dove comincia il nome: due numeri da 4 byte e due da 8.
    const NOME: usize = 24;
    let numero = |da: usize| Some(u32::from_ne_bytes(byte.get(da..da + 4)?.try_into().ok()?) as usize);
    let (mut nomi, mut da) = (Vec::new(), 0);
    loop {
        let (prossimo, lungo) = (numero(da)?, numero(da + 4)?);
        let nome: Vec<u16> = byte.get(da + NOME..da + NOME + lungo)?.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c)).collect();
        // Un nome non Unicode resta diverso da quelli noti.
        nomi.push(String::from_utf16_lossy(&nome));
        if prossimo == 0 {
            return Some(nomi);
        }
        da += prossimo;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flussi_di_un_file() {
        let t = tempfile::tempdir().unwrap();
        // Non un nome di una lettera: con `:` sarebbe un'unità.
        let p = t.path().join("uno");
        fs::write(&p, "x").unwrap();
        let guarda = || solo_flussi_noti(&File::open(&p).unwrap());
        assert_eq!(guarda(), Ok(()));
        fs::write(t.path().join("uno:Zone.Identifier"), "[ZoneTransfer]").unwrap();
        assert_eq!(guarda(), Ok(()));
        // Tanti da non stare nel primo spazio provato.
        for n in 0..200 {
            fs::write(t.path().join(format!("uno:flusso-inventato-{n:03}")), "x").unwrap();
        }
        assert_eq!(guarda(), Err(Motivo::FlussiNascosti));
        fs::write(t.path().join("due"), "x").unwrap();
        fs::write(t.path().join("due:Zone.Identifier.altro"), "x").unwrap();
        assert_eq!(solo_flussi_noti(&File::open(t.path().join("due")).unwrap()), Err(Motivo::FlussiNascosti));
        assert_eq!(nomi_dei_flussi(&[0; 20]), None);
    }

    #[test]
    fn attributi_dall_elenco() {
        let t = tempfile::tempdir().unwrap();
        let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
        fs::write(base.join("a"), "x").unwrap();
        assert_eq!(attributi_nell_elenco(&base.join("a")).unwrap() & CARTELLA, 0);
        assert_ne!(attributi_nell_elenco(&base).unwrap() & CARTELLA, 0);
        assert_eq!(da_errore(&attributi_nell_elenco(&base.join("manca")).unwrap_err()), Motivo::Sparito);
    }

    /// Il file può essere di un altro programma, che mentre lo si legge lo deve poter rinominare ed eliminare.
    #[test]
    fn rileggere_un_file_altrui_non_lo_blocca() {
        let t = tempfile::tempdir().unwrap();
        let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
        let (a, b) = (base.join("a"), base.join("b"));
        fs::write(&a, "x").unwrap();
        let f = riapri_per_leggere(&a).unwrap();
        assert!(fs::write(&a, "altro").is_err(), "finché si legge non cambia");
        fs::rename(&a, &b).unwrap();
        fs::remove_file(&b).unwrap();
        assert!(eliminato(&f));
    }

    /// Il filo non intralcia, segue il file, e sa se è stato eliminato.
    #[test]
    fn il_filo_segue_il_file() {
        let t = tempfile::tempdir().unwrap();
        let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
        let (a, b) = (base.join("a"), base.join("b"));
        fs::write(&a, "x").unwrap();
        let f = filo(&a).unwrap();
        assert!(apri(&a, GENERIC_READ.0 | DELETE.0, 0, 0).is_ok(), "non conta come aperto");
        fs::rename(&a, &b).unwrap();
        assert_eq!((dove_sta(&f), eliminato(&f)), (Some(b.clone()), false));
        fs::remove_file(&b).unwrap();
        assert!(eliminato(&f));
    }
}
