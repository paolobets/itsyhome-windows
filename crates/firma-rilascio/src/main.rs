//! `isola-firma`: lo strumento con cui il proprietario firma i rilasci di isola (H4, spec «punti
//! restanti» §5.6). Non si distribuisce.
//!
//! - `isola-firma genera-chiave [--file <percorso>]`: crea la chiave, una volta sola;
//! - `isola-firma verifica <cartella|v3.X.Y>`: firma e impronte di un rilascio.
//!
//! Il codice di uscita è 0 solo se tutto torna. La frase segreta non si passa mai come argomento; un
//! comando scritto male non viene ripetuto nell'errore, perché potrebbe contenerla.

mod chiave;
mod console;
mod deposito;
mod verifica;

use chiave::{cifra, decifra, frase_ammessa, ChiavePrivata, Parametri};
use console::{Console, ConsoleVera};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use verifica::Bersaglio;

const USO: &str = "Uso:\n  isola-firma genera-chiave [--file <percorso>]\n  isola-firma verifica <cartella|v3.X.Y>";
const SENZA_CHIAVI: &str = "Nessuna chiave pubblica in chiavi.rs.";
const DOMANDA: &str = "Frase segreta, almeno 16 caratteri (mentre scrivi non si vede):";
const DI_NUOVO: &str = "Ancora la stessa frase:";
const COPIA: &str = "Copia questo file su una chiavetta USB: senza il file o senza la frase non potrai più firmare aggiornamenti.";

fn main() -> ExitCode {
    let argomenti: Vec<OsString> = std::env::args_os().skip(1).collect();
    match esegui(&argomenti, &ConsoleVera, aggiornamento::CHIAVI) {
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
    Verifica(OsString),
}

fn comando(argomenti: &[OsString]) -> Option<Comando> {
    let nome = argomenti.first()?.to_str()?;
    match (nome, &argomenti[1..]) {
        ("genera-chiave", []) => Some(Comando::Genera(None)),
        ("genera-chiave", [opzione, file]) if opzione == "--file" => Some(Comando::Genera(Some(file.into()))),
        ("verifica", [che_cosa]) => Some(Comando::Verifica(che_cosa.clone())),
        _ => None,
    }
}

fn esegui(argomenti: &[OsString], console: &dyn Console, chiavi: &[[u8; 32]]) -> Result<(), String> {
    match comando(argomenti).ok_or(USO)? {
        Comando::Genera(file) => {
            let file = file.map_or_else(|| deposito::predefinito(std::env::var_os("APPDATA").as_deref()), Ok)?;
            genera_chiave(&file, console, chiavi, Parametri::VERI)
        }
        Comando::Verifica(_) if chiavi.is_empty() => Err(SENZA_CHIAVI.to_owned()),
        Comando::Verifica(che_cosa) => {
            let bersaglio = verifica::bersaglio(&che_cosa)?;
            let esito = match bersaglio {
                Bersaglio::Cartella(cartella) => verifica::cartella(cartella, chiavi)?,
                Bersaglio::Tag(v) => {
                    let temporanei = std::env::temp_dir();
                    for resto in verifica::resti(&temporanei) {
                        console.dici(&format!("Rimasta da un giro interrotto, si può cancellare: {}", resto.display()))?;
                    }
                    verifica::tag(v, &aggiornamento::github(), chiavi, &temporanei)?
                }
            };
            let omonima = matches!(bersaglio, Bersaglio::Tag(_)) && Path::new(&che_cosa).is_dir();
            console.dici(&verifica::provenienza(&bersaglio, omonima))?;
            let m = esito.firmato.manifest();
            console.dici(&format!("isola {} del {}: la firma è valida e questi file sono quelli firmati.", m.versione, m.pubblicata))?;
            for file in m.file.iter().chain([&m.zip]) {
                console.dici(&format!("  {} ({} byte)", file.nome, file.dimensione))?;
            }
            if !esito.altri.is_empty() {
                console.dici(&format!("Non controllati: {}", esito.altri.join(", ")))?;
            }
            Ok(())
        }
    }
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
    use aggiornamento::prova::{pubblica, Rilascio, SEME};
    use std::collections::{BTreeMap, BTreeSet};

    const PROVA: Parametri = Parametri::di_prova();

    fn parole(s: &str) -> Vec<OsString> {
        s.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn comandi() {
        assert_eq!(comando(&parole("genera-chiave")), Some(Comando::Genera(None)));
        assert_eq!(comando(&parole("genera-chiave --file x")), Some(Comando::Genera(Some("x".into()))));
        assert_eq!(comando(&parole("verifica v3.1.0")), Some(Comando::Verifica("v3.1.0".into())));
        for no in ["", "genera-chiave --file", "genera-chiave x", "genera-chiave --file x y", "genera-chiave --frase x", "verifica", "verifica a b", "altro"] {
            assert_eq!(comando(&parole(no)), None, "{no}");
        }
        // Una frase scritta per sbaglio fra gli argomenti non torna sullo schermo.
        let errore = esegui(&parole("genera-chiave --frase cavallibluinriva"), &ConsoleFinta::default(), &[]).unwrap_err();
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
        let r = Rilascio::nuovo("3.1.0");
        verifica::test::metti(base.path(), &r);
        let c = ConsoleFinta::default();
        let argomenti = [OsString::from("verifica"), base.path().into()];
        assert_eq!(esegui(&argomenti, &c, &[pubblica(&SEME)]), Ok(()));
        let detto = c.detto();
        assert!(detto.contains("3.1.0") && detto.contains("isola-3.1.0-windows-x64.zip"), "{detto}");
        assert!(detto.contains(&base.path().display().to_string()) && !detto.contains("on controllat"), "{detto}");
        std::fs::write(base.path().join("version.dll"), "x").unwrap();
        let con_uno_in_piu = ConsoleFinta::default();
        assert_eq!(esegui(&argomenti, &con_uno_in_piu, &[pubblica(&SEME)]), Ok(()));
        assert!(con_uno_in_piu.righe.borrow().last().unwrap().contains("Non controllati: version.dll"), "{}", con_uno_in_piu.detto());
        // Senza chiavi non c'è niente con cui verificare: né un tag, e nessuna rete, né una cartella buona.
        for argomenti in [&argomenti[..], &parole("verifica v3.1.0")] {
            assert_eq!(esegui(argomenti, &c, &[]), Err("Nessuna chiave pubblica in chiavi.rs.".to_owned()));
        }
        std::fs::write(base.path().join(aggiornamento::FILE[0]), "altro").unwrap();
        let c = ConsoleFinta::default();
        assert!(esegui(&argomenti, &c, &[pubblica(&SEME)]).is_err());
        assert_eq!(c.detto(), "", "niente di rassicurante prima dell'errore");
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
}
