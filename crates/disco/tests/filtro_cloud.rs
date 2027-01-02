//! Una radice sincronizzata vera, e il filtro dei file nel cloud (`CldFlt`) che la gestisce. Solo su GitHub Actions: cambia
//! il sistema.
//!
//! Il filtro attaccato o no vale per tutto il volume, quindi per ogni prova di ogni processo. Per questo sta qui da sola:
//! `cargo test` esegue un file di prove per volta, e in questo ce n'è una. Alla fine il volume torna com'era, anche se cade:
//! il risultato delle altre non dipende da quando gira lei. **Non aggiungere qui altre prove.**
//!
//! Pagine ufficiali, lette il 2/1/2027 (https://learn.microsoft.com/en-us/…):
//! - «Tools for Minifilter Development and Testing» (windows-hardware/drivers/ifs/development-and-testing-tools): `fltmc`
//!   serve anche a «attach or detach minifilter drivers from volumes».
//! - `FilterDetach` (windows/win32/api/fltuser/nf-fltuser-filterdetach): il volume può essere «a drive letter».
//! - «Build a Cloud Sync Engine» (windows/win32/cfapi/build-a-cloud-file-sync-engine): il filtro «always hides its reparse
//!   points from all applications except for sync engines and processes whose main image resides under %systemroot%». Per
//!   questo il tag si chiede anche a `fsutil`.
//! - `CfRegisterSyncRoot` e `CfUnregisterSyncRoot` (windows/win32/api/cfapi/…), `GetFileInformationByHandleEx`
//!   (windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex).
#![cfg(windows)]

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use disco::sistema::{reparse_di, sincronizzata};
use windows_sys::Win32::Storage::CloudFilters::*;
use windows_sys::Win32::Storage::FileSystem::{
    FileAttributeTagInfo, GetFileInformationByHandleEx, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
};

const FILTRO: &str = "CldFlt";
/// Oltre, un comando si chiude: staccare un filtro può restare in attesa.
const ATTESA: Duration = Duration::from_secs(20);

/// Si vede anche quando la prova riesce.
fn di(cosa: &str) {
    let _ = io::stderr().write_all(format!("\n{cosa}\n").as_bytes());
}

/// `None` = saltata, prima di toccare qualunque cosa.
fn solo_su_github() -> Option<()> {
    let gira = std::env::var_os("CI").is_some();
    let che_cosa = if gira { "GIRA" } else { "SALTATO: gira solo su GitHub Actions (registra una radice e stacca un filtro)" };
    di(&format!("{che_cosa}: {}", std::thread::current().name().unwrap_or_default()));
    gira.then_some(())
}

/// Un comando di Windows: se è riuscito, e ciò che ha scritto.
fn comando(nome: &str, argomenti: &[&str]) -> (bool, String) {
    let mut figlio = match Command::new(nome).args(argomenti).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(f) => f,
        Err(e) => return (false, format!("non parte: {e}")),
    };
    let da = Instant::now();
    while figlio.try_wait().unwrap().is_none() {
        if da.elapsed() > ATTESA {
            let _ = figlio.kill();
            let _ = figlio.wait();
            return (false, "BLOCCATO".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let uscita = figlio.wait_with_output().unwrap();
    let testo = [uscita.stdout, uscita.stderr].map(|b| String::from_utf8_lossy(&b).into_owned()).concat();
    (uscita.status.success(), testo)
}

fn in_riga(testo: &str) -> String {
    testo.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fltmc(argomenti: &[&str]) {
    let (riuscito, testo) = comando("fltmc.exe", argomenti);
    di(&format!("FILTRO: fltmc {}: {}; {}", argomenti.join(" "), if riuscito { "riuscito" } else { "NON riuscito" }, in_riga(&testo)));
}

/// Se il filtro è attaccato al volume. `None` = non si sa.
fn attaccato(volume: &str) -> Option<bool> {
    let (riuscito, testo) = comando("fltmc.exe", &["instances"]);
    riuscito.then(|| {
        testo.lines().any(|r| {
            let mut parole = r.split_whitespace();
            parole.next().is_some_and(|f| f.eq_ignore_ascii_case(FILTRO)) && parole.next().is_some_and(|v| v.eq_ignore_ascii_case(volume))
        })
    })
}

fn largo(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn registra(radice: &[u16], come_flag: CF_REGISTER_FLAGS) -> i32 {
    let nome = largo(Path::new("Prova inventata"));
    // SAFETY: strutture di soli numeri e puntatori, per cui tutti zeri è un valore valido.
    let (mut chi, mut come): (CF_SYNC_REGISTRATION, CF_SYNC_POLICIES) = unsafe { std::mem::zeroed() };
    chi.StructSize = size_of::<CF_SYNC_REGISTRATION>() as u32;
    (chi.ProviderName, chi.ProviderVersion) = (nome.as_ptr(), nome.as_ptr());
    come.StructSize = size_of::<CF_SYNC_POLICIES>() as u32;
    (come.Hydration.Primary, come.Population.Primary) = (CF_HYDRATION_POLICY_FULL, CF_POPULATION_POLICY_FULL);
    // SAFETY: i testi finiscono con uno zero e, come le strutture, vivono per tutta la chiamata.
    unsafe { CfRegisterSyncRoot(radice.as_ptr(), &chi, &come, come_flag) }
}

/// Il volume e la radice: qualunque cosa succeda, alla fine tornano com'erano.
struct ComEra {
    volume: String,
    /// Se all'inizio il filtro era attaccato.
    prima: Option<bool>,
    radice: Vec<u16>,
    registrata: bool,
}

impl ComEra {
    /// Il filtro di nuovo al suo posto: senza, la radice non si può togliere.
    fn attacca(&self) {
        if attaccato(&self.volume) == Some(true) {
            return;
        }
        fltmc(&["attach", FILTRO, &self.volume]);
        if self.registrata && attaccato(&self.volume) != Some(true) {
            // Registrando, Windows lo attacca da solo.
            di(&format!("FILTRO: riattaccato registrando di nuovo: {:#010x}", registra(&self.radice, CF_REGISTER_FLAG_UPDATE)));
        }
    }

    fn togli_radice(&mut self) -> i32 {
        // SAFETY: il testo finisce con uno zero e vive per tutta la chiamata.
        let esito = unsafe { CfUnregisterSyncRoot(self.radice.as_ptr()) };
        self.registrata = esito != 0;
        esito
    }

    fn rimetti(&mut self) {
        if self.registrata {
            self.attacca();
            let esito = self.togli_radice();
            if esito != 0 {
                di(&format!("FILTRO: RADICE NON TOLTA {esito:#010x}"));
            }
        }
        match self.prima {
            Some(true) => self.attacca(),
            Some(false) if attaccato(&self.volume) != Some(false) => fltmc(&["detach", FILTRO, &self.volume]),
            _ => {}
        }
    }
}

impl Drop for ComEra {
    fn drop(&mut self) {
        self.rimetti();
        let adesso = attaccato(&self.volume);
        let esito = if adesso == self.prima && adesso.is_some() { "il volume è com'era" } else { "VOLUME NON RIMESSO COM'ERA" };
        di(&format!("FILTRO alla fine: {esito} (prima {:?}, adesso {adesso:?})", self.prima));
    }
}

/// La risposta com'è: si riconosce anche quella che per il prodotto vuol dire «non si sa».
fn risposta(p: &Path) -> String {
    match sincronizzata(p) {
        Ok(true) => "0x00000000 (sì)".into(),
        Ok(false) => "0x80070186 (no)".into(),
        // `0x8007…` viene da `CfGetSyncRootInfoByHandle`; un numero piccolo dall'apertura della cartella, che è prima.
        Err(e) => format!("{:#010x} (non si sa: {e})", e.raw_os_error().unwrap_or(0)),
    }
}

/// Attributi e tag come li dà Windows a questo processo.
fn grezzi(p: &Path) -> io::Result<String> {
    let f = File::options().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(p)?;
    let mut info = FILE_ATTRIBUTE_TAG_INFO { FileAttributes: 0, ReparseTag: 0 };
    // SAFETY: `f` resta aperto per tutta la chiamata; `info` è la struttura che `FileAttributeTagInfo` riempie, con la sua misura.
    let esito = unsafe {
        GetFileInformationByHandleEx(f.as_raw_handle() as _, FileAttributeTagInfo, (&raw mut info).cast(), size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32)
    };
    if esito == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(format!("attributi {:#010x}, tag {:#010x}", info.FileAttributes, info.ReparseTag))
}

/// Il tag secondo `fsutil`, a cui il filtro non lo nasconde. Solo la riga col numero: il resto sono i dati della radice.
fn per_fsutil(p: &Path) -> String {
    let (riuscito, testo) = comando("fsutil.exe", &["reparsepoint", "query", p.to_str().unwrap()]);
    let riga = testo.lines().find(|r| r.contains("0x")).or_else(|| testo.lines().find(|r| !r.trim().is_empty())).unwrap_or_default();
    format!("{}, {}", if riuscito { "c'è" } else { "nessuno" }, in_riga(riga))
}

/// Le cartelle e il file della prova.
struct Posti {
    radice: PathBuf,
    sotto: PathBuf,
    file: PathBuf,
    fuori: PathBuf,
}

impl Posti {
    fn descrivi(&self, quando: &str, volume: &str) {
        di(&format!("CLOUD [{quando}] filtro attaccato: {:?}", attaccato(volume)));
        for (nome, p) in [("radice", &self.radice), ("sotto", &self.sotto), ("fuori", &self.fuori)] {
            di(&format!("CLOUD [{quando}] {nome}: risposta {}; reparse_di {:?}; {:?}; fsutil: {}", risposta(p), reparse_di(p), grezzi(p), per_fsutil(p)));
        }
        // Un file normale nella radice: dal file da solo si vedrebbe che è nel cloud?
        di(&format!("CLOUD [{quando}] file nella radice: reparse_di {:?}; {:?}; fsutil: {}", reparse_di(&self.file), grezzi(&self.file), per_fsutil(&self.file)));
    }

    fn viste(&self) -> [Option<bool>; 3] {
        [&self.radice, &self.sotto, &self.fuori].map(|p| sincronizzata(p).ok())
    }
}

/// Una radice vera, registrata su una cartella temporanea e poi tolta; e che cosa risponde Windows se intanto il filtro non
/// c'è. Le risposte senza filtro si stampano soltanto.
#[test]
fn radice_sincronizzata_vera() {
    if solo_su_github().is_none() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let vera = fs::canonicalize(t.path()).unwrap();
    let base = PathBuf::from(vera.to_str().unwrap().strip_prefix(r"\\?\").unwrap());
    let volume = base.to_str().unwrap()[..2].to_owned();
    let sotto = base.join("radice").join("a").join("b");
    let posti = Posti { radice: base.join("radice"), file: sotto.join("inventato.txt"), sotto, fuori: base.join("fuori") };
    fs::create_dir_all(&posti.sotto).unwrap();
    fs::create_dir(&posti.fuori).unwrap();
    fs::write(&posti.file, "inventato").unwrap();

    let prima = attaccato(&volume);
    posti.descrivi("prima", &volume);
    let mut com_era = ComEra { volume: volume.clone(), prima, radice: largo(&posti.radice), registrata: false };
    let registrata = registra(&com_era.radice, CF_REGISTER_FLAG_NONE);
    // Se non si registra non si è provato niente: su GitHub Actions è un errore, non una prova riuscita.
    assert_eq!(registrata, 0, "NON GIRA: CfRegisterSyncRoot {registrata:#x}");
    com_era.registrata = true;
    posti.descrivi("registrata", &volume);
    let con_la_radice = posti.viste();

    fltmc(&["detach", FILTRO, &volume]);
    match attaccato(&volume) {
        Some(false) => posti.descrivi("registrata, SENZA FILTRO", &volume),
        Some(true) => di("CLOUD: il filtro non si stacca con una radice registrata, il caso peggiore NON si è provato"),
        None => di("CLOUD: non si sa se il filtro si è staccato, il caso peggiore NON si è provato"),
    }
    com_era.attacca();
    posti.descrivi("registrata, filtro rimesso", &volume);

    let tolta = com_era.togli_radice();
    posti.descrivi("tolta", &volume);
    let senza_radice = sincronizzata(&posti.sotto).ok();
    com_era.rimetti();
    posti.descrivi("alla fine", &volume);

    assert_eq!(tolta, 0, "CfUnregisterSyncRoot {tolta:#x}");
    assert_eq!(con_la_radice[..2], [Some(true); 2]);
    // Fuori non è mai un sì. Che sia un no non si pretende: un Windows può anche non saperlo.
    assert_ne!(con_la_radice[2], Some(true));
    assert_ne!(senza_radice, Some(true));
}
