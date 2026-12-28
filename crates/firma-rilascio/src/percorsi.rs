//! I percorsi di questo PC negli eseguibili: contengono il nome dell'utente, e un rilascio è pubblico.
//!
//! - **La rimappatura** (`rimappatura`): `rustc` scrive nei panici i percorsi dei sorgenti, e
//!   `--remap-path-prefix` li cambia con un nome qualunque. Vale l'ultima regola che combacia
//!   (https://doc.rust-lang.org/rustc/remap-source-paths.html).
//! - **Il controllo** (`trovato`), prima della firma: è la difesa vera, perché la rimappatura non tocca ciò
//!   che scrivono i compilatori C e C++, né un percorso che un sorgente ha incorporato come testo.

use std::path::{Path, PathBuf};

/// Una cartella di questo PC che in un rilascio non deve comparire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Privato {
    /// Come si chiama negli errori, che il percorso non lo dicono.
    pub nome: &'static str,
    /// Che cosa scrive `rustc` al suo posto.
    pub al_posto: &'static str,
    pub percorso: PathBuf,
}

/// Le opzioni per `rustc`, separate da `\x1f` come le vuole `CARGO_ENCODED_RUSTFLAGS`
/// (https://doc.rust-lang.org/cargo/reference/environment-variables.html). Le cartelle più interne in fondo.
pub fn rimappatura(privati: &[Privato]) -> Result<String, String> {
    let mut regole: Vec<(PathBuf, &Privato)> = privati.iter().flat_map(|p| forme(&p.percorso).into_iter().map(move |f| (f, p))).collect();
    regole.sort_by_key(|(forma, _)| forma.components().count());
    let una = |(forma, p): &(PathBuf, &Privato)| match forma.to_str() {
        Some(f) if !f.contains('\x1f') => Ok(format!("--remap-path-prefix={f}={}", p.al_posto)),
        _ => Err(format!("{}: il nome della cartella ha un carattere che non si può passare a rustc.", p.nome)),
    };
    Ok(regole.iter().map(una).collect::<Result<Vec<_>, _>>()?.join("\x1f"))
}

/// Il nome della prima cartella che compare in `byte`, in UTF-8 o in UTF-16, con qualunque separatore e senza
/// badare alle maiuscole (dell'ASCII: un `Ò` al posto di `ò` non si riconosce).
pub fn trovato(byte: &[u8], privati: &[Privato]) -> Result<Option<&'static str>, String> {
    let coppie = |da: usize| piega(byte.get(da..).unwrap_or_default().as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)));
    let come_utf8 = piega(byte.iter().map(|b| u16::from(*b)));
    let come_utf16 = [coppie(0), coppie(1)];
    for p in privati {
        for forma in forme(&p.percorso) {
            let non_va = || format!("{}: non so cercare questa cartella negli eseguibili.", p.nome);
            let testo = forma.to_str().ok_or_else(non_va)?;
            let testo = testo.trim_end_matches(['/', '\\']);
            let utf8 = piega(testo.bytes().map(u16::from));
            let utf16 = piega(testo.encode_utf16());
            // Una radice, o un pezzo di percorso, comparirebbe ovunque o non vorrebbe dire niente.
            let dopo_il_disco = if utf8.get(1) == Some(&u16::from(b':')) { &utf8[2..] } else { &utf8[..] };
            if dopo_il_disco.first() != Some(&SEPARATORE) || dopo_il_disco.len() < 2 {
                return Err(non_va());
            }
            if contiene(&come_utf8, &utf8) || come_utf16.iter().any(|t| contiene(t, &utf16)) {
                return Ok(Some(p.nome));
            }
        }
    }
    Ok(None)
}

const SEPARATORE: u16 = b'\\' as u16;

/// Minuscole, e un solo `\` al posto di `/` e di più separatori di fila.
fn piega(unita: impl Iterator<Item = u16>) -> Vec<u16> {
    let mut piegate: Vec<u16> = Vec::with_capacity(unita.size_hint().0);
    for u in unita {
        let u = match u8::try_from(u) {
            Ok(b'/') => SEPARATORE,
            Ok(b) => u16::from(b.to_ascii_lowercase()),
            Err(_) => u,
        };
        if u != SEPARATORE || piegate.last() != Some(&SEPARATORE) {
            piegate.push(u);
        }
    }
    piegate
}

fn contiene(testo: &[u16], cercato: &[u16]) -> bool {
    testo.windows(cercato.len()).any(|f| f == cercato)
}

/// Il percorso com'è scritto, e gli altri modi di scrivere la stessa cartella: quello vero dietro un
/// collegamento, e in Windows quello corto (`ADAROS~1`), che `%TEMP%` può avere.
fn forme(p: &Path) -> Vec<PathBuf> {
    let vera = std::fs::canonicalize(p).ok().map(|v| match v.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        // Un disco; di una condivisione di rete resta com'è.
        Some(s) if !s.starts_with("UNC") => s.into(),
        _ => v,
    });
    let mut forme = vec![p.to_owned()];
    #[cfg(windows)]
    forme.extend([Some(p), vera.as_deref()].into_iter().flatten().filter_map(corta));
    forme.extend(vera);
    let mut viste: Vec<PathBuf> = Vec::new();
    for f in forme {
        if !viste.iter().any(|v| v.as_os_str() == f.as_os_str()) {
            viste.push(f);
        }
    }
    viste
}

#[cfg(windows)]
fn corta(p: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let nome: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut dove = [0u16; 1024];
    // SAFETY: `nome` finisce con lo zero; il posto è nostro, con la sua misura. Torna quante unità ha
    // scritto; 0 o più del posto se non è riuscita.
    let n = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(nome.as_ptr(), dove.as_mut_ptr(), dove.len() as u32) } as usize;
    (n > 0 && n < dove.len()).then(|| std::ffi::OsString::from_wide(&dove[..n]).into())
}

#[cfg(test)]
mod test {
    use super::*;

    fn privato(nome: &'static str, percorso: &str) -> Privato {
        Privato { nome, al_posto: "/x", percorso: percorso.into() }
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Le più specifiche in fondo, comunque arrivino.
    #[test]
    fn regole_in_ordine() {
        let privati = [
            Privato { nome: "a", al_posto: "/cargo", percorso: "/casa/Ada Rossi/.cargo".into() },
            Privato { nome: "b", al_posto: "/profilo", percorso: "/casa/Ada Rossi".into() },
            Privato { nome: "c", al_posto: "/isola", percorso: "/casa/Ada Rossi/temp/giro/1".into() },
        ];
        let regole = rimappatura(&privati).unwrap();
        let regole: Vec<&str> = regole.split('\x1f').collect();
        assert_eq!(regole, ["--remap-path-prefix=/casa/Ada Rossi=/profilo", "--remap-path-prefix=/casa/Ada Rossi/.cargo=/cargo", "--remap-path-prefix=/casa/Ada Rossi/temp/giro/1=/isola"]);
        // Un nome che spezzerebbe l'elenco non diventa un'altra opzione.
        assert!(rimappatura(&[privato("a", "/casa/x\x1f-Clinker=y")]).is_err());
    }

    #[test]
    fn percorsi_in_ogni_scrittura() {
        let privati = [privato("il profilo", r"C:\Users\Ada Rossi"), privato("il repository", r"D:\lavoro\isola")];
        let prima = b"MZ\0\x01 testo \\ e C:\\Users\\Public\\x ".to_vec();
        assert_eq!(trovato(&prima, &privati), Ok(None));
        assert_eq!(trovato(b"", &privati), Ok(None));
        for (nome, scritto) in [
            ("il profilo", r"C:\Users\Ada Rossi\.cargo\registry\x.rs"),
            ("il profilo", r"c:\USERS\ada rossi"),
            ("il profilo", "C:/Users/Ada Rossi/x.rs"),
            ("il profilo", r"C:\\Users\\Ada Rossi\\x.rs"),
            ("il profilo", r"file:///C:/Users\\Ada Rossi"),
            ("il profilo", r"\\?\C:\Users\Ada Rossi\x"),
            ("il repository", r"D:\lavoro\isola\crates"),
        ] {
            for scritto in [scritto.as_bytes().to_vec(), utf16(scritto)] {
                for riempi in 0..2 {
                    // Anche a un posto dispari.
                    let byte = [&prima[..], &vec![0xff; riempi], &scritto, b"\0 dopo"].concat();
                    assert_eq!(trovato(&byte, &privati), Ok(Some(nome)), "{riempi} {scritto:?}");
                }
            }
        }
        // Un nome con gli accenti.
        let privati = [privato("il profilo", r"C:\Users\Nicolò")];
        for scritto in [r"c:\users\Nicolò\x".as_bytes().to_vec(), utf16(r"c:\users\Nicolò\x")] {
            assert_eq!(trovato(&scritto, &privati), Ok(Some("il profilo")));
        }
        // Un percorso che non dice niente troverebbe tutto, o niente: non si può controllare.
        for no in ["", "C:\\", "/", "relativo"] {
            assert!(trovato(b"x", &[privato("il profilo", no)]).is_err(), "{no}");
        }
    }

    /// Dal percorso com'è scritto si trovano anche gli altri nomi della stessa cartella: quello vero dietro un
    /// collegamento, e quello corto di Windows. Il contrario non si può: da quello vero non si sa da dove si
    /// era partiti, e `tempdir()` può già passare da un collegamento (macOS) o da un nome corto.
    #[test]
    fn anche_l_altro_nome() {
        let base = tempfile::tempdir().unwrap();
        let lunga = base.path().join("una cartella dal nome lungo");
        std::fs::create_dir(&lunga).unwrap();
        let vera = std::fs::canonicalize(&lunga).unwrap();
        // Due modi di scriverla che non sono mai quello vero, su nessun PC.
        let mut scritte = vec![lunga.clone(), lunga.join("..").join("una cartella dal nome lungo")];
        let collegamento = base.path().join("un collegamento");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&lunga, &collegamento).unwrap();
        // In Windows ci vuole un permesso che può mancare.
        #[cfg(windows)]
        let _ = std::os::windows::fs::symlink_dir(&lunga, &collegamento);
        scritte.extend(std::fs::symlink_metadata(&collegamento).is_ok().then_some(collegamento));
        for scritta in scritte {
            let privati = [Privato { nome: "la cartella", al_posto: "/x", percorso: scritta.clone() }];
            let regole = rimappatura(&privati).unwrap();
            let sue = forme(&scritta);
            assert_eq!(sue[0], scritta);
            for byte in sue.iter().chain([&vera]).map(|f| f.to_str().unwrap()) {
                assert_eq!(trovato(byte.as_bytes(), &privati), Ok(Some("la cartella")), "{} {byte}", scritta.display());
                let come_rustc = byte.trim_start_matches(r"\\?\");
                assert!(regole.split('\x1f').any(|r| r == format!("--remap-path-prefix={come_rustc}=/x")), "{byte}: {regole}");
            }
        }
        // Dove il disco dà i nomi corti (di solito C:, e i runner), la forma corta c'è.
        #[cfg(windows)]
        if let Some(corta) = corta(&lunga) {
            assert!(forme(&lunga).contains(&corta));
        }
    }
}
