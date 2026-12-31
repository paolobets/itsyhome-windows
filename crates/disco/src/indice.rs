//! Le impronte complete già calcolate, per non rileggere al giro dopo i file che non sono cambiati.
//!
//! È l'unica scrittura del motore: `disco-indice.jsonl` nella cartella `dati`, il suo temporaneo mentre
//! si riscrive, e `disco-motore.blocco`, vuoto, che fa lavorare un motore per volta. Con le stesse regole c'è
//! `disco-azioni.blocco`, del processo delle azioni.
//!
//! Una riga JSON per file. Si aggiunge in coda appena un'impronta è pronta, così un giro interrotto non la perde;
//! [`Indice::chiudi`] toglie poi le righe superate, e [`Indice::chiudi_senza_spariti`] anche quelle dei file che un
//! giro completo non ha più visto.
//!
//! Un'impronta vale solo se dimensione, data di modifica e `ChangeTime` del file sono ancora quelli. Non è una
//! prova del contenuto di adesso: un programma può falsare apposta anche il `ChangeTime`.
//!
//! In memoria non ci sono percorsi, solo la loro impronta: 80 byte a voce, più uno di servizio. La tabella
//! cresce a potenze di due: circa 21 MB con 200.000 voci, 42 a [`VOCI_MASSIME`] e 64 nel momento in cui raddoppia.
//!
//! `CreateFileW` (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew, letta il
//! 30/12/2026): con `dwShareMode` a zero «prevents other processes from opening a file or device if they request
//! delete, read, or write access»; la maniglia si chiude col processo, comunque finisca.
//!
//! `std::fs::rename` (https://doc.rust-lang.org/std/fs/fn.rename.html, letta il 30/12/2026): «replacing the
//! original file if `to` already exists».

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use disco_protocollo::Codice;
use serde::{Deserialize, Serialize};

use crate::impronte::{esadecimale, Impronta};
use crate::perimetro::risolto;
use crate::scorri::Trovato;
use crate::sistema;

const NOME: &str = "disco-indice.jsonl";
/// Nome fisso: uno lasciato da un arresto si butta, non si accumula.
const TEMPORANEO: &str = "disco-indice.tmp";
const BLOCCO: &str = "disco-motore.blocco";
const BLOCCO_AZIONI: &str = "disco-azioni.blocco";
/// Un indice più grande si butta e si ricomincia: le righe che servono ci stanno, il resto si è accumulato.
const BYTE_MASSIMI: u64 = 256 * 1024 * 1024;
/// Quanto si insiste se il blocco o l'indice è preso: un antivirus o una copia di riserva lo tengono per un attimo, un motore a lungo.
const INSISTI: Duration = Duration::from_secs(1);
/// Un percorso di Windows ha al più 32.767 caratteri: una riga più lunga non è nostra.
const RIGA_MASSIMA: usize = 256 * 1024;
/// Oltre non se ne aggiungono: quei file si rileggono a ogni giro. Da 458.753 voci la tabella raddoppierebbe
/// ancora, a 85 MB con un picco di 127.
const VOCI_MASSIME: usize = 450_000;

/// Nanosecondi da inizio 1970, negativi prima.
pub(crate) fn nanosecondi(t: SystemTime) -> i128 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(dopo) => dopo.as_nanos() as i128,
        Err(prima) => -(prima.duration().as_nanos() as i128),
    }
}

/// Una riga del file. Senza `Debug`: porta il percorso.
#[derive(Serialize, Deserialize)]
struct Riga {
    percorso: String,
    byte: u64,
    /// Nanosecondi da inizio 1970.
    modificato: i128,
    /// `ChangeTime` di Windows, o `ctime` in nanosecondi. Una riga che non lo ha non vale.
    cambio: i64,
    /// 64 cifre esadecimali.
    impronta: String,
}

/// La data è in due pezzi perché con un `i128` il segno `vista` costerebbe 16 byte a voce.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Voce {
    byte: u64,
    cambio: i64,
    impronta: Impronta,
    secondi: i64,
    nano: u32,
    /// In questo giro il file c'è.
    vista: bool,
}

impl Voce {
    fn dice_lo_stesso(&self, altra: &Self) -> bool {
        Self { vista: false, ..*self } == Self { vista: false, ..*altra }
    }
}

/// `None` se è fuori da ciò che un file system sa scrivere.
fn in_due(nanosecondi: i128) -> Option<(i64, u32)> {
    const UNO: i128 = 1_000_000_000;
    Some((i64::try_from(nanosecondi.div_euclid(UNO)).ok()?, nanosecondi.rem_euclid(UNO) as u32))
}

/// Al posto del percorso: i primi 128 bit del suo SHA-256.
fn chiave(percorso: &str) -> u128 {
    let somma = ring::digest::digest(&ring::digest::SHA256, percorso.as_bytes());
    somma.as_ref().iter().take(16).fold(0, |c, b| c << 8 | u128::from(*b))
}

/// Il percorso e la sua voce. `None` se la riga non è di quelle che scrive [`Indice::aggiungi`].
fn voce_da(riga: &[u8]) -> Option<(String, Voce)> {
    let r: Riga = serde_json::from_slice(riga).ok()?;
    let cifre = r.impronta.as_bytes();
    if cifre.len() != 64 || !cifre.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut impronta = [0; 32];
    for (n, byte) in impronta.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&r.impronta[2 * n..2 * n + 2], 16).ok()?;
    }
    let (secondi, nano) = in_due(r.modificato)?;
    Some((r.percorso, Voce { byte: r.byte, cambio: r.cambio, impronta, secondi, nano, vista: false }))
}

/// Legge la prossima riga, senza la sua fine; vuota se è più lunga di [`RIGA_MASSIMA`], che si salta senza
/// tenerla in memoria. `false` = finito.
fn prossima(r: &mut impl BufRead, riga: &mut Vec<u8>) -> io::Result<bool> {
    riga.clear();
    if r.by_ref().take(RIGA_MASSIMA as u64 + 1).read_until(b'\n', riga)? == 0 {
        return Ok(false);
    }
    if riga.last() == Some(&b'\n') {
        riga.pop();
    } else if riga.len() > RIGA_MASSIMA {
        r.skip_until(b'\n')?;
        riga.clear();
    }
    Ok(true)
}

/// Passa a `f` le righe non vuote e non smisurate.
fn righe_di(mut r: impl BufRead, mut f: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    let mut riga = Vec::new();
    while prossima(&mut r, &mut riga)? {
        if !riga.is_empty() {
            f(&riga)?;
        }
    }
    Ok(())
}

/// Finché esiste nessun altro motore, o nessun altro processo delle azioni, lavora con la stessa cartella `dati`: due motori
/// si toglierebbero a vicenda il temporaneo. Il file resta, vuoto: conta solo chi lo tiene aperto.
pub struct Blocco {
    _aperto: File,
}

impl Blocco {
    /// `MotoreGiaAperto` se ce l'ha un altro, ancora dopo un secondo; `DatiNonScrivibili` se non si può creare.
    pub fn prendi(dati: &Path) -> Result<Self, Codice> {
        Self::su(&dati.join(BLOCCO))
    }

    /// Quello del processo delle azioni, con gli stessi codici. Lo prende anche isola: se è libero, di quei processi non ne
    /// resta nessuno.
    pub fn delle_azioni(dati: &Path) -> Result<Self, Codice> {
        Self::su(&dati.join(BLOCCO_AZIONI))
    }

    /// Se in questa cartella lavora un processo delle azioni, anche uno rimasto da un'altra apertura di isola. Non crea niente.
    pub fn azioni_in_corso(dati: &Path) -> bool {
        let percorso = dati.join(BLOCCO_AZIONI);
        let mut come = File::options();
        come.write(true);
        matches!(insisti(|| da_solo(come.clone(), &percorso), |e| *e == Codice::MotoreGiaAperto), Err(Codice::MotoreGiaAperto))
    }

    fn su(percorso: &Path) -> Result<Self, Codice> {
        // Aprire un collegamento creerebbe un file altrove.
        if fs::symlink_metadata(percorso).is_ok_and(|m| !m.is_file()) {
            return Err(Codice::DatiNonScrivibili);
        }
        let mut come = File::options();
        come.write(true).create(true).truncate(false);
        insisti(|| da_solo(come.clone(), percorso), |e| *e == Codice::MotoreGiaAperto).map(|aperto| Self { _aperto: aperto })
    }
}

/// Riprova per al più [`INSISTI`] finché l'errore è `passeggero`.
fn insisti<T, E>(mut prova: impl FnMut() -> Result<T, E>, passeggero: impl Fn(&E) -> bool) -> Result<T, E> {
    let da = Instant::now();
    loop {
        match prova() {
            Err(e) if passeggero(&e) && da.elapsed() < INSISTI => thread::sleep(Duration::from_millis(50)),
            esito => return esito,
        }
    }
}

/// `ERROR_SHARING_VIOLATION`: un altro programma lo tiene aperto. Altrove aprire un file non lo toglie a nessuno.
fn in_uso(e: &io::Error) -> bool {
    cfg!(windows) && e.raw_os_error() == Some(32)
}

#[cfg(windows)]
fn da_solo(mut come: fs::OpenOptions, percorso: &Path) -> Result<File, Codice> {
    use std::os::windows::fs::OpenOptionsExt;
    come.share_mode(0).open(percorso).map_err(|e| if in_uso(&e) { Codice::MotoreGiaAperto } else { Codice::DatiNonScrivibili })
}

/// Altrove la condivisione non si toglie aprendo: si prende un blocco sul file.
#[cfg(not(windows))]
fn da_solo(come: fs::OpenOptions, percorso: &Path) -> Result<File, Codice> {
    let file = come.open(percorso).map_err(|_| Codice::DatiNonScrivibili)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(Codice::MotoreGiaAperto),
        Err(fs::TryLockError::Error(_)) => Err(Codice::DatiNonScrivibili),
    }
}

/// Apre in coda l'indice, o lo crea, e controlla sul file aperto che sia proprio lì e senza altri nomi: attraverso
/// un collegamento, anche fisico, si scriverebbe nel file di qualcun altro.
fn apri_in_coda(dati: &Path) -> io::Result<File> {
    let percorso = dati.join(NOME);
    let no = || io::Error::from(io::ErrorKind::InvalidInput);
    // Un percorso relativo dipenderebbe da dove è partito il processo.
    if !dati.is_absolute() || fs::symlink_metadata(&percorso).is_ok_and(|m| !m.is_file()) {
        return Err(no());
    }
    let file = File::options().read(true).append(true).create(true).open(&percorso)?;
    let forma = |p: PathBuf| risolto(p).map(|(_, c)| c).ok_or_else(no);
    let al_suo_posto = forma(sistema::percorso_della(&file, &percorso)?)? == forma(fs::canonicalize(dati)?.join(NOME))?;
    if !al_suo_posto || sistema::nomi_della(&file) != Some(1) {
        return Err(no());
    }
    Ok(file)
}

/// Le impronte note. `Debug` mostra solo quante sono.
pub struct Indice {
    voci: HashMap<u128, Voce>,
    /// Aperto in coda.
    file: File,
    dati: PathBuf,
    /// L'ultima riga è rimasta a metà: la prossima comincia da capo.
    a_capo: bool,
    massime: usize,
}

impl fmt::Debug for Indice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Indice").field("voci", &self.voci.len()).finish_non_exhaustive()
    }
}

impl Indice {
    /// Apre l'indice della cartella `dati`, che deve esistere, o ne comincia uno. Le righe illeggibili si
    /// ignorano: costano solo una rilettura. Uno oltre [`BYTE_MASSIMI`] si butta. `DatiNonScrivibili` se lì non si può
    /// scrivere, se il file dell'indice è un collegamento, anche fisico, o se un altro programma lo tiene per più di un secondo.
    pub fn apri(dati: &Path) -> Result<Self, Codice> {
        insisti(|| Self::da(dati, VOCI_MASSIME), in_uso).map_err(|_| Codice::DatiNonScrivibili)
    }

    fn da(dati: &Path, massime: usize) -> io::Result<Self> {
        let mut file = apri_in_coda(dati)?;
        if file.metadata()?.len() > BYTE_MASSIMI {
            // Aperto in coda non si può svuotare.
            drop(file);
            fs::remove_file(dati.join(NOME))?;
            file = apri_in_coda(dati)?;
        }
        let mut voci: HashMap<u128, Voce> = HashMap::new();
        // Se la lettura si rompe a metà vale ciò che si è letto.
        let _ = righe_di(BufReader::new(&file), |riga| {
            if let Some((percorso, voce)) = voce_da(riga) {
                let chiave = chiave(&percorso);
                // Una voce che c'è si aggiorna sempre: quella superata non deve restare.
                if voci.len() < massime || voci.contains_key(&chiave) {
                    voci.insert(chiave, voce);
                }
            }
            Ok(())
        });
        let mut ultimo = *b"\n";
        if file.metadata()?.len() > 0 {
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut ultimo)?;
        }
        Ok(Self { voci, file, dati: dati.to_path_buf(), a_capo: ultimo != *b"\n", massime })
    }

    fn voce(&self, t: &Trovato) -> Option<&Voce> {
        let voce = self.voci.get(&chiave(t.percorso.to_str()?))?;
        (voce.byte == t.byte && Some((voce.secondi, voce.nano)) == in_due(nanosecondi(t.modificato))).then_some(voce)
    }

    /// In questo giro questi file ci sono: le loro voci restano anche dopo [`chiudi_senza_spariti`](Self::chiudi_senza_spariti).
    pub(crate) fn visti(&mut self, file: &[Trovato]) {
        // Al primo giro non c'è niente da segnare.
        if self.voci.is_empty() {
            return;
        }
        for percorso in file.iter().filter_map(|t| t.percorso.to_str()) {
            if let Some(voce) = self.voci.get_mut(&chiave(percorso)) {
                voce.vista = true;
            }
        }
    }

    /// Se c'è una voce con la stessa dimensione e la stessa data. Non basta a fidarsene: serve [`cerca`](Self::cerca).
    pub(crate) fn conosce(&self, t: &Trovato) -> bool {
        self.voce(t).is_some()
    }

    /// L'impronta completa del file, se da allora non è cambiato. `cambio` è quello del file aperto
    /// (`sistema::cambio_della`): senza, non si può sapere e non si risponde.
    pub fn cerca(&self, t: &Trovato, cambio: Option<i64>) -> Option<Impronta> {
        self.voce(t).filter(|v| cambio == Some(v.cambio)).map(|v| v.impronta)
    }

    /// Conserva un'impronta **completa**, col `cambio` del file da cui è stata letta. Senza `cambio`, o oltre
    /// [`VOCI_MASSIME`], non fa niente. Anche se la scrittura fallisce, [`cerca`](Self::cerca) la trova fino a
    /// [`chiudi`](Self::chiudi).
    pub fn aggiungi(&mut self, t: &Trovato, cambio: Option<i64>, i: Impronta) -> io::Result<()> {
        // La visita dà solo nomi Unicode.
        let (Some(percorso), Some(cambio)) = (t.percorso.to_str(), cambio) else { return Ok(()) };
        let modificato = nanosecondi(t.modificato);
        let Some((secondi, nano)) = in_due(modificato) else { return Ok(()) };
        let voce = Voce { byte: t.byte, cambio, impronta: i, secondi, nano, vista: true };
        let chiave = chiave(percorso);
        if self.voci.len() >= self.massime && !self.voci.contains_key(&chiave) {
            return Ok(());
        }
        if self.voci.insert(chiave, voce).is_some_and(|c_era| c_era.dice_lo_stesso(&voce)) {
            return Ok(());
        }
        let mut riga = if self.a_capo { vec![b'\n'] } else { Vec::new() };
        serde_json::to_writer(&mut riga, &Riga { percorso: percorso.to_owned(), byte: voce.byte, modificato, cambio, impronta: esadecimale(&i) })?;
        riga.push(b'\n');
        // In una volta sola: un arresto può troncare al più l'ultima riga.
        let esito = self.file.write_all(&riga);
        self.a_capo = esito.is_err();
        esito
    }

    /// Riscrive l'indice senza le righe superate o illeggibili. Se non riesce resta quello di prima, buono.
    /// Le voci dei file spariti restano: un giro fermato può non aver visto tutto.
    pub fn chiudi(self) -> io::Result<()> {
        self.chiudi_con(&|_| true)
    }

    /// Come [`chiudi`](Self::chiudi), dopo un giro completo: tiene solo le voci dei file visti. Quelle dei file spariti, e
    /// delle cartelle che la richiesta non ha più, non restano scritte coi loro nomi e non rubano il posto a quelle nuove.
    /// Se un file non si è visto per un guasto passeggero, costa solo una rilettura.
    pub fn chiudi_senza_spariti(self) -> io::Result<()> {
        self.chiudi_con(&|voce| voce.vista)
    }

    fn chiudi_con(self, resta: &dyn Fn(&Voce) -> bool) -> io::Result<()> {
        let (nuovo, percorso) = (self.dati.join(TEMPORANEO), self.dati.join(NOME));
        // Quello di un arresto. Si toglie, non si riapre: se fosse un collegamento si scriverebbe altrove.
        match fs::remove_file(&nuovo) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let esito = self.riscrivi(&nuovo, resta).and_then(|()| fs::rename(&nuovo, percorso));
        if esito.is_err() {
            let _ = fs::remove_file(&nuovo);
        }
        esito
    }

    /// Copia in `nuovo` le righe che valgono e per cui `resta` dice sì, una volta ciascuna, e chiude l'indice vecchio.
    fn riscrivi(mut self, nuovo: &Path, resta: &dyn Fn(&Voce) -> bool) -> io::Result<()> {
        let mut scritto = BufWriter::new(File::options().write(true).create_new(true).open(nuovo)?);
        self.file.rewind()?;
        righe_di(BufReader::new(&self.file), |riga| {
            let Some((percorso, voce)) = voce_da(riga) else { return Ok(()) };
            let chiave = chiave(&percorso);
            if self.voci.get(&chiave).is_some_and(|v| v.dice_lo_stesso(&voce) && resta(v)) {
                self.voci.remove(&chiave);
                scritto.write_all(riga)?;
                scritto.write_all(b"\n")?;
            }
            Ok(())
        })?;
        // Sul disco prima della rinomina: dopo un arresto non deve restare un indice vuoto.
        scritto.into_inner()?.sync_all()
    }

    /// Da qui in poi le scritture falliscono, come col disco pieno.
    #[cfg(test)]
    pub(crate) fn rompi(&mut self) {
        self.file = File::open(self.dati.join(NOME)).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::prove::{collega, data};

    const CAMBIO: Option<i64> = Some(5);

    fn file(nome: &str, byte: u64, modificato: SystemTime) -> Trovato {
        Trovato { percorso: Path::new(r"C:\dati").join(nome), byte, modificato, nuvola: disco_protocollo::Nuvola::No, nascosto: false }
    }

    fn righe(t: &Path) -> Vec<String> {
        fs::read_to_string(t.join(NOME)).unwrap().lines().map(str::to_owned).collect()
    }

    /// Con le voci `a`, `b`, … e l'impronta tutta del loro numero.
    fn con_voci(t: &Path, quante: u8) -> Indice {
        let mut i = Indice::apri(t).unwrap();
        for n in 0..quante {
            i.aggiungi(&voce(n), CAMBIO, [n; 32]).unwrap();
        }
        i
    }

    fn voce(n: u8) -> Trovato {
        file(&char::from(b'a' + n).to_string(), 7, data())
    }

    #[test]
    fn indice_riusato() {
        let t = tempfile::tempdir().unwrap();
        let i = con_voci(t.path(), 2);
        assert_eq!(i.cerca(&voce(0), CAMBIO), Some([0; 32]), "anche subito");
        // Senza `chiudi`, come dopo un arresto, e poi con.
        drop(i);
        for _ in 0..2 {
            let i = Indice::apri(t.path()).unwrap();
            assert_eq!((i.cerca(&voce(0), CAMBIO), i.cerca(&voce(1), CAMBIO), i.cerca(&voce(2), CAMBIO)), (Some([0; 32]), Some([1; 32]), None));
            assert_eq!(i.cerca(&file("a", 7, data() + Duration::from_nanos(100)), CAMBIO), None, "data cambiata");
            assert_eq!(i.cerca(&file("a", 8, data()), CAMBIO), None, "dimensione cambiata");
            for cambio in [Some(6), Some(4), None] {
                assert_eq!(i.cerca(&voce(0), cambio), None, "{cambio:?}");
            }
            assert!(i.conosce(&voce(0)) && !i.conosce(&file("a", 8, data())) && !i.conosce(&voce(2)));
            i.chiudi().unwrap();
        }
        assert_eq!(righe(t.path()).len(), 2);
        assert_eq!(fs::read_dir(t.path()).unwrap().count(), 1, "nessun temporaneo");
    }

    #[test]
    fn com_e_scritta_una_riga() {
        let t = tempfile::tempdir().unwrap();
        let mut i = Indice::apri(t.path()).unwrap();
        i.aggiungi(&file("è\"1", 7, SystemTime::UNIX_EPOCH + Duration::new(1, 500)), CAMBIO, std::array::from_fn(|n| n as u8 * 8)).unwrap();
        let v: serde_json::Value = serde_json::from_str(&righe(t.path())[0]).unwrap();
        let impronta = "0008101820283038404850586068707880889098a0a8b0b8c0c8d0d8e0e8f0f8";
        let percorso = Path::new(r"C:\dati").join("è\"1");
        assert_eq!(v, serde_json::json!({ "percorso": percorso.to_str(), "byte": 7, "modificato": 1_000_000_500_i64, "cambio": 5, "impronta": impronta }));
    }

    #[test]
    fn date_prima_del_1970_e_lontane() {
        let lontano = Duration::from_secs(300 * 365 * 24 * 60 * 60);
        let epoca = SystemTime::UNIX_EPOCH;
        assert_eq!(nanosecondi(epoca - Duration::from_nanos(1500)), -1500);
        assert_eq!(nanosecondi(epoca), 0);
        assert_eq!(nanosecondi(epoca + Duration::new(2, 300)), 2_000_000_300);
        let t = tempfile::tempdir().unwrap();
        let date = [epoca - lontano, epoca - Duration::from_nanos(1500), epoca, epoca + lontano];
        let mut i = Indice::apri(t.path()).unwrap();
        for (n, d) in date.into_iter().enumerate() {
            i.aggiungi(&file(&n.to_string(), 1, d), CAMBIO, [n as u8; 32]).unwrap();
        }
        i.chiudi().unwrap();
        let i = Indice::apri(t.path()).unwrap();
        for (n, d) in date.into_iter().enumerate() {
            assert_eq!(i.cerca(&file(&n.to_string(), 1, d), CAMBIO), Some([n as u8; 32]));
        }
    }

    #[test]
    fn indice_rovinato_si_ricostruisce() {
        let t = tempfile::tempdir().unwrap();
        con_voci(t.path(), 3).chiudi().unwrap();
        let buone = righe(t.path());
        // Fra le righe buone: vuote, non JSON, non UTF-8, impronte sbagliate, una lunghissima.
        let mut testo = Vec::new();
        for (buona, rotta) in buone.iter().zip([&b"\n{}\n[1]\n\xFF\xFE\n"[..], &[b'x'; 3 * RIGA_MASSIMA], &[b' '; RIGA_MASSIMA + 1]]) {
            testo.extend_from_slice(rotta);
            testo.push(b'\n');
            testo.extend_from_slice(buona.as_bytes());
            testo.push(b'\n');
        }
        let corta = buone[0].replace("00\"}", "\"}");
        let strana = buone[0].replace("00\"}", "+1\"}");
        assert!(corta != buone[0] && strana != buone[0]);
        testo.extend_from_slice(format!("{corta}\n{strana}\n").as_bytes());
        fs::write(t.path().join(NOME), testo).unwrap();
        let i = Indice::apri(t.path()).unwrap();
        for n in 0..3 {
            assert_eq!(i.cerca(&voce(n), CAMBIO), Some([n; 32]), "{n}");
        }
        i.chiudi().unwrap();
        assert_eq!(righe(t.path()), buone);
        // Niente di buono: si ricomincia da zero.
        fs::write(t.path().join(NOME), [0u8; 5000]).unwrap();
        con_voci(t.path(), 1).chiudi().unwrap();
        assert_eq!(righe(t.path()), buone[..1]);
    }

    /// Le righe di prima, senza `cambio`, non dicono abbastanza: si buttano.
    #[test]
    fn riga_senza_cambio_non_vale() {
        let t = tempfile::tempdir().unwrap();
        con_voci(t.path(), 2).chiudi().unwrap();
        let r = righe(t.path());
        let vecchia = r[0].replace("\"cambio\":5,", "");
        assert_ne!(vecchia, r[0]);
        fs::write(t.path().join(NOME), format!("{vecchia}\n{}\n", r[1])).unwrap();
        let i = Indice::apri(t.path()).unwrap();
        assert!(!i.conosce(&voce(0)) && i.conosce(&voce(1)));
        i.chiudi().unwrap();
        assert_eq!(righe(t.path()), r[1..]);
        // E senza un `ChangeTime` non se ne scrivono.
        let mut i = Indice::apri(t.path()).unwrap();
        i.aggiungi(&voce(2), None, [2; 32]).unwrap();
        assert!(!i.conosce(&voce(2)));
        assert_eq!(righe(t.path()).len(), 1);
    }

    #[test]
    fn tetto_delle_voci() {
        let t = tempfile::tempdir().unwrap();
        drop(con_voci(t.path(), 3));
        // Una quarta riga, che aggiorna la prima voce.
        let nuova = file("a", 9, data());
        Indice::apri(t.path()).unwrap().aggiungi(&nuova, CAMBIO, [9; 32]).unwrap();
        let mut i = Indice::da(t.path(), 2).unwrap();
        assert_eq!((i.cerca(&nuova, CAMBIO), i.cerca(&voce(1), CAMBIO), i.cerca(&voce(2), CAMBIO)), (Some([9; 32]), Some([1; 32]), None));
        i.aggiungi(&voce(3), CAMBIO, [3; 32]).unwrap();
        assert_eq!((i.voci.len(), righe(t.path()).len()), (2, 4), "una nuova non entra");
        i.aggiungi(&voce(0), CAMBIO, [8; 32]).unwrap();
        assert_eq!(i.cerca(&voce(0), CAMBIO), Some([8; 32]), "una che c'è si aggiorna");
        i.chiudi().unwrap();
        assert_eq!(righe(t.path()).len(), 2);
        // I conti scritti in testa al modulo.
        assert_eq!(size_of::<(u128, Voce)>(), 80);
        const { assert!(VOCI_MASSIME <= (1 << 19) / 8 * 7) };
    }

    #[test]
    fn riga_smisurata_non_si_accumula() {
        let testo = [&vec![b'x'; 5 * RIGA_MASSIMA][..], b"\nbuona\n", &vec![b'y'; 2 * RIGA_MASSIMA]].concat();
        let mut lette = Vec::new();
        righe_di(&testo[..], |r| {
            lette.push(r.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(lette, [b"buona"]);
        let (mut r, mut riga) = (&testo[..], Vec::new());
        while prossima(&mut r, &mut riga).unwrap() {
            assert!(riga.capacity() <= 2 * RIGA_MASSIMA + 2, "{}", riga.capacity());
        }
    }

    /// Il PC si è spento mentre si scriveva: la riga nuova non si attacca a quella rotta.
    #[test]
    fn ultima_riga_troncata() {
        let t = tempfile::tempdir().unwrap();
        con_voci(t.path(), 2).chiudi().unwrap();
        let testo = fs::read(t.path().join(NOME)).unwrap();
        // Rotta a metà, o intera ma senza la fine della riga.
        for (tolti, resta) in [(20, None), (1, Some([1; 32]))] {
            fs::write(t.path().join(NOME), &testo[..testo.len() - tolti]).unwrap();
            let mut i = Indice::apri(t.path()).unwrap();
            assert_eq!(i.cerca(&voce(1), CAMBIO), resta);
            i.aggiungi(&voce(2), CAMBIO, [2; 32]).unwrap();
            i.aggiungi(&voce(3), CAMBIO, [3; 32]).unwrap();
            drop(i);
            let i = Indice::apri(t.path()).unwrap();
            assert_eq!([0, 1, 2, 3].map(|n| i.cerca(&voce(n), CAMBIO)), [Some([0; 32]), resta, Some([2; 32]), Some([3; 32])]);
        }
    }

    /// Il disco si riempie a metà di una riga e poi si libera: la riga dopo comincia da capo.
    #[test]
    fn scrittura_fallita_a_meta() {
        let t = tempfile::tempdir().unwrap();
        let mut i = con_voci(t.path(), 1);
        i.rompi();
        assert!(i.aggiungi(&voce(1), CAMBIO, [1; 32]).is_err());
        assert_eq!(i.cerca(&voce(1), CAMBIO), Some([1; 32]), "in questo giro vale lo stesso");
        i.file = File::options().read(true).append(true).open(t.path().join(NOME)).unwrap();
        i.file.write_all(b"{\"percorso\":\"C:").unwrap();
        i.aggiungi(&voce(2), CAMBIO, [2; 32]).unwrap();
        drop(i);
        let i = Indice::apri(t.path()).unwrap();
        assert_eq!([0, 1, 2].map(|n| i.cerca(&voce(n), CAMBIO)), [Some([0; 32]), None, Some([2; 32])]);
    }

    #[test]
    fn chiudi_toglie_le_voci_superate() {
        let t = tempfile::tempdir().unwrap();
        let mut i = con_voci(t.path(), 2);
        let nuova = file("a", 9, data() + Duration::from_secs(1));
        i.aggiungi(&nuova, CAMBIO, [9; 32]).unwrap();
        i.aggiungi(&nuova, CAMBIO, [9; 32]).unwrap();
        assert_eq!((i.cerca(&voce(0), CAMBIO), i.cerca(&nuova, CAMBIO)), (None, Some([9; 32])));
        assert_eq!(righe(t.path()).len(), 3, "la stessa voce non si riscrive");
        // Una doppia arrivata comunque.
        let doppia = righe(t.path())[2].clone();
        fs::write(t.path().join(NOME), righe(t.path()).join("\n") + "\n" + &doppia).unwrap();
        let tutte = righe(t.path());
        // Anche riaprendolo vince l'ultima.
        drop(i);
        Indice::apri(t.path()).unwrap().chiudi().unwrap();
        // La voce `b` resta anche se in questo giro nessuno l'ha cercata: il file può essere sparito o no.
        assert_eq!(righe(t.path()), tutte[1..3]);
    }

    #[test]
    fn temporaneo_vecchio_non_da_fastidio() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join(TEMPORANEO), "vecchio e molto più lungo di una riga nuova".repeat(50)).unwrap();
        con_voci(t.path(), 1).chiudi().unwrap();
        assert_eq!(righe(t.path()).len(), 1);
        assert!(!t.path().join(TEMPORANEO).exists());
    }

    /// Se non si riesce a riscriverlo resta com'era, buono.
    #[test]
    fn chiudi_fallito_lascia_il_vecchio() {
        let t = tempfile::tempdir().unwrap();
        let i = con_voci(t.path(), 2);
        let prima = righe(t.path());
        fs::create_dir(t.path().join(TEMPORANEO)).unwrap();
        assert!(i.chiudi().is_err());
        assert_eq!(righe(t.path()), prima);
        assert_eq!(Indice::apri(t.path()).unwrap().cerca(&voce(1), CAMBIO), Some([1; 32]));
    }

    #[test]
    fn dove_non_si_puo_scrivere() {
        let t = tempfile::tempdir().unwrap();
        let no = |p: &Path| assert_eq!(Indice::apri(p).unwrap_err(), Codice::DatiNonScrivibili);
        // Un percorso relativo dipenderebbe da dove è partito il processo.
        no(Path::new(""));
        no(Path::new("."));
        // Una cartella che manca non si crea.
        no(&t.path().join("manca"));
        assert!(!t.path().join("manca").exists());
        fs::create_dir(t.path().join(NOME)).unwrap();
        no(t.path());
        // Un collegamento porterebbe a scrivere altrove.
        fs::remove_dir(t.path().join(NOME)).unwrap();
        fs::create_dir(t.path().join("altrove")).unwrap();
        collega(&t.path().join(NOME), &t.path().join("altrove"));
        no(t.path());
    }

    /// Un altro nome dello stesso file: scrivendo nell'indice si cambierebbe un file di chissà chi.
    #[test]
    fn indice_con_due_nomi() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("dati")).unwrap();
        let (altrui, dati) = (t.path().join("altrui.txt"), t.path().join("dati"));
        // Anche vuoto, come se fosse appena nato.
        for contenuto in ["intatto, senza a capo", ""] {
            fs::write(&altrui, contenuto).unwrap();
            fs::hard_link(&altrui, dati.join(NOME)).unwrap();
            assert_eq!(Indice::apri(&dati).unwrap_err(), Codice::DatiNonScrivibili);
            assert_eq!(fs::read_to_string(&altrui).unwrap(), contenuto);
            assert_eq!(fs::read_dir(&dati).unwrap().count(), 1);
            fs::remove_file(dati.join(NOME)).unwrap();
        }
        con_voci(&dati, 1).chiudi().unwrap();
        assert!(Indice::apri(&dati).is_ok());
    }

    #[test]
    fn indice_smisurato_si_ricomincia() {
        let t = tempfile::tempdir().unwrap();
        con_voci(t.path(), 2).chiudi().unwrap();
        // Cresce senza scrivere davvero: in coda ci sono solo zeri.
        File::options().write(true).open(t.path().join(NOME)).unwrap().set_len(BYTE_MASSIMI + 1).unwrap();
        let mut i = Indice::apri(t.path()).unwrap();
        assert!(!i.conosce(&voce(0)));
        assert_eq!(fs::metadata(t.path().join(NOME)).unwrap().len(), 0);
        i.aggiungi(&voce(3), CAMBIO, [3; 32]).unwrap();
        i.chiudi().unwrap();
        assert_eq!(righe(t.path()).len(), 1);
    }

    #[test]
    fn blocco_uno_per_volta() {
        let t = tempfile::tempdir().unwrap();
        let primo = Blocco::prendi(t.path()).unwrap();
        assert_eq!(Blocco::prendi(t.path()).err(), Some(Codice::MotoreGiaAperto));
        drop(primo);
        drop(Blocco::prendi(t.path()).unwrap());
        // Chi lo tiene per un attimo, come un antivirus, non è un altro motore.
        let per_poco = Blocco::prendi(t.path()).unwrap();
        let lascia = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(per_poco);
        });
        drop(Blocco::prendi(t.path()).unwrap());
        lascia.join().unwrap();
        assert_eq!(fs::read(t.path().join(BLOCCO)).unwrap(), b"");
        assert_eq!(Blocco::prendi(&t.path().join("manca")).err(), Some(Codice::DatiNonScrivibili));
        // Un collegamento porterebbe a creare un file altrove.
        fs::remove_file(t.path().join(BLOCCO)).unwrap();
        fs::create_dir(t.path().join("altrove")).unwrap();
        collega(&t.path().join(BLOCCO), &t.path().join("altrove"));
        assert_eq!(Blocco::prendi(t.path()).err(), Some(Codice::DatiNonScrivibili));
    }

    /// Motore e azioni hanno ognuno il suo: per loro il turno lo tiene isola.
    #[test]
    fn blocco_delle_azioni_a_parte() {
        let t = tempfile::tempdir().unwrap();
        let _motore = Blocco::prendi(t.path()).unwrap();
        let azioni = Blocco::delle_azioni(t.path()).unwrap();
        assert_eq!(Blocco::delle_azioni(t.path()).err(), Some(Codice::MotoreGiaAperto));
        assert!(Blocco::azioni_in_corso(t.path()));
        drop(azioni);
        assert!(!Blocco::azioni_in_corso(t.path()));
        // Chi guarda e basta non lascia niente.
        let vuota = tempfile::tempdir().unwrap();
        assert!(!Blocco::azioni_in_corso(vuota.path()) && !Blocco::azioni_in_corso(&vuota.path().join("manca")));
        assert_eq!(fs::read_dir(vuota.path()).unwrap().count(), 0);
        drop(Blocco::delle_azioni(t.path()).unwrap());
    }

    /// Un antivirus che tiene l'indice per un attimo non ferma il giro; se lo tiene a lungo non si può scrivere.
    #[cfg(windows)]
    #[test]
    fn indice_in_uso_per_poco() {
        let t = tempfile::tempdir().unwrap();
        drop(Indice::apri(t.path()).unwrap());
        let tieni = || std::os::windows::fs::OpenOptionsExt::share_mode(File::options().read(true), 0).open(t.path().join(NOME)).unwrap();
        let per_poco = tieni();
        let lascia = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(per_poco);
        });
        drop(Indice::apri(t.path()).unwrap());
        lascia.join().unwrap();
        let _a_lungo = tieni();
        let da = Instant::now();
        assert_eq!(Indice::apri(t.path()).err(), Some(Codice::DatiNonScrivibili));
        assert!(da.elapsed() >= INSISTI);
        // Un altro errore si dice subito.
        let da = Instant::now();
        assert_eq!(Indice::apri(&t.path().join("manca")).err(), Some(Codice::DatiNonScrivibili));
        assert!(da.elapsed() < INSISTI);
    }

    #[cfg(unix)]
    #[test]
    fn mai_attraverso_un_collegamento() {
        let t = tempfile::tempdir().unwrap();
        let altrui = t.path().join("altrui");
        fs::write(&altrui, "intatto").unwrap();
        std::os::unix::fs::symlink(&altrui, t.path().join(NOME)).unwrap();
        assert!(Indice::apri(t.path()).is_err());
        fs::remove_file(t.path().join(NOME)).unwrap();
        std::os::unix::fs::symlink(&altrui, t.path().join(TEMPORANEO)).unwrap();
        con_voci(t.path(), 1).chiudi().unwrap();
        assert_eq!(fs::read_to_string(&altrui).unwrap(), "intatto");
    }

    #[test]
    fn debug_senza_percorsi() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(format!("{:?}", con_voci(t.path(), 2)), "Indice { voci: 2, .. }");
    }
}
