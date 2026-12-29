//! `isola-firma`: lo strumento con cui il proprietario firma i rilasci di isola (H4, spec «punti
//! restanti» §5.6). Non si distribuisce.
//!
//! - `isola-firma genera-chiave [--file <percorso>]`: crea la chiave, una volta sola;
//! - `isola-firma verifica <cartella|v3.X.Y> [--evento <file>] [--commit <sha>]`: firma e impronte di un
//!   rilascio; le due opzioni le usa la CI: i nomi dei file, e il commit del tag;
//! - `isola-firma rilascia 3.X.Y [--file <chiave>]`: compila, firma e prepara la bozza su GitHub;
//! - `isola-firma pubblica 3.X.Y [--rendi-latest]`: rende pubblica la bozza.
//!
//! Il codice di uscita è 0 solo se tutto torna. La frase segreta non si passa mai come argomento; un
//! comando scritto male non viene ripetuto nell'errore, perché potrebbe contenerla.

mod chiave;
mod console;
mod deposito;
mod esterni;
mod passaggio;
mod percorsi;
mod pubblica;
mod rilascia;
mod strumenti;
mod verifica;

use aggiornamento::{spazio_libero, Versione};
use chiave::{cifra, decifra, frase_ammessa, ChiavePrivata, Parametri};
use console::{Console, ConsoleVera};
use passaggio::{Chiavi, PASSAGGIO};
use percorsi::Privato;
use rilascia::Banco;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use strumenti::{Strumenti, StrumentiVeri};
use verifica::Bersaglio;

const USO: &str = "Uso:\n  isola-firma genera-chiave [--file <percorso>]\n  isola-firma verifica <cartella|v3.X.Y> [--evento <file>] [--commit <sha>]\n  isola-firma rilascia <3.X.Y> [--file <chiave>]\n  isola-firma pubblica <3.X.Y> [--rendi-latest]";
const SENZA_CHIAVI: &str = "Nessuna chiave pubblica in chiavi.rs.";
const DOMANDA: &str = "Frase segreta, almeno 16 caratteri (mentre scrivi non si vede):";
const DI_NUOVO: &str = "Ancora la stessa frase:";
const COPIA: &str = "Copia questo file su una chiavetta USB: senza il file o senza la frase non potrai più firmare aggiornamenti.";

fn main() -> ExitCode {
    let argomenti: Vec<OsString> = std::env::args_os().skip(1).collect();
    match esegui(&argomenti, &ConsoleVera, &StrumentiVeri, Chiavi { elenco: aggiornamento::CHIAVI, passaggio: PASSAGGIO }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Comando {
    /// Col percorso di `--file`, se c'è.
    Genera(Option<PathBuf>),
    /// Una cartella o un tag, e il file dell'evento.
    Verifica(OsString, Option<PathBuf>, Option<String>),
    /// Col percorso di `--file`, se c'è.
    Rilascia(Versione, Option<PathBuf>),
    /// `true` con `--rendi-latest`.
    Pubblica(Versione, bool),
}

fn comando(argomenti: &[OsString]) -> Option<Comando> {
    let nome = argomenti.first()?.to_str()?;
    // Solo una versione scritta per bene arriva più in là di qui.
    let versione = |a: &OsString| Versione::leggi(a.to_str()?).filter(|v| Versione::da_tag(&v.tag()).is_some());
    match (nome, &argomenti[1..]) {
        ("genera-chiave", []) => Some(Comando::Genera(None)),
        ("genera-chiave", [opzione, file]) if opzione == "--file" => Some(Comando::Genera(Some(file.into()))),
        ("verifica", [che_cosa, opzioni @ ..]) if opzioni.len() % 2 == 0 => {
            let (mut evento, mut commit) = (None, None);
            for [nome, valore] in opzioni.as_chunks::<2>().0 {
                match nome.to_str()? {
                    "--evento" if evento.is_none() => evento = Some(PathBuf::from(valore)),
                    // Per intero: una variabile vuota non deve voler dire «non guardare».
                    "--commit" if commit.is_none() => commit = Some(rilascia::oggetto(valore.to_str()?.to_owned(), "").ok()?),
                    _ => return None,
                }
            }
            Some(Comando::Verifica(che_cosa.clone(), evento, commit))
        }
        ("rilascia", [v]) => Some(Comando::Rilascia(versione(v)?, None)),
        ("rilascia", [v, opzione, file]) if opzione == "--file" => Some(Comando::Rilascia(versione(v)?, Some(file.into()))),
        ("pubblica", [v]) => Some(Comando::Pubblica(versione(v)?, false)),
        ("pubblica", [v, opzione]) if opzione == "--rendi-latest" => Some(Comando::Pubblica(versione(v)?, true)),
        _ => None,
    }
}

fn esegui(argomenti: &[OsString], console: &dyn Console, strumenti: &dyn Strumenti, chiavi: Chiavi) -> Result<(), String> {
    match comando(argomenti).ok_or(USO)? {
        Comando::Genera(file) => {
            let file = file_della_chiave(file)?;
            genera_chiave(&file, console, chiavi.elenco, Parametri::VERI)
        }
        _ if chiavi.elenco.is_empty() => Err(SENZA_CHIAVI.to_owned()),
        _ if chiavi.controlla().is_err() => chiavi.controlla(),
        Comando::Verifica(che_cosa, evento, commit) => {
            let bersaglio = verifica::bersaglio(&che_cosa)?;
            let esito = match bersaglio {
                Bersaglio::Cartella(_) if evento.is_some() => return Err("--evento vale solo con un tag.".to_owned()),
                Bersaglio::Cartella(cartella) => verifica::cartella(cartella, chiavi, strumenti)?,
                Bersaglio::Tag(v) => {
                    let temporanei = std::env::temp_dir();
                    di_resti(console, &temporanei)?;
                    let nomi = evento.map(|file| verifica::nomi_dall_evento(&file, v)).transpose()?;
                    verifica::tag(v, &aggiornamento::github(), chiavi, &temporanei, nomi, strumenti)?
                }
            };
            if commit.is_some() && commit != esito.commit {
                return Err("Il manifest è firmato, ma viene da un altro commit, non da quello del tag.".to_owned());
            }
            let omonima = matches!(bersaglio, Bersaglio::Tag(_)) && Path::new(&che_cosa).is_dir();
            console.dici(&verifica::provenienza(&bersaglio, omonima))?;
            let m = esito.firmato.manifest();
            console.dici(&format!("isola {} del {}: la firma è valida e questi file sono quelli firmati.", m.versione, m.pubblicata))?;
            if chiavi.di_passaggio(m.versione) {
                console.dici(&format!("{} Chi ha rubato la chiave può firmare allo stesso modo: confronta le impronte con quelle stampate da rilascia.", passaggio::AVVISO))?;
            }
            for file in m.file.iter().chain([&m.zip]) {
                console.dici(&format!("  {} ({} byte) {}", file.nome, file.dimensione, verifica::esadecimale(&file.sha256)))?;
            }
            for (nome, byte) in [(aggiornamento::MANIFEST, esito.firmato.byte()), (aggiornamento::FIRMA, esito.firmato.firma().as_bytes())] {
                console.dici(&format!("  {nome} ({} byte) {}", byte.len(), verifica::esadecimale(&verifica::sha256(byte))))?;
            }
            if !esito.altri.is_empty() {
                console.dici(&format!("Non controllati: {}", esito.altri.join(", ")))?;
            }
            if let Some(commit) = esito.commit {
                console.dici(&format!("Compilata dal commit {commit}"))?;
            }
            Ok(())
        }
        Comando::Rilascia(v, file) => al_banco(console, strumenti, chiavi, file, &|b| rilascia::rilascia(v, b)),
        Comando::Pubblica(v, rendi_latest) => al_banco(console, strumenti, chiavi, None, &|b| pubblica::pubblica(v, rendi_latest, b)),
    }
}

fn file_della_chiave(file: Option<PathBuf>) -> Result<PathBuf, String> {
    file.map_or_else(|| deposito::predefinito(std::env::var_os("APPDATA").as_deref()), Ok)
}

/// Le cartelle temporanee di un giro interrotto con Ctrl+C: si dicono, e le toglie chi legge.
fn di_resti(console: &dyn Console, temporanei: &Path) -> Result<(), String> {
    for resto in verifica::resti(temporanei) {
        console.dici(&format!("Rimasta da un giro interrotto; se non c'è un altro isola-firma aperto, si può cancellare: {}", resto.display()))?;
    }
    Ok(())
}

/// Prepara ciò che serve a `rilascia` e `pubblica`. Solo Windows: la frase, lo zip e gli eseguibili sono lì.
fn al_banco(console: &dyn Console, strumenti: &dyn Strumenti, chiavi: Chiavi, chiave: Option<PathBuf>, fai: &dyn Fn(&Banco) -> Result<(), String>) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Un rilascio si prepara e si pubblica solo da Windows.".to_owned());
    }
    let temporanei = std::env::temp_dir();
    di_resti(console, &temporanei)?;
    let cartella = |nome: &str| std::env::var_os(nome).map(PathBuf::from);
    let cargo_home = cartella("CARGO_HOME").or_else(|| Some(cartella("USERPROFILE")?.join(".cargo")));
    // Come le vedono i programmi, dalla più esterna.
    let rustup_home = cartella("RUSTUP_HOME").or_else(|| Some(cartella("USERPROFILE")?.join(".rustup")));
    let privati = [("la cartella dell'utente", "/utente", cartella("USERPROFILE")), ("quella di cargo", "/cargo", cargo_home), ("quella di rustup", "/rustup", rustup_home)];
    let privati: Option<Vec<Privato>> = privati.into_iter().map(|(nome, al_posto, percorso)| Some(Privato { nome, al_posto, percorso: percorso? })).collect();
    fai(&Banco {
        strumenti,
        console,
        chiavi,
        qui: &std::env::current_dir().map_err(|_| "Non so qual è la cartella corrente.")?,
        // Completo: `git` e gli altri lavorano da altre cartelle.
        chiave: &std::path::absolute(file_della_chiave(chiave)?).map_err(|_| "Il percorso del file della chiave non è valido.")?,
        temporanei: &temporanei,
        curl: &esterni::config_di_curl(&strumenti::per_cargo, &strumenti::dove_cerca_cargo()),
        privati: &privati.ok_or("Non so qual è la cartella dell'utente (USERPROFILE).")?,
        skia: &esterni::SKIA,
        config: &strumenti::config_di_cargo(&temporanei),
        spazio: &spazio_libero,
        oggi: &chrono::Local::now().format("%Y-%m-%d").to_string(),
        costo: Parametri::VERI,
    })
}

/// Crea la chiave in `file`. Dice che è fatta solo dopo averla riletta dal disco e riaperta con la frase.
fn genera_chiave(file: &Path, console: &dyn Console, chiavi: &[[u8; 32]], costo: Parametri) -> Result<(), String> {
    // Prima di chiedere la frase: se lì non si può, meglio saperlo subito.
    let file = deposito::controlla(file)?;
    if deposito::togli_provvisorio(&file)? {
        console.dici("C'era il file provvisorio di un tentativo interrotto, mai diventato una chiave: l'ho tolto.")?;
    }
    let frase = console.frase(DOMANDA)?;
    frase_ammessa(&frase)?;
    if console.frase(DI_NUOVO)? != frase {
        return Err("Le due frasi non sono uguali: non ho creato niente.".to_owned());
    }
    console.dici("Un momento: preparo la chiave e la riapro per prova.")?;
    let chiave = ChiavePrivata::genera()?;
    let si_riapre = |byte: &[u8]| decifra(byte, &frase, costo).is_ok_and(|k| k.pubblica() == chiave.pubblica());
    deposito::scrivi_nuovo(&file, &cifra(&chiave, &frase, costo)?, &si_riapre)?;
    racconta(&file, console, chiavi, chiave.pubblica()).map_err(|e| {
        format!("{e} La chiave è stata creata in {}, ma la riga per chiavi.rs potresti non averla vista: allora sposta il file altrove e ripeti.", file.display())
    })
}

/// Dov'è la chiave appena creata e che cosa farne.
fn racconta(file: &Path, console: &dyn Console, chiavi: &[[u8; 32]], pubblica: [u8; 32]) -> Result<(), String> {
    console.dici(&format!("La chiave è in {}", file.display()))?;
    console.dici(COPIA)?;
    console.dici("")?;
    console.dici("In crates/aggiornamento/src/chiavi.rs, al posto della riga che comincia con «pub const CHIAVI»:")?;
    console.dici(&riga_chiavi(chiavi, pubblica))?;
    if chiavi.len() >= 2 {
        console.dici("Isola ne ammette al più due: togli la prima, che è la più vecchia.")?;
    }
    Ok(())
}

/// La riga di `chiavi.rs` con le chiavi di adesso e in fondo quella nuova.
fn riga_chiavi(attuali: &[[u8; 32]], nuova: [u8; 32]) -> String {
    let una = |c: &[u8; 32]| format!("[{}]", c.map(|b| format!("0x{b:02x}")).join(", "));
    let tutte: Vec<String> = attuali.iter().chain([&nuova]).map(una).collect();
    format!("pub const CHIAVI: &[[u8; 32]] = &[{}];", tutte.join(", "))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::chiave::test::FRASE;
    use crate::console::test::ConsoleFinta;
    use crate::strumenti::test::Finto;
    use aggiornamento::prova::{pubblica, SEME};
    use std::collections::{BTreeMap, BTreeSet};

    const PROVA: Parametri = Parametri::di_prova();

    fn parole(s: &str) -> Vec<OsString> {
        s.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn comandi() {
        assert_eq!(comando(&parole("genera-chiave")), Some(Comando::Genera(None)));
        assert_eq!(comando(&parole("genera-chiave --file x")), Some(Comando::Genera(Some("x".into()))));
        assert_eq!(comando(&parole("verifica v3.1.0")), Some(Comando::Verifica("v3.1.0".into(), None, None)));
        assert_eq!(comando(&parole("verifica v3.1.0 --evento e.json")), Some(Comando::Verifica("v3.1.0".into(), Some("e.json".into()), None)));
        let c40 = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(comando(&parole(&format!("verifica v3.1.0 --commit {c40}"))), Some(Comando::Verifica("v3.1.0".into(), None, Some(c40.into()))));
        for tutte in [format!("verifica v3.1.0 --evento e.json --commit {c40}"), format!("verifica v3.1.0 --commit {c40} --evento e.json")] {
            assert_eq!(comando(&parole(&tutte)), Some(Comando::Verifica("v3.1.0".into(), Some("e.json".into()), Some(c40.into()))));
        }
        // Una variabile vuota nel workflow non deve voler dire «non guardare».
        assert_eq!(comando(&["verifica".into(), "v3.1.0".into(), "--commit".into(), "".into()]), None);
        let v = Versione::leggi("3.1.0").unwrap();
        assert_eq!(comando(&parole("rilascia 3.1.0")), Some(Comando::Rilascia(v, None)));
        assert_eq!(comando(&parole("rilascia 3.1.0 --file k")), Some(Comando::Rilascia(v, Some("k".into()))));
        assert_eq!(comando(&parole("pubblica 3.1.0")), Some(Comando::Pubblica(v, false)));
        assert_eq!(comando(&parole("pubblica 3.1.0 --rendi-latest")), Some(Comando::Pubblica(v, true)));
        // Una versione scritta male, o di un altro prodotto, non arriva a nessun programma.
        for no in ["v3.1.0", "3.1", "2.1.2", "4.0.0", "3.1.0-beta", "--draft=false", "3.1.0;calc", "3.1.0^{}", "03.1.0"] {
            assert_eq!(comando(&["rilascia".into(), no.into()]), None, "{no}");
            assert_eq!(comando(&["pubblica".into(), no.into()]), None, "{no}");
        }
        for no in ["", "genera-chiave --file", "genera-chiave x", "genera-chiave --file x y", "genera-chiave --frase x", "verifica", "verifica a b", "verifica a --evento", "verifica a --commit", "verifica a --commit HEAD", "verifica a --evento x --evento y", "verifica a --altro x", "rilascia", "rilascia 3.1.0 --latest", "rilascia 3.1.0 --file", "pubblica", "pubblica 3.1.0 --latest", "pubblica 3.1.0 --rendi-latest x", "altro"] {
            assert_eq!(comando(&parole(no)), None, "{no}");
        }
        // Una frase scritta per sbaglio fra gli argomenti non torna sullo schermo.
        let errore = esegui(&parole("genera-chiave --frase cavallibluinriva"), &ConsoleFinta::default(), &Finto::solo_tar(), Chiavi::sole(&[])).unwrap_err();
        assert_eq!(errore, USO);
    }

    #[test]
    fn genera_e_dice_che_cosa_fare() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("isola-firma").join("chiave.cifrata");
        let c = ConsoleFinta::con(&[FRASE, FRASE]);
        genera_chiave(&file, &c, &[], PROVA).unwrap();
        assert_eq!(c.domande.borrow().len(), 2);
        let sul_disco = std::fs::read(&file).unwrap();
        let k = decifra(&sul_disco, FRASE, PROVA).unwrap();
        let detto = c.detto();
        assert!(detto.contains(&riga_chiavi(&[], k.pubblica())), "{detto}");
        assert!(detto.contains(&file.display().to_string()) && detto.contains(COPIA), "{detto}");
        assert!(!detto.contains(FRASE), "{detto}");
        // Una seconda volta: niente domande, e la chiave resta quella.
        let c = ConsoleFinta::con(&[FRASE, FRASE]);
        assert!(genera_chiave(&file, &c, &[], PROVA).unwrap_err().contains("c'è già"));
        assert!(c.domande.borrow().is_empty() && c.righe.borrow().is_empty());
        assert_eq!(std::fs::read(&file).unwrap(), sul_disco);
    }

    /// Comunque sia finito il tentativo prima, il secondo riesce o dice che cosa fare.
    #[test]
    fn secondo_tentativo_dopo_un_interruzione() {
        let buono = cifra(&ChiavePrivata::genera().unwrap(), FRASE, PROVA).unwrap();
        // Interrotto prima del nome definitivo: vuoto, a metà o già buono, si ricomincia.
        for resto in [&b""[..], &buono[..40], &buono] {
            let base = tempfile::tempdir().unwrap();
            let file = base.path().join("chiave.cifrata");
            let provvisorio = base.path().join("chiave.cifrata.provvisorio");
            std::fs::write(&provvisorio, resto).unwrap();
            let c = ConsoleFinta::con(&[FRASE, FRASE]);
            genera_chiave(&file, &c, &[], PROVA).unwrap();
            assert!(c.righe.borrow()[0].contains("interrotto"), "{}", c.detto());
            assert_ne!(std::fs::read(&file).unwrap(), buono, "una chiave nuova");
            assert!(!provvisorio.exists());
        }
        // Interrotto dopo: il file è una chiave buona, e non si tocca né lui né altro.
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        std::fs::write(&file, &buono).unwrap();
        let errore = genera_chiave(&file, &ConsoleFinta::con(&[FRASE, FRASE]), &[], PROVA).unwrap_err();
        assert!(errore.contains("c'è già") && errore.contains("chiavi.rs") && errore.contains("sposta"), "{errore}");
        assert_eq!(std::fs::read(&file).unwrap(), buono);
    }

    /// Prima dei calcoli lunghi si dice di aspettare.
    #[test]
    fn un_momento_prima_dei_calcoli() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("chiave.cifrata");
        let c = ConsoleFinta { chiusa_dopo: Some(0), ..ConsoleFinta::con(&[FRASE, FRASE]) };
        assert!(genera_chiave(&file, &c, &[], PROVA).is_err());
        assert_eq!(std::fs::read_dir(base.path()).unwrap().count(), 0, "col terminale chiuso non si comincia");
        let c = ConsoleFinta::con(&[FRASE, FRASE]);
        genera_chiave(&file, &c, &[], PROVA).unwrap();
        assert!(c.righe.borrow()[0].contains("Un momento"), "{}", c.detto());
    }

    /// Chiave creata, ma la riga per `chiavi.rs` non si è vista: non finisce come se andasse tutto bene.
    #[test]
    fn riga_mai_mostrata() {
        for viste in 1..6 {
            let base = tempfile::tempdir().unwrap();
            let file = base.path().join("chiave.cifrata");
            let c = ConsoleFinta { chiusa_dopo: Some(viste), ..ConsoleFinta::con(&[FRASE, FRASE]) };
            let errore = genera_chiave(&file, &c, &[], PROVA).unwrap_err();
            assert!(errore.contains("sposta") && errore.contains(&file.display().to_string()), "{viste}: {errore}");
            assert!(file.exists());
        }
    }

    #[test]
    fn terza_chiave() {
        let base = tempfile::tempdir().unwrap();
        for (n, avvisa) in [(0, false), (1, false), (2, true)] {
            let c = ConsoleFinta::con(&[FRASE, FRASE]);
            genera_chiave(&base.path().join(n.to_string()), &c, &[[1; 32], [2; 32]][..n], PROVA).unwrap();
            assert_eq!(c.detto().contains("togli la prima"), avvisa, "{}", c.detto());
        }
    }

    #[test]
    fn frase_corta_o_diversa() {
        for (frasi, domande) in [(vec!["quindici caratt", "quindici caratt"], 1), (vec![FRASE, "quattro cavalli blu al mara"], 2), (vec![FRASE], 2), (vec![], 1), (vec!["quattro cavalli blu, perché no"; 2], 1)] {
            let base = tempfile::tempdir().unwrap();
            let file = base.path().join("isola-firma").join("chiave.cifrata");
            let c = ConsoleFinta::con(&frasi);
            let errore = genera_chiave(&file, &c, &[], PROVA).unwrap_err();
            assert_eq!(c.domande.borrow().len(), domande, "{errore}");
            assert!(c.righe.borrow().is_empty() && !file.parent().unwrap().exists(), "{errore}");
            assert!(frasi.iter().all(|f| !errore.contains(f)), "{errore}");
        }
    }

    #[test]
    fn riga_da_incollare() {
        let (a, mut b) = ([0; 32], [255; 32]);
        b[1] = 10;
        let zeri = ["0x00"; 32].join(", ");
        assert_eq!(riga_chiavi(&[], a), format!("pub const CHIAVI: &[[u8; 32]] = &[[{zeri}]];"));
        // Durante una rotazione quella di prima resta.
        let altra = format!("0xff, 0x0a, {}", ["0xff"; 30].join(", "));
        assert_eq!(riga_chiavi(&[a], b), format!("pub const CHIAVI: &[[u8; 32]] = &[[{zeri}], [{altra}]];"));
        // La riga che c'è ora in `chiavi.rs` comincia allo stesso modo: è quella da sostituire.
        let sorgente = include_str!("../../aggiornamento/src/chiavi.rs");
        assert_eq!(sorgente.matches("\npub const CHIAVI: &[[u8; 32]] = &[").count(), 1);
    }

    #[test]
    fn verifica_dal_comando() {
        let base = tempfile::tempdir().unwrap();
        let r = verifica::test::rilascio("3.1.0");
        verifica::test::metti(base.path(), &r);
        let c = ConsoleFinta::default();
        let argomenti = [OsString::from("verifica"), base.path().into()];
        assert_eq!(esegui(&argomenti, &c, &Finto::solo_tar(), Chiavi::sole(&[pubblica(&SEME)])), Ok(()));
        let detto = c.detto();
        assert!(detto.contains("3.1.0") && detto.contains("isola-3.1.0-windows-x64.zip"), "{detto}");
        assert!(detto.contains(&base.path().display().to_string()) && !detto.contains("on controllat"), "{detto}");
        std::fs::write(base.path().join("version.dll"), "x").unwrap();
        let con_uno_in_piu = ConsoleFinta::default();
        assert_eq!(esegui(&argomenti, &con_uno_in_piu, &Finto::solo_tar(), Chiavi::sole(&[pubblica(&SEME)])), Ok(()));
        assert!(con_uno_in_piu.righe.borrow().last().unwrap().contains("Non controllati: version.dll"), "{}", con_uno_in_piu.detto());
        // Senza chiavi non c'è niente con cui verificare: né un tag, e nessuna rete, né una cartella buona.
        for argomenti in [&argomenti[..], &parole("verifica v3.1.0"), &parole("rilascia 3.1.0"), &parole("pubblica 3.1.0")] {
            assert_eq!(esegui(argomenti, &c, &Finto::solo_tar(), Chiavi::sole(&[])), Err("Nessuna chiave pubblica in chiavi.rs.".to_owned()));
        }
        std::fs::write(base.path().join(aggiornamento::FILE[0]), "altro").unwrap();
        let c = ConsoleFinta::default();
        assert!(esegui(&argomenti, &c, &Finto::solo_tar(), Chiavi::sole(&[pubblica(&SEME)])).is_err());
        assert_eq!(c.detto(), "", "niente di rassicurante prima dell'errore");
    }

    /// Il passaggio si dice; scritto male, ferma tutto prima di guardare i file.
    #[test]
    fn verifica_un_passaggio() {
        let base = tempfile::tempdir().unwrap();
        let r = verifica::test::rilascio("3.1.0");
        verifica::test::metti(base.path(), &r);
        let argomenti = [OsString::from("verifica"), base.path().into()];
        let con = |elenco: &[[u8; 32]], passaggio| {
            let c = ConsoleFinta::default();
            let esito = esegui(&argomenti, &c, &Finto::solo_tar(), Chiavi { elenco, passaggio });
            (esito, c.detto())
        };
        let passaggio = Some((r.versione, pubblica(&SEME)));
        let (esito, detto) = con(&[[1; 32]], passaggio);
        assert_eq!(esito, Ok(()));
        assert!(detto.contains(passaggio::AVVISO) && detto.contains("confronta le impronte"), "{detto}");
        // Le stesse sei impronte di `rilascia`.
        for byte in r.file.iter().map(Vec::as_slice).chain([&r.zip[..], &r.manifest, r.firma.trim_ascii_end()]) {
            assert!(detto.contains(&verifica::esadecimale(&verifica::sha256(byte))), "{detto}");
        }
        let (esito, detto) = con(&[pubblica(&SEME)], passaggio);
        assert!(esito.unwrap_err().contains("non più la vecchia") && detto.is_empty(), "{detto}");
        let (esito, detto) = con(&[pubblica(&SEME)], None);
        assert!(esito.is_ok() && !detto.contains(passaggio::AVVISO), "{detto}");
    }

    /// La CI dice il commit del tag: il manifest firmato deve venire da quello.
    #[test]
    fn commit_del_tag_e_del_manifest() {
        use crate::strumenti::test::{ALTRO_COMMIT, COMMIT};
        let p = rilascia::test::Prova::nuova();
        p.rilascia().unwrap();
        let dove = tempfile::tempdir().unwrap();
        for (nome, byte) in &p.finto.mondo.borrow().github[0].file {
            std::fs::write(dove.path().join(nome), byte).unwrap();
        }
        let con = |cartella: &Path, commit: &str, chiavi: &[[u8; 32]]| esegui(&["verifica".into(), cartella.into(), "--commit".into(), commit.into()], &ConsoleFinta::default(), &Finto::solo_tar(), Chiavi::sole(chiavi));
        assert_eq!(con(dove.path(), COMMIT, &p.chiavi), Ok(()));
        assert!(con(dove.path(), ALTRO_COMMIT, &p.chiavi).is_err_and(|e| e.contains("un altro commit")));
        // Un manifest che non dice il commit non basta.
        let senza = tempfile::tempdir().unwrap();
        verifica::test::metti(senza.path(), &verifica::test::rilascio("3.1.0"));
        assert!(con(senza.path(), COMMIT, &[pubblica(&SEME)]).is_err());
    }

    #[test]
    fn resti_forse_in_uso() {
        let base = tempfile::tempdir().unwrap();
        let resto = base.path().join(format!("isola-firma-{}", "0a".repeat(16)));
        std::fs::create_dir(&resto).unwrap();
        let c = ConsoleFinta::default();
        di_resti(&c, base.path()).unwrap();
        assert!(c.detto().contains("se non c'è un altro isola-firma aperto") && c.detto().contains(resto.to_str().unwrap()), "{}", c.detto());
    }

    /// `assistente` non ha lo strumento né le sue cifrature, nemmeno attraverso un'altra dipendenza.
    #[test]
    fn isola_senza_lo_strumento() {
        const VIETATI: [&str; 3] = ["firma-rilascio", "scrypt", "chacha20poly1305"];
        let manifest = include_str!("../../assistente/Cargo.toml");
        for vietato in VIETATI {
            assert!(!manifest.contains(vietato), "crates/assistente/Cargo.toml nomina {vietato}");
        }
        // Dal Cargo.lock: chi dipende da chi, per nome e senza guardare la versione (al più troppo).
        let mut dipende: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for pacchetto in include_str!("../../../Cargo.lock").split("[[package]]").skip(1) {
            let mut righe = pacchetto.lines().map(str::trim);
            let nome = righe.find_map(|r| r.strip_prefix("name = \"")).unwrap().trim_end_matches('"');
            let sue = righe.skip_while(|r| *r != "dependencies = [").skip(1).take_while(|r| *r != "]");
            let sue = sue.map(|r| r.trim_matches(['"', ',']).split(' ').next().unwrap());
            dipende.entry(nome).or_default().extend(sue);
        }
        let tutte = |da: &'static str| {
            let (mut viste, mut resto) = (BTreeSet::new(), vec![da]);
            while let Some(p) = resto.pop() {
                if viste.insert(p) {
                    resto.extend(dipende.get(p).into_iter().flatten());
                }
            }
            viste
        };
        let isola = tutte("assistente");
        assert!(isola.contains("aggiornamento") && isola.contains("ring"), "il Cargo.lock non si è letto");
        assert!(VIETATI.iter().all(|v| tutte("firma-rilascio").contains(v)), "la ricerca non trova ciò che c'è");
        for vietato in VIETATI {
            assert!(!isola.contains(vietato), "assistente dipende da {vietato}");
        }
    }

    /// Il workflow che verifica un rilascio non può scrivere niente, non ha segreti e non mette nello script
    /// un testo scelto da altri.
    #[test]
    fn workflow_senza_scritture() {
        let testo = include_str!("../../../.github/workflows/verifica-rilascio.yml").replace("\r\n", "\n");
        let righe: Vec<&str> = testo.lines().filter(|r| !r.trim_start().starts_with('#')).collect();
        let quante = |cosa: &str| righe.iter().filter(|r| r.contains(cosa)).count();
        let permessi = righe.iter().position(|r| *r == "permissions:").expect("senza permissions vale quello del repository");
        assert_eq!(righe[permessi + 1], "  contents: read");
        assert!(!righe[permessi + 2].starts_with(' '), "altri permessi: {}", righe[permessi + 2]);
        assert_eq!(quante("permissions"), 1);
        for no in ["write", "secrets", "github.token", "GITHUB_TOKEN", "pull_request", "cache"] {
            assert_eq!(quante(no), 0, "{no}");
        }
        assert_eq!(quante("types: [published]"), 1);
        assert_eq!(quante("startsWith(github.ref_name, 'v3.')"), 1);
        assert_eq!(quante("persist-credentials: false"), 1);
        assert!(righe.iter().filter(|r| r.contains("uses:")).all(|r| r.contains("uses: actions/checkout@")), "un'azione di altri");
        // Ogni `run:`, su una riga o a blocco: fino alla prima riga rientrata come lui o meno.
        let rientro = |r: &str| r.len() - r.trim_start().len();
        let mut script = String::new();
        for (n, r) in righe.iter().enumerate().filter(|(_, r)| r.trim_start().trim_start_matches("- ").starts_with("run:")) {
            script += r;
            let dentro = righe[n + 1..].iter().take_while(|x| x.trim().is_empty() || rientro(x) > rientro(r));
            script.extend(dentro.map(|x| format!("\n{x}")));
        }
        assert!(script.contains("cargo run --release --locked -p firma-rilascio -- verifica \"$env:TAG\""), "{script}");
        assert!(!script.contains("${{"), "{script}");
        assert!(script.contains("--commit \"$env:GITHUB_SHA\""), "{script}");
        assert_eq!(quante("TAG: ${{ github.ref_name }}"), 1);
    }

    /// Un tag si può spostare su un altro codice: ogni azione è fissata al commit intero, col tag in commento.
    #[test]
    fn azioni_fissate_al_commit() {
        for (nome, testo) in [
            ("v3-build", include_str!("../../../.github/workflows/v3-build.yml")),
            ("verifica-rilascio", include_str!("../../../.github/workflows/verifica-rilascio.yml")),
        ] {
            let azioni: Vec<&str> = testo.lines().filter(|r| !r.trim_start().starts_with('#')).filter_map(|r| r.split_once("uses:")).map(|(_, a)| a.trim()).collect();
            assert!(!azioni.is_empty(), "{nome}");
            for a in azioni {
                let (commit, tag) = a.split_once('@').and_then(|(_, r)| r.split_once(" # ")).unwrap_or_else(|| panic!("{nome}: {a}"));
                assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) && tag.starts_with('v'), "{nome}: {a}");
            }
        }
    }

    /// Le frasi che chi installa deve trovare nello zip.
    #[test]
    fn leggimi_dice_l_essenziale() {
        let testo = include_str!("../LEGGIMI.txt");
        for serve in ["%LOCALAPPDATA%\\Programs\\isola", "assistente.exe", "SmartScreen", "Ulteriori informazioni", "Esegui comunque", "Per toglierla", "altri utenti possono modificare"] {
            assert!(testo.contains(serve), "{serve}");
        }
    }

    /// Le sezioni che il LEGGIMI e il README nominano sono quelle delle Impostazioni, e i comandi del LEGGIMI ci sono.
    #[test]
    fn i_nomi_del_leggimi_sono_quelli_di_isola() {
        let ui = include_str!("../../assistente/ui/impostazioni.slint");
        let sezioni = ui.lines().find(|r| r.contains("nomi-sezioni: [")).unwrap();
        let leggimi = include_str!("../LEGGIMI.txt");
        let nominate = |testo: &'static str| testo.split("Impostazioni › ").skip(1).map(|r| r.split([' ', ',', '.', ';', ')', '*']).next().unwrap());
        assert_eq!(nominate(leggimi).count(), 2);
        // «Admin» è nella Console di Anthropic.
        for nome in nominate(leggimi).chain(nominate(include_str!("../../../README.md")).filter(|n| *n != "Admin")) {
            assert!(sezioni.contains(&format!("\"{nome}\"")), "«{nome}» non è una sezione");
        }
        for comando in ["Scollega", "Avvia isola con Windows"] {
            assert!(leggimi.contains(&format!("«{comando}»")) && ui.contains(&format!("\"{comando}\"")), "{comando}");
        }
    }
}
