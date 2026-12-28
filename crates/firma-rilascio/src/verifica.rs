//! `isola-firma verifica`: la firma e le impronte di un rilascio, in una cartella o su GitHub.
//!
//! È lo stesso codice di isola (`aggiornamento`), più lo zip, che isola non scarica. La rete la usa solo
//! quel client, coi suoi limiti. Un tag diventa una `Versione` prima di ogni altra cosa: né gli indirizzi
//! né i percorsi contengono mai il testo scritto da chi usa lo strumento.

use aggiornamento::{impronta_file, scarica, spazio_libero, verifica_cartella, Client, ErroreAggiornamento, Firmato, Versione};
use std::path::{Path, PathBuf};

/// Quello che si verifica.
#[derive(Debug, PartialEq, Eq)]
pub enum Bersaglio<'a> {
    Tag(Versione),
    Cartella(&'a Path),
}

/// Un tag `v3.X.Y`, o una cartella che c'è.
pub fn bersaglio(argomento: &std::ffi::OsStr) -> Result<Bersaglio<'_>, String> {
    if let Some(v) = argomento.to_str().and_then(Versione::da_tag) {
        return Ok(Bersaglio::Tag(v));
    }
    let cartella = Path::new(argomento);
    if !cartella.is_dir() {
        return Err("Serve un tag come v3.1.0, o una cartella che esiste.".to_owned());
    }
    Ok(Bersaglio::Cartella(cartella))
}

fn non_va(e: ErroreAggiornamento) -> String {
    format!("Il rilascio non è verificato: {e}.")
}

/// Tutto il rilascio in `cartella`: manifest, firma, i tre eseguibili e lo zip.
pub fn cartella(cartella: &Path, chiavi: &[[u8; 32]]) -> Result<Firmato, String> {
    let firmato = verifica_cartella(cartella, chiavi).map_err(non_va)?;
    let zip = &firmato.manifest().zip;
    if impronta_file(&cartella.join(&zip.nome), zip.dimensione) != Ok(zip.sha256) {
        return Err(format!("Il rilascio non è verificato: {} manca o non è quello firmato.", zip.nome));
    }
    Ok(firmato)
}

/// Scarica il rilascio `v` in una cartella nuova dentro `temporanei` e lo verifica lì. La cartella alla
/// fine non c'è più, comunque vada.
pub fn tag(v: Versione, client: &Client, chiavi: &[[u8; 32]], temporanei: &Path) -> Result<Firmato, String> {
    let firmato = client.manifest(v, chiavi).map_err(non_va)?;
    let dove = Temporanea::nuova(temporanei)?;
    let zip = firmato.manifest().zip.dimensione;
    // `scarica` conta solo gli eseguibili: lo spazio dello zip si toglie prima.
    let liberi = |p: &Path| spazio_libero(p).map(|n| n.saturating_sub(zip));
    scarica(client, &firmato, &dove.0, &liberi).map_err(non_va)?;
    client.scarica_zip(&firmato, &dove.0).map_err(non_va)?;
    // Da capo, da quello che è arrivato sul disco.
    cartella(&dove.0, chiavi)
}

/// Una cartella nostra, che cade col valore.
struct Temporanea(PathBuf);

impl Temporanea {
    /// Il nome non si può indovinare, e se la cartella c'è già non va bene: nessuno la può preparare prima.
    fn nuova(dentro: &Path) -> Result<Temporanea, String> {
        let mut caso = [0; 16];
        crate::chiave::a_caso(&mut caso)?;
        let caso: String = caso.iter().map(|b| format!("{b:02x}")).collect();
        let cartella = dentro.join(format!("isola-firma-{caso}"));
        crate::deposito::crea_cartella(&cartella).map_err(|e| format!("Non riesco a creare una cartella temporanea: {e}"))?;
        Ok(Temporanea(cartella))
    }
}

impl Drop for Temporanea {
    fn drop(&mut self) {
        match std::fs::remove_dir_all(&self.0) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("Resta da cancellare a mano {}: {e}", self.0.display()),
            _ => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use aggiornamento::prova::{pubblica, Rilascio, ALTRO_SEME, SEME};
    use aggiornamento::server_finto::{Risposta, ServerFinto};
    use aggiornamento::{finto, nome_zip, FILE, FIRMA, MANIFEST};
    use std::ffi::OsStr;

    /// I file di un rilascio in `dove`, come li pubblica `rilascia`.
    pub fn metti(dove: &Path, r: &Rilascio) {
        for (nome, byte) in FILE.iter().zip(&r.file) {
            std::fs::write(dove.join(nome), byte).unwrap();
        }
        std::fs::write(dove.join(nome_zip(r.versione)), &r.zip).unwrap();
        std::fs::write(dove.join(MANIFEST), &r.manifest).unwrap();
        std::fs::write(dove.join(FIRMA), &r.firma).unwrap();
    }

    fn vuota(cartella: &Path) -> bool {
        std::fs::read_dir(cartella).unwrap().next().is_none()
    }

    #[test]
    fn verifica_cartella_buona_e_manomessa() {
        let r = Rilascio::nuovo("3.1.0");
        let base = tempfile::tempdir().unwrap();
        let dove = base.path();
        let chiavi = [pubblica(&SEME)];
        metti(dove, &r);
        assert_eq!(cartella(dove, &chiavi).unwrap().manifest().versione, r.versione);
        assert!(cartella(dove, &[pubblica(&ALTRO_SEME)]).is_err(), "un'altra chiave");
        // Ogni file, zip compreso: un byte diverso, uno in più, o il file che manca.
        for nome in FILE.into_iter().chain([MANIFEST, FIRMA, &nome_zip(r.versione)]) {
            let file = dove.join(nome);
            let buono = std::fs::read(&file).unwrap();
            let mut cambiato = buono.clone();
            cambiato[buono.len() / 2] ^= 1;
            for byte in [Some(cambiato), Some([buono.as_slice(), b"x"].concat()), None] {
                match &byte {
                    Some(byte) => std::fs::write(&file, byte).unwrap(),
                    None => std::fs::remove_file(&file).unwrap(),
                }
                assert!(cartella(dove, &chiavi).is_err(), "{nome} {:?}", byte.map(|b| b.len()));
            }
            std::fs::write(&file, &buono).unwrap();
            assert!(cartella(dove, &chiavi).is_ok(), "{nome} rimesso");
        }
    }

    /// Dal server finto: si scarica tutto, si verifica, e la cartella temporanea non resta.
    #[test]
    fn verifica_un_tag() {
        let r = Rilascio::nuovo("3.1.0");
        let dato = r.clone();
        let temporanei = tempfile::tempdir().unwrap();
        let guarda = temporanei.path().to_owned();
        // La cartella vista durante lo scaricamento.
        let vista = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let v = vista.clone();
        let s = ServerFinto::avvia(move |q| {
            v.lock().unwrap().extend(std::fs::read_dir(&guarda).unwrap().map(|x| x.unwrap().file_name().into_string().unwrap()));
            dato.risposta(&q.bersaglio)
        });
        let client = finto(&s.base()).unwrap();
        for _ in 0..2 {
            let firmato = tag(r.versione, &client, &[pubblica(&SEME)], temporanei.path()).unwrap();
            assert_eq!(firmato.byte(), r.manifest);
            assert!(vuota(temporanei.path()));
        }
        let bersagli = s.bersagli();
        for nome in FILE.into_iter().chain([MANIFEST, FIRMA, &nome_zip(r.versione)]) {
            assert_eq!(bersagli.iter().filter(|b| **b == r.percorso(nome)).count(), 2, "{nome}");
        }
        let mut nomi = vista.lock().unwrap().clone();
        nomi.sort();
        nomi.dedup();
        assert_eq!(nomi.len(), 2, "un nome nuovo ogni volta: {nomi:?}");
        assert!(nomi.iter().all(|n| n.strip_prefix("isola-firma-").is_some_and(|c| c.len() == 32)), "{nomi:?}");
    }

    #[test]
    fn verifica_un_tag_che_non_va() {
        let r = Rilascio::nuovo("3.1.0");
        let zip = nome_zip(r.versione);
        let temporanei = tempfile::tempdir().unwrap();
        for guasto in [zip.as_str(), FILE[1], MANIFEST, FIRMA] {
            for codice in [200, 404] {
                let (dato, male) = (r.clone(), r.percorso(guasto));
                let s = ServerFinto::avvia(move |q| if q.bersaglio == male { Risposta::nuova(codice, "altro") } else { dato.risposta(&q.bersaglio) });
                assert!(tag(r.versione, &finto(&s.base()).unwrap(), &[pubblica(&SEME)], temporanei.path()).is_err(), "{guasto} {codice}");
                assert!(vuota(temporanei.path()), "{guasto} {codice}");
            }
        }
        // Un rilascio autentico, ma di un'altra versione, sotto questo tag.
        let altro = Rilascio::nuovo("3.0.9");
        let s = ServerFinto::avvia(move |q| altro.risposta(&q.bersaglio.replace("3.1.0", "3.0.9")));
        assert!(tag(r.versione, &finto(&s.base()).unwrap(), &[pubblica(&SEME)], temporanei.path()).is_err());
        assert!(vuota(temporanei.path()));
    }

    /// Un argomento o è un tag scritto per bene, e allora resta solo la versione, o è una cartella che
    /// esiste, che si legge soltanto: niente che somigli a un tag finisce in un indirizzo o nel nome della
    /// cartella temporanea.
    #[test]
    fn bersagli() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(bersaglio(OsStr::new("v3.1.0")), Ok(Bersaglio::Tag(Versione::leggi("3.1.0").unwrap())));
        assert_eq!(bersaglio(base.path().as_os_str()), Ok(Bersaglio::Cartella(base.path())));
        for no in ["", "v3.1", "v2.1.2", "3.1.0", "v3.1.0/../../v3.0.0", "v3.1.0\\..\\..", "v3.1.0?x=1", "v3.1.0 ", "../v3.1.0", "https://example.com/v3.1.0"] {
            // Per Windows `v3.1.0\\..\\..` è la cartella sopra a questa: una cartella, non un tag.
            assert!(!matches!(bersaglio(OsStr::new(no)), Ok(Bersaglio::Tag(_))), "{no:?}");
        }
        assert!(bersaglio(OsStr::new("v3.1")).is_err() && bersaglio(OsStr::new("")).is_err());
        let file = base.path().join("un-file");
        std::fs::write(&file, "x").unwrap();
        assert!(bersaglio(file.as_os_str()).is_err());
    }
}
