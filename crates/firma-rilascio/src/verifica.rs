//! `isola-firma verifica`: la firma e le impronte di un rilascio, in una cartella o su GitHub.
//!
//! È lo stesso codice di isola (`aggiornamento`), più lo zip, che isola non scarica. La rete la usa solo
//! quel client, coi suoi limiti. Un tag diventa una `Versione` prima di ogni altra cosa: né gli indirizzi
//! né i percorsi contengono mai il testo scritto da chi usa lo strumento.
//!
//! **Il contenuto dello zip** si confronta coi file firmati, perché la sua impronta dice solo che è quello
//! firmato, non che dentro ci siano i file giusti. Lo legge il `tar.exe` di Windows (D13), senza scrivere
//! niente sul disco: prima l'elenco dei nomi, che deve essere proprio quello atteso (quindi niente `..`,
//! percorsi assoluti o nomi ripetuti), poi ogni file sull'uscita, confrontato con dimensione e SHA-256.
//!
//! **I nomi dei file su GitHub** devono essere i sei attesi: uno in più non è firmato da nessuno, e chi
//! scarica a mano non lo può sapere. In CI vengono dal file dell'evento (`GITHUB_EVENT_PATH`,
//! https://docs.github.com/en/actions/reference/workflows-and-actions/variables, letta il 28/12/2026),
//! fotografati alla pubblicazione: senza token le richieste all'API sono 60 l'ora per indirizzo, e quelli
//! dei runner sono condivisi. Altrimenti si chiedono a GitHub.

use crate::passaggio::Chiavi;
use crate::rilascia::LEGGIMI;
use crate::strumenti::{chiedi, pulito, Programma, Strumenti};
use aggiornamento::{impronta_file, nome_zip, scarica, spazio_libero, verifica_cartella, Client, ErroreAggiornamento, Firmato, Versione, FILE, FIRMA, MANIFEST};
use serde::Deserialize;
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

/// Un rilascio verificato.
#[derive(Debug)]
pub struct Verificato {
    pub firmato: Firmato,
    /// Che cos'altro c'è lì accanto, e non si è controllato.
    pub altri: Vec<String>,
    /// Il commit scritto nel manifest, se c'è.
    pub commit: Option<String>,
}

pub fn sha256(byte: &[u8]) -> [u8; 32] {
    ring::digest::digest(&ring::digest::SHA256, byte).as_ref().try_into().expect("32 byte")
}

pub fn esadecimale(byte: &[u8]) -> String {
    byte.iter().map(|b| format!("{b:02x}")).collect()
}

/// I nomi dei file di un rilascio, tutti e solo loro.
pub fn nomi(trovati: &[String], v: Versione) -> Result<(), String> {
    let zip = nome_zip(v);
    let attesi: Vec<&str> = FILE.into_iter().chain([zip.as_str(), MANIFEST, FIRMA]).collect();
    let estranei: Vec<String> = trovati.iter().filter(|n| !attesi.contains(&n.as_str())).map(|n| pulito(n)).collect();
    if !estranei.is_empty() {
        return Err(format!("Nel rilascio su GitHub c'è un file che non dovrebbe esserci: {}.", estranei.join(", ")));
    }
    if let Some(manca) = attesi.iter().find(|a| trovati.iter().filter(|n| n == *a).count() != 1) {
        return Err(format!("Nel rilascio su GitHub {manca} manca, o c'è più volte."));
    }
    Ok(())
}

/// I nomi dei file dal file dell'evento `release` di GitHub Actions, se è quello di `v`.
pub fn nomi_dall_evento(file: &Path, v: Versione) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Evento {
        release: Rilascio,
    }
    #[derive(Deserialize)]
    struct Rilascio {
        tag_name: String,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
    }
    let byte = std::fs::read(file).map_err(|e| format!("Non riesco a leggere il file dell'evento: {e}"))?;
    let e: Evento = serde_json::from_slice(&byte).map_err(|_| "Il file dell'evento non è quello di un rilascio.")?;
    if e.release.tag_name != v.tag() {
        return Err("Il file dell'evento è di un altro rilascio.".to_owned());
    }
    Ok(e.release.assets.into_iter().map(|a| a.name).collect())
}

/// Il massimo per `LEGGIMI.txt`.
const TETTO_LEGGIMI: usize = 64 * 1024;

/// Nello zip `nome` di `cartella` ci sono proprio i file `attesi` (nome, dimensione e SHA-256) e
/// `LEGGIMI.txt`, con questo testo se lo si sa.
pub fn zip(s: &dyn Strumenti, cartella: &Path, nome: &str, attesi: &[(&str, u64, String)], leggimi: Option<&[u8]>) -> Result<(), String> {
    const CHE_COSA: &str = "Guardare nello zip";
    let elenco = chiedi(s, Programma::Tar, &["-tf", nome], cartella, CHE_COSA)?;
    let elenco = String::from_utf8_lossy(&elenco);
    let mut dentro: Vec<&str> = elenco.lines().collect();
    let mut giusti: Vec<&str> = attesi.iter().map(|a| a.0).chain([LEGGIMI]).collect();
    dentro.sort_unstable();
    giusti.sort_unstable();
    if dentro != giusti {
        return Err(format!("Il rilascio non è verificato: dentro {nome} non ci sono proprio i file attesi."));
    }
    let leggi = |file: &str| chiedi(s, Programma::Tar, &["-xOf", nome, file], cartella, CHE_COSA);
    for (file, dimensione, impronta) in attesi {
        let byte = leggi(file)?;
        if byte.len() as u64 != *dimensione || esadecimale(&sha256(&byte)) != *impronta {
            return Err(format!("Il rilascio non è verificato: {file} dentro {nome} non è quello firmato."));
        }
    }
    let suo = leggi(LEGGIMI)?;
    if suo.is_empty() || suo.len() > TETTO_LEGGIMI || leggimi.is_some_and(|atteso| suo != atteso) {
        return Err(format!("Il rilascio non è verificato: {LEGGIMI} dentro {nome} non è quello atteso."));
    }
    Ok(())
}

/// Da dove vengono i file verificati, da dire a chi usa lo strumento. `omonima`: c'è una cartella che si
/// chiama come il tag.
pub fn provenienza(b: &Bersaglio, omonima: bool) -> String {
    match b {
        Bersaglio::Cartella(cartella) => format!("Verificati i file nella cartella {}", cartella.display()),
        Bersaglio::Tag(v) => {
            let da_github = format!("Verificati i file scaricati adesso da GitHub, rilascio {}", v.tag());
            match omonima {
                false => da_github,
                true => format!("{da_github}. Qui c'è anche una cartella che si chiama così, e non l'ho guardata: per quella scrivi ./{}", v.tag()),
            }
        }
    }
}

/// Le cartelle temporanee rimaste da un giro interrotto.
pub fn resti(temporanei: &Path) -> Vec<PathBuf> {
    let caso = |nome: &str| nome.strip_prefix(TEMPORANEA).is_some_and(|c| c.len() == 32 && c.bytes().all(|b| b.is_ascii_hexdigit()));
    let voci = std::fs::read_dir(temporanei).into_iter().flatten().flatten();
    let nostre = voci.filter(|v| v.file_name().to_str().is_some_and(caso) && v.file_type().is_ok_and(|t| t.is_dir()));
    nostre.map(|v| v.path()).collect()
}

/// I nomi di ciò che c'è in `cartella` oltre ai file del rilascio, in ordine.
fn altri(cartella: &Path, firmato: &Firmato) -> Result<Vec<String>, String> {
    let m = firmato.manifest();
    let suoi: Vec<&str> = m.file.iter().chain([&m.zip]).map(|f| f.nome.as_str()).chain([MANIFEST, FIRMA]).collect();
    let voci: std::io::Result<Vec<_>> = std::fs::read_dir(cartella).and_then(Iterator::collect);
    let voci = voci.map_err(|e| format!("Non riesco a guardare in {}: {e}", cartella.display()))?;
    let nomi = voci.iter().map(|v| v.file_name()).filter(|nome| !suoi.iter().any(|suo| nome == suo));
    // Un nome lo può scegliere chiunque: niente caratteri che comandano il terminale.
    let mut nomi: Vec<String> = nomi.map(|nome| nome.to_string_lossy().chars().map(|c| if c.is_control() { '?' } else { c }).collect()).collect();
    nomi.sort();
    Ok(nomi)
}

/// Tutto il rilascio in `cartella`: manifest, firma, i tre eseguibili, lo zip e ciò che contiene.
pub fn cartella(cartella: &Path, chiavi: Chiavi, s: &dyn Strumenti) -> Result<Verificato, String> {
    let firmato = verifica_cartella(cartella, &chiavi.tutte()).map_err(non_va)?;
    let m = firmato.manifest();
    // La versione si sa solo adesso, ed è firmata: la chiave deve essere una di quelle che valgono per lei.
    if aggiornamento::verifica(firmato.byte(), firmato.firma(), &chiavi.per(m.versione)).is_err() {
        return Err(format!("Il rilascio non è verificato: la chiave che l'ha firmato non vale per isola {}.", m.versione));
    }
    if impronta_file(&cartella.join(&m.zip.nome), m.zip.dimensione) != Ok(m.zip.sha256) {
        return Err(format!("Il rilascio non è verificato: {} manca o non è quello firmato.", m.zip.nome));
    }
    let attesi: Vec<_> = m.file.iter().map(|f| (f.nome.as_str(), f.dimensione, esadecimale(&f.sha256))).collect();
    zip(s, cartella, &m.zip.nome, &attesi, None)?;
    let altri = altri(cartella, &firmato)?;
    let campi: serde_json::Value = serde_json::from_slice(firmato.byte()).unwrap_or_default();
    let commit = campi["commit"].as_str().map(pulito);
    Ok(Verificato { firmato, altri, commit })
}

/// Scarica il rilascio `v` in una cartella nuova dentro `temporanei` e lo verifica lì. La cartella alla
/// fine non c'è più, tranne che con Ctrl+C. `trovati` sono i nomi dei file sulla pagina del rilascio, se si
/// sanno già; se no si chiedono a GitHub.
pub fn tag(v: Versione, client: &Client, chiavi: Chiavi, temporanei: &Path, trovati: Option<Vec<String>>, s: &dyn Strumenti) -> Result<Verificato, String> {
    let trovati = trovati.map_or_else(|| client.nomi_dei_file(v).map_err(|e| format!("Non so quali file ci sono nel rilascio: {e}.")), Ok)?;
    nomi(&trovati, v)?;
    let firmato = client.manifest(v, &chiavi.per(v)).map_err(non_va)?;
    let dove = Temporanea::nuova(temporanei)?;
    let zip = firmato.manifest().zip.dimensione;
    // `scarica` conta solo gli eseguibili: lo spazio dello zip si toglie prima.
    let liberi = |p: &Path| spazio_libero(p).map(|n| n.saturating_sub(zip));
    scarica(client, &firmato, &dove.0, &liberi).map_err(non_va)?;
    client.scarica_zip(&firmato, &dove.0).map_err(non_va)?;
    // Da capo, da quello che è arrivato sul disco.
    cartella(&dove.0, chiavi, s)
}

const TEMPORANEA: &str = "isola-firma-";

/// Una cartella nostra, che cade col valore. Con Ctrl+C il processo si chiude senza passare da `drop`, e la
/// cartella resta: la ritrova `resti`.
pub struct Temporanea(pub PathBuf);

impl Temporanea {
    /// Il nome non si può indovinare, e se la cartella c'è già non va bene: nessuno la può preparare prima.
    pub fn nuova(dentro: &Path) -> Result<Temporanea, String> {
        let mut caso = [0; 16];
        crate::chiave::a_caso(&mut caso)?;
        let caso: String = caso.iter().map(|b| format!("{b:02x}")).collect();
        let cartella = dentro.join(format!("{TEMPORANEA}{caso}"));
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
    use crate::strumenti::test::{sei_nomi, zip_finto, Finto};
    use aggiornamento::prova::{pubblica, Rilascio, ALTRO_SEME, SEME};
    use aggiornamento::server_finto::{Risposta, ServerFinto};
    use aggiornamento::{finto, nome_zip, FILE};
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

    /// Un rilascio finto con uno zip che contiene i suoi file.
    pub fn rilascio(versione: &str) -> Rilascio {
        let file = Rilascio::nuovo(versione).file;
        let zip = zip_finto(&[(FILE[0], &file[0]), (FILE[1], &file[1]), (FILE[2], &file[2]), (LEGGIMI, b"leggimi")]);
        Rilascio::con_zip(versione, file, zip)
    }

    /// Il rilascio `v3.1.0` come lo dà l'API, con questi file.
    fn pagina(nomi: &[String]) -> Risposta {
        let file: Vec<_> = nomi.iter().map(|n| serde_json::json!({ "name": n })).collect();
        Risposta::ok(serde_json::json!({ "tag_name": "v3.1.0", "draft": false, "prerelease": false, "assets": file }).to_string())
    }

    /// Lo zip è quello firmato, ma dentro non ci sono i file firmati: cade lo stesso.
    #[test]
    fn contenuto_dello_zip() {
        let file = Rilascio::nuovo("3.1.0").file;
        let [a, b, c] = [&file[0][..], &file[1], &file[2]];
        let (l, buone) = ((LEGGIMI, &b"leggimi"[..]), [(FILE[0], a), (FILE[1], b), (FILE[2], c)]);
        let [x, y, z] = buone;
        let grande = vec![b'x'; TETTO_LEGGIMI + 1];
        type Voci<'a> = Vec<(&'a str, &'a [u8])>;
        let casi: Vec<(&str, bool, Voci)> = vec![
            ("buono", true, vec![x, y, z, l]),
            ("in un altro ordine", true, vec![l, z, y, x]),
            ("un file diverso", false, vec![x, y, (FILE[2], b), l]),
            ("un byte in meno", false, vec![x, y, (FILE[2], &c[1..]), l]),
            ("due scambiati", false, vec![(FILE[0], b), (FILE[1], a), z, l]),
            ("ripetuto", false, vec![x, y, z, z, l]),
            ("ripetuto, e uno manca", false, vec![x, y, y, l]),
            ("uno in più", false, vec![x, y, z, l, ("version.dll", b)]),
            ("uno che esce", false, vec![x, y, z, l, ("../assistente.exe", c)]),
            ("uno che esce al posto suo", false, vec![x, y, ("../assistente.exe", c), l]),
            ("assoluto", false, vec![x, y, ("C:/assistente.exe", c), l]),
            ("in una cartella", false, vec![x, y, ("isola/assistente.exe", c), l]),
            ("con altre maiuscole", false, vec![x, y, ("Assistente.exe", c), l]),
            ("senza LEGGIMI", false, vec![x, y, z]),
            ("LEGGIMI ripetuto", false, vec![x, y, z, l, l]),
            ("LEGGIMI vuoto", false, vec![x, y, z, (LEGGIMI, b"")]),
            ("LEGGIMI enorme", false, vec![x, y, z, (LEGGIMI, &grande)]),
        ];
        for (caso, va, voci) in casi {
            let base = tempfile::tempdir().unwrap();
            metti(base.path(), &Rilascio::con_zip("3.1.0", file.clone(), zip_finto(&voci)));
            let esito = cartella(base.path(), Chiavi::sole(&[pubblica(&SEME)]), &Finto::solo_tar());
            assert_eq!(esito.is_ok(), va, "{caso}: {:?}", esito.err());
        }
        // Uno zip che non è uno zip, ma firmato; e il testo di LEGGIMI, per chi lo sa.
        let base = tempfile::tempdir().unwrap();
        metti(base.path(), &Rilascio::con_zip("3.1.0", file.clone(), vec![9; 3_000]));
        assert!(cartella(base.path(), Chiavi::sole(&[pubblica(&SEME)]), &Finto::solo_tar()).is_err());
        let r = rilascio("3.1.0");
        metti(base.path(), &r);
        let attesi: Vec<_> = FILE.iter().zip(&r.file).map(|(n, b)| (*n, b.len() as u64, esadecimale(&sha256(b)))).collect();
        let con = |testo| zip(&Finto::solo_tar(), base.path(), &nome_zip(r.versione), &attesi, testo);
        assert_eq!((con(None), con(Some(b"leggimi"))), (Ok(()), Ok(())));
        assert!(con(Some(b"un altro")).is_err());
    }

    #[test]
    fn nomi_dei_file_su_github() {
        let v = Versione::leggi("3.1.0").unwrap();
        let sei = sei_nomi();
        assert_eq!(nomi(&sei, v), Ok(()));
        let con = |altro: &str| [&sei[..], &[altro.to_owned()]].concat();
        for altro in ["version.dll", "assistente.exe", "Assistente.exe", "isola-3.0.9-windows-x64.zip", "a\u{1b}[2J.exe"] {
            let errore = nomi(&con(altro), v).unwrap_err();
            assert!(!errore.contains('\u{1b}'), "{errore}");
        }
        for n in 0..6 {
            let mut cinque = sei.clone();
            cinque.remove(n);
            assert!(nomi(&cinque, v).is_err(), "{}", sei[n]);
        }
        assert!(nomi(&sei, Versione::leggi("3.1.1").unwrap()).is_err());
    }

    /// Un asset estraneo fa cadere la verifica del tag, che i nomi vengano dall'evento o da GitHub.
    #[test]
    fn asset_estraneo_fa_cadere_il_tag() {
        let r = rilascio("3.1.0");
        let sette = [sei_nomi(), vec!["isola-setup.exe".to_owned()]].concat();
        let temporanei = tempfile::tempdir().unwrap();
        for (nomi, sulla_pagina, va) in [(None, sei_nomi(), true), (None, sette.clone(), false), (Some(sette.clone()), sei_nomi(), false), (Some(sei_nomi()), sette, true)] {
            let dato = r.clone();
            let s = ServerFinto::avvia(move |q| if q.bersaglio.starts_with("/repos/") { pagina(&sulla_pagina) } else { dato.risposta(&q.bersaglio) });
            let esito = tag(r.versione, &finto(&s.base()).unwrap(), Chiavi::sole(&[pubblica(&SEME)]), temporanei.path(), nomi.clone(), &Finto::solo_tar());
            assert_eq!(esito.is_ok(), va, "{nomi:?} {:?}", esito.err());
            // Coi nomi già in mano all'API non si chiede niente.
            assert_eq!(s.bersagli().iter().any(|b| b.starts_with("/repos/")), nomi.is_none());
        }
    }

    #[test]
    fn nomi_dal_file_dell_evento() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("event.json");
        let v = Versione::leggi("3.1.0").unwrap();
        assert!(nomi_dall_evento(&file, v).is_err());
        std::fs::write(&file, r#"{"action":"published","release":{"tag_name":"v3.1.0","assets":[{"name":"a.exe","size":1},{"name":"b"}]},"repository":{}}"#).unwrap();
        assert_eq!(nomi_dall_evento(&file, v).unwrap(), ["a.exe", "b"]);
        assert!(nomi_dall_evento(&file, Versione::leggi("3.1.1").unwrap()).is_err(), "un altro rilascio");
        for no in ["", "{}", r#"{"ref":"refs/heads/x"}"#, r#"{"release":{"tag_name":"v3.1.0"}}"#] {
            std::fs::write(&file, no).unwrap();
            assert!(nomi_dall_evento(&file, v).is_err(), "{no}");
        }
    }

    fn vuota(cartella: &Path) -> bool {
        std::fs::read_dir(cartella).unwrap().next().is_none()
    }

    #[test]
    fn verifica_cartella_buona_e_manomessa() {
        let r = rilascio("3.1.0");
        let base = tempfile::tempdir().unwrap();
        let dove = base.path();
        let chiavi = [pubblica(&SEME)];
        let chiavi = Chiavi::sole(&chiavi);
        metti(dove, &r);
        assert_eq!(cartella(dove, chiavi, &Finto::solo_tar()).unwrap().firmato.manifest().versione, r.versione);
        assert!(cartella(dove, Chiavi::sole(&[pubblica(&ALTRO_SEME)]), &Finto::solo_tar()).is_err(), "un'altra chiave");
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
                assert!(cartella(dove, chiavi, &Finto::solo_tar()).is_err(), "{nome} {:?}", byte.map(|b| b.len()));
            }
            std::fs::write(&file, &buono).unwrap();
            assert!(cartella(dove, chiavi, &Finto::solo_tar()).is_ok(), "{nome} rimesso");
        }
    }

    /// Il rilascio finto è firmato con `SEME`: qui è la chiave vecchia, e poi la nuova.
    #[test]
    fn la_chiave_vecchia_solo_per_il_passaggio() {
        let (vecchia, nuova) = ([pubblica(&SEME)], [pubblica(&ALTRO_SEME)]);
        let v = |s: &str| Versione::leggi(s).unwrap();
        let r = rilascio("3.1.0");
        let base = tempfile::tempdir().unwrap();
        metti(base.path(), &r);
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| dato.risposta(&q.bersaglio));
        let temporanei = tempfile::tempdir().unwrap();
        let prova = |chiavi: Chiavi| {
            let da_cartella = cartella(base.path(), chiavi, &Finto::solo_tar()).map(drop);
            let da_tag = tag(r.versione, &finto(&s.base()).unwrap(), chiavi, temporanei.path(), Some(sei_nomi()), &Finto::solo_tar()).map(drop);
            assert_eq!(da_cartella.is_ok(), da_tag.is_ok(), "{da_cartella:?} {da_tag:?}");
            da_cartella
        };
        assert_eq!(prova(Chiavi { elenco: &nuova, passaggio: Some((v("3.1.0"), vecchia[0])) }), Ok(()));
        for altra in ["3.0.9", "3.1.1"] {
            let errore = prova(Chiavi { elenco: &nuova, passaggio: Some((v(altra), vecchia[0])) }).unwrap_err();
            assert!(errore.contains("non vale per isola 3.1.0"), "{altra}: {errore}");
        }
        assert!(prova(Chiavi::sole(&nuova)).is_err(), "senza passaggio");
        // La versione di passaggio firmata con la chiave nuova: nessuna isola installata la accetterebbe.
        let rovescio = Chiavi { elenco: &vecchia, passaggio: Some((v("3.1.0"), nuova[0])) };
        assert!(prova(rovescio).unwrap_err().contains("non vale per isola 3.1.0"));
        assert_eq!(prova(Chiavi { passaggio: Some((v("3.1.1"), nuova[0])), ..rovescio }), Ok(()), "le altre come sempre");
    }

    /// Quello che non è del rilascio non lo fa cadere, ma si dice.
    #[test]
    fn file_in_piu_elencati() {
        let r = rilascio("3.1.0");
        let base = tempfile::tempdir().unwrap();
        metti(base.path(), &r);
        assert!(cartella(base.path(), Chiavi::sole(&[pubblica(&SEME)]), &Finto::solo_tar()).unwrap().altri.is_empty());
        std::fs::write(base.path().join("version.dll"), "x").unwrap();
        std::fs::create_dir(base.path().join("altra")).unwrap();
        assert_eq!(cartella(base.path(), Chiavi::sole(&[pubblica(&SEME)]), &Finto::solo_tar()).unwrap().altri, ["altra", "version.dll"]);
    }

    #[test]
    fn si_dice_da_dove() {
        let base = tempfile::tempdir().unwrap();
        let qui = provenienza(&Bersaglio::Cartella(base.path()), false);
        assert!(qui.contains(&base.path().display().to_string()) && !qui.contains("GitHub"), "{qui}");
        let v = Bersaglio::Tag(Versione::leggi("3.1.0").unwrap());
        let (solo, omonima) = (provenienza(&v, false), provenienza(&v, true));
        assert!(solo.contains("GitHub") && solo.contains("v3.1.0") && !solo.contains("cartella"), "{solo}");
        assert!(omonima.starts_with(&solo) && omonima.contains("cartella") && omonima.contains("./v3.1.0"), "{omonima}");
    }

    #[test]
    fn resti_di_un_giro_interrotto() {
        let base = tempfile::tempdir().unwrap();
        assert!(resti(base.path()).is_empty() && resti(&base.path().join("manca")).is_empty());
        let mia = base.path().join(format!("isola-firma-{}", "0a".repeat(16)));
        std::fs::create_dir(&mia).unwrap();
        // Altri nomi, e un file: non sono nostri.
        for altra in ["isola-firma-", "isola-firma-documenti", "altro"] {
            std::fs::create_dir(base.path().join(altra)).unwrap();
        }
        std::fs::write(base.path().join(format!("isola-firma-{}", "0b".repeat(16))), "x").unwrap();
        assert!(resti(base.path()).iter().eq([&mia]));
        assert!(mia.is_dir(), "si dicono e basta");
    }

    /// Dal server finto: si scarica tutto, si verifica, e la cartella temporanea non resta.
    #[test]
    fn verifica_un_tag() {
        let r = rilascio("3.1.0");
        let dato = r.clone();
        let temporanei = tempfile::tempdir().unwrap();
        let guarda = temporanei.path().to_owned();
        // La cartella vista durante lo scaricamento.
        let vista = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let v = vista.clone();
        let s = ServerFinto::avvia(move |q| {
            v.lock().unwrap().extend(std::fs::read_dir(&guarda).unwrap().map(|x| x.unwrap().file_name().into_string().unwrap()));
            if q.bersaglio.starts_with("/repos/") { pagina(&sei_nomi()) } else { dato.risposta(&q.bersaglio) }
        });
        let client = finto(&s.base()).unwrap();
        for nomi in [None, Some(sei_nomi())] {
            let v = tag(r.versione, &client, Chiavi::sole(&[pubblica(&SEME)]), temporanei.path(), nomi, &Finto::solo_tar()).unwrap();
            assert_eq!(v.firmato.byte(), r.manifest);
            assert!(v.altri.is_empty(), "{:?}", v.altri);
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
        let r = rilascio("3.1.0");
        let zip = nome_zip(r.versione);
        let temporanei = tempfile::tempdir().unwrap();
        for guasto in [zip.as_str(), FILE[1], MANIFEST, FIRMA] {
            for codice in [200, 404] {
                let (dato, male) = (r.clone(), r.percorso(guasto));
                let s = ServerFinto::avvia(move |q| if q.bersaglio == male { Risposta::nuova(codice, "altro") } else { dato.risposta(&q.bersaglio) });
                assert!(tag(r.versione, &finto(&s.base()).unwrap(), Chiavi::sole(&[pubblica(&SEME)]), temporanei.path(), Some(sei_nomi()), &Finto::solo_tar()).is_err(), "{guasto} {codice}");
                assert!(vuota(temporanei.path()), "{guasto} {codice}");
            }
        }
        // Un rilascio autentico, ma di un'altra versione, sotto questo tag.
        let altro = rilascio("3.0.9");
        let s = ServerFinto::avvia(move |q| altro.risposta(&q.bersaglio.replace("3.1.0", "3.0.9")));
        assert!(tag(r.versione, &finto(&s.base()).unwrap(), Chiavi::sole(&[pubblica(&SEME)]), temporanei.path(), Some(sei_nomi()), &Finto::solo_tar()).is_err());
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
