//! Ciò che entra in un rilascio senza stare né nel commit né nel `Cargo.lock`.
//!
//! **Skia.** Il build script di `skia-bindings` scarica con `curl` le librerie già compilate, e non ne
//! controlla l'impronta (0.153.3, `build_support/binary_cache`). Qui la si controlla dopo la compilazione e
//! prima della firma, sull'archivio che lascia in `out/.cache`. Se lo scaricamento non riesce compila Skia
//! dai sorgenti, che scarica anche quelli: allora l'archivio non c'è, e ci si ferma. È l'unico pacchetto fra
//! quelli di isola che scarica qualcosa mentre si compila (guardati tutti il 28/12/2026).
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

/// Nella compilazione in `compilati` c'è un solo archivio scaricato, ed è `atteso`.
pub fn controlla(compilati: &Path, atteso: &Archivio) -> Result<(), String> {
    let mut trovati = Vec::new();
    cerca(compilati, &mut trovati).map_err(|e| format!("Non riesco a cercare l'archivio di Skia: {e}"))?;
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
    Ok(())
}

/// Tutto ciò che sta in una cartella `.cache`, e ogni `skia-binaries-*` ovunque sia: la forma delle cartelle
/// di cargo è già cambiata una volta (`skia-bindings-<hash>`, poi `skia-bindings/<hash>`).
fn cerca(cartella: &Path, trovati: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let in_cache = cartella.file_name() == Some(".cache".as_ref());
    for voce in std::fs::read_dir(cartella)? {
        let voce = voce?;
        if voce.file_type()?.is_dir() {
            cerca(&voce.path(), trovati)?;
        } else if in_cache || voce.file_name().to_string_lossy().starts_with("skia-binaries-") {
            trovati.push(voce.path());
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
            }
            assert_eq!(controlla(base.path(), &atteso).is_ok(), va, "{caso}");
        }
        assert!(controlla(Path::new("una cartella che non c'è"), &atteso).is_err());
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
