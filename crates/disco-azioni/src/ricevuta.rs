//! La ricevuta: accanto al registro di isola, una riga per ogni file di cui si è detto com'è andata, scritta sul disco
//! **prima** di dirlo sullo stdout. Se intanto isola si è chiusa, o non riesce a scrivere il registro, dov'è finito il file si sa
//! lo stesso. Contiene percorsi: sta solo nella cartella dei dati, e isola la toglie quando ha scritto tutto nel registro.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use disco::perimetro::risolto;
use disco::sistema::{nomi_della, percorso_della};
use disco_protocollo::azioni::{riga_da_ricevuta, EventoAzione, Ricevuta, RICEVUTA};

/// Quante volte si prova ad aprirla: un antivirus o una copia di riserva la tengono per un attimo.
const PROVE: u32 = 10;
const FRA_LE_PROVE: Duration = Duration::from_millis(100);

pub(crate) struct Esiti {
    ordine: u64,
    file: File,
}

impl Esiti {
    /// Apre la ricevuta della cartella `dati`, già risolta, e prova a scriverci. Con un errore l'ordine non deve cominciare.
    pub fn apri(dati: &Path, ordine: u64) -> io::Result<Self> {
        let mut prova = 1;
        loop {
            match apri_in_coda(dati).and_then(|mut file| a_capo(&mut file).map(|()| file)) {
                Ok(file) => return Ok(Self { ordine, file }),
                Err(e) if prova == PROVE => return Err(e),
                Err(_) => prova += 1,
            }
            thread::sleep(FRA_LE_PROVE);
        }
    }

    /// Torna quando la riga è sul disco.
    pub fn scrivi(&mut self, evento: &EventoAzione) -> io::Result<()> {
        // Prima di ogni riga si va a capo: una rimasta a metà non rovina la successiva.
        let riga = format!("\n{}\n", riga_da_ricevuta(&Ricevuta { ordine: self.ordine, evento: evento.clone() }));
        self.file.write_all(riga.as_bytes())?;
        self.file.sync_all()
    }
}

/// Una riga vuota, che non conta: chiude quella rimasta a metà e dice se si può scrivere.
fn a_capo(file: &mut File) -> io::Result<()> {
    file.write_all(b"\n")?;
    file.sync_all()
}

/// Attraverso un collegamento, anche fisico, si scriverebbe nel file di qualcun altro.
fn apri_in_coda(dati: &Path) -> io::Result<File> {
    let percorso = dati.join(RICEVUTA);
    let no = || io::Error::from(io::ErrorKind::InvalidInput);
    if fs::symlink_metadata(&percorso).is_ok_and(|m| !m.is_file()) {
        return Err(no());
    }
    let file = File::options().read(true).append(true).create(true).open(&percorso)?;
    let forma = |p: PathBuf| risolto(p).map(|(_, c)| c).ok_or_else(no);
    let al_suo_posto = forma(percorso_della(&file, &percorso)?)? == forma(fs::canonicalize(dati)?.join(RICEVUTA))?;
    if !al_suo_posto || nomi_della(&file) != Some(1) {
        return Err(no());
    }
    Ok(file)
}
