//! La rinomina sul file aperto e le cartelle d'arrivo.
//!
//! Pagine ufficiali, lette il 30/12/2026 (https://learn.microsoft.com/en-us/windows/win32/api/…):
//! - `SetFileInformationByHandle` (fileapi/nf-fileapi-setfileinformationbyhandle) con `FileRenameInfo`: agisce sul file
//!   dietro la maniglia, che va aperta con `DELETE`; quindi si sposta proprio il file controllato.
//! - `FILE_RENAME_INFO` (winbase/ns-winbase-file_rename_info): con `ReplaceIfExists` falso, se la destinazione esiste
//!   «then operation will return an error». `FileName` può essere un percorso assoluto; `FileNameLength` è in byte.
//!   Una rinomina non passa da un volume all'altro: dà `ERROR_NOT_SAME_DEVICE`, e il file resta dov'è.

use std::fs::{self, File};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use disco::perimetro::componenti;
use disco::sistema::{self, Reparse};
use disco_protocollo::azioni::Motivo;
use disco_protocollo::Richiesta;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_NOT_SAME_DEVICE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FileRenameInfo, SetFileInformationByHandle, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_RENAME_INFO,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use crate::controlli::{apri, da_errore, di_windows, dove_sta, largo, rifiuto, Ambiente, Rifiuto};
use crate::luogo::{arrivo, Arrivo};

/// Dà al file aperto un altro nome, anche in un'altra cartella dello stesso volume. Mai sopra un altro.
pub(crate) fn rinomina(file: &File, verso: &Path) -> Result<(), Motivo> {
    let nome = largo(verso);
    let senza_zero = (nome.len() - 1) * 2;
    let misura = std::mem::offset_of!(FILE_RENAME_INFO, FileName) + nome.len() * 2;
    // Parole da otto byte: la struttura contiene una maniglia. Mai meno della struttura intera.
    let mut dati = vec![0u64; misura.max(size_of::<FILE_RENAME_INFO>()).div_ceil(8)];
    let info = dati.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    let byte = u32::try_from(dati.len() * 8).map_err(|_| Motivo::NonRiuscito)?;
    // SAFETY: `dati` è allineato e abbastanza grande per la struttura col nome intero, zero finale compreso; il resto è a
    // zero, cioè `ReplaceIfExists` falso e nessuna cartella di partenza. `file` è aperto per tutta la chiamata.
    let esito = unsafe {
        (&raw mut (*info).FileNameLength).write(senza_zero as u32);
        std::ptr::copy_nonoverlapping(nome.as_ptr(), (&raw mut (*info).FileName).cast::<u16>(), nome.len());
        SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileRenameInfo, info.cast(), byte)
    };
    esito.map_err(|e| {
        let codice = e.code();
        if codice == ERROR_ALREADY_EXISTS.to_hresult() || codice == ERROR_FILE_EXISTS.to_hresult() {
            Motivo::EsisteGia
        } else if codice == ERROR_NOT_SAME_DEVICE.to_hresult() {
            Motivo::AltroDisco
        } else {
            da_errore(&di_windows(&e))
        }
    })
}

/// Una cartella d'arrivo che c'è, ricontrollata e tenuta aperta: finché lo resta nessuno la può rinominare né
/// eliminare, e nemmeno quelle sopra.
pub(crate) struct Tenuta {
    /// Dove sta davvero.
    pub dove: PathBuf,
    _aperta: File,
}

/// Crea le cartelle che mancano, una per volta, e ricontrolla tutto da capo: fra il primo controllo e adesso una può
/// essere diventata una giunzione. Se qualcosa non va, le cartelle vuote già create restano.
pub(crate) fn prepara(a: &Ambiente, r: &Richiesta, dove: &Path) -> Result<Tenuta, Motivo> {
    for cartella in arrivo(a, r, dove)?.mancano {
        match fs::create_dir(&cartella) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(da_errore(&e)),
            _ => {}
        }
        if !matches!(sistema::reparse_di(&cartella), Ok(Reparse::Nessuno)) {
            return Err(Motivo::FuoriPerimetro);
        }
    }
    let condivide = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0;
    let aperta = apri(dove, FILE_LIST_DIRECTORY.0, condivide, (FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0).map_err(|e| da_errore(&e))?;
    // Dopo averla aperta: da qui in poi non si muove.
    let Arrivo { mancano, .. } = arrivo(a, r, dove)?;
    let vero = dove_sta(&aperta).ok_or(Motivo::NonRiuscito)?;
    if !mancano.is_empty() || componenti(&vero) != componenti(dove) {
        return Err(Motivo::FuoriPerimetro);
    }
    Ok(Tenuta { dove: vero, _aperta: aperta })
}

/// Sposta il file aperto in `verso`, e controlla che sia arrivato proprio lì. Se è finito altrove lo riporta indietro.
pub(crate) fn sposta(file: &File, da: &Path, verso: &Path) -> Result<PathBuf, Rifiuto> {
    rinomina(file, verso).map_err(|m| rifiuto(file, da, m))?;
    if dove_sta(file).as_deref() == Some(verso) {
        return Ok(verso.to_path_buf());
    }
    let _ = rinomina(file, da);
    Err(rifiuto(file, da, Motivo::NonRiuscito))
}

#[cfg(test)]
mod tests {
    use super::*;
    use disco::perimetro::risolto;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Storage::FileSystem::DELETE;

    fn da_spostare(p: &Path) -> File {
        crate::prove::aspetta_libero(p);
        apri(p, GENERIC_READ.0 | DELETE.0, 0, 0).unwrap()
    }

    /// Un rifiuto dice dov'è il file.
    #[test]
    fn rifiuto_dice_dove() {
        let t = tempfile::tempdir().unwrap();
        let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
        let (a, b) = (base.join("primo"), base.join("secondo"));
        fs::write(&a, "x").unwrap();
        let f = da_spostare(&a);
        let detto = |ora_in: Option<PathBuf>, perso| Rifiuto { motivo: Motivo::InUso, misura: ora_in.as_ref().map(|_| (1, crate::prove::sha("x"))), ora_in, perso };
        assert_eq!(rifiuto(&f, &a, Motivo::InUso), detto(None, false));
        rinomina(&f, &b).unwrap();
        assert_eq!(rifiuto(&f, &a, Motivo::InUso), detto(Some(b), false));
        // Un nome che non si può ridare a Windows senza prefisso: è come non saperlo.
        rinomina(&f, &base.join("strano.")).unwrap();
        assert_eq!(rifiuto(&f, &a, Motivo::InUso), detto(None, true));
        rinomina(&f, &a).unwrap();
    }

    #[test]
    fn rinomina_mai_sopra_un_altro() {
        let t = tempfile::tempdir().unwrap();
        let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
        let (a, b, cartella) = (base.join("a"), base.join("b"), base.join("c"));
        fs::write(&a, "uno").unwrap();
        fs::write(&b, "due").unwrap();
        fs::create_dir(&cartella).unwrap();
        let f = da_spostare(&a);
        for occupato in [&b, &cartella, &base.join("B")] {
            assert_eq!(rinomina(&f, occupato), Err(Motivo::EsisteGia));
        }
        // Anche un nome lunghissimo, oltre i 260 caratteri del percorso.
        let lungo = base.join("x".repeat(250));
        assert_eq!(sposta(&f, &a, &lungo), Ok(lungo.clone()));
        assert!(rinomina(&f, &base.join("y".repeat(300))).is_err());
        assert!(rinomina(&f, &base.join("manca").join("a")).is_err());
        drop(f);
        assert_eq!((fs::read(&lungo).unwrap(), fs::read(&b).unwrap(), a.exists()), (b"uno".to_vec(), b"due".to_vec(), false));
    }
}
