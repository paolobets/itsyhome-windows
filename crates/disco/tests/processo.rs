//! Il motore come processo vero, con pipe vere: l'esempio `motore`, che chiama solo la libreria.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};

use disco_protocollo::{evento_da_riga, riga_da_comando, Comando, Esito, Evento, Richiesta, ORE_RECENTE, VERSIONE};

/// Largo: il motore gira a priorità bassa, e la CI è lenta.
const ATTESA: Duration = Duration::from_secs(60);

/// L'esempio `motore`, che `cargo test` costruisce nella cartella `examples` del profilo. Si cerca risalendo da
/// questa prova: secondo la versione di Cargo sta in `deps` o in `build/<pacchetto>/<impronta>`.
fn esempio() -> PathBuf {
    let (prova, nome) = (std::env::current_exe().unwrap(), format!("motore{}", std::env::consts::EXE_SUFFIX));
    let trovato = prova.ancestors().skip(1).map(|c| c.join("examples").join(&nome)).find(|p| p.is_file());
    trovato.expect("manca l'esempio `motore`: lo costruisce `cargo test --workspace`")
}

fn comando(modo: Option<&str>) -> Command {
    let mut c = Command::new(esempio());
    c.args(modo).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Le cartelle di OneDrive vere non c'entrano.
    for nome in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        c.env_remove(nome);
    }
    c
}

/// Un processo nostro: se la prova si ferma prima, si chiude.
struct Motore {
    figlio: Child,
    stdin: Option<ChildStdin>,
}

impl Drop for Motore {
    fn drop(&mut self) {
        let _ = self.figlio.kill();
        let _ = self.figlio.wait();
    }
}

impl Motore {
    fn avvia(mut c: Command) -> Self {
        let mut figlio = c.spawn().unwrap();
        let stdin = figlio.stdin.take();
        Self { figlio, stdin }
    }

    fn eventi(&mut self) -> Eventi {
        let stdout = self.figlio.stdout.take().unwrap();
        let (manda, eventi) = mpsc::channel();
        std::thread::spawn(move || {
            for riga in BufReader::new(stdout).lines() {
                let _ = manda.send(evento_da_riga(&riga.unwrap()).unwrap());
            }
        });
        Eventi(eventi)
    }

    fn manda(&mut self, c: &Comando) {
        self.riga(&riga_da_comando(c));
    }

    fn riga(&mut self, riga: &str) {
        writeln!(self.stdin.as_mut().unwrap(), "{riga}").unwrap();
    }

    /// Il codice d'uscita, quando esce da solo, e ciò che ha scritto su stderr.
    fn esce(&mut self) -> (Option<i32>, String) {
        let da = Instant::now();
        let codice = loop {
            if let Some(stato) = self.figlio.try_wait().unwrap() {
                break stato.code();
            }
            assert!(da.elapsed() < ATTESA, "non esce");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut errori = String::new();
        self.figlio.stderr.take().unwrap().read_to_string(&mut errori).unwrap();
        (codice, errori)
    }
}

struct Eventi(Receiver<Evento>);

impl Eventi {
    /// Il prossimo che non sia un avanzamento; `None` = lo stdout si è chiuso.
    fn prossimo(&self) -> Option<Evento> {
        loop {
            match self.0.recv_timeout(ATTESA) {
                Ok(Evento::Avanzamento { .. }) => {}
                Ok(e) => return Some(e),
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(e) => panic!("{e}"),
            }
        }
    }

    fn pronto(&self) {
        assert!(self.prossimo() == Some(Evento::Pronto { versione: VERSIONE }));
    }

    fn esito(&self) -> Esito {
        match self.prossimo() {
            Some(Evento::Esito(e)) => e,
            altro => panic!("{altro:?}"),
        }
    }
}

/// Due file uguali con una data vecchia, e la richiesta per trovarli.
fn da_leggere() -> (tempfile::TempDir, Comando) {
    let t = tempfile::tempdir().unwrap();
    for c in ["file", "dati"] {
        std::fs::create_dir(t.path().join(c)).unwrap();
    }
    for nome in ["a", "b"] {
        let mut f = File::create(t.path().join("file").join(nome)).unwrap();
        f.write_all(&[7; 1000]).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(72 * 3600)).unwrap();
    }
    // Dove sta davvero: la cartella temporanea può essere scritta con un nome corto, e `dati` non può.
    let vera = std::fs::canonicalize(t.path()).unwrap();
    let testo = |c: &str| vera.join(c).to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
    let r = Richiesta {
        radici: vec![testo("file")],
        escluse: vec![],
        dati: testo("dati"),
        minimo_byte: 0,
        cloud: vec![],
        parole_versione: vec![],
        ore_recente: ORE_RECENTE,
        scaricati: vec![],
    };
    (t, Comando::Avvia(r))
}

#[test]
fn giro_in_un_processo() {
    let (t, avvia) = da_leggere();
    let mut m = Motore::avvia(comando(Some("--prova")));
    let eventi = m.eventi();
    eventi.pronto();
    m.manda(&avvia);
    let e = eventi.esito();
    assert!(e.completo);
    assert_eq!(e.doppioni.iter().map(|g| g.file.len()).collect::<Vec<_>>(), [2]);
    // Esce da solo, con lo stdin ancora aperto e senza scrivere altro.
    assert_eq!(m.esce(), (Some(0), String::new()));
    assert!(eventi.prossimo().is_none());
    assert!(t.path().join("dati").join("disco-indice.jsonl").is_file());
}

/// Il motore vero evita le cartelle di sistema vere: quelle temporanee stanno in `AppData`.
#[cfg(windows)]
#[test]
fn quello_vero_rifiuta_appdata() {
    let (t, avvia) = da_leggere();
    let vera = std::fs::canonicalize(t.path()).unwrap().to_str().unwrap().to_lowercase();
    // Su un PC con le cartelle temporanee altrove si costruisce una `AppData` lì: vale il nome, ovunque sia.
    let (sotto, avvia) = if vera.contains(r"\appdata\") {
        (None, avvia)
    } else {
        let p = t.path().join("AppData");
        std::fs::create_dir(&p).unwrap();
        let Comando::Avvia(r) = avvia else { unreachable!() };
        (Some(p.clone()), Comando::Avvia(Richiesta { radici: vec![p.to_str().unwrap().into()], ..r }))
    };
    let mut m = Motore::avvia(comando(None));
    let eventi = m.eventi();
    eventi.pronto();
    m.manda(&avvia);
    assert!(eventi.prossimo() == Some(Evento::Errore { codice: disco_protocollo::Codice::RadiceRifiutata, quale: Some(disco_protocollo::Quale::Radice(0)) }), "{}", sotto.is_some());
    assert_eq!(m.esce(), (Some(2), String::new()));
    assert!(!t.path().join("dati").join("disco-indice.jsonl").exists());
}

#[test]
fn stdin_chiuso_il_processo_esce() {
    let (_t, avvia) = da_leggere();
    // Prima di cominciare, e con un giro che da solo non finirebbe.
    for in_pausa in [false, true] {
        let mut m = Motore::avvia(comando(Some("--prova")));
        let eventi = m.eventi();
        eventi.pronto();
        if in_pausa {
            // In una scrittura sola: la pausa arriva quasi sempre prima della fine del giro. Se no il giro
            // finisce, ed esce lo stesso.
            let righe = [&avvia, &Comando::Pausa].map(riga_da_comando).join("\n");
            m.riga(&righe);
        }
        m.stdin = None;
        assert_eq!(m.esce(), (Some(0), String::new()), "in pausa: {in_pausa}");
    }
}

/// Isola non legge più, e la pipe è piena: chi scrive è bloccato per sempre, ma lo stdin chiuso basta.
#[test]
fn stdin_chiuso_con_lo_stdout_pieno() {
    let (_t, avvia) = da_leggere();
    let mut m = Motore::avvia(comando(Some("--prova")));
    // In pausa il giro non finisce. A ogni riga sbagliata una risposta: in tutto più di quanto tenga una pipe.
    let righe = [&avvia, &Comando::Pausa].map(|c| riga_da_comando(c) + "\n").concat() + &"?\n".repeat(20_000);
    // Se la pausa arrivasse tardi il processo uscirebbe prima di leggere tutto: va bene lo stesso.
    let _ = m.stdin.take().unwrap().write_all(righe.as_bytes());
    let (codice, errori) = m.esce();
    assert_eq!((codice, errori.as_str()), (Some(0), ""));
}

/// Come un eseguibile senza console avviato senza pipe: non c'è niente da fare, si esce.
#[test]
fn senza_stdin_ne_stdout() {
    let mut c = comando(None);
    c.stdin(Stdio::null()).stdout(Stdio::null());
    assert_eq!(Motore::avvia(c).esce(), (Some(0), String::new()));
}

#[test]
fn panico_senza_percorsi() {
    let mut m = Motore::avvia(comando(Some("--panico")));
    let (codice, errori) = m.esce();
    assert_eq!((codice, errori.trim_end()), (Some(0), "motore disco: errore interno"));
}
