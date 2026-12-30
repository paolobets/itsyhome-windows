//! Ciò che il motore chiede al sistema: tag dei punti di analisi, attributi, tipo di unità, percorso
//! risolto, identità dei file, priorità bassa. Fuori da Windows ci sono sostituti minimi.
//!
//! Pagine ufficiali, lette il 30/12/2026 (https://learn.microsoft.com/en-us/…):
//! - «Reparse Point Tags» (windows/win32/fileio/reparse-point-tags): il tag vale solo se c'è
//!   `FILE_ATTRIBUTE_REPARSE_POINT`; fra i tag di Microsoft ci sono `IO_REPARSE_TAG_CLOUD`,
//!   `CLOUD_1`…`CLOUD_F` e `CLOUD_MASK`. I valori stanno in MS-FSCC, «Reparse Tags»
//!   (openspecs/windows_protocols/ms-fscc/c8e77b37-3909-4fe6-a4ea-2b9d423b1ee4): da `0x9000001A` a
//!   `0x9000F01A`, «for files managed by a sync engine such as Microsoft OneDrive»; giunzione
//!   `0xA0000003`, collegamento simbolico `0xA000000C`. Il bit `0x20000000` («name surrogate») dice che
//!   il file o la cartella «represents another named entity in the system»: è un collegamento.
//! - «File Attribute Constants» (windows/win32/fileio/file-attribute-constants): `OFFLINE`, «the data
//!   of a file is not available immediately»; `RECALL_ON_DATA_ACCESS`, leggere il file o elencare la
//!   cartella ne scarica il contenuto; `RECALL_ON_OPEN`, basta aprirlo. Quest'ultimo «only appears in
//!   directory enumeration classes»: va letto dagli attributi dell'elenco della cartella
//!   (`DirEntry::metadata`), non da un file aperto, e ha lo stesso valore di `FILE_ATTRIBUTE_EA`.
//! - `GetDriveTypeW` (windows/win32/api/fileapi/nf-fileapi-getdrivetypew): `DRIVE_FIXED` = 3,
//!   `DRIVE_REMOTE` = 4; «a trailing backslash is required».
//! - `GetVolumePathNameW` (…/nf-fileapi-getvolumepathnamew): il volume su cui sta davvero un percorso,
//!   anche se è montato in una cartella; un percorso relativo dà il volume d'avvio.
//! - `GetFinalPathNameByHandleW` (…/nf-fileapi-getfinalpathnamebyhandlew): «the path that is returned
//!   when a path is fully resolved», nella forma `\\?\`. Lo usa `std::fs::canonicalize`
//!   (https://doc.rust-lang.org/std/fs/fn.canonicalize.html, letta il 30/12/2026).
//!   Vale anche per il file dietro una maniglia già aperta: è il controllo di [`percorso_della`].
//! - `CreateFileW` (…/nf-fileapi-createfilew): `FILE_FLAG_OPEN_REPARSE_POINT` apre il punto di analisi
//!   e non ciò a cui porta; `FILE_FLAG_BACKUP_SEMANTICS` serve per le cartelle; con accesso zero si
//!   leggono solo i metadati.
//! - `GetFileInformationByHandleEx` (windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex)
//!   con `FileAttributeTagInfo`: attributi e tag insieme.
//! - `GetFileInformationByHandle` e `BY_HANDLE_FILE_INFORMATION` (windows/win32/api/fileapi/…): numero
//!   del volume e del file dicono se due maniglie sono lo stesso file. Su ReFS il numero a 64 bit «is
//!   not guaranteed to be unique».
//! - `FILE_BASIC_INFO` (windows/win32/api/winbase/ns-winbase-file_basic_info): `LastWriteTime` «relates to
//!   the underlying data-stream, while ChangeTime refers to changes to file metadata, such as renames and
//!   attribute changes». Anche rimettere la data di modifica è un cambio di metadati.
//! - `SetPriorityClass` (windows/win32/api/processthreadsapi/nf-processthreadsapi-setpriorityclass):
//!   `PROCESS_MODE_BACKGROUND_BEGIN` abbassa «the resource scheduling priorities of the process (and
//!   its threads)», non solo la CPU: «even an idle CPU priority process can easily interfere with
//!   system responsiveness when it uses the disk and memory». Vale solo per il processo corrente e
//!   fallisce se è già in quello stato.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// Cosa c'è dietro il punto di analisi (reparse) di un file o di una cartella.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reparse {
    /// Nessuno: file o cartella normale.
    Nessuno,
    /// Gestito da un servizio cloud (OneDrive): la cartella si percorre.
    Cloud,
    /// Giunzione o collegamento: si salta, porta altrove.
    Altro,
    /// Un tag che non si conosce: si salta, ma chi lo salta lo dica.
    Sconosciuto,
}

/// Se c'è qualcosa con questo nome, qualunque cosa sia: un collegamento non si segue, niente si apre in
/// lettura. Un errore diverso da «non trovato» resta un errore: non si sa.
pub fn esiste(p: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(p) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Riconosce il tag. `None` = nessun punto di analisi. Sono cloud solo `IO_REPARSE_TAG_CLOUD` e le sue
/// varianti `CLOUD_1`…`CLOUD_F`, che cambiano solo nei bit `0x0000F000`.
pub fn reparse_da_tag(tag: Option<u32>) -> Reparse {
    match tag {
        None => Reparse::Nessuno,
        Some(t) if t & 0xFFFF_0FFF == 0x9000_001A => Reparse::Cloud,
        // Lo stesso bit che guarda `Metadata::is_symlink`.
        Some(t) if t & 0x2000_0000 != 0 => Reparse::Altro,
        Some(_) => Reparse::Sconosciuto,
    }
}

/// Se il contenuto non è (tutto) sul disco: aprirlo o leggerlo lo scaricherebbe. Gli attributi vanno
/// presi dall'elenco della cartella (`RECALL_ON_OPEN` c'è solo lì).
pub fn solo_cloud(attributi: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    attributi & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

/// Se il percorso sta su un disco che Windows dice fisso: anche molti dischi USB, non le chiavette che
/// si dichiarano rimovibili. Vale per un'unità (`C:\`) e per una cartella, che può essere il punto dove
/// è montato un altro volume. Nel dubbio `false`; fuori da Windows sempre `true`.
#[cfg(windows)]
pub fn unita_fissa(radice: &Path) -> bool {
    fissa_con(radice, tipo_di_unita, volume_di)
}

/// Prima la sola lettera, e il resto solo se è fissa: cercare il volume di un'unità di rete potrebbe
/// svegliare chi sta in rete.
#[cfg(windows)]
fn fissa_con(radice: &Path, tipo: impl Fn(&Path) -> u32, volume: impl Fn(&Path) -> Option<PathBuf>) -> bool {
    use std::path::{Component, Prefix};
    let con_lettera = matches!(radice.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    let Some(unita) = radice.ancestors().last().filter(|_| con_lettera && radice.is_absolute()) else { return false };
    tipo(unita) == DRIVE_FIXED && (radice == unita || volume(radice).is_some_and(|v| tipo(&v) == DRIVE_FIXED))
}

#[cfg(windows)]
const DRIVE_FIXED: u32 = 3;

/// Il testo per Windows, finito da zero. `None` se ha uno zero in mezzo, che lo troncherebbe.
#[cfg(windows)]
fn largo(p: &Path) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let mut largo: Vec<u16> = p.as_os_str().encode_wide().collect();
    (!largo.contains(&0)).then(|| {
        largo.push(0);
        largo
    })
}

/// Il tipo secondo `GetDriveTypeW`; 0 (sconosciuto) se il percorso non si può passare.
#[cfg(windows)]
fn tipo_di_unita(unita: &Path) -> u32 {
    let Some(largo) = largo(unita) else { return 0 };
    // SAFETY: `largo` finisce con uno zero e vive per tutta la chiamata.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(largo.as_ptr()) }
}

/// Dove è montato il volume su cui sta il percorso, con la barra finale.
#[cfg(windows)]
fn volume_di(p: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let largo = largo(p)?;
    // Un posto in più del percorso: serve alla barra finale, che `GetDriveTypeW` vuole.
    let mut volume = vec![0u16; largo.len().max(260) + 1];
    let posti = u32::try_from(volume.len()).ok()?;
    // SAFETY: `largo` finisce con uno zero; `volume` è scrivibile per i `posti` dichiarati. Nessuno dei
    // due puntatori resta a Windows.
    let esito = unsafe { windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW(largo.as_ptr(), volume.as_mut_ptr(), posti) };
    let fine = volume.iter().position(|c| *c == 0)?;
    (esito != 0).then(|| std::ffi::OsString::from_wide(&volume[..fine]).into())
}

#[cfg(not(windows))]
pub fn unita_fissa(_radice: &Path) -> bool {
    true
}

/// Dove porta davvero una cartella esistente: segue giunzioni e collegamenti, scioglie `subst` e nomi
/// corti 8.3. Su Windows la risposta ha il prefisso `\\?\`. Un file dà `NotADirectory`: il perimetro
/// è fatto di cartelle, e un file escluso non fermerebbe nessuno.
pub fn percorso_risolto(p: &Path) -> io::Result<PathBuf> {
    let vero = std::fs::canonicalize(p)?;
    if !std::fs::metadata(&vero)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(vero)
}

/// Il punto di analisi del file o della cartella stessa, non di ciò a cui porta. Legge solo i metadati:
/// non scarica niente dal cloud.
#[cfg(windows)]
pub fn reparse_di(p: &Path) -> io::Result<Reparse> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};

    reparse_della(&File::options().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(p)?)
}

/// Il punto di analisi del file aperto. Non legge niente.
#[cfg(windows)]
pub fn reparse_della(file: &File) -> io::Result<Reparse> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileAttributeTagInfo, GetFileInformationByHandleEx, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
    };

    let mut info = FILE_ATTRIBUTE_TAG_INFO { FileAttributes: 0, ReparseTag: 0 };
    // SAFETY: `file` è aperto per tutta la chiamata; `info` è la struttura che `FileAttributeTagInfo`
    // riempie, con la sua misura esatta.
    let esito = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle() as _,
            FileAttributeTagInfo,
            (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if esito == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(reparse_da_tag((info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0).then_some(info.ReparseTag)))
}

#[cfg(not(windows))]
pub fn reparse_di(p: &Path) -> io::Result<Reparse> {
    Ok(if std::fs::symlink_metadata(p)?.is_symlink() { Reparse::Altro } else { Reparse::Nessuno })
}

/// Un file aperto non è mai un collegamento: aprendolo lo si è seguito.
#[cfg(not(windows))]
pub fn reparse_della(_file: &File) -> io::Result<Reparse> {
    Ok(Reparse::Nessuno)
}

/// Dove sta adesso il file dietro la maniglia, risolto, col prefisso `\\?\`. `aperto` è il percorso con cui
/// lo si è aperto: qui non serve.
#[cfg(windows)]
pub fn percorso_della(file: &File, _aperto: &Path) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, VOLUME_NAME_DOS};

    let mut testo = vec![0u16; 512];
    loop {
        let posti = u32::try_from(testo.len()).map_err(|_| io::ErrorKind::InvalidData)?;
        // SAFETY: `file` è aperto per tutta la chiamata; `testo` è scrivibile per i `posti` dichiarati.
        let lungo = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle() as _, testo.as_mut_ptr(), posti, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) };
        match lungo as usize {
            0 => return Err(io::Error::last_os_error()),
            // Senza lo zero finale.
            n if n < testo.len() => return Ok(std::ffi::OsString::from_wide(&testo[..n]).into()),
            // Non ci sta: è la misura che serve, zero compreso.
            n => testo.resize(n.max(testo.len() + 1), 0),
        }
    }
}

/// Senza una chiamata comune ai sistemi Unix: si risolve il percorso `aperto`, e deve portare allo stesso
/// file della maniglia.
#[cfg(unix)]
pub fn percorso_della(file: &File, aperto: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let vero = std::fs::canonicalize(aperto)?;
    let m = std::fs::symlink_metadata(&vero)?;
    if identita(file) != Some((m.dev(), m.ino())) {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(vero)
}

/// Volume e numero del file: uguali per due nomi dello stesso file (collegamenti fisici). `None` se il
/// sistema non lo dice.
#[cfg(windows)]
pub fn identita(f: &File) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};

    // SAFETY: struttura di soli interi, per cui tutti zeri è un valore valido.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `f` è aperto per tutta la chiamata e `info` è scrivibile.
    let esito = unsafe { GetFileInformationByHandle(f.as_raw_handle() as _, &mut info) };
    (esito != 0).then(|| (info.dwVolumeSerialNumber.into(), u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow)))
}

/// Quando il file è cambiato l'ultima volta, nome e attributi compresi (`ChangeTime`): di norma si sposta
/// anche se un programma rimette com'era la data di modifica. Serve solo da confrontare con sé stesso. `None`
/// se il file system non lo tiene (FAT dà zero).
#[cfg(windows)]
pub fn cambio_della(file: &File) -> Option<i64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileBasicInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO};

    let mut info = FILE_BASIC_INFO { CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0, FileAttributes: 0 };
    // SAFETY: `file` è aperto per tutta la chiamata; `info` è la struttura che `FileBasicInfo` riempie, con la
    // sua misura esatta.
    let esito = unsafe {
        GetFileInformationByHandleEx(file.as_raw_handle() as _, FileBasicInfo, (&mut info as *mut FILE_BASIC_INFO).cast(), size_of::<FILE_BASIC_INFO>() as u32)
    };
    (esito != 0 && info.ChangeTime != 0).then_some(info.ChangeTime)
}

/// Il `ctime`, in nanosecondi.
#[cfg(unix)]
pub fn cambio_della(file: &File) -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata().ok()?;
    m.ctime().checked_mul(1_000_000_000)?.checked_add(m.ctime_nsec())
}

#[cfg(unix)]
pub fn identita(f: &File) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    f.metadata().ok().map(|m| (m.dev(), m.ino()))
}

/// Mette tutto il processo in secondo piano: meno CPU, disco e memoria a favore di chi usa il PC. Se
/// non riesce si lavora lo stesso. Fuori da Windows non fa niente.
pub fn priorita_bassa() {
    #[cfg(windows)]
    let _ = sottofondo();
}

#[cfg(windows)]
fn sottofondo() -> io::Result<()> {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, PROCESS_MODE_BACKGROUND_BEGIN};
    // SAFETY: nessun puntatore; la maniglia del processo corrente è sempre valida e non si chiude.
    if unsafe { SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn solo_i_tag_cloud_si_percorrono() {
        for n in 0..=0xF_u32 {
            assert_eq!(reparse_da_tag(Some(0x9000_001A | n << 12)), Reparse::Cloud);
        }
        // Giunzione, collegamento, collegamento di WSL, ProjFS, contenitori, vecchio OneDrive, e tag
        // che somigliano a quello cloud per un bit solo.
        for tag in [0xA000_0003, 0xA000_000C, 0xA000_001D, u32::MAX, 0xB000_001A] {
            assert_eq!(reparse_da_tag(Some(tag)), Reparse::Altro, "{tag:#x}");
        }
        for tag in [0x9000_001C, 0x9000_1018, 0x8000_0021, 0, 0x8000_001A, 0x9001_001A, 0x9000_011A, 0x9000_001B, 0x8000_0013] {
            assert_eq!(reparse_da_tag(Some(tag)), Reparse::Sconosciuto, "{tag:#x}");
        }
        assert_eq!(reparse_da_tag(None), Reparse::Nessuno);
    }

    #[test]
    fn basta_un_attributo_per_solo_cloud() {
        assert!(solo_cloud(0x40_0020) && solo_cloud(0x4_0020) && solo_cloud(0x1020) && !solo_cloud(0x420));
        assert!(!solo_cloud(0));
        // Tutti gli altri bit insieme non bastano.
        assert!(!solo_cloud(!(0x1000 | 0x4_0000 | 0x40_0000)));
    }

    #[test]
    fn cartelle_e_file_normali_senza_reparse() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("a.txt");
        fs::write(&f, "a").unwrap();
        assert_eq!(reparse_di(t.path()).unwrap(), Reparse::Nessuno);
        assert_eq!(reparse_di(&f).unwrap(), Reparse::Nessuno);
        assert!(reparse_di(&t.path().join("manca")).is_err());
    }

    #[test]
    fn identita_dello_stesso_file() {
        let t = tempfile::tempdir().unwrap();
        let (a, b, legato) = (t.path().join("a"), t.path().join("b"), t.path().join("legato"));
        fs::write(&a, "x").unwrap();
        fs::write(&b, "x").unwrap();
        fs::hard_link(&a, &legato).unwrap();
        let di = |p: &Path| identita(&File::open(p).unwrap()).unwrap();
        assert_eq!(di(&a), di(&legato));
        assert_ne!(di(&a), di(&b));
        assert_eq!(di(&a).0, di(&b).0, "stesso volume");
    }

    /// Una data di modifica rimessa com'era lascia il segno.
    #[test]
    fn cambio_anche_con_la_data_rimessa() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("a");
        let prima = crate::prove::crea(&p, b"x");
        let cambio = || cambio_della(&File::open(&p).unwrap()).unwrap();
        let c = cambio();
        assert_eq!(cambio(), c, "leggere non cambia niente");
        crate::prove::scatta();
        let dopo = crate::prove::crea(&p, b"y");
        assert_eq!((dopo.byte, dopo.modificato), (prima.byte, prima.modificato));
        assert_ne!(cambio(), c);
    }

    /// Il percorso è quello di adesso, anche per un file rinominato o tolto mentre era aperto.
    #[test]
    fn percorso_del_file_aperto() {
        let t = tempfile::tempdir().unwrap();
        // Più lungo del primo spazio provato.
        let lunga = (0..6).fold(percorso_risolto(t.path()).unwrap(), |p, _| p.join("x".repeat(100)));
        fs::create_dir_all(&lunga).unwrap();
        for cartella in [percorso_risolto(t.path()).unwrap(), lunga] {
            let (a, b) = (cartella.join("a"), cartella.join("b"));
            fs::write(&a, "x").unwrap();
            let f = File::open(&a).unwrap();
            assert_eq!(percorso_della(&f, &a).unwrap(), a);
            fs::rename(&a, &b).unwrap();
            fs::write(&a, "x").unwrap();
            if cfg!(windows) {
                assert_eq!(percorso_della(&f, &a).unwrap(), b);
            } else {
                assert_eq!(percorso_della(&f, &a).unwrap_err().kind(), io::ErrorKind::NotFound, "`a` non è più lui");
            }
            fs::remove_file(&b).unwrap();
            assert!(percorso_della(&f, &a).map_or(true, |p| p != a && p != b));
        }
    }

    #[test]
    fn esiste_qualunque_cosa_sia() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("f"), "x").unwrap();
        assert!(esiste(t.path()).unwrap() && esiste(&t.path().join("f")).unwrap());
        assert!(!esiste(&t.path().join("manca")).unwrap() && !esiste(&t.path().join("manca").join("x")).unwrap());
        assert!(esiste(&t.path().join("a\0b")).is_err(), "non si sa");
        // Un collegamento rotto c'è.
        let l = t.path().join("l");
        fs::create_dir(t.path().join("meta")).unwrap();
        crate::prove::collega(&l, &t.path().join("meta"));
        fs::remove_dir(t.path().join("meta")).unwrap();
        assert!(esiste(&l).unwrap());
    }

    #[test]
    fn percorso_che_manca_non_si_risolve() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(percorso_risolto(&t.path().join("manca")).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn collegamento_simbolico_altro() {
        let t = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(t.path(), t.path().join("l")).unwrap();
        assert_eq!(reparse_di(&t.path().join("l")).unwrap(), Reparse::Altro);
    }

    #[cfg(windows)]
    #[test]
    fn giunzione_vera_riconosciuta_e_risolta() {
        let t = tempfile::tempdir().unwrap();
        let (meta, porta) = (t.path().join("meta"), t.path().join("porta"));
        fs::create_dir_all(meta.join("sotto")).unwrap();
        crate::prove::giunzione(&porta, &meta);
        assert_eq!(reparse_di(&porta).unwrap(), Reparse::Altro);
        assert_eq!(reparse_di(&porta.join("sotto")).unwrap(), Reparse::Nessuno);
        assert_eq!(percorso_risolto(&porta.join("sotto")).unwrap(), percorso_risolto(&meta.join("sotto")).unwrap());
        // Una giunzione rotta si riconosce, ma non si risolve.
        fs::remove_dir_all(&meta).unwrap();
        assert_eq!(reparse_di(&porta).unwrap(), Reparse::Altro);
        assert!(percorso_risolto(&porta).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn unita_della_cartella_temporanea() {
        let t = tempfile::tempdir().unwrap();
        assert!(unita_fissa(t.path()));
        assert!(unita_fissa(t.path().ancestors().last().unwrap()));
        // Senza unità Windows risponderebbe per quella d'avvio.
        assert!(!unita_fissa(Path::new("relativo")));
        assert!(!unita_fissa(Path::new(r"\senza-unita")));
        assert!(!unita_fissa(Path::new("")));
        assert!(!unita_fissa(Path::new("C:\\a\0b")));
    }

    /// Un'unità di rete si riconosce dalla lettera: il volume, che potrebbe svegliare chi sta in rete, non si cerca.
    #[cfg(windows)]
    #[test]
    fn unita_prima_la_lettera() {
        use std::cell::RefCell;
        const DRIVE_REMOTE: u32 = 4;
        let prova = |p: &str| {
            let chiamate = RefCell::new(Vec::new());
            let nota = |cosa: &str, p: &Path| chiamate.borrow_mut().push(format!("{cosa} {}", p.display()));
            let tipo = |p: &Path| {
                nota("tipo", p);
                if p.starts_with(r"N:\") || p.starts_with(r"C:\mnt") { DRIVE_REMOTE } else { DRIVE_FIXED }
            };
            let volume = |p: &Path| {
                nota("volume", p);
                Some(PathBuf::from(if p.starts_with(r"C:\mnt") { r"C:\mnt\" } else { r"C:\" }))
            };
            (fissa_con(Path::new(p), tipo, volume), chiamate.take())
        };
        assert_eq!(prova(r"N:\"), (false, vec![r"tipo N:\".into()]));
        assert_eq!(prova(r"N:\foto\x"), (false, vec![r"tipo N:\".into()]));
        assert_eq!(prova(r"C:\"), (true, vec![r"tipo C:\".into()]));
        assert_eq!(prova(r"C:\Dati"), (true, vec![r"tipo C:\".into(), r"volume C:\Dati".into(), r"tipo C:\".into()]));
        assert_eq!(prova(r"C:\mnt\x"), (false, vec![r"tipo C:\".into(), r"volume C:\mnt\x".into(), r"tipo C:\mnt\".into()]));
        // Senza una lettera non si chiede niente.
        for p in ["relativo", r"\x", r"\\server\foto", r"\\?\UNC\server\foto", ""] {
            assert_eq!(prova(p), (false, vec![]), "{p}");
        }
    }

    #[test]
    fn un_file_non_si_risolve() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("a.txt");
        fs::write(&f, "a").unwrap();
        assert_eq!(percorso_risolto(&f).unwrap_err().kind(), io::ErrorKind::NotADirectory);
        assert!(percorso_risolto(t.path()).is_ok());
    }

    /// In un processo a parte: lo stato vale per tutto il processo, e rallenterebbe le altre prove.
    #[cfg(windows)]
    #[test]
    fn sottofondo_una_volta_sola() {
        const FIGLIO: &str = "DISCO_PROVA_SOTTOFONDO";
        const ERROR_PROCESS_MODE_ALREADY_BACKGROUND: i32 = 402;
        if std::env::var_os(FIGLIO).is_some() {
            sottofondo().unwrap();
            // Fallisce solo perché la prima volta ha avuto effetto.
            assert_eq!(sottofondo().unwrap_err().raw_os_error(), Some(ERROR_PROCESS_MODE_ALREADY_BACKGROUND));
            priorita_bassa(); // Una volta di troppo non è un errore.
            return;
        }
        let esito = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "sistema::tests::sottofondo_una_volta_sola"])
            .env(FIGLIO, "1")
            .output()
            .unwrap();
        let testo = String::from_utf8_lossy(&esito.stdout);
        assert!(esito.status.success() && testo.contains("1 passed"), "{testo}");
    }
}
