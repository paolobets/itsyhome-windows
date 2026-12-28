//! Uno scambio di file per volta, anche fra processi diversi: un blocco sul file
//! `aggiornamento.lock`, nella cartella dei dati, tenuto per tutta la durata di `installa`,
//! `riprendi` e `prepara_ritorno`, e per il tempo di ogni scrittura di `Stato::aggiorna_da_solo`.
//!
//! Conta il blocco preso sul file, non il file: resta lì anche a scambio finito. Se il processo muore
//! il blocco lo toglie il sistema:
//! - `LockFileEx`: «If a process terminates with a portion of a file locked or closes a file that has
//!   outstanding locks, the locks are unlocked by the operating system»; può volerci un momento, e la
//!   pagina consiglia di sbloccare in modo esplicito: lo fa il `Drop` di `Lucchetto`
//!   (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-lockfileex, letta il
//!   28/12/2026);
//! - `File::try_lock` vale fra due aperture dello stesso file anche nello stesso processo
//!   (https://doc.rust-lang.org/std/fs/struct.File.html, letta il 28/12/2026).

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

const NOME: &str = "aggiornamento.lock";

/// Il lucchetto preso. Si lascia quando questo valore cade.
#[derive(Debug)]
pub(crate) struct Lucchetto {
    file: File,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NonPreso {
    /// Lo tiene un altro: c'è uno scambio in corso.
    Occupato,
    /// Il file non si apre o non si può bloccare.
    Errore,
}

impl Lucchetto {
    /// Lo prende, senza aspettare. Se il file manca lo crea.
    pub(crate) fn prendi(dati: &Path) -> Result<Lucchetto, NonPreso> {
        std::fs::create_dir_all(dati).map_err(|_| NonPreso::Errore)?;
        Lucchetto::con(OpenOptions::new().write(true).create(true).truncate(false).open(dati.join(NOME)))
    }

    /// Come `prendi`, ma se il file manca non lo crea e dà `None`: `installa` lo crea prima di ogni
    /// altra cosa, quindi nessuno sta scambiando.
    pub(crate) fn se_c_e(dati: &Path) -> Result<Option<Lucchetto>, NonPreso> {
        match OpenOptions::new().write(true).open(dati.join(NOME)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            aperto => Lucchetto::con(aperto).map(Some),
        }
    }

    fn con(aperto: io::Result<File>) -> Result<Lucchetto, NonPreso> {
        let file = aperto.map_err(|_| NonPreso::Errore)?;
        match file.try_lock() {
            Ok(()) => Ok(Lucchetto { file }),
            Err(TryLockError::WouldBlock) => Err(NonPreso::Occupato),
            Err(TryLockError::Error(_)) => Err(NonPreso::Errore),
        }
    }
}

impl Drop for Lucchetto {
    fn drop(&mut self) {
        // Se non riesce ci pensa la chiusura del file, subito dopo.
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn uno_per_volta() {
        let base = tempfile::tempdir().unwrap();
        let dati = base.path().join("non").join("ancora");
        assert!(Lucchetto::se_c_e(&dati).unwrap().is_none());
        assert!(!dati.exists(), "chi guarda soltanto non crea niente");
        let mio = Lucchetto::prendi(&dati).unwrap();
        assert_eq!(Lucchetto::prendi(&dati).unwrap_err(), NonPreso::Occupato);
        assert_eq!(Lucchetto::se_c_e(&dati).unwrap_err(), NonPreso::Occupato);
        drop(mio);
        let mio = Lucchetto::se_c_e(&dati).unwrap().expect("il file resta");
        assert_eq!(Lucchetto::prendi(&dati).unwrap_err(), NonPreso::Occupato);
        drop(mio);
        assert!(Lucchetto::prendi(&dati).is_ok());
    }

    /// Il blocco si toglie subito e in modo esplicito: non aspetta che si chiudano tutte le maniglie del
    /// file. Qui una seconda maniglia dello stesso file aperto lo terrebbe.
    #[test]
    fn si_lascia_anche_con_un_altra_maniglia() {
        let dati = tempfile::tempdir().unwrap();
        let mio = Lucchetto::prendi(dati.path()).unwrap();
        let _altra = mio.file.try_clone().unwrap();
        drop(mio);
        assert!(Lucchetto::prendi(dati.path()).is_ok());
    }

    /// Una cartella al posto del file: nessun sistema la apre in scrittura.
    #[test]
    fn file_che_non_si_apre() {
        let dati = tempfile::tempdir().unwrap();
        std::fs::create_dir(dati.path().join(NOME)).unwrap();
        assert_eq!(Lucchetto::prendi(dati.path()).unwrap_err(), NonPreso::Errore);
        assert_eq!(Lucchetto::se_c_e(dati.path()).unwrap_err(), NonPreso::Errore);
    }
}
