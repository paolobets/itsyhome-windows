//! Ciò che entra in un rilascio senza stare né nel commit né nel `Cargo.lock`.
//!
//! **Skia.** Il build script di `skia-bindings` scarica con `curl` le librerie già compilate, e non ne
//! controlla l'impronta (0.153.3, `build_support/binary_cache`). Qui la si controlla dopo la compilazione e
//! prima della firma, sull'archivio che lascia in `out/.cache`. L'archivio giusto però non prova che Skia
//! venga da lì: se non si spacchetta, il build script ne scarica un altro, o scarica i sorgenti e compila
//! quelli. Per questo si legge anche ciò che ha scritto (`registro_buono`). È l'unico pacchetto fra quelli
//! di isola che scarica qualcosa mentre si compila (guardati tutti il 28/12/2026).
//!
//! **`curl`** legge da solo un file di configurazione, che può spegnere i controlli della connessione o
//! mandare tutto altrove: `config_di_curl` li trova, e `rilascia` si ferma. Dove li cerca:
//! https://everything.curl.dev/cmdline/configfile.html e, della 8.23.0, `src/tool_findfile.c` e
//! `src/tool_parsecfg.c`, letti il 28/12/2026.

use crate::verifica::esadecimale;
use aggiornamento::impronta_file;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Un archivio che la compilazione scarica.
#[derive(Debug, PartialEq, Eq)]
pub struct Archivio<'a> {
    pub nome: &'a str,
    pub dimensione: u64,
    pub sha256: &'a str,
}

/// La versione di `skia-bindings` a cui appartiene `SKIA`. Come si rinnovano: `docs/RILASCIO.md`.
#[cfg(test)]
const SKIA_BINDINGS: &str = "0.153.3";
/// Dal rilascio 0.153.3 di https://github.com/rust-skia/skia-binaries, impronta pubblicata da GitHub.
pub const SKIA: Archivio = Archivio {
    nome: "skia-binaries-b7f043e0b1e2a850e702-x86_64-pc-windows-msvc-d3d-ganesh-gl-jpegd-jpege-pdf.tar.gz",
    dimensione: 9_986_601,
    sha256: "a19adbcb3c8e9d691ce4e9350fcc3e3ce066a0793263d5358185efbceae46f30",
};

/// Nella compilazione in `compilati` c'è un solo archivio scaricato, è `atteso`, e Skia viene da quello.
pub fn controlla(compilati: &Path, atteso: &Archivio) -> Result<(), String> {
    let (mut trovati, mut registri) = (Vec::new(), Vec::new());
    cerca(compilati, &mut trovati, &mut registri).map_err(|e| format!("Non riesco a cercare l'archivio di Skia: {e}"))?;
    let [uno] = trovati.as_slice() else {
        return Err(format!("La compilazione doveva scaricare solo l'archivio di Skia, e di archivi ne trovo {}. Non firmo.", trovati.len()));
    };
    if uno.file_name() != Some(atteso.nome.as_ref()) {
        return Err(format!("L'archivio di Skia scaricato non è {}: se Skia è stata aggiornata, rinnova l'impronta in esterni.rs. Non firmo.", atteso.nome));
    }
    let sua = impronta_file(uno, atteso.dimensione).map(|i| esadecimale(&i));
    if sua.as_deref() != Ok(atteso.sha256) {
        return Err("L'archivio di Skia scaricato non è quello atteso: l'impronta è diversa. Non firmo.".to_owned());
    }
    // `<compilazione>/out/.cache/<archivio>`, e il registro della stessa compilazione.
    let sua = uno.ancestors().nth(3);
    let [Registro { compilazione, esito, errori }] = registri.as_slice() else {
        return Err(format!("Non so com'è andata la compilazione di Skia: doveva lasciare un registro, e ne trovo {}. Non firmo.", registri.len()));
    };
    let leggi = |file: &Path| std::fs::read(file).map(|b| String::from_utf8_lossy(&b).into_owned());
    match (leggi(esito), leggi(errori)) {
        (Ok(esito), Ok(errori)) if sua == Some(compilazione) && registro_buono(&esito, &errori) => Ok(()),
        (Ok(_), Ok(_)) => Err("Il registro della compilazione di Skia non dice che viene tutta dall'archivio controllato: può averne scaricato un altro, o averla compilata dai sorgenti. Non firmo.".to_owned()),
        _ => Err("Non riesco a leggere il registro della compilazione di Skia. Non firmo.".to_owned()),
    }
}

/// Dove cargo mette ciò che scrive un build script.
struct Registro {
    compilazione: PathBuf,
    esito: PathBuf,
    errori: PathBuf,
}

/// L'archivio si è spacchettato una volta sola, è andata bene, e il build script non ha fatto altro. Le parole
/// sono quelle della 0.153.3 (`build.rs`, `build_support/binary_cache/download.rs`), che le scrive tutte
/// sull'uscita normale; quelle che non vanno si cercano anche fra gli errori.
fn registro_buono(esito: &str, errori: &str) -> bool {
    const NON_VANNO: [&str; 5] = ["DOWNLOAD OR UNPACK FAILED", "DELETING THE CACHED DOWNLOAD", "DOWNLOAD AND INSTALL FAILED", "DOWNLOADING:", "STARTING "];
    let quante = |va: &dyn Fn(&str) -> bool| esito.lines().filter(|r| va(r)).count();
    quante(&|r| r.starts_with("UNPACKING ARCHIVE INTO: ")) == 1
        && quante(&|r| r == "DOWNLOAD AND INSTALL SUCCEEDED") == 1
        && !NON_VANNO.iter().any(|no| esito.contains(no) || errori.contains(no))
}

/// Tutto ciò che sta in una cartella `.cache`, e ogni `skia-binaries-*` ovunque sia: la forma delle cartelle
/// di cargo è già cambiata una volta (`skia-bindings-<hash>`, poi `skia-bindings/<hash>`). Insieme, i registri
/// del suo build script: `<hash>/run/stdout` oggi, `skia-bindings-<hash>/output` prima.
fn cerca(cartella: &Path, trovati: &mut Vec<PathBuf>, registri: &mut Vec<Registro>) -> std::io::Result<()> {
    let in_cache = cartella.file_name() == Some(".cache".as_ref());
    let nome = |c: Option<&Path>| c.and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    let di_adesso = nome(Some(cartella)) == "run" && nome(cartella.ancestors().nth(2)) == "skia-bindings";
    let di_prima = nome(Some(cartella)).starts_with("skia-bindings-");
    for voce in std::fs::read_dir(cartella)? {
        let voce = voce?;
        if voce.file_type()?.is_dir() {
            cerca(&voce.path(), trovati, registri)?;
        } else if in_cache || voce.file_name().to_string_lossy().starts_with("skia-binaries-") {
            trovati.push(voce.path());
        } else if di_adesso && voce.file_name() == "stdout" || di_prima && voce.file_name() == "output" {
            let compilazione = cartella.parent().filter(|_| di_adesso).unwrap_or(cartella).to_owned();
            registri.push(Registro { compilazione, esito: voce.path(), errori: cartella.join("stderr") });
        }
    }
    Ok(())
}

/// I file di configurazione che `curl` leggerebbe. `variabile` è l'ambiente che la compilazione riceve;
/// `eseguibili` sono le cartelle in cui può stare `curl`.
pub fn config_di_curl(variabile: &dyn Fn(&str) -> Option<OsString>, eseguibili: &[PathBuf]) -> Vec<PathBuf> {
    // `CURL_HOME` e `XDG_CONFIG_HOME` la compilazione non le riceve.
    let dove = [("HOME", ""), ("USERPROFILE", ""), ("APPDATA", ""), ("USERPROFILE", "Application Data")];
    let mut possibili: Vec<PathBuf> = dove.iter().filter_map(|(nome, dentro)| Some(PathBuf::from(variabile(nome)?).join(dentro))).collect();
    let curl = format!("curl{}", std::env::consts::EXE_SUFFIX);
    possibili.extend(eseguibili.iter().filter(|c| c.join(&curl).is_file()).cloned());
    let mut file: Vec<PathBuf> = possibili.iter().flat_map(|c| [".curlrc", "_curlrc"].map(|f| c.join(f))).collect();
    file.extend(variabile("HOME").map(|h| PathBuf::from(h).join(".config").join("curlrc")));
    file.retain(|f| std::fs::symlink_metadata(f).is_ok());
    file.sort();
    file.dedup();
    file
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::strumenti::test::REGISTRO;
    use crate::verifica::sha256;

    const BYTE: &[u8] = b"le librerie di Skia";

    fn metti(base: &Path, dove: &str, byte: &[u8]) {
        let file = base.join(dove);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, byte).unwrap();
    }

    #[test]
    fn un_solo_archivio_e_quello() {
        let impronta = esadecimale(&sha256(BYTE));
        let atteso = Archivio { nome: "skia-binaries-a-b.tar.gz", dimensione: BYTE.len() as u64, sha256: &impronta };
        // Le due forme delle cartelle di cargo: quella di adesso e quella di prima.
        let (nuova, vecchia) = ("release/build/skia-bindings/ab12/out/.cache", "release/build/skia-bindings-ab12/out/.cache");
        let buono = format!("{nuova}/{}", atteso.nome);
        let di_prima = format!("{vecchia}/{}", atteso.nome);
        let altro_nome = format!("{nuova}/skia-binaries-c-d.tar.gz");
        let fuori_posto = format!("release/build/skia-bindings/ab12/out/{}", atteso.nome);
        let innocuo = "release/build/skia-bindings/ab12/out/skia/lib.a";
        let mut un_byte = BYTE.to_vec();
        un_byte[3] ^= 1;
        type File<'a> = Vec<(&'a str, &'a [u8])>;
        let casi: Vec<(&str, bool, File)> = vec![
            ("buono", true, vec![(&buono, BYTE), (innocuo, b"x")]),
            ("nella cartella di prima", true, vec![(&di_prima, BYTE)]),
            ("nessuno", false, vec![(innocuo, b"x")]),
            ("un byte diverso", false, vec![(&buono, &un_byte)]),
            ("più corto", false, vec![(&buono, &BYTE[1..])]),
            ("vuoto", false, vec![(&buono, b"")]),
            ("due uguali", false, vec![(&buono, BYTE), (&di_prima, BYTE)]),
            ("due, uno di un altro nome", false, vec![(&buono, BYTE), (&altro_nome, BYTE)]),
            ("solo un altro nome", false, vec![(&altro_nome, BYTE)]),
            ("un altro file nella stessa cartella", false, vec![(&buono, BYTE), ("release/build/altro/1/out/.cache/roba.zip", b"x")]),
            ("uno anche fuori posto", false, vec![(&buono, BYTE), (&fuori_posto, &un_byte)]),
        ];
        for (caso, va, file) in casi {
            let base = tempfile::tempdir().unwrap();
            for (dove, byte) in file {
                metti(base.path(), dove, byte);
                // Accanto a ogni archivio il registro buono: qui si guarda solo l'archivio.
                if let Some((sua, _)) = dove.split_once("/out/") {
                    let registro = if sua.contains("skia-bindings-") { ["output", "stderr"] } else { ["run/stdout", "run/stderr"] };
                    metti(base.path(), &format!("{sua}/{}", registro[0]), REGISTRO.as_bytes());
                    metti(base.path(), &format!("{sua}/{}", registro[1]), b"");
                }
            }
            assert_eq!(controlla(base.path(), &atteso).is_ok(), va, "{caso}");
        }
        assert!(controlla(Path::new("una cartella che non c'è"), &atteso).is_err());
    }

    /// L'archivio giusto non basta: il registro deve dire che Skia viene da lì, e al primo colpo.
    #[test]
    fn skia_viene_da_quell_archivio() {
        let impronta = esadecimale(&sha256(BYTE));
        let atteso = Archivio { nome: "skia-binaries-a-b.tar.gz", dimensione: BYTE.len() as u64, sha256: &impronta };
        let con = |archivio: &str, file: &[(&str, &str)]| {
            let base = tempfile::tempdir().unwrap();
            metti(base.path(), &format!("release/build/{archivio}/out/.cache/{}", atteso.nome), BYTE);
            for (dove, testo) in file {
                metti(base.path(), &format!("release/build/{dove}"), testo.as_bytes());
            }
            controlla(base.path(), &atteso)
        };
        const STDOUT: &str = "skia-bindings/ab12/run/stdout";
        const STDERR: &str = "skia-bindings/ab12/run/stderr";
        let nuova = |testo: &str, errori: &str| con("skia-bindings/ab12", &[(STDOUT, testo), (STDERR, errori)]);
        let rumore = "fatal: not a git repository (or any of the parent directories): .git\n";
        assert_eq!(nuova(REGISTRO, rumore), Ok(()));
        assert_eq!(nuova(&REGISTRO.replace('\n', "\r\n"), rumore), Ok(()));
        assert_eq!(con("skia-bindings-ab12", &[("skia-bindings-ab12/output", REGISTRO), ("skia-bindings-ab12/stderr", rumore)]), Ok(()));
        // I registri degli altri pacchetti non contano.
        assert_eq!(con("skia-bindings/ab12", &[(STDOUT, REGISTRO), (STDERR, ""), ("ring/1/run/stdout", "x"), ("ring-1/output", "x")]), Ok(()));

        const RIUSCITO: &str = "DOWNLOAD AND INSTALL SUCCEEDED\n";
        let spacchettato = "UNPACKING ARCHIVE INTO: C:\\giro\\out\\skia\n";
        let secondo = format!("{spacchettato}DOWNLOAD OR UNPACK FAILED: x\nDELETING THE CACHED DOWNLOAD AND RETRYING\n{spacchettato}");
        for (caso, testo, errori) in [
            ("ripiego sui sorgenti", REGISTRO.replace(RIUSCITO, "DOWNLOAD AND INSTALL FAILED: x\nSTARTING A FULL BUILD\n"), ""),
            ("sorgenti anche se riuscito", format!("{REGISTRO}STARTING A FULL BUILD\n"), ""),
            ("sorgenti scaricati", format!("{REGISTRO}DOWNLOADING: https://codeload.github.com/x\n"), ""),
            ("sorgenti di questo PC", format!("{REGISTRO}STARTING OFFLINE BUILD\n"), ""),
            ("Skia di questo PC", format!("{REGISTRO}STARTING BIND AGAINST SYSTEM SKIA\n"), ""),
            ("secondo scaricamento", REGISTRO.replace(spacchettato, &secondo), ""),
            ("cancellato e basta", format!("{REGISTRO}DELETING THE CACHED DOWNLOAD AND RETRYING\n"), ""),
            ("spacchettato due volte", REGISTRO.replace(spacchettato, &spacchettato.repeat(2)), ""),
            ("mai spacchettato", REGISTRO.replace(spacchettato, ""), ""),
            ("senza esito", REGISTRO.replace(RIUSCITO, ""), ""),
            ("riuscito due volte", REGISTRO.replace(RIUSCITO, &RIUSCITO.repeat(2)), ""),
            ("esito dentro un'altra riga", REGISTRO.replace(RIUSCITO, "cargo:warning=DOWNLOAD AND INSTALL SUCCEEDED\n"), ""),
            ("vuoto", String::new(), ""),
            ("esito solo negli errori", REGISTRO.replace(RIUSCITO, ""), RIUSCITO),
            ("ripiego detto negli errori", REGISTRO.to_owned(), "STARTING A FULL BUILD\n"),
        ] {
            assert!(nuova(&testo, errori).is_err_and(|e| e.contains("Skia") && !e.contains("giro")), "{caso}");
        }
        for (caso, archivio, file) in [
            ("nessun registro", "skia-bindings/ab12", &[][..]),
            ("solo gli errori", "skia-bindings/ab12", &[(STDERR, REGISTRO)]),
            ("senza gli errori", "skia-bindings/ab12", &[(STDOUT, REGISTRO)]),
            ("doppio, le due forme", "skia-bindings/ab12", &[(STDOUT, REGISTRO), (STDERR, ""), ("skia-bindings-ab12/output", REGISTRO), ("skia-bindings-ab12/stderr", "")]),
            ("compilata due volte", "skia-bindings/ab12", &[(STDOUT, REGISTRO), (STDERR, ""), ("skia-bindings/cd34/run/stdout", "STARTING A FULL BUILD\n"), ("skia-bindings/cd34/run/stderr", "")]),
            ("di un'altra compilazione", "skia-bindings/ab12", &[("skia-bindings/cd34/run/stdout", REGISTRO), ("skia-bindings/cd34/run/stderr", "")]),
            ("forma ignota", "skia-bindings/ab12", &[("skia-bindings/ab12/registro.txt", REGISTRO), (STDERR, "")]),
        ] {
            assert!(con(archivio, file).is_err_and(|e| e.contains("Skia")), "{caso}");
        }
    }

    /// Un aggiornamento di Skia deve far cadere questa prova: l'impronta va rinnovata (`docs/RILASCIO.md`).
    #[test]
    fn impronta_della_versione_nel_lock() {
        let lock = include_str!("../../../Cargo.lock").replace("\r\n", "\n");
        assert_eq!(lock.matches("name = \"skia-bindings\"\n").count(), 1);
        assert!(lock.contains(&format!("name = \"skia-bindings\"\nversion = \"{SKIA_BINDINGS}\"\n")), "Skia è cambiata: rinnova SKIA e SKIA_BINDINGS come dice docs/RILASCIO.md");
        assert!(SKIA.sha256.len() == 64 && SKIA.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }

    #[test]
    fn configurazioni_di_curl() {
        let base = tempfile::tempdir().unwrap();
        let p = |s: &str| base.path().join(s);
        let variabile = |nome: &str| ["HOME", "USERPROFILE", "APPDATA"].contains(&nome).then(|| p(nome).into_os_string());
        let eseguibili = [p("sistema"), p("senza")];
        metti(base.path(), &format!("sistema/curl{}", std::env::consts::EXE_SUFFIX), b"x");
        metti(base.path(), "senza/.curlrc", b"non la legge nessuno");
        metti(base.path(), "HOME/altro", b"x");
        assert_eq!(config_di_curl(&variabile, &eseguibili), Vec::<PathBuf>::new());
        for dove in ["HOME/.curlrc", "HOME/_curlrc", "HOME/.config/curlrc", "USERPROFILE/.curlrc", "USERPROFILE/_curlrc", "APPDATA/.curlrc", "APPDATA/_curlrc", "USERPROFILE/Application Data/_curlrc", "sistema/.curlrc", "sistema/_curlrc"] {
            metti(base.path(), dove, b"insecure");
            assert_eq!(config_di_curl(&variabile, &eseguibili), [p(dove)], "{dove}");
            std::fs::remove_file(p(dove)).unwrap();
        }
        assert_eq!(config_di_curl(&|_| None, &[]), Vec::<PathBuf>::new());
    }
}
