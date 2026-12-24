//! Il lavoro dell'aiutante `isola-hook.exe evento` (spec M3 §10), qui per poterlo provare.
//!
//! Legge lo stdin dell'hook (al più 256 KB), lo riduce a `RecordEvento` (e ai suoi `DatiEvento`)
//! **qui**, apre il tubo, verifica che il server sia isola (`tubo::collega`) e solo allora manda.
//! Decide l'`Uscita` per Claude Code, sempre dopo una risposta di isola verificata:
//! - `Decisione` (stdout) **solo** per un `PermissionRequest`, e nasce solo da
//!   `messaggio::decisione_json`;
//! - `Risveglio` (stderr, codice 2) **solo** per uno `Stop` a cui isola ha risposto `Attendi` e poi
//!   il testo dell'utente, e nasce solo da `messaggio::testo_risveglio`.
//!
//! Ogni altro caso → `Niente`: nessun output, Claude Code prosegue come se l'hook non ci fosse.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use crate::evento::{evento_con_dati_da_json, TipoEvento};
use crate::messaggio::{decisione_json, testo_risveglio, Richiesta, Risposta, RispostaUtente};
use crate::tubo::{self, Decisione, Destinazione, ATTESA_MASSIMA, ATTESA_RISPOSTA};

/// Stdin letto al più per tanto: oltre, il JSON è troncato e non vale.
pub const STDIN_MASSIMO: usize = 256 * 1024;
/// Tempo totale per un evento che non è un permesso (Claude Code aspetta i `PreToolUse`).
pub const TEMPO_EVENTO: Duration = Duration::from_millis(300);
/// Budget totale della barra di stato.
pub const TEMPO_BARRA: Duration = Duration::from_millis(40);

/// Che cosa l'aiutante fa uscire per Claude Code, deciso solo da `esito_con`. Lo scrive solo
/// `principale`.
///
/// Il `Debug` è scritto a mano (spec §1.5): mostra solo le lunghezze, mai il testo dell'utente né
/// il JSON della decisione.
#[derive(PartialEq, Eq)]
pub enum Uscita {
    /// Niente su stdout né su stderr, codice 0: Claude Code prosegue come se l'hook non ci fosse.
    Niente,
    /// Su stdout, codice 0: la decisione di un `PermissionRequest` (solo da `decisione_json`).
    Decisione(String),
    /// Su stderr, codice 2: il testo che sveglia Claude Code dopo uno `Stop` (solo da
    /// `testo_risveglio`).
    Risveglio(String),
}

impl std::fmt::Debug for Uscita {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Uscita::Niente => f.write_str("Niente"),
            Uscita::Decisione(t) => write!(f, "Decisione({} byte)", t.len()),
            Uscita::Risveglio(t) => write!(f, "Risveglio({} caratteri)", t.chars().count()),
        }
    }
}

/// Il corpo di `isola-hook.exe` (e dell'esempio di prova `aiutante_prova`, che cambia solo la
/// destinazione): `evento` o `barra`, ogni altro comando non fa nulla. Restituisce il codice
/// d'uscita. È **l'unico punto** in cui `evento` scrive: su stdout solo la `Decisione` (codice 0),
/// su stderr solo il `Risveglio` (codice 2). Svuota stdout e stderr prima di restituire, perché
/// `std::process::exit` non lo fa.
pub fn principale(
    comando: Option<&str>,
    ingresso: impl Read,
    mut uscita: impl Write,
    mut errore: impl Write,
    destinazione: Option<&Destinazione>,
) -> i32 {
    let codice = match comando {
        Some("evento") => match esito(ingresso, destinazione) {
            Uscita::Niente => 0,
            Uscita::Decisione(testo) => {
                let _ = uscita.write_all(testo.as_bytes());
                0
            }
            // Senza il testo scritto il 2 sveglierebbe Claude con nulla da leggere: allora 0.
            Uscita::Risveglio(testo) => match errore.write_all(testo.as_bytes()) {
                Ok(()) => 2,
                Err(_) => 0,
            },
        },
        Some("barra") => {
            let _ = crate::barra::esegui(ingresso, &mut uscita, destinazione, TEMPO_BARRA);
            0
        }
        _ => 0,
    };
    let _ = uscita.flush();
    let _ = errore.flush();
    codice
}

fn resto(inizio: Instant, tempo: Duration) -> Option<Duration> {
    let r = tempo.saturating_sub(inizio.elapsed());
    (!r.is_zero()).then_some(r)
}

/// `isola-hook evento` come lo vedeva M3: il testo per stdout, cioè la `Decisione` di `esito`; ogni
/// altra uscita (anche un `Risveglio`) → `None`.
pub fn evento(ingresso: impl Read, destinazione: Option<&Destinazione>) -> Option<String> {
    match esito(ingresso, destinazione) {
        Uscita::Decisione(testo) => Some(testo),
        Uscita::Niente | Uscita::Risveglio(_) => None,
    }
}

/// `isola-hook evento`: vedi l'intestazione del modulo. Uno `Stop` aspetta la risposta dell'utente
/// al più `ATTESA_RISPOSTA`.
pub fn esito(ingresso: impl Read, destinazione: Option<&Destinazione>) -> Uscita {
    esito_con(ingresso, destinazione, ATTESA_RISPOSTA)
}

/// Come `esito`, con l'attesa della risposta a uno `Stop` data (i test la accorciano).
pub fn esito_con(
    ingresso: impl Read,
    destinazione: Option<&Destinazione>,
    attesa: Duration,
) -> Uscita {
    leggi_e_manda(ingresso, destinazione, attesa).unwrap_or(Uscita::Niente)
}

fn leggi_e_manda(
    ingresso: impl Read,
    destinazione: Option<&Destinazione>,
    attesa: Duration,
) -> Option<Uscita> {
    let inizio = Instant::now();
    let mut corpo = Vec::new();
    ingresso
        .take(STDIN_MASSIMO as u64 + 1)
        .read_to_end(&mut corpo)
        .ok()?;
    if corpo.len() > STDIN_MASSIMO {
        return None;
    }
    let (record, dati) = evento_con_dati_da_json(&corpo).ok()?;
    let tipo = record.tipo;
    // I dati viaggiano solo se ci sono: altrimenti la richiesta è quella di M3.
    let richiesta = if dati.vuoto() {
        Richiesta::Evento(record)
    } else {
        Richiesta::EventoConDati(record, dati)
    };
    let messaggio = richiesta.in_byte()?;
    // La verifica del server avviene dentro `collega`, prima di qualunque scrittura.
    let canale = tubo::collega(destinazione?, resto(inizio, TEMPO_EVENTO)?)?;
    if !canale.manda(&messaggio, resto(inizio, TEMPO_EVENTO)?) {
        return None;
    }
    match tipo {
        TipoEvento::PermissionRequest => {
            let decisione = match Risposta::da_byte(&canale.ricevi(ATTESA_MASSIMA)?)? {
                Risposta::Consenti => Decisione::Consenti,
                Risposta::Nega => Decisione::Nega,
                Risposta::Nessuna | Risposta::Ricevuto | Risposta::Attendi => return None,
            };
            decisione_json(decisione).map(Uscita::Decisione)
        }
        TipoEvento::Stop => {
            // Solo dopo `Attendi` si legge **una** risposta dell'utente; solo un testo sveglia.
            let prima = Risposta::da_byte(&canale.ricevi(resto(inizio, TEMPO_EVENTO)?)?)?;
            if prima != Risposta::Attendi {
                return None;
            }
            match RispostaUtente::da_byte_risposta(&canale.ricevi_risposta(attesa)?)? {
                RispostaUtente::Testo(t) => testo_risveglio(&t).map(Uscita::Risveglio),
                RispostaUtente::Annulla => None,
            }
        }
        // Solo il «ricevuto» (isola ci riconosce mentre siamo ancora vivi); qualunque risposta si
        // ignora: fuori dal permesso e dallo `Stop` non esce mai nulla.
        _ => {
            let _ = canale.ricevi(resto(inizio, TEMPO_EVENTO)?);
            None
        }
    }
}

#[cfg(all(test, windows))]
mod test {
    use super::*;
    use crate::tubo::sys::{self, Collegamento, EventoWin};
    use crate::tubo::{nome_di_prova, NOME_SERVER};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::thread::JoinHandle;

    fn exe() -> PathBuf {
        std::env::current_exe().unwrap()
    }

    const PRE_TOOL: &str = r#"{"session_id":"s1","hook_event_name":"PreToolUse","cwd":"C:\\x\\progetto","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    const PERMESSO: &str = r#"{"session_id":"s1","hook_event_name":"PermissionRequest","cwd":"C:\\x\\progetto","tool_name":"Bash","tool_input":{"command":"ls"}}"#;

    /// Un server finto (questo processo, senza le regole di isola): registra ciò che legge e, se
    /// glielo si dice, risponde.
    struct ServerGrezzo {
        fermo: Arc<EventoWin>,
        thread: Option<JoinHandle<Option<Vec<u8>>>>,
    }

    impl ServerGrezzo {
        fn nuovo(nome: &str, risposta: Option<Risposta>) -> ServerGrezzo {
            ServerGrezzo::con_messaggi(nome, risposta.map(Risposta::in_byte).into_iter().collect())
        }

        /// Come `nuovo`, con i messaggi da mandare in fila dopo la lettura (anche nessuno): letto
        /// il record, li scrive tutti e aspetta che il cliente chiuda (al più 1 s), poi chiude.
        fn con_messaggi(nome: &str, messaggi: Vec<Vec<u8>>) -> ServerGrezzo {
            let d = sys::descrittore_solo_utente().unwrap();
            let h = sys::crea_istanza(&sys::larga(nome), true, &d).unwrap();
            let fermo = Arc::new(EventoWin::nuovo().unwrap());
            let f2 = Arc::clone(&fermo);
            let thread = std::thread::spawn(move || {
                if !matches!(sys::connetti(&h, &f2), Collegamento::Collegato) {
                    return None;
                }
                let letto = sys::leggi(&h, 70_000, Some(Duration::from_secs(1)), None).ok();
                if letto.is_some() && !messaggi.is_empty() {
                    for m in &messaggi {
                        sys::scrivi(&h, m, Duration::from_secs(1), None);
                    }
                    let _ = sys::leggi(&h, 1, Some(Duration::from_secs(1)), None);
                }
                letto
            });
            ServerGrezzo {
                fermo,
                thread: Some(thread),
            }
        }

        /// Ciò che il server ha letto (`None` = nessun byte).
        fn letto(mut self) -> Option<Vec<u8>> {
            self.fermo.segnala();
            self.thread.take().unwrap().join().unwrap()
        }
    }

    #[test]
    fn senza_isola_esce_in_silenzio() {
        let d = Destinazione {
            nome: nome_di_prova(),
            server_atteso: exe(),
        };
        let inizio = Instant::now();
        assert_eq!(evento(PERMESSO.as_bytes(), Some(&d)), None);
        assert_eq!(evento(PRE_TOOL.as_bytes(), None), None);
        assert!(
            inizio.elapsed() < Duration::from_millis(300),
            "{:?}",
            inizio.elapsed()
        );
    }

    #[test]
    fn server_falso_non_riceve_nulla() {
        // Il server del tubo è questo processo, non `assistente.exe`: nessun byte, nessun testo.
        let nome = nome_di_prova();
        let s = ServerGrezzo::nuovo(&nome, Some(Risposta::Consenti));
        let d = Destinazione {
            nome: nome.clone(),
            server_atteso: exe().with_file_name(NOME_SERVER),
        };
        assert_eq!(evento(PERMESSO.as_bytes(), Some(&d)), None);
        assert_eq!(s.letto(), None, "il server falso ha ricevuto qualcosa");
        // Controprova: lo stesso server, se fosse quello atteso, riceverebbe il record.
        let nome = nome_di_prova();
        let s = ServerGrezzo::nuovo(&nome, Some(Risposta::Consenti));
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        assert!(evento(PERMESSO.as_bytes(), Some(&d)).is_some());
        assert!(s.letto().is_some_and(|b| !b.is_empty()));
    }

    #[test]
    fn mai_decisioni_fuori_dal_permesso() {
        // Un server (verificato) che risponde «Consenti» a un PreToolUse: nessun testo.
        let nome = nome_di_prova();
        let s = ServerGrezzo::nuovo(&nome, Some(Risposta::Consenti));
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        assert_eq!(evento(PRE_TOOL.as_bytes(), Some(&d)), None);
        let letto = s.letto().expect("il record è arrivato");
        assert!(
            matches!(Richiesta::da_byte(&letto), Ok(Richiesta::Evento(e)) if e.tipo == TipoEvento::PreToolUse)
        );
        // Per un PermissionRequest la stessa risposta diventa la decisione.
        let nome = nome_di_prova();
        let s = ServerGrezzo::nuovo(&nome, Some(Risposta::Consenti));
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        assert_eq!(
            evento(PERMESSO.as_bytes(), Some(&d)),
            decisione_json(Decisione::Consenti)
        );
        s.letto();
        // «Nega» e «Nessuna».
        for (r, atteso) in [
            (Risposta::Nega, decisione_json(Decisione::Nega)),
            (Risposta::Nessuna, None),
            (Risposta::Ricevuto, None),
        ] {
            let nome = nome_di_prova();
            let s = ServerGrezzo::nuovo(&nome, Some(r));
            let d = Destinazione {
                nome,
                server_atteso: exe(),
            };
            assert_eq!(evento(PERMESSO.as_bytes(), Some(&d)), atteso, "{r:?}");
            s.letto();
        }
    }

    #[test]
    fn stdin_illeggibile_o_troppo_grande() {
        let nome = nome_di_prova();
        let s = ServerGrezzo::nuovo(&nome, Some(Risposta::Consenti));
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        let mut grande = PERMESSO.as_bytes().to_vec();
        grande.extend(std::iter::repeat_n(b' ', STDIN_MASSIMO));
        for stdin in [
            &grande[..],
            b"",
            b"[",
            br#"{"session_id":"s1","hook_event_name":"SubagentStart"}"#,
        ] {
            assert_eq!(evento(stdin, Some(&d)), None);
        }
        assert_eq!(s.letto(), None, "niente è stato mandato");
    }

    // -----------------------------------------------------------------------------------------
    // Risveglio dopo uno `Stop` (H1, Task 3). I test dei permessi qui sopra restano identici.

    const STOP: &str = r#"{"session_id":"s1","hook_event_name":"Stop","cwd":"C:\\x\\progetto"}"#;
    const STOP_DOMANDA: &str = r#"{"session_id":"s1","hook_event_name":"Stop","cwd":"C:\\x\\progetto","last_assistant_message":"Vado avanti?"}"#;
    /// Un evento per tipo (sette), alcuni con i dati accanto (`EventoConDati`).
    const SETTE: [&str; 7] = [
        r#"{"session_id":"s1","hook_event_name":"UserPromptSubmit","cwd":"C:\\x\\progetto","prompt":"fai i test"}"#,
        r#"{"session_id":"s1","hook_event_name":"PreToolUse","cwd":"C:\\x\\progetto","tool_name":"Write","tool_input":{"file_path":"C:\\x\\a.rs"}}"#,
        PERMESSO,
        r#"{"session_id":"s1","hook_event_name":"Notification","cwd":"C:\\x\\progetto","notification_type":"idle_prompt"}"#,
        STOP_DOMANDA,
        r#"{"session_id":"s1","hook_event_name":"StopFailure","cwd":"C:\\x\\progetto","error":"rate_limit"}"#,
        r#"{"session_id":"s1","hook_event_name":"SessionEnd","cwd":"C:\\x\\progetto"}"#,
    ];
    /// Attesa della risposta nei test: più lunga del secondo in cui `ServerGrezzo` aspetta la
    /// chiusura, così un `None` viene dalla chiusura del server e non dal tempo.
    const ATTESA_PROVA: Duration = Duration::from_secs(5);

    fn attendi() -> Vec<u8> {
        Risposta::Attendi.in_byte()
    }
    fn testo(t: &str) -> Vec<u8> {
        RispostaUtente::Testo(t.into()).in_byte().unwrap()
    }
    fn annulla() -> Vec<u8> {
        RispostaUtente::Annulla.in_byte().unwrap()
    }

    /// `esito_con` verso un server finto verificato che risponde `messaggi`.
    fn esito_verso(stdin: &str, messaggi: Vec<Vec<u8>>) -> Uscita {
        let nome = nome_di_prova();
        let s = ServerGrezzo::con_messaggi(&nome, messaggi);
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        let u = esito_con(stdin.as_bytes(), Some(&d), ATTESA_PROVA);
        s.letto();
        u
    }

    /// `evento` (la funzione di M3) verso lo stesso server finto.
    fn evento_verso(stdin: &str, messaggi: Vec<Vec<u8>>) -> Option<String> {
        let nome = nome_di_prova();
        let s = ServerGrezzo::con_messaggi(&nome, messaggi);
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        let u = evento(stdin.as_bytes(), Some(&d));
        s.letto();
        u
    }

    #[test]
    fn stop_con_testo_risveglia() {
        for stdin in [STOP, STOP_DOMANDA] {
            assert_eq!(
                esito_verso(stdin, vec![attendi(), testo("ciao")]),
                Uscita::Risveglio("L'utente risponde dall'isola: ciao".into())
            );
        }
        for (messaggi, caso) in [
            (vec![attendi(), annulla()], "annullo"),
            (vec![attendi()], "chiusura dopo Attendi"),
            (vec![Risposta::Ricevuto.in_byte()], "ricevuto"),
            (vec![], "nessuna risposta"),
        ] {
            assert_eq!(esito_verso(STOP, messaggi), Uscita::Niente, "{caso}");
        }
    }

    #[test]
    fn debug_di_uscita_senza_il_testo() {
        let segreto = "password-di-prova-123";
        let r = Uscita::Risveglio(segreto.to_string());
        let d = Uscita::Decisione(format!("{{\"message\":\"{segreto}\"}}"));
        for u in [&r, &d, &Uscita::Niente] {
            for t in [format!("{u:?}"), format!("{u:#?}")] {
                assert!(!t.contains(segreto), "il Debug mostra il testo: {t}");
            }
        }
        assert_eq!(format!("{r:?}"), "Risveglio(21 caratteri)");
        assert_eq!(format!("{:?}", Uscita::Niente), "Niente");
    }

    #[test]
    fn mai_uscite_fuori_dal_previsto() {
        let risposte: Vec<(&str, Vec<Vec<u8>>)> = vec![
            ("Ricevuto", vec![Risposta::Ricevuto.in_byte()]),
            ("Consenti", vec![Risposta::Consenti.in_byte()]),
            ("Nega", vec![Risposta::Nega.in_byte()]),
            ("Nessuna", vec![Risposta::Nessuna.in_byte()]),
            ("Attendi", vec![attendi()]),
            ("Annulla", vec![annulla()]),
            ("Testo", vec![testo("x")]),
            ("Attendi+Testo", vec![attendi(), testo("x")]),
            ("Attendi+Annulla", vec![attendi(), annulla()]),
        ];
        for stdin in SETTE {
            let tipo = crate::evento::evento_da_json(stdin.as_bytes()).unwrap().tipo;
            for (nome, messaggi) in &risposte {
                let atteso = match (tipo, *nome) {
                    (TipoEvento::PermissionRequest, "Consenti") => {
                        Uscita::Decisione(decisione_json(Decisione::Consenti).unwrap())
                    }
                    (TipoEvento::PermissionRequest, "Nega") => {
                        Uscita::Decisione(decisione_json(Decisione::Nega).unwrap())
                    }
                    (TipoEvento::Stop, "Attendi+Testo") => {
                        Uscita::Risveglio("L'utente risponde dall'isola: x".into())
                    }
                    _ => Uscita::Niente,
                };
                let caso = format!("{tipo:?} × {nome}");
                let u = esito_verso(stdin, messaggi.clone());
                assert_eq!(u, atteso, "{caso}");
                // La funzione vecchia: `Some` solo dove `esito` è una decisione, con lo stesso testo.
                let vecchia = evento_verso(stdin, messaggi.clone());
                match u {
                    Uscita::Decisione(t) => assert_eq!(vecchia, Some(t), "{caso}"),
                    Uscita::Niente | Uscita::Risveglio(_) => assert_eq!(vecchia, None, "{caso}"),
                }
            }
        }
    }

    /// `principale` con un server finto: stdout, stderr e codice.
    fn principale_verso(stdin: &str, messaggi: Vec<Vec<u8>>) -> (String, String, i32) {
        let nome = nome_di_prova();
        let s = ServerGrezzo::con_messaggi(&nome, messaggi);
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let codice = principale(Some("evento"), stdin.as_bytes(), &mut out, &mut err, Some(&d));
        s.letto();
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
            codice,
        )
    }

    #[test]
    fn principale_unico_punto_delle_uscite() {
        assert_eq!(
            principale_verso(STOP, vec![attendi(), testo("ciao")]),
            (
                String::new(),
                "L'utente risponde dall'isola: ciao".to_owned(),
                2
            )
        );
        assert_eq!(
            principale_verso(PERMESSO, vec![Risposta::Consenti.in_byte()]),
            (decisione_json(Decisione::Consenti).unwrap(), String::new(), 0)
        );
        for (stdin, messaggi) in [
            (STOP, vec![Risposta::Ricevuto.in_byte()]),
            (STOP, vec![attendi(), annulla()]),
            (PRE_TOOL, vec![attendi(), testo("ciao")]),
        ] {
            assert_eq!(
                principale_verso(stdin, messaggi),
                (String::new(), String::new(), 0)
            );
        }
        // Senza destinazione e con comandi sconosciuti: niente, 0.
        for comando in [Some("evento"), Some("altro"), None] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            assert_eq!(principale(comando, STOP.as_bytes(), &mut out, &mut err, None), 0);
            assert!(out.is_empty() && err.is_empty());
        }
    }

    #[test]
    fn stop_senza_isola_esce_in_silenzio() {
        let d = Destinazione {
            nome: nome_di_prova(),
            server_atteso: exe(),
        };
        let inizio = Instant::now();
        for stdin in [STOP, STOP_DOMANDA] {
            assert_eq!(esito(stdin.as_bytes(), Some(&d)), Uscita::Niente);
            assert_eq!(esito(stdin.as_bytes(), None), Uscita::Niente);
        }
        assert!(
            inizio.elapsed() < Duration::from_millis(300),
            "{:?}",
            inizio.elapsed()
        );
    }

    #[test]
    fn stop_verso_server_falso_nessun_byte() {
        // Il server del tubo è questo processo, non `assistente.exe`: nessun byte, nessun risveglio.
        for stdin in [STOP, STOP_DOMANDA] {
            let nome = nome_di_prova();
            let s = ServerGrezzo::con_messaggi(&nome, vec![attendi(), testo("ciao")]);
            let d = Destinazione {
                nome,
                server_atteso: exe().with_file_name(NOME_SERVER),
            };
            assert_eq!(esito(stdin.as_bytes(), Some(&d)), Uscita::Niente);
            assert_eq!(s.letto(), None, "il server falso ha ricevuto qualcosa");
        }
        // Controprova: verificato, lo stesso server riceve lo `Stop` coi dati accanto e sveglia.
        let nome = nome_di_prova();
        let s = ServerGrezzo::con_messaggi(&nome, vec![attendi(), testo("ciao")]);
        let d = Destinazione {
            nome,
            server_atteso: exe(),
        };
        assert!(matches!(
            esito_con(STOP_DOMANDA.as_bytes(), Some(&d), ATTESA_PROVA),
            Uscita::Risveglio(_)
        ));
        let letto = s.letto().expect("il record è arrivato");
        assert!(matches!(
            Richiesta::da_byte(&letto),
            Ok(Richiesta::EventoConDati(e, dati)) if e.tipo == TipoEvento::Stop && dati.domanda
        ));
    }
}
