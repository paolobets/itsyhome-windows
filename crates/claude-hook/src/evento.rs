//! Un evento degli hook di Claude Code, ridotto ai soli campi che servono (spec M3 §6.3).
//!
//! Il corpo si legge in una struttura grezza con i soli campi ammessi: `transcript_path` e simili
//! non vengono mai deserializzati, quindi non restano in memoria. Dal 16/12 (H1.1) si leggono
//! anche `prompt` e `last_assistant_message`, ma **solo** coi due visitatori `testo_tagliato` (la
//! richiesta pulita e tagliata a `MASSIMO_RICHIESTA`) e `finisce_con_domanda` (un booleano: del
//! testo non si tiene nulla); finiscono in `DatiEvento`, mai in `EventoHook`. Di `tool_input` si
//! tengono il riassunto di una `PermissionRequest` (comando, percorso, indirizzo o ricerca),
//! tagliato, e il solo nome del file di un `PreToolUse` che scrive (`file_di`).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;

/// Lunghezza massima della cartella.
const MASSIMO_CARTELLA: usize = 60;
/// Lunghezza massima del nome dello strumento.
const MASSIMO_STRUMENTO: usize = 40;
/// Lunghezza massima di `notifica` ed `errore`.
const ERRORE_MASSIMO: usize = 200;
/// Lunghezza massima del riassunto.
const MASSIMO_RIASSUNTO: usize = 2000;
/// Lunghezza massima della richiesta dell'utente (`DatiEvento::richiesta`).
pub const MASSIMO_RICHIESTA: usize = 400;
/// Lunghezza massima del nome del file (`DatiEvento::file`).
pub const MASSIMO_FILE: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TipoEvento {
    UserPromptSubmit,
    PreToolUse,
    PermissionRequest,
    Notification,
    Stop,
    StopFailure,
    SessionEnd,
}

/// L'evento ridotto: nessun testo di prompt, risposta o file. È anche il record che l'aiutante
/// manda per il tubo (`messaggio::RecordEvento`): chi lo riceve lo riconvalida con `convalida`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventoHook {
    pub sessione: String,
    pub tipo: TipoEvento,
    /// Ultimo componente di `cwd`.
    pub cartella: String,
    pub strumento: Option<String>,
    /// `notification_type` di una `Notification`.
    pub notifica: Option<String>,
    /// `error` di una `StopFailure`.
    pub errore: Option<String>,
    /// Solo per `PermissionRequest`: cosa lo strumento sta per fare.
    pub riassunto: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreEvento {
    /// JSON illeggibile, `session_id` mancante o strano.
    NonValido,
    /// Nome di evento che non gestiamo.
    Sconosciuto,
}

/// Un `session_id` si accetta se è di 1..=128 caratteri `[A-Za-z0-9_-]`.
pub(crate) fn sessione_valida(s: Option<&str>) -> Option<&str> {
    s.filter(|s| {
        (1..=128).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// Un testo; qualunque altro tipo JSON diventa `None` (senza costruirne l'albero).
pub(crate) fn solo_testo<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Option<String>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("un valore JSON")
        }
        fn visit_str<E: Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_owned()))
        }
        fn visit_string<E: Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_bool<E: Error>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E: Error>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E: Error>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E: Error>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
            while a.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
            while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    d.deserialize_any(V)
}

#[derive(Deserialize)]
struct Grezzo {
    #[serde(default, deserialize_with = "solo_testo")]
    session_id: Option<String>,
    #[serde(default, deserialize_with = "solo_testo")]
    hook_event_name: Option<String>,
    #[serde(default, deserialize_with = "solo_testo")]
    cwd: Option<String>,
    #[serde(default, deserialize_with = "solo_testo")]
    tool_name: Option<String>,
    #[serde(default, deserialize_with = "solo_testo")]
    notification_type: Option<String>,
    #[serde(default, deserialize_with = "solo_testo")]
    error: Option<String>,
    /// Si analizza solo per `PermissionRequest` e per il `PreToolUse` di uno strumento che scrive.
    #[serde(default)]
    tool_input: Option<Box<RawValue>>,
    /// Già pulito e tagliato; si tiene solo per `UserPromptSubmit`.
    #[serde(default, deserialize_with = "testo_tagliato")]
    prompt: Option<String>,
    /// Solo il booleano; vale solo per `Stop`.
    #[serde(default, deserialize_with = "finisce_con_domanda")]
    last_assistant_message: bool,
}

/// Vero se il testo, tolti gli spazi in fondo, finisce con «?» o «？»; qualunque altro tipo JSON è
/// falso. Il visitatore guarda il testo in prestito e restituisce solo il booleano: nessuna
/// `String` resta (H1-12).
fn finisce_con_domanda<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = bool;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("un valore JSON")
        }
        fn visit_str<E: Error>(self, v: &str) -> Result<bool, E> {
            Ok(v.trim_end().ends_with(['?', '？']))
        }
        fn visit_unit<E: Error>(self) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_bool<E: Error>(self, _: bool) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_i64<E: Error>(self, _: i64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_u64<E: Error>(self, _: u64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_f64<E: Error>(self, _: f64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<bool, A::Error> {
            while a.next_element::<IgnoredAny>()?.is_some() {}
            Ok(false)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<bool, A::Error> {
            while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(false)
        }
    }
    d.deserialize_any(V)
}

/// Un testo pulito (`testo_pulito_a_capo`) e **poi** tagliato a `MASSIMO_RICHIESTA` caratteri
/// (pre-flight P16: così chi lo riceve sa che è tagliato se ne ha esattamente 400). Vuoto dopo la
/// pulizia o non testo → `None`.
fn testo_tagliato<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(solo_testo(d)?.and_then(|t| {
        let pulito = gestione_protocollo::testo_pulito_a_capo(&t);
        (!pulito.is_empty()).then(|| taglia(&pulito, MASSIMO_RICHIESTA))
    }))
}

/// Al più `n` caratteri.
fn taglia(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// L'ultimo componente non vuoto di un percorso, con `/` o `\`.
fn ultimo_componente(percorso: &str) -> &str {
    percorso
        .split(['/', '\\'])
        .rfind(|p| !p.is_empty())
        .unwrap_or("")
}

fn cartella_di(cwd: &str) -> String {
    taglia(ultimo_componente(cwd), MASSIMO_CARTELLA)
}

/// Il nome del file (senza cartelle, al più `MASSIMO_FILE` caratteri) che uno strumento che scrive
/// sta per toccare: `file_path` o `notebook_path` per tutti e quattro (contesto D12, la doc non
/// nomina i campi di `MultiEdit` e `NotebookEdit`). Gli altri strumenti → `None`. Funzione a parte:
/// `riassunto` è dei permessi e non cambia (pre-flight P7).
fn file_di(strumento: &str, input: &RawValue) -> Option<String> {
    if !matches!(strumento, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
        return None;
    }
    // Gli altri campi (contenuti, modifiche) si saltano senza costruirli.
    #[derive(Deserialize)]
    struct Percorsi {
        #[serde(default, deserialize_with = "solo_testo")]
        file_path: Option<String>,
        #[serde(default, deserialize_with = "solo_testo")]
        notebook_path: Option<String>,
    }
    let p: Percorsi = serde_json::from_str(input.get()).ok()?;
    let percorso = p.file_path.or(p.notebook_path)?;
    // Il nome lo scrive Claude, non il file system: si ripulisce come ogni testo non fidato
    // (direzione, larghezza zero, a capo, ESC), come il titolo della barra.
    nome_pulito(ultimo_componente(&percorso))
}

/// Un nome di file non fidato: `testo_pulito`, al più `MASSIMO_FILE` caratteri, senza lo spazio
/// che il taglio può lasciare in fondo; vuoto → `None`. Ripulire un nome già pulito non lo cambia:
/// `DatiEvento::convalida` si appoggia a questo.
fn nome_pulito(nome: &str) -> Option<String> {
    let pulito = gestione_protocollo::testo_pulito(nome);
    let corto = taglia(&pulito, MASSIMO_FILE).trim_end().to_owned();
    (!corto.is_empty()).then_some(corto)
}

/// Una richiesta come la produce `testo_tagliato`: non vuota, senza caratteri invisibili né
/// controlli tranne `\n` e `\t`, senza U+2028/U+2029. Non si confronta con `testo_pulito_a_capo`
/// perché dopo il taglio a `MASSIMO_RICHIESTA` lo spazio in fondo resta (pre-flight P16).
fn richiesta_pulita(r: &str) -> bool {
    !r.is_empty()
        && !r.chars().any(|c| {
            gestione_protocollo::carattere_invisibile(c)
                || matches!(c, '\u{2028}' | '\u{2029}')
                || (c.is_control() && c != '\n' && c != '\t')
        })
}

/// Il campo di `tool_input` che dice cosa farà lo strumento.
fn riassunto(strumento: &str, input: &RawValue) -> Option<String> {
    let campo = match strumento {
        // Su Windows la shell di Claude Code si chiama `PowerShell`.
        "Bash" | "PowerShell" => "command",
        "Edit" | "MultiEdit" | "Write" | "Read" | "NotebookEdit" => "file_path",
        "WebFetch" => "url",
        "WebSearch" => "query",
        _ => return None,
    };
    #[derive(Deserialize)]
    struct Uno {
        #[serde(default, deserialize_with = "solo_testo")]
        v: Option<String>,
    }
    // Un solo campo per volta: si rinomina senza costruire l'albero del resto.
    let mut mappa: std::collections::HashMap<String, Box<RawValue>> =
        serde_json::from_str(input.get()).ok()?;
    let valore = mappa.remove(campo)?;
    let testo: Option<String> = serde_json::from_str::<Uno>(&format!("{{\"v\":{}}}", valore.get()))
        .ok()?
        .v;
    testo.map(|t| taglia(&t, MASSIMO_RIASSUNTO))
}

impl EventoHook {
    /// Le regole di `evento_da_json` applicate a un record già ridotto (quello arrivato per il
    /// tubo): sessione valida, lunghezze massime, cartella senza separatori, riassunto solo per
    /// `PermissionRequest`. Ciò che non le rispetta è rifiutato, non corretto.
    pub fn convalida(self) -> Result<EventoHook, ErroreEvento> {
        let lungo =
            |t: &Option<String>, n: usize| t.as_ref().is_some_and(|t| t.chars().count() > n);
        let ok = sessione_valida(Some(&self.sessione)).is_some()
            && self.cartella.chars().count() <= MASSIMO_CARTELLA
            && !self.cartella.contains(['/', '\\'])
            && !lungo(&self.strumento, MASSIMO_STRUMENTO)
            && !lungo(&self.notifica, ERRORE_MASSIMO)
            && !lungo(&self.errore, ERRORE_MASSIMO)
            && !lungo(&self.riassunto, MASSIMO_RIASSUNTO)
            && (self.riassunto.is_none() || self.tipo == TipoEvento::PermissionRequest);
        if ok {
            Ok(self)
        } else {
            Err(ErroreEvento::NonValido)
        }
    }
}

/// I dati che viaggiano accanto all'evento (H1.1), solo per tre tipi; tutti vuoti negli altri.
/// Arrivano per il tubo come `Richiesta::EventoConDati`, solo quando non sono vuoti, e chi li
/// riceve li riconvalida con `convalida`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatiEvento {
    /// Solo `Stop`: la risposta di Claude finisce con una domanda. Del testo non resta altro.
    #[serde(default)]
    pub domanda: bool,
    /// Solo `UserPromptSubmit`: la richiesta dell'utente, pulita e poi tagliata a
    /// `MASSIMO_RICHIESTA` caratteri.
    #[serde(default)]
    pub richiesta: Option<String>,
    /// Solo `PreToolUse` di `Edit`, `Write`, `MultiEdit`, `NotebookEdit`: il nome del file, senza
    /// cartelle.
    #[serde(default)]
    pub file: Option<String>,
}

/// A mano: della richiesta solo la lunghezza, del file solo se c'è (§1.5, H1-9).
impl std::fmt::Debug for DatiEvento {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let richiesta = match &self.richiesta {
            Some(r) => format!("{} caratteri", r.chars().count()),
            None => "nessuna".to_owned(),
        };
        let file = if self.file.is_some() { "sì" } else { "no" };
        f.debug_struct("DatiEvento")
            .field("domanda", &self.domanda)
            .field("richiesta", &format_args!("{richiesta}"))
            .field("file", &format_args!("{file}"))
            .finish()
    }
}

impl DatiEvento {
    /// Nessun dato: l'aiutante manda `Richiesta::Evento` come prima.
    pub fn vuoto(&self) -> bool {
        *self == DatiEvento::default()
    }

    /// Le regole di `evento_con_dati_da_json` applicate ai dati arrivati per il tubo, per l'evento
    /// di tipo `tipo`: `domanda` solo per `Stop`, `richiesta` solo per `UserPromptSubmit` (al più
    /// `MASSIMO_RICHIESTA`, non vuota e già pulita: `richiesta_pulita`), `file` solo per
    /// `PreToolUse` (senza `/` né `\`, già pulito e tagliato: `nome_pulito(f) == Some(f)`).
    /// Ciò che non le rispetta è rifiutato, non corretto.
    pub fn convalida(self, tipo: TipoEvento) -> Result<DatiEvento, ErroreEvento> {
        let ok = (!self.domanda || tipo == TipoEvento::Stop)
            && self.richiesta.as_ref().is_none_or(|r| {
                tipo == TipoEvento::UserPromptSubmit
                    && r.chars().count() <= MASSIMO_RICHIESTA
                    && richiesta_pulita(r)
            })
            && self.file.as_ref().is_none_or(|f| {
                tipo == TipoEvento::PreToolUse
                    && !f.contains(['/', '\\'])
                    && nome_pulito(f).as_ref() == Some(f)
            });
        if ok {
            Ok(self)
        } else {
            Err(ErroreEvento::NonValido)
        }
    }
}

/// Legge lo stdin di un hook di Claude Code (nell'aiutante) e lo riduce ai soli campi ammessi:
/// l'evento e, accanto, i suoi `DatiEvento` (vuoti fuori da `Stop`, `UserPromptSubmit` e
/// `PreToolUse` di uno strumento che scrive).
pub fn evento_con_dati_da_json(corpo: &[u8]) -> Result<(EventoHook, DatiEvento), ErroreEvento> {
    let g: Grezzo = serde_json::from_slice(corpo).map_err(|_| ErroreEvento::NonValido)?;
    let sessione = sessione_valida(g.session_id.as_deref())
        .ok_or(ErroreEvento::NonValido)?
        .to_owned();
    let tipo = match g
        .hook_event_name
        .as_deref()
        .ok_or(ErroreEvento::NonValido)?
    {
        "UserPromptSubmit" => TipoEvento::UserPromptSubmit,
        "PreToolUse" => TipoEvento::PreToolUse,
        "PermissionRequest" => TipoEvento::PermissionRequest,
        "Notification" => TipoEvento::Notification,
        "Stop" => TipoEvento::Stop,
        "StopFailure" => TipoEvento::StopFailure,
        "SessionEnd" => TipoEvento::SessionEnd,
        _ => return Err(ErroreEvento::Sconosciuto),
    };
    let riassunto = match (tipo, g.tool_name.as_deref(), g.tool_input.as_deref()) {
        (TipoEvento::PermissionRequest, Some(s), Some(i)) => riassunto(s, i),
        _ => None,
    };
    let file = match (tipo, g.tool_name.as_deref(), g.tool_input.as_deref()) {
        (TipoEvento::PreToolUse, Some(s), Some(i)) => file_di(s, i),
        _ => None,
    };
    let dati = DatiEvento {
        domanda: tipo == TipoEvento::Stop && g.last_assistant_message,
        richiesta: g.prompt.filter(|_| tipo == TipoEvento::UserPromptSubmit),
        file,
    };
    let evento = EventoHook {
        sessione,
        tipo,
        cartella: g.cwd.as_deref().map(cartella_di).unwrap_or_default(),
        strumento: g.tool_name.as_deref().map(|s| taglia(s, MASSIMO_STRUMENTO)),
        notifica: g
            .notification_type
            .as_deref()
            .map(|s| taglia(s, ERRORE_MASSIMO)),
        errore: g.error.as_deref().map(|s| taglia(s, ERRORE_MASSIMO)),
        riassunto,
    };
    Ok((evento, dati))
}

/// Legge lo stdin di un hook di Claude Code (nell'aiutante) e lo riduce ai soli campi ammessi:
/// l'evento di `evento_con_dati_da_json`, senza i dati accanto.
pub fn evento_da_json(corpo: &[u8]) -> Result<EventoHook, ErroreEvento> {
    evento_con_dati_da_json(corpo).map(|(e, _)| e)
}

#[cfg(test)]
mod test {
    use super::*;

    fn leggi(j: &str) -> Result<EventoHook, ErroreEvento> {
        evento_da_json(j.as_bytes())
    }

    #[test]
    fn solo_i_campi_necessari() {
        let e = leggi(
            r#"{"session_id":"s1","hook_event_name":"PermissionRequest","cwd":"C:\\lavoro\\a",
            "tool_name":"Bash","tool_input":{"command":"cargo test","description":"TESTO-DESCRIZIONE"},
            "prompt":"TESTO-PROMPT","transcript_path":"TESTO-TRASCRIZIONE",
            "last_assistant_message":"TESTO-RISPOSTA"}"#,
        )
        .unwrap();
        let d = format!("{e:?}");
        for ammesso in ["cargo test", "s1"] {
            assert!(d.contains(ammesso));
        }
        for vietato in [
            "TESTO-PROMPT",
            "TESTO-TRASCRIZIONE",
            "TESTO-RISPOSTA",
            "TESTO-DESCRIZIONE",
        ] {
            assert!(!d.contains(vietato), "{vietato} è rimasto nell'evento");
        }
    }

    #[test]
    fn tool_input_si_ignora_fuori_dal_permesso() {
        let e = leggi(
            r#"{"session_id":"s1","hook_event_name":"PreToolUse","tool_name":"Bash",
            "tool_input":{"command":"SEGRETO"}}"#,
        )
        .unwrap();
        assert_eq!(e.riassunto, None);
        assert!(!format!("{e:?}").contains("SEGRETO"));
    }

    #[test]
    fn cartella_e_l_ultimo_nome() {
        let c = |cwd: &str| {
            leggi(&format!(
                r#"{{"session_id":"s","hook_event_name":"Stop","cwd":{}}}"#,
                serde_json::to_string(cwd).unwrap()
            ))
            .unwrap()
            .cartella
        };
        assert_eq!(c("C:\\lavoro\\progetto-a"), "progetto-a");
        assert_eq!(c("/home/x/progetto-a/"), "progetto-a");
        assert_eq!(c(&"x".repeat(100)).chars().count(), 60);
    }

    #[test]
    fn riassunto_per_strumento() {
        let r = |strumento: &str, input: &str| {
            leggi(&format!(
                r#"{{"session_id":"s","hook_event_name":"PermissionRequest","tool_name":"{strumento}","tool_input":{input}}}"#
            ))
            .unwrap()
            .riassunto
        };
        assert_eq!(
            r("Bash", r#"{"command":"cargo test"}"#).as_deref(),
            Some("cargo test")
        );
        assert_eq!(
            r("PowerShell", r#"{"command":"Get-Date"}"#).as_deref(),
            Some("Get-Date")
        );
        assert_eq!(
            r("Write", r#"{"file_path":"src/a.rs","content":"corpo"}"#).as_deref(),
            Some("src/a.rs")
        );
        assert_eq!(
            r("WebFetch", r#"{"url":"https://x.it"}"#).as_deref(),
            Some("https://x.it")
        );
        assert_eq!(
            r("WebSearch", r#"{"query":"rust"}"#).as_deref(),
            Some("rust")
        );
        assert_eq!(r("Strano", r#"{"command":"x"}"#), None);
        assert_eq!(r("Bash", r#"{"altro":"x"}"#), None);
        let lungo = format!(r#"{{"command":"{}"}}"#, "a".repeat(3000));
        assert_eq!(r("Bash", &lungo).unwrap().chars().count(), 2000);
    }

    #[test]
    fn strumento_lungo_tagliato() {
        let e = leggi(&format!(
            r#"{{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"{}"}}"#,
            "t".repeat(90)
        ))
        .unwrap();
        assert_eq!(e.strumento.unwrap().chars().count(), 40);
    }

    #[test]
    fn session_id_strano_rifiutato() {
        for id in ["", &"a".repeat(129), "a/b", "a b"] {
            let j = format!(r#"{{"session_id":"{id}","hook_event_name":"Stop"}}"#);
            assert_eq!(leggi(&j), Err(ErroreEvento::NonValido), "{id:?}");
        }
        assert_eq!(
            leggi(r#"{"hook_event_name":"Stop"}"#),
            Err(ErroreEvento::NonValido)
        );
        assert_eq!(leggi("non json"), Err(ErroreEvento::NonValido));
        assert!(leggi(&format!(
            r#"{{"session_id":"{}","hook_event_name":"Stop"}}"#,
            "a".repeat(128)
        ))
        .is_ok());
    }

    #[test]
    fn evento_sconosciuto() {
        let j = r#"{"session_id":"s","hook_event_name":"SubagentStart"}"#;
        assert_eq!(leggi(j), Err(ErroreEvento::Sconosciuto));
    }

    #[test]
    fn notifica_ed_errore_tagliati_a_200_caratteri() {
        let lungo = "è".repeat(500);
        let e = leggi(&format!(
            r#"{{"session_id":"s","hook_event_name":"StopFailure","error":"{lungo}","notification_type":"{lungo}"}}"#
        ))
        .unwrap();
        for t in [e.errore.unwrap(), e.notifica.unwrap()] {
            assert_eq!(t.chars().count(), 200);
            assert!(t.chars().all(|c| c == 'è'));
        }
    }

    fn con_dati(j: &str) -> (EventoHook, DatiEvento) {
        evento_con_dati_da_json(j.as_bytes()).unwrap()
    }

    /// Un evento col campo `chiave` scritto come JSON (`valore`).
    fn json(tipo: &str, chiave: &str, valore: &serde_json::Value) -> String {
        serde_json::json!({
            "session_id": "s1",
            "hook_event_name": tipo,
            "cwd": "C:\\x\\progetto",
            chiave: valore,
        })
        .to_string()
    }

    /// Il record che l'aiutante manderebbe, in testo.
    fn record(e: &EventoHook, d: &DatiEvento) -> String {
        let r = crate::messaggio::Richiesta::EventoConDati(e.clone(), d.clone());
        String::from_utf8(r.in_byte().unwrap()).unwrap()
    }

    #[test]
    fn domanda_solo_booleano() {
        let stop = |v: serde_json::Value| con_dati(&json("Stop", "last_assistant_message", &v));
        let (e, d) = stop("Vuoi che proceda?  \n".into());
        assert!(d.domanda);
        let r = record(&e, &d);
        for testo in [format!("{e:?}"), format!("{d:?}"), format!("{d:#?}"), r] {
            assert!(!testo.contains("Vuoi"), "{testo}");
        }
        assert!(stop("Procedo？".into()).1.domanda, "punto di domanda largo");
        assert!(!stop("Fatto.".into()).1.domanda);
        assert!(!stop("Perché? Fatto.".into()).1.domanda);
        assert!(!stop(serde_json::json!(42)).1.domanda);
        assert!(!stop(serde_json::json!(["?"])).1.domanda);
        assert!(!con_dati(r#"{"session_id":"s1","hook_event_name":"Stop"}"#).1.domanda);
        // Fuori dallo `Stop` non vale.
        let (_, d) = con_dati(&json("Notification", "last_assistant_message", &"Ok?".into()));
        assert!(!d.domanda);
    }

    #[test]
    fn richiesta_tagliata_a_400() {
        let (_, d) = con_dati(&json("UserPromptSubmit", "prompt", &"a".repeat(1000).into()));
        assert_eq!(d.richiesta.as_deref(), Some("a".repeat(MASSIMO_RICHIESTA).as_str()));
        // Pulita prima del taglio: i caratteri invisibili in testa non rubano posto.
        let sporco = format!("\u{200B}\r\n{}", "b".repeat(1000));
        let (_, d) = con_dati(&json("UserPromptSubmit", "prompt", &sporco.clone().into()));
        assert_eq!(d.richiesta.as_deref(), Some("b".repeat(MASSIMO_RICHIESTA).as_str()));
        let (_, d) = con_dati(&json("UserPromptSubmit", "prompt", &"riga 1\r\nriga\u{202E} 2".into()));
        assert_eq!(d.richiesta.as_deref(), Some("riga 1\nriga 2"));
        // Lo stesso prompt su un altro evento non si tiene.
        let (_, d) = con_dati(&json("PreToolUse", "prompt", &sporco.into()));
        assert_eq!(d.richiesta, None);
        // Vuoto dopo la pulizia o non testo: niente.
        let (_, d) = con_dati(&json("UserPromptSubmit", "prompt", &"\u{200B} \n".into()));
        assert_eq!(d.richiesta, None);
        let (_, d) = con_dati(&json("UserPromptSubmit", "prompt", &serde_json::json!({"a": 1})));
        assert_eq!(d.richiesta, None);
    }

    #[test]
    fn solo_il_nome_del_file() {
        let usa = |strumento: &str, input: serde_json::Value| {
            let j = serde_json::json!({
                "session_id": "s1",
                "hook_event_name": "PreToolUse",
                "cwd": "C:\\x\\progetto",
                "tool_name": strumento,
                "tool_input": input,
            });
            con_dati(&j.to_string())
        };
        let (e, d) = usa(
            "Edit",
            serde_json::json!({"file_path": "C:\\Users\\segreto\\src\\lista.rs", "old_string": "a"}),
        );
        assert_eq!(d.file.as_deref(), Some("lista.rs"));
        let r = record(&e, &d);
        for vietato in ["segreto", "Users", "old_string"] {
            assert!(!r.contains(vietato), "{vietato} nel record: {r}");
        }
        assert_eq!(
            usa("NotebookEdit", serde_json::json!({"notebook_path": "/home/x/quaderno.ipynb"}))
                .1
                .file
                .as_deref(),
            Some("quaderno.ipynb")
        );
        assert_eq!(
            usa("Write", serde_json::json!({"file_path": "src/a.rs", "content": "x"})).1.file.as_deref(),
            Some("a.rs")
        );
        assert_eq!(
            usa("MultiEdit", serde_json::json!({"file_path": "C:/w/b.rs", "edits": []})).1.file.as_deref(),
            Some("b.rs")
        );
        assert_eq!(usa("Bash", serde_json::json!({"command": "ls x.rs"})).1.file, None);
        assert_eq!(usa("Read", serde_json::json!({"file_path": "a.rs"})).1.file, None);
        assert_eq!(usa("Edit", serde_json::json!({"file_path": 3})).1.file, None);
        let lungo = format!("C:\\w\\{}", "n".repeat(100));
        assert_eq!(
            usa("Edit", serde_json::json!({"file_path": lungo})).1.file.unwrap().chars().count(),
            MASSIMO_FILE
        );
        // Il nome lo scrive Claude: si ripulisce come un testo non fidato.
        let nome = |p: &str| usa("Edit", serde_json::json!({"file_path": p})).1.file;
        assert_eq!(nome("C:\\w\\a\u{202E}b\n.rs").as_deref(), Some("ab .rs"));
        assert_eq!(nome("C:\\w\\fattura\u{202E}fdp.exe").as_deref(), Some("fatturafdp.exe"));
        assert_eq!(nome("a\u{1b}[31mb.rs").as_deref(), Some("a [31mb.rs"));
        assert_eq!(nome("C:\\w\\\u{200B}\n "), None);
        // Il taglio non lascia uno spazio in fondo.
        let spazio = format!("{} coda.rs", "n".repeat(MASSIMO_FILE - 1));
        assert_eq!(nome(&spazio), Some("n".repeat(MASSIMO_FILE - 1)));
        // Fuori dal `PreToolUse` non si tiene.
        let j = r#"{"session_id":"s1","hook_event_name":"PermissionRequest","tool_name":"Edit","tool_input":{"file_path":"a.rs"}}"#;
        assert_eq!(con_dati(j).1.file, None);
    }

    #[test]
    fn dati_vuoti_senza_campi_nuovi() {
        let permesso = r#"{"session_id":"s1","hook_event_name":"PermissionRequest","cwd":"C:\\x\\a",
            "tool_name":"Bash","tool_input":{"command":"ls"},"prompt":"P","last_assistant_message":"Ok?"}"#;
        let bash = r#"{"session_id":"s1","hook_event_name":"PreToolUse","tool_name":"Bash",
            "tool_input":{"command":"ls","file_path":"a.rs"}}"#;
        for j in [permesso, bash] {
            let (e, d) = con_dati(j);
            assert_eq!(d, DatiEvento::default());
            assert!(d.vuoto());
            assert_eq!(evento_da_json(j.as_bytes()).unwrap(), e);
        }
        assert!(!DatiEvento { domanda: true, ..DatiEvento::default() }.vuoto());
        assert!(!DatiEvento { file: Some("a".into()), ..DatiEvento::default() }.vuoto());
        assert_eq!(
            evento_con_dati_da_json(b"[").map(|_| ()),
            Err(ErroreEvento::NonValido)
        );
    }

    #[test]
    fn convalida_dei_campi_nuovi() {
        use crate::messaggio::Richiesta;
        let d = |domanda: bool, richiesta: Option<String>, file: Option<&str>| DatiEvento {
            domanda,
            richiesta,
            file: file.map(Into::into),
        };
        let buoni = [
            (TipoEvento::Stop, d(true, None, None)),
            (TipoEvento::UserPromptSubmit, d(false, Some("r".repeat(400)), None)),
            (TipoEvento::UserPromptSubmit, d(false, Some("riga 1\n\triga 2 ".into()), None)),
            (TipoEvento::PreToolUse, d(false, None, Some(&"f".repeat(80)))),
            (TipoEvento::PreToolUse, d(false, None, Some("a b.rs"))),
        ];
        let cattivi = [
            (TipoEvento::PreToolUse, d(true, None, None)),
            (TipoEvento::UserPromptSubmit, d(false, Some("r".repeat(401)), None)),
            (TipoEvento::Stop, d(false, Some("r".into()), None)),
            (TipoEvento::PreToolUse, d(false, None, Some("a\\b.rs"))),
            (TipoEvento::PreToolUse, d(false, None, Some("a/b.rs"))),
            (TipoEvento::PreToolUse, d(false, None, Some(&"f".repeat(81)))),
            (TipoEvento::Stop, d(false, None, Some("a.rs"))),
            // Nome del file sporco o vuoto: un cliente che non è l'aiutante.
            (TipoEvento::PreToolUse, d(false, None, Some("a\u{202E}b.rs"))),
            (TipoEvento::PreToolUse, d(false, None, Some("a\nb.rs"))),
            (TipoEvento::PreToolUse, d(false, None, Some("a\u{1b}b.rs"))),
            (TipoEvento::PreToolUse, d(false, None, Some("a  b.rs"))),
            (TipoEvento::PreToolUse, d(false, None, Some("a.rs "))),
            (TipoEvento::PreToolUse, d(false, None, Some(""))),
            // Richiesta vuota o sporca.
            (TipoEvento::UserPromptSubmit, d(false, Some(String::new()), None)),
            (TipoEvento::UserPromptSubmit, d(false, Some("a\u{202E}b".into()), None)),
            (TipoEvento::UserPromptSubmit, d(false, Some("a\u{1b}[2Jb".into()), None)),
            (TipoEvento::UserPromptSubmit, d(false, Some("a\r\nb".into()), None)),
            (TipoEvento::UserPromptSubmit, d(false, Some("a\u{2028}b".into()), None)),
        ];
        let evento = |tipo| EventoHook {
            sessione: "s1".into(),
            tipo,
            cartella: "a".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        };
        for (tipo, dati) in buoni {
            assert_eq!(dati.clone().convalida(tipo), Ok(dati.clone()));
            let b = Richiesta::EventoConDati(evento(tipo), dati).in_byte().unwrap();
            assert!(Richiesta::da_byte(&b).is_ok(), "{tipo:?}");
        }
        for (tipo, dati) in cattivi {
            assert_eq!(dati.clone().convalida(tipo), Err(ErroreEvento::NonValido), "{tipo:?} {dati:?}");
            let b = Richiesta::EventoConDati(evento(tipo), dati).in_byte().unwrap();
            assert!(Richiesta::da_byte(&b).is_err(), "{tipo:?}");
        }
        // Una chiave estranea nei dati.
        let estranea = r#"{"EventoConDati":[{"sessione":"s1","tipo":"Stop","cartella":"a","strumento":null,"notifica":null,"errore":null,"riassunto":null},{"domanda":true,"prompt":"x"}]}"#;
        assert!(Richiesta::da_byte(estranea.as_bytes()).is_err());
        assert!(Richiesta::da_byte(estranea.replace(",\"prompt\":\"x\"", "").as_bytes()).is_ok());
    }

    #[test]
    fn debug_senza_contenuti() {
        let d = DatiEvento {
            domanda: true,
            richiesta: Some("SEGRETO nella richiesta".into()),
            file: Some("SEGRETO.rs".into()),
        };
        for testo in [format!("{d:?}"), format!("{d:#?}")] {
            assert!(!testo.contains("SEGRETO"), "{testo}");
            assert!(testo.contains("23 caratteri") && testo.contains("sì"), "{testo}");
        }
    }

    #[test]
    fn notifica_ed_errore_letti() {
        let n = leggi(r#"{"session_id":"s","hook_event_name":"Notification","notification_type":"idle_prompt"}"#)
            .unwrap();
        assert_eq!(n.notifica.as_deref(), Some("idle_prompt"));
        let f = leggi(r#"{"session_id":"s","hook_event_name":"StopFailure","error":"rate_limit"}"#)
            .unwrap();
        assert_eq!(f.errore.as_deref(), Some("rate_limit"));
    }
}
