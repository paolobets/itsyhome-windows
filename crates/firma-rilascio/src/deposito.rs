//! Il file della chiave cifrata sul disco: dove sta, come si crea e come si rilegge.
//!
//! - **Mai sovrascritto:** nasce come `<nome>.provvisorio` e prende il suo nome solo dopo essere stato
//!   riletto e riaperto, con una rinomina che non riesce se quel nome c'è già. Un'interruzione lascia al
//!   più un provvisorio, che il tentativo dopo toglie: di quella chiave nessuno ha mai visto la metà
//!   pubblica. Un file col nome definitivo non si toglie mai da qui.
//! - **Mai dentro un repository git:** si rifiuta, non si avvisa. La chiave non deve arrivare su GitHub
//!   nemmeno cifrata, un avviso si salta, e un'altra cartella costa niente. Si cerca `.git` dalla
//!   cartella in su, coi collegamenti risolti; un repository tenuto altrove (`GIT_DIR`, `--work-tree`)
//!   da qui non si vede.
//! - **Solo dell'utente:** su Windows il file nasce con una DACL protetta e un solo permesso, all'utente;
//!   su Unix con `0600`. È un limite, non un muro: un amministratore può prenderselo, un programma che
//!   gira come l'utente lo legge, e su un disco senza permessi (una chiavetta FAT) non vale niente. Per
//!   questo il file è cifrato.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Un file di chiave è di circa 300 byte.
const TETTO: u64 = 4096;

/// `%APPDATA%\isola-firma\chiave.cifrata` (spec §5.6). `appdata` è il valore della variabile.
pub fn predefinito(appdata: Option<&OsStr>) -> Result<PathBuf, String> {
    let base = appdata.map(Path::new).filter(|p| p.is_absolute());
    let base = base.ok_or("Non so dove mettere il file della chiave: indicalo con --file.")?;
    Ok(base.join("isola-firma").join("chiave.cifrata"))
}

/// Il percorso completo di un file di chiave da creare, se lì si può. Non crea niente.
pub fn controlla(file: &Path) -> Result<PathBuf, String> {
    let file = std::path::absolute(file).map_err(|_| "Il percorso del file della chiave non è valido.")?;
    let (Some(_), Some(cartella)) = (file.file_name(), file.parent()) else {
        return Err("Il percorso del file della chiave non è valido.".to_owned());
    };
    // Senza seguire i collegamenti: anche uno rotto è già qualcosa.
    match std::fs::symlink_metadata(&file) {
        Ok(_) => return Err(c_e_gia(&file)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Non riesco a guardare in {}: {e}", cartella.display())),
    }
    // Se la cartella non c'è ancora si guarda quella sopra, che deve esserci.
    let vera = std::fs::canonicalize(cartella).or_else(|e| match (e.kind(), cartella.parent()) {
        (io::ErrorKind::NotFound, Some(sopra)) => std::fs::canonicalize(sopra),
        _ => Err(e),
    });
    let vera = vera.map_err(|e| format!("Non riesco ad aprire la cartella {}: {e}", cartella.display()))?;
    for sopra in vera.ancestors() {
        match std::fs::symlink_metadata(sopra.join(".git")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            // Anche se non si riesce a guardare: nel dubbio no.
            _ => return Err(format!("{} è dentro un repository git: la chiave privata non deve finirci. Scegli un'altra cartella con --file.", cartella.display())),
        }
    }
    Ok(file)
}

fn c_e_gia(file: &Path) -> String {
    format!(
        "In {} c'è già qualcosa, e una chiave non si sovrascrive mai. Se la sua chiave pubblica è in chiavi.rs, lascialo dov'è: è quello che firma gli aggiornamenti. Se in chiavi.rs non l'hai mai messa (per esempio il tentativo prima si è interrotto e non l'hai vista), sposta il file altrove e ripeti.",
        file.display()
    )
}

/// Il nome che il file ha finché non si è riaperto.
fn provvisorio(file: &Path) -> PathBuf {
    let mut nome = file.as_os_str().to_owned();
    nome.push(".provvisorio");
    nome.into()
}

/// Toglie il provvisorio di un tentativo interrotto. `true` se c'era.
pub fn togli_provvisorio(file: &Path) -> Result<bool, String> {
    let provvisorio = provvisorio(file);
    match std::fs::symlink_metadata(&provvisorio) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        // Una cartella non l'abbiamo fatta noi.
        Ok(m) if !m.is_dir() && std::fs::remove_file(&provvisorio).is_ok() => Ok(true),
        _ => Err(format!("Non riesco a togliere {}: toglilo a mano e ripeti.", provvisorio.display())),
    }
}

/// Crea il file con questi byte e torna solo quando sono sul disco e, riletti, sono quelli e per
/// `si_riapre` vanno bene. Se manca l'ultima cartella la crea. Se qualcosa non riesce il provvisorio si
/// toglie, e il nome definitivo non c'è mai stato.
pub fn scrivi_nuovo(file: &Path, byte: &[u8], si_riapre: &dyn Fn(&[u8]) -> bool) -> Result<(), String> {
    let file = controlla(file)?;
    let cartella = file.parent().unwrap_or(&file);
    let non_scritto = |e: io::Error| format!("Non riesco a scrivere {}: {e}", file.display());
    if !cartella.is_dir() {
        crea_cartella(cartella).map_err(non_scritto)?;
    }
    let provvisorio = provvisorio(&file);
    let nuovo = crea(&provvisorio).map_err(non_scritto)?;
    // Da qui il provvisorio è nostro.
    let esito = riempi(nuovo, byte).map_err(non_scritto).and_then(|()| {
        let riletto = leggi(&provvisorio)?;
        if riletto != byte || !si_riapre(&riletto) {
            return Err("Il file appena scritto non si riapre: quella chiave non vale. Riprova.".to_owned());
        }
        rinomina(&provvisorio, &file).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { c_e_gia(&file) } else { non_scritto(e) })
    });
    if let Err(errore) = esito {
        return Err(match std::fs::remove_file(&provvisorio) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => format!("{errore} Resta {}: toglilo a mano.", provvisorio.display()),
            _ => errore,
        });
    }
    porta_sul_disco(cartella).map_err(non_scritto)?;
    // Un altro `genera-chiave` nello stesso momento potrebbe aver scambiato il provvisorio.
    if leggi(&file)? != byte {
        return Err(format!("{} non è quello appena scritto: spostalo altrove e ripeti.", file.display()));
    }
    Ok(())
}

/// Il file si chiude qui, a scrittura finita.
fn riempi(mut file: File, byte: &[u8]) -> io::Result<()> {
    file.write_all(byte)?;
    file.sync_all()
}

pub fn leggi(file: &Path) -> Result<Vec<u8>, String> {
    let mut byte = Vec::new();
    File::open(file)
        .and_then(|f| f.take(TETTO + 1).read_to_end(&mut byte))
        .map_err(|e| format!("Non riesco a leggere {}: {e}", file.display()))?;
    if byte.len() as u64 > TETTO {
        return Err(format!("{} è troppo grande per essere un file di chiave.", file.display()));
    }
    Ok(byte)
}

#[cfg(windows)]
use windows::{crea, rinomina};

/// Dà al file il nome `a`, se nessuno ce l'ha: una rinomina di Unix sovrascriverebbe, un collegamento no.
#[cfg(not(windows))]
fn rinomina(da: &Path, a: &Path) -> io::Result<()> {
    std::fs::hard_link(da, a)?;
    std::fs::remove_file(da)
}

/// Eredita i permessi di quella sopra: a contare sono quelli del file.
#[cfg(not(unix))]
pub fn crea_cartella(cartella: &Path) -> io::Result<()> {
    std::fs::create_dir(cartella)
}

/// Su Windows una cartella non si sincronizza.
#[cfg(not(unix))]
fn porta_sul_disco(_cartella: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn crea(file: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)
}

#[cfg(unix)]
pub fn crea_cartella(cartella: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(cartella)
}

/// Il nome del file nuovo sta nella cartella: si sincronizza anche lei.
#[cfg(unix)]
fn porta_sul_disco(cartella: &Path) -> io::Result<()> {
    File::open(cartella)?.sync_all()
}

#[cfg(windows)]
mod windows {
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::path::Path;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{LocalFree, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, MoveFileExW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, MOVEFILE_WRITE_THROUGH};

    fn larga(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain([0]).collect()
    }

    /// Un file nuovo, aperto in scrittura e per nessun altro, che nasce già coi permessi del solo utente:
    /// stringendoli dopo, per un momento sarebbe aperto agli altri.
    pub fn crea(file: &Path) -> io::Result<File> {
        let sid = claude_hook::verifica::sid_utente().ok_or_else(|| io::Error::other("non so chi è l'utente di Windows"))?;
        let sddl = larga(format!("D:P(A;;FA;;;{sid})").as_ref());
        let nome = larga(file.as_os_str());
        let mut descrittore = null_mut();
        // SAFETY: stringhe terminate da zero; il descrittore lo alloca la prima chiamata, vive per tutta la
        // seconda e si libera una volta con `LocalFree`. La maniglia, se c'è, passa a `File`.
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descrittore, null_mut()) == 0 {
                return Err(io::Error::last_os_error());
            }
            let permessi = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descrittore,
                bInheritHandle: 0,
            };
            let maniglia = CreateFileW(nome.as_ptr(), GENERIC_WRITE, 0, &permessi, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, 0);
            // Prima di `LocalFree`, che può cambiare l'ultimo errore.
            let esito = if maniglia == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(File::from_raw_handle(maniglia as _)) };
            LocalFree(descrittore);
            esito
        }
    }

    /// Dà al file il nome `a`, se nessuno ce l'ha: senza `MOVEFILE_REPLACE_EXISTING` non sovrascrive
    /// (https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw).
    pub fn rinomina(da: &Path, a: &Path) -> io::Result<()> {
        let (da, a) = (larga(da.as_os_str()), larga(a.as_os_str()));
        // SAFETY: stringhe terminate da zero, vive per tutta la chiamata.
        match unsafe { MoveFileExW(da.as_ptr(), a.as_ptr(), MOVEFILE_WRITE_THROUGH) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// Per le prove: se la DACL è protetta, e i suoi permessi come (tipo, maschera, SID).
    #[cfg(test)]
    pub fn permessi(file: &Path) -> (bool, Vec<(u8, u32, String)>) {
        use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows_sys::Win32::Security::{GetAce, GetSecurityDescriptorControl, ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, SE_DACL_PROTECTED};
        let nome = larga(file.as_os_str());
        let (mut dacl, mut descrittore): (*mut ACL, _) = (null_mut(), null_mut());
        let (mut controllo, mut revisione) = (0, 0);
        let mut voci = Vec::new();
        // SAFETY: `dacl` e le sue voci puntano dentro a `descrittore`, che si libera alla fine; le voci di
        // tipo semplice hanno la forma di `ACCESS_ALLOWED_ACE`, col SID che comincia da `SidStart`.
        unsafe {
            assert_eq!(GetNamedSecurityInfoW(nome.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descrittore), 0);
            assert!(!dacl.is_null(), "senza DACL: aperto a tutti");
            assert_ne!(GetSecurityDescriptorControl(descrittore, &mut controllo, &mut revisione), 0);
            for i in 0..u32::from((*dacl).AceCount) {
                let (mut voce, mut sid) = (null_mut(), null_mut());
                assert_ne!(GetAce(dacl, i, &mut voce), 0);
                let voce = voce.cast::<ACCESS_ALLOWED_ACE>();
                assert_ne!(ConvertSidToStringSidW(std::ptr::addr_of_mut!((*voce).SidStart).cast(), &mut sid), 0);
                let lungo = (0..).take_while(|n| *sid.add(*n) != 0).count();
                voci.push(((*voce).Header.AceType, (*voce).Mask, String::from_utf16_lossy(std::slice::from_raw_parts(sid, lungo))));
                LocalFree(sid.cast());
            }
            LocalFree(descrittore);
        }
        (controllo & SE_DACL_PROTECTED != 0, voci)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn sempre(_: &[u8]) -> bool {
        true
    }

    #[test]
    fn percorso_predefinito() {
        let base = tempfile::tempdir().unwrap();
        let atteso = base.path().join("isola-firma").join("chiave.cifrata");
        assert_eq!(predefinito(Some(base.path().as_os_str())), Ok(atteso));
        for no in [None, Some(OsStr::new("")), Some(OsStr::new("relativa"))] {
            assert!(predefinito(no).is_err(), "{no:?}");
        }
    }

    #[test]
    fn non_sovrascrive() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        assert_eq!(scrivi_nuovo(&file, b"la prima", &sempre), Ok(()));
        assert!(controlla(&file).unwrap_err().contains("c'è già"));
        assert!(scrivi_nuovo(&file, b"la seconda", &sempre).unwrap_err().contains("c'è già"));
        assert_eq!(leggi(&file).unwrap(), b"la prima", "né sovrascritta né tolta");
        // Nemmeno se lì c'è una cartella.
        assert!(controlla(base.path()).is_err());
        assert!(scrivi_nuovo(base.path(), b"x", &sempre).is_err() && base.path().is_dir());
    }

    /// Il nome definitivo c'è solo dopo la riapertura, che lavora sui byte riletti.
    #[test]
    fn nome_definitivo_solo_dopo_la_riapertura() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        let visto = std::cell::Cell::new(None);
        let guarda = |byte: &[u8]| {
            visto.set(Some((byte.to_vec(), file.exists(), provvisorio(&file).exists())));
            true
        };
        assert_eq!(scrivi_nuovo(&file, b"chiave", &guarda), Ok(()));
        assert_eq!(visto.take(), Some((b"chiave".to_vec(), false, true)));
        assert_eq!((leggi(&file).unwrap().as_slice(), provvisorio(&file).exists()), (&b"chiave"[..], false));
    }

    #[test]
    fn file_che_non_si_riapre_si_toglie() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        assert!(scrivi_nuovo(&file, b"chiave", &|_| false).unwrap_err().contains("non si riapre"));
        assert_eq!(std::fs::read_dir(base.path()).unwrap().count(), 0);
    }

    /// Il definitivo comparso mentre si lavorava (un secondo `genera-chiave`) resta quello che è.
    #[test]
    fn definitivo_comparso_intanto() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        let intanto = |_: &[u8]| std::fs::write(&file, "di un altro").is_ok();
        assert!(scrivi_nuovo(&file, b"chiave", &intanto).unwrap_err().contains("c'è già"));
        assert_eq!(leggi(&file).unwrap(), b"di un altro");
        assert!(!provvisorio(&file).exists());
    }

    /// Un errore che nessuno potrebbe rimediare da solo si dice.
    #[cfg(windows)]
    #[test]
    fn provvisorio_che_non_si_toglie() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        // Aperto da un altro programma, che non lo lascia cancellare.
        let tenuto = std::cell::RefCell::new(None);
        let tieni = |_: &[u8]| {
            use std::os::windows::fs::OpenOptionsExt;
            *tenuto.borrow_mut() = Some(std::fs::OpenOptions::new().read(true).share_mode(1).open(provvisorio(&file)).unwrap());
            false
        };
        let errore = scrivi_nuovo(&file, b"chiave", &tieni).unwrap_err();
        assert!(errore.contains("non si riapre") && errore.contains("a mano") && errore.contains(".provvisorio"), "{errore}");
        assert!(togli_provvisorio(&file).is_err());
        drop(tenuto.take());
        assert_eq!(togli_provvisorio(&file), Ok(true));
        assert_eq!(togli_provvisorio(&file), Ok(false));
    }

    /// Non è un file nostro: non si tocca.
    #[test]
    fn provvisorio_che_e_una_cartella() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        std::fs::create_dir(provvisorio(&file)).unwrap();
        assert!(togli_provvisorio(&file).is_err() && provvisorio(&file).is_dir());
    }

    /// Un collegamento che non porta da nessuna parte: `exists` direbbe che lì non c'è niente.
    #[cfg(unix)]
    #[test]
    fn collegamento_rotto_c_e_gia() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        std::os::unix::fs::symlink(base.path().join("altrove"), &file).unwrap();
        assert!(controlla(&file).unwrap_err().contains("c'è già"));
        assert!(scrivi_nuovo(&file, b"x", &sempre).is_err() && !base.path().join("altrove").exists());
    }

    /// Crea al più l'ultima cartella, e solo scrivendo.
    #[test]
    fn cartella_da_creare() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("isola-firma").join("chiave.cifrata");
        assert_eq!(controlla(&file), Ok(file.clone()));
        assert!(!file.parent().unwrap().exists(), "chi controlla non crea");
        assert_eq!(scrivi_nuovo(&file, b"x", &sempre), Ok(()));
        assert!(controlla(&base.path().join("non").join("ancora").join("chiave")).is_err());
        // Relativo o con `..`: il percorso da mostrare è completo.
        let giro = base.path().join("isola-firma").join("..").join("altra");
        assert!(controlla(&giro).unwrap().is_absolute());
    }

    /// `.git` è una cartella in un clone, un file in un worktree o in un sottomodulo.
    #[test]
    fn mai_dentro_un_repository() {
        for worktree in [false, true] {
            let base = tempfile::tempdir().unwrap();
            let repo = base.path().join("repo");
            let dentro = repo.join("a").join("b");
            std::fs::create_dir_all(&dentro).unwrap();
            assert!(controlla(&dentro.join("chiave")).is_ok());
            if worktree {
                std::fs::write(repo.join(".git"), "gitdir: altrove").unwrap();
            } else {
                std::fs::create_dir(repo.join(".git")).unwrap();
            }
            let no = |file: PathBuf| {
                assert!(controlla(&file).unwrap_err().contains("repository git"), "{}", file.display());
                assert!(scrivi_nuovo(&file, b"x", &sempre).unwrap_err().contains("repository git"));
                assert!(!file.exists());
            };
            no(repo.join("chiave"));
            no(dentro.join("chiave"));
            no(dentro.join("nuova").join("chiave"));
            std::fs::create_dir(base.path().join("altra")).unwrap();
            no(base.path().join("altra").join("..").join("repo").join("chiave"));
            if !worktree {
                no(repo.join(".git").join("chiave"));
            }
            assert!(!dentro.join("nuova").exists());
            assert!(controlla(&base.path().join("chiave")).is_ok(), "accanto al repository sì");
        }
    }

    /// Una cartella fuori dal repository che è un collegamento a una dentro.
    #[cfg(unix)]
    #[test]
    fn mai_dentro_un_repository_per_collegamento() {
        let base = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(base.path().join("repo").join(".git")).unwrap();
        std::os::unix::fs::symlink(base.path().join("repo"), base.path().join("fuori")).unwrap();
        assert!(controlla(&base.path().join("fuori").join("chiave")).unwrap_err().contains("repository git"));
        assert!(controlla(&base.path().join("fuori").join("nuova").join("chiave")).unwrap_err().contains("repository git"));
    }

    #[test]
    fn lettura_con_un_tetto() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave");
        assert!(leggi(&file).is_err());
        std::fs::write(&file, vec![b' '; TETTO as usize]).unwrap();
        assert_eq!(leggi(&file).unwrap().len(), TETTO as usize);
        std::fs::write(&file, vec![b' '; TETTO as usize + 1]).unwrap();
        assert!(leggi(&file).is_err());
    }

    /// Riletto dal disco: DACL protetta, un solo permesso, completo, all'utente. Per confronto, un file
    /// creato normalmente lì accanto eredita anche quelli degli altri.
    #[cfg(windows)]
    #[test]
    fn permessi_solo_dell_utente() {
        let base = tempfile::tempdir().unwrap();
        let (mio, normale) = (base.path().join("chiave"), base.path().join("normale"));
        scrivi_nuovo(&mio, b"x", &sempre).unwrap();
        std::fs::write(&normale, "x").unwrap();
        let sid = claude_hook::verifica::sid_utente().unwrap();
        assert_eq!(windows::permessi(&mio), (true, vec![(0, 0x001F_01FF, sid.clone())]));
        assert_ne!(windows::permessi(&normale), windows::permessi(&mio));
    }

    #[cfg(unix)]
    #[test]
    fn permessi_solo_dell_utente() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("isola-firma").join("chiave");
        scrivi_nuovo(&file, b"x", &sempre).unwrap();
        let modo = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((modo(&file), modo(file.parent().unwrap())), (0o600, 0o700));
    }
}
