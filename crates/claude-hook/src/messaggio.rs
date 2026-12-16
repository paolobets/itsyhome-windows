//! Ciò che passa per il tubo (spec M3 §10): una richiesta dell'aiutante e la risposta di isola.
//!
//! La richiesta porta solo i campi già ridotti (`RecordEvento` = i campi di `EventoHook`, con
//! accanto i `DatiEvento` quando non sono vuoti, oppure `DatiBarra`); isola la riconvalida con le
//! stesse regole di chi l'ha costruita. La risposta dice solo «ricevuto», una decisione o «attendi»:
//! il testo che l'aiutante può stampare per Claude Code su stdout nasce **solo** da
//! `decisione_json`, quello che scrive su stderr per svegliarlo **solo** da `testo_risveglio`.
//! Dopo `Attendi` isola manda una `RispostaUtente` (annullo o testo dell'utente), che ha un tipo e
//! un lettore suoi: `Risposta::da_byte` non accetta mai un testo.

use serde::{Deserialize, Serialize};

use crate::barra::DatiBarra;
use crate::evento::{DatiEvento, ErroreEvento, EventoHook};
use crate::tubo::Decisione;

/// Un messaggio sul tubo, in byte: oltre, non si manda e non si legge.
pub const MESSAGGIO_MASSIMO: usize = 64 * 1024;

/// Una `RispostaUtente` in byte: oltre, non si manda e non si legge (5000 caratteri di 4 byte
/// stanno dentro, con le virgolette e gli escape di qualche a capo).
pub const RISPOSTA_MASSIMA: usize = 24 * 1024;
/// Caratteri al più del testo dell'utente.
pub const MASSIMO_TESTO: usize = 5000;
/// L'inizio fisso del testo che sveglia Claude Code.
pub const PREFISSO_RISVEGLIO: &str = "L'utente risponde dall'isola: ";

/// Il motivo che accompagna un «Nega».
const MESSAGGIO_NEGATO: &str = "Negato da isola.";

/// Il record di un evento: i soli campi di `EventoHook` (§6.3, §6.4), niente prompt, risposte,
/// percorsi completi o contenuti di file.
pub type RecordEvento = EventoHook;

/// Una richiesta dell'aiutante.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Richiesta {
    Evento(RecordEvento),
    Barra(DatiBarra),
    /// L'evento con i suoi dati nuovi; l'aiutante la manda **solo** se i dati non sono vuoti,
    /// altrimenti manda `Evento` come prima.
    EventoConDati(RecordEvento, DatiEvento),
}

impl Richiesta {
    /// Il messaggio da mandare; `None` se supererebbe `MESSAGGIO_MASSIMO`.
    pub fn in_byte(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self)
            .ok()
            .filter(|b| b.len() <= MESSAGGIO_MASSIMO)
    }

    /// Un messaggio ricevuto: JSON di una `Richiesta`, entro il limite, riconvalidato.
    pub fn da_byte(b: &[u8]) -> Result<Richiesta, ErroreEvento> {
        if b.len() > MESSAGGIO_MASSIMO {
            return Err(ErroreEvento::NonValido);
        }
        match serde_json::from_slice(b).map_err(|_| ErroreEvento::NonValido)? {
            Richiesta::Evento(e) => Ok(Richiesta::Evento(e.convalida()?)),
            Richiesta::Barra(d) => Ok(Richiesta::Barra(d.convalida()?)),
            // Dati vuoti viaggiano come `Evento`: una sola forma per lo stesso contenuto.
            Richiesta::EventoConDati(_, d) if d.vuoto() => Err(ErroreEvento::NonValido),
            Richiesta::EventoConDati(e, d) => {
                let e = e.convalida()?;
                let d = d.convalida(e.tipo)?;
                Ok(Richiesta::EventoConDati(e, d))
            }
        }
    }
}

/// La risposta di isola. Per gli eventi diversi da `PermissionRequest` l'aiutante aspetta solo
/// `Ricevuto` (e comunque non stampa nulla).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Risposta {
    Ricevuto,
    Consenti,
    Nega,
    /// Nessuna decisione: decide il terminale.
    Nessuna,
    /// Uno `Stop` a cui l'utente può rispondere dall'isola: l'aiutante resta in attesa di una
    /// `RispostaUtente`.
    Attendi,
}

impl Risposta {
    pub fn in_byte(self) -> Vec<u8> {
        serde_json::to_vec(&self).unwrap_or_default()
    }

    pub fn da_byte(b: &[u8]) -> Option<Risposta> {
        if b.len() > 64 {
            return None;
        }
        serde_json::from_slice(b).ok()
    }

    pub fn da_decisione(d: Decisione) -> Risposta {
        match d {
            Decisione::Consenti => Risposta::Consenti,
            Decisione::Nega => Risposta::Nega,
            Decisione::Nessuna => Risposta::Nessuna,
        }
    }
}

/// Ciò che isola manda all'aiutante dopo `Risposta::Attendi`: l'annullo dell'attesa o il testo
/// scritto dall'utente nella casella. Si legge **solo** con `da_byte_risposta`: `Risposta::da_byte`
/// non conosce il testo, quindi non lo accetta mai.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RispostaUtente {
    Annulla,
    Testo(String),
}

/// A mano: del testo solo la lunghezza (§1.5, H1-9).
impl std::fmt::Debug for RispostaUtente {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RispostaUtente::Annulla => f.write_str("Annulla"),
            RispostaUtente::Testo(t) => write!(f, "Testo({} caratteri)", t.chars().count()),
        }
    }
}

impl RispostaUtente {
    /// Il messaggio da mandare; `None` se supererebbe `RISPOSTA_MASSIMA` (l'aiutante lo
    /// scarterebbe: meglio non mandarlo e saperlo).
    pub fn in_byte(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self)
            .ok()
            .filter(|b| b.len() <= RISPOSTA_MASSIMA)
    }

    /// Una risposta dell'utente: al più `RISPOSTA_MASSIMA` byte; un testo solo se è già pulito,
    /// non vuoto ed entro `MASSIMO_TESTO` caratteri (`testo_valido(t) == Some(t)`): ciò che non lo
    /// è si rifiuta, non si corregge.
    pub fn da_byte_risposta(b: &[u8]) -> Option<RispostaUtente> {
        if b.len() > RISPOSTA_MASSIMA {
            return None;
        }
        match serde_json::from_slice(b).ok()? {
            RispostaUtente::Annulla => Some(RispostaUtente::Annulla),
            RispostaUtente::Testo(t) => {
                (testo_valido(&t).as_ref() == Some(&t)).then_some(RispostaUtente::Testo(t))
            }
        }
    }
}

/// Il testo dell'utente pronto per partire: pulito (`testo_pulito_a_capo`), non vuoto, al più
/// `MASSIMO_TESTO` caratteri. `None` = non parte.
pub fn testo_valido(t: &str) -> Option<String> {
    let pulito = gestione_protocollo::testo_pulito_a_capo(t);
    (!pulito.is_empty() && pulito.chars().count() <= MASSIMO_TESTO).then_some(pulito)
}

/// Ciò che l'aiutante scrive su stderr per svegliare Claude Code: il prefisso fisso e il testo
/// dell'utente (`testo_valido`), nient'altro.
pub fn testo_risveglio(t: &str) -> Option<String> {
    testo_valido(t).map(|t| format!("{PREFISSO_RISVEGLIO}{t}"))
}

/// L'unico testo che l'aiutante può stampare per Claude Code: la decisione di un
/// `PermissionRequest`. `Nessuna` → `None` (nessun output = decide il terminale). Testo scritto a
/// mano: l'ordine dei campi è quello della documentazione di Claude Code.
pub fn decisione_json(d: Decisione) -> Option<String> {
    let decisione = match d {
        Decisione::Consenti => r#"{"behavior":"allow"}"#.to_owned(),
        Decisione::Nega => {
            let messaggio = serde_json::Value::from(MESSAGGIO_NEGATO);
            format!(r#"{{"behavior":"deny","message":{messaggio}}}"#)
        }
        Decisione::Nessuna => return None,
    };
    Some(format!(
        r#"{{"hookSpecificOutput":{{"hookEventName":"PermissionRequest","decision":{decisione}}}}}"#
    ))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::evento::{evento_da_json, TipoEvento};

    #[test]
    fn decisione_json_unica_uscita() {
        assert_eq!(
            decisione_json(Decisione::Consenti).as_deref(),
            Some(
                r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}"#
            )
        );
        assert_eq!(
            decisione_json(Decisione::Nega).as_deref(),
            Some(
                r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Negato da isola."}}}"#
            )
        );
        assert_eq!(decisione_json(Decisione::Nessuna), None);
        // Mai le chiavi che comandano altri eventi.
        for d in [Decisione::Consenti, Decisione::Nega] {
            let t = decisione_json(d).unwrap();
            for vietato in [
                "permissionDecision",
                "additionalContext",
                "\"block\"",
                "systemMessage",
                "continue",
            ] {
                assert!(!t.contains(vietato), "{vietato} in {t}");
            }
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            assert_eq!(
                v["hookSpecificOutput"]["hookEventName"],
                "PermissionRequest"
            );
        }
    }

    #[test]
    fn record_senza_campi_estranei() {
        let stdin = r#"{"session_id":"s1","hook_event_name":"PermissionRequest","cwd":"C:\\Users\\segreto\\progetto",
            "transcript_path":"C:\\TRASCRIZIONE.jsonl","prompt":"TESTO-PROMPT","permission_mode":"default",
            "tool_name":"Write","tool_input":{"file_path":"src/a.rs","content":"CONTENUTO-DEL-FILE"}}"#;
        let r = Richiesta::Evento(evento_da_json(stdin.as_bytes()).unwrap());
        let b = r.in_byte().unwrap();
        let t = String::from_utf8(b.clone()).unwrap();
        for vietato in [
            "segreto",
            "TRASCRIZIONE",
            "transcript",
            "TESTO-PROMPT",
            "prompt",
            "CONTENUTO-DEL-FILE",
            "content",
            "permission_mode",
            "Users",
        ] {
            assert!(!t.contains(vietato), "{vietato} nel record: {t}");
        }
        assert!(t.contains("src/a.rs") && t.contains("progetto"), "{t}");
        // Riletto da isola: identico.
        assert_eq!(Richiesta::da_byte(&b).unwrap(), r);
    }

    #[test]
    fn richiesta_riconvalidata() {
        let buona = |extra: &str| {
            format!(
                r#"{{"Evento":{{"sessione":"s1","tipo":"PreToolUse","cartella":"a","strumento":null,"notifica":null,"errore":null,"riassunto":null{extra}}}}}"#
            )
        };
        assert!(Richiesta::da_byte(buona("").as_bytes()).is_ok());
        // Campi estranei, sessione strana, cartella con separatori, riassunto fuori dal permesso.
        assert!(Richiesta::da_byte(buona(r#","prompt":"x""#).as_bytes()).is_err());
        let storta = buona("").replace("\"s1\"", "\"a b\"");
        assert!(Richiesta::da_byte(storta.as_bytes()).is_err());
        let cartella = buona("").replace("\"cartella\":\"a\"", "\"cartella\":\"C:\\\\x\\\\a\"");
        assert!(Richiesta::da_byte(cartella.as_bytes()).is_err());
        let riassunto = buona("").replace("\"riassunto\":null", "\"riassunto\":\"rm -rf\"");
        assert!(Richiesta::da_byte(riassunto.as_bytes()).is_err());
        let lungo = buona("").replace(
            "\"strumento\":null",
            &format!("\"strumento\":\"{}\"", "t".repeat(41)),
        );
        assert!(Richiesta::da_byte(lungo.as_bytes()).is_err());
        assert!(
            Richiesta::da_byte(br#"{"Evento":{"sessione":"s","tipo":"SubagentStart"}}"#).is_err()
        );
        assert!(Richiesta::da_byte(&vec![b' '; MESSAGGIO_MASSIMO + 1]).is_err());
        // La barra con le sue regole.
        assert!(Richiesta::da_byte(br#"{"Barra":{"sessione":"a b","modello":null,"contesto":null,"cinque_ore":null,"sette_giorni":null}}"#).is_err());
        let e = EventoHook {
            sessione: "s".into(),
            tipo: TipoEvento::PermissionRequest,
            cartella: "a".into(),
            strumento: Some("Bash".into()),
            notifica: None,
            errore: None,
            riassunto: Some("x".repeat(2000)),
        };
        assert!(Richiesta::da_byte(&Richiesta::Evento(e).in_byte().unwrap()).is_ok());
    }

    #[test]
    fn risposta_andata_e_ritorno() {
        for r in [
            Risposta::Ricevuto,
            Risposta::Consenti,
            Risposta::Nega,
            Risposta::Nessuna,
        ] {
            assert_eq!(Risposta::da_byte(&r.in_byte()), Some(r));
        }
        assert_eq!(Risposta::da_byte(b"{\"hookSpecificOutput\":{}}"), None);
        assert_eq!(Risposta::da_byte(&[b'"'; 100]), None);
    }

    #[test]
    fn risposte_nuove_andata_e_ritorno() {
        assert_eq!(
            Risposta::da_byte(&Risposta::Attendi.in_byte()),
            Some(Risposta::Attendi)
        );
        for r in [
            RispostaUtente::Annulla,
            RispostaUtente::Testo("x".into()),
            RispostaUtente::Testo("riga 1\nriga 2".into()),
        ] {
            assert_eq!(RispostaUtente::da_byte_risposta(&r.in_byte().unwrap()), Some(r));
        }
        // Il testo non è mai una `Risposta`, e una `Risposta` non è mai una risposta dell'utente.
        assert_eq!(
            Risposta::da_byte(&RispostaUtente::Testo("x".into()).in_byte().unwrap()),
            None
        );
        for r in [Risposta::Attendi, Risposta::Consenti, Risposta::Ricevuto] {
            assert_eq!(RispostaUtente::da_byte_risposta(&r.in_byte()), None);
        }
        // 5000 caratteri di 4 byte stanno nel limite e si rileggono uguali.
        let lungo = RispostaUtente::Testo("𝄞".repeat(MASSIMO_TESTO));
        let b = lungo.in_byte().unwrap();
        assert!(b.len() <= RISPOSTA_MASSIMA, "{}", b.len());
        assert_eq!(RispostaUtente::da_byte_risposta(&b), Some(lungo));
        // Un testo costruito senza `testo_valido` e oltre il limite non parte (come `Richiesta`).
        assert_eq!(RispostaUtente::Testo("a".repeat(RISPOSTA_MASSIMA)).in_byte(), None);
        // Troppo lungo, vuoto, sporco: mai.
        for t in [
            "a".repeat(MASSIMO_TESTO + 1),
            String::new(),
            "a\u{202E}".into(),
            "  a".into(),
            "a\r\nb".into(),
        ] {
            let b = serde_json::to_vec(&serde_json::json!({ "Testo": t })).unwrap();
            assert_eq!(RispostaUtente::da_byte_risposta(&b), None, "{t:?}");
        }
        assert_eq!(
            RispostaUtente::da_byte_risposta(&vec![b' '; RISPOSTA_MASSIMA + 1]),
            None
        );
    }

    #[test]
    fn testo_valido_ai_confini() {
        assert_eq!(testo_valido("  ciao\r\n"), Some("ciao".into()));
        assert_eq!(testo_valido("\u{200B} \n"), None);
        let cinquemila = "è".repeat(MASSIMO_TESTO);
        assert_eq!(testo_valido(&cinquemila), Some(cinquemila.clone()));
        assert_eq!(testo_valido(&format!("{cinquemila}è")), None);
    }

    #[test]
    fn testo_risveglio_solo_dal_testo() {
        assert_eq!(
            testo_risveglio("ciao").as_deref(),
            Some("L'utente risponde dall'isola: ciao")
        );
        assert_eq!(
            testo_risveglio(" a\u{202E}\r\nb ").as_deref(),
            Some("L'utente risponde dall'isola: a\nb")
        );
        assert_eq!(testo_risveglio("   "), None);
        assert_eq!(testo_risveglio(""), None);
        let t = testo_risveglio("ciao").unwrap();
        for vietato in ["hookSpecificOutput", "decision", "systemMessage"] {
            assert!(!t.contains(vietato), "{vietato} in {t}");
        }
    }

    #[test]
    fn debug_di_risposta_senza_testo() {
        let r = RispostaUtente::Testo("SEGRETO".into());
        for d in [format!("{r:?}"), format!("{r:#?}")] {
            assert!(!d.contains("SEGRETO"), "{d}");
            assert!(d.contains("7 caratteri"), "{d}");
        }
        assert_eq!(format!("{:?}", RispostaUtente::Annulla), "Annulla");
    }

    #[test]
    fn evento_con_dati_riconvalidato() {
        use crate::evento::{evento_con_dati_da_json, DatiEvento};
        let stdin = r#"{"session_id":"s1","hook_event_name":"UserPromptSubmit","cwd":"C:\\x\\progetto","prompt":"fai i test"}"#;
        let (e, d) = evento_con_dati_da_json(stdin.as_bytes()).unwrap();
        let r = Richiesta::EventoConDati(e.clone(), d);
        assert_eq!(Richiesta::da_byte(&r.in_byte().unwrap()).unwrap(), r);
        // Dati vuoti: si manda `Evento`, quindi un `EventoConDati` vuoto non si accetta.
        let vuoto = Richiesta::EventoConDati(e.clone(), DatiEvento::default());
        assert!(Richiesta::da_byte(&vuoto.in_byte().unwrap()).is_err());
        // L'evento dentro si riconvalida come quello da solo.
        let mut storto = e;
        storto.cartella = "C:\\x".into();
        let dati = DatiEvento {
            richiesta: Some("x".into()),
            ..DatiEvento::default()
        };
        let b = Richiesta::EventoConDati(storto, dati).in_byte().unwrap();
        assert!(Richiesta::da_byte(&b).is_err());
    }
}
