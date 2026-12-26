//! Le risposte di Google, nei soli campi che servono.
//!
//! Un campo che manca non diventa mai zero: è `None`, oppure l'elemento si scarta. Un elemento
//! dell'elenco che non torna (id assente, tipo sbagliato, date impossibili) si scarta da solo; un
//! corpo che non è un oggetto JSON, o un elenco che non è un elenco, è `Formato`.
//!
//! Fonti, lette il 26/12/2026:
//! - https://developers.google.com/identity/protocols/oauth2/native-app: risposte del token;
//! - https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.labels:
//!   `threadsUnread` = conversazioni non lette. Che ci sia per le etichette `CATEGORY_*` non è
//!   scritto: assente vale «non si sa»;
//! - https://developers.google.com/workspace/calendar/api/v3/reference/events e
//!   https://developers.google.com/workspace/calendar/api/v3/reference/events/list: una pagina può
//!   essere incompleta, lo dice `nextPageToken`;
//! - https://developers.google.com/workspace/calendar/api/guides/errors: motivi dei 403.

use crate::chiamate::IdCalendario;
use crate::client::ErroreGoogle;
use crate::segreto::Segreto;
use chrono::{DateTime, NaiveDate};
use serde_json::{Map, Value};

/// Quanto vale un access token se la risposta non dice `expires_in`.
const SCADENZA_NON_DETTA: u64 = 300;

pub struct RispostaToken {
    pub accesso: Segreto,
    /// Secondi, come li dice Google; `None` se non li dice (vedi [`RispostaToken::vale_per`]).
    pub scade_fra: Option<u64>,
    pub refresh: Option<Segreto>,
    /// `None` se manca: non si sa che cosa è stato concesso.
    pub scope: Option<String>,
    pub id_token: Option<Segreto>,
}

impl RispostaToken {
    /// Per quanti secondi usare l'access token: 5 minuti se Google non lo dice.
    pub fn vale_per(&self) -> u64 {
        self.scade_fra.unwrap_or(SCADENZA_NON_DETTA)
    }
}

impl std::fmt::Debug for RispostaToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RispostaToken")
            .field("scade_fra", &self.scade_fra)
            .field("con_refresh", &self.refresh.is_some())
            .field("con_scope", &self.scope.is_some())
            .field("con_id_token", &self.id_token.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct CalendarioLetto {
    pub id: IdCalendario,
    /// Il nome dato da Paolo, altrimenti quello del calendario; vuoto se manca.
    pub nome: String,
}

impl std::fmt::Debug for CalendarioLetto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CalendarioLetto(…)")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct EventoLetto {
    pub id: String,
    /// Com'è arrivato, da ripulire prima di mostrarlo; vuoto se manca.
    pub titolo: String,
    pub quando: QuandoLetto,
    /// Com'è arrivato: si controlla prima di aprirlo.
    pub link: Option<String>,
}

impl std::fmt::Debug for EventoLetto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventoLetto").field("quando", &self.quando).finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QuandoLetto {
    /// Ore Unix in secondi.
    Ore { inizio: i64, fine: i64 },
    /// Giorni interi; `al` è escluso.
    Giorni { dal: NaiveDate, al: NaiveDate },
}

impl std::fmt::Debug for QuandoLetto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            QuandoLetto::Ore { .. } => "Ore",
            QuandoLetto::Giorni { .. } => "Giorni",
        })
    }
}

/// Una pagina di un elenco, con il segno della successiva.
pub(crate) struct Pagina<T> {
    pub elementi: Vec<T>,
    pub prossima: Option<String>,
}

type Oggetto = Map<String, Value>;

/// Il corpo come oggetto JSON. L'annidamento ha il limite di `serde_json` (128): oltre è un errore,
/// non un panico.
fn oggetto(corpo: &[u8]) -> Result<Oggetto, ErroreGoogle> {
    match serde_json::from_slice(corpo) {
        Ok(Value::Object(o)) => Ok(o),
        _ => Err(ErroreGoogle::Formato),
    }
}

/// Un testo facoltativo: `Some(None)` se manca o è `null`, `None` se è di un altro tipo.
fn testo<'o>(o: &'o Oggetto, nome: &str) -> Option<Option<&'o str>> {
    match o.get(nome) {
        None | Some(Value::Null) => Some(None),
        Some(v) => v.as_str().map(Some),
    }
}

/// Un intero facoltativo non negativo, con le stesse regole.
fn intero(o: &Oggetto, nome: &str) -> Option<Option<u64>> {
    match o.get(nome) {
        None | Some(Value::Null) => Some(None),
        Some(v) => v.as_u64().map(Some),
    }
}

/// Un token: si sposta fuori dall'oggetto senza copiarlo. Vuoto o con caratteri che non stanno in
/// un'intestazione non è un token.
fn token(o: &mut Oggetto, nome: &str) -> Result<Option<Segreto>, ErroreGoogle> {
    match o.remove(nome) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let segreto = Segreto::nuovo(s.into_bytes());
            let buono = !segreto.byte().is_empty() && segreto.byte().iter().all(u8::is_ascii_graphic);
            if buono { Ok(Some(segreto)) } else { Err(ErroreGoogle::Formato) }
        }
        Some(_) => Err(ErroreGoogle::Formato),
    }
}

/// Tutto o niente: un campo del tipo sbagliato non lascia un accesso a metà. Con l'errore torna il
/// token che c'era comunque (il refresh, se c'è): chi ha appena scambiato un codice lo revoca.
pub(crate) fn leggi_token(corpo: &[u8]) -> Result<RispostaToken, (ErroreGoogle, Option<Segreto>)> {
    let mut o = oggetto(corpo).map_err(|e| (e, None))?;
    let tre = ["access_token", "refresh_token", "id_token"].map(|nome| token(&mut o, nome));
    match (tre, intero(&o, "expires_in"), testo(&o, "scope")) {
        ([Ok(Some(accesso)), Ok(refresh), Ok(id_token)], Some(scade_fra), Some(scope)) => {
            Ok(RispostaToken { accesso, scade_fra, refresh, scope: scope.map(str::to_owned), id_token })
        }
        ([accesso, refresh, _], ..) => Err((ErroreGoogle::Formato, refresh.ok().flatten().or(accesso.ok().flatten()))),
    }
}

/// Un elenco assente è vuoto (con `fields` Google può non mandarlo); di un altro tipo è `Formato`.
fn pagina<T>(corpo: &[u8], elemento: impl Fn(&Oggetto) -> Option<T>) -> Result<Pagina<T>, ErroreGoogle> {
    let o = oggetto(corpo)?;
    let elementi = match o.get("items") {
        None => Vec::new(),
        Some(v) => v.as_array().ok_or(ErroreGoogle::Formato)?.iter().filter_map(|v| elemento(v.as_object()?)).collect(),
    };
    let prossima = testo(&o, "nextPageToken").ok_or(ErroreGoogle::Formato)?;
    Ok(Pagina { elementi, prossima: prossima.filter(|p| !p.is_empty()).map(str::to_owned) })
}

/// I calendari mostrati (`selected` vero, detto da Google); `true` accanto a quello principale.
pub(crate) fn leggi_calendari(corpo: &[u8]) -> Result<Pagina<(bool, CalendarioLetto)>, ErroreGoogle> {
    pagina(corpo, |o| {
        if o.get("selected") != Some(&Value::Bool(true)) {
            return None;
        }
        let id = IdCalendario::nuovo(testo(o, "id")??)?;
        let (suo, dato) = (testo(o, "summary")?, testo(o, "summaryOverride")?);
        let nome = dato.filter(|n| !n.is_empty()).or(suo).unwrap_or_default().to_owned();
        Some((o.get("primary") == Some(&Value::Bool(true)), CalendarioLetto { id, nome }))
    })
}

/// Gli impegni: senza quelli annullati, rifiutati da Paolo e i luoghi di lavoro (D13).
pub(crate) fn leggi_eventi(corpo: &[u8]) -> Result<Pagina<EventoLetto>, ErroreGoogle> {
    pagina(corpo, |o| {
        let id = testo(o, "id")??;
        let annullato = testo(o, "status")? == Some("cancelled");
        let luogo = testo(o, "eventType")? == Some("workingLocation");
        if id.is_empty() || annullato || luogo || rifiutato(o)? {
            return None;
        }
        Some(EventoLetto {
            id: id.to_owned(),
            titolo: testo(o, "summary")?.unwrap_or_default().to_owned(),
            quando: quando(o)?,
            link: testo(o, "htmlLink")?.map(str::to_owned),
        })
    })
}

/// Paolo ha rifiutato l'invito? `None` se i partecipanti non sono nel formato atteso.
fn rifiutato(o: &Oggetto) -> Option<bool> {
    let partecipanti = match o.get("attendees") {
        None | Some(Value::Null) => return Some(false),
        Some(v) => v.as_array()?,
    };
    let mut rifiutato = false;
    for p in partecipanti {
        let p = p.as_object()?;
        let io = p.get("self").map_or(Some(false), Value::as_bool)?;
        rifiutato |= io && testo(p, "responseStatus")? == Some("declined");
    }
    Some(rifiutato)
}

/// Inizio e fine dello stesso tipo, la fine mai prima dell'inizio (per i giorni, `al` escluso,
/// almeno uno).
fn quando(o: &Oggetto) -> Option<QuandoLetto> {
    let (inizio, fine) = (o.get("start")?.as_object()?, o.get("end")?.as_object()?);
    if let Some(i) = testo(inizio, "dateTime")? {
        let (inizio, fine) = (istante(i)?, istante(testo(fine, "dateTime")??)?);
        return (fine >= inizio).then_some(QuandoLetto::Ore { inizio, fine });
    }
    let (dal, al) = (giorno(testo(inizio, "date")??)?, giorno(testo(fine, "date")??)?);
    (al > dal).then_some(QuandoLetto::Giorni { dal, al })
}

fn istante(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp())
}

/// `AAAA-MM-GG` esatto: `chrono` accetterebbe anche anni di più cifre, col segno.
fn giorno(s: &str) -> Option<NaiveDate> {
    if s.len() != 10 { None } else { NaiveDate::parse_from_str(s, "%Y-%m-%d").ok() }
}

/// `None` se Google non dice il numero.
pub(crate) fn leggi_non_lette(corpo: &[u8]) -> Result<Option<u32>, ErroreGoogle> {
    let n = intero(&oggetto(corpo)?, "threadsUnread").ok_or(ErroreGoogle::Formato)?;
    n.map(|n| u32::try_from(n).map_err(|_| ErroreGoogle::Formato)).transpose()
}

/// L'errore di una risposta non 2xx. `accesso`: la richiesta era di scambio, rinnovo o revoca, dove
/// `error` è un testo; nelle letture è un oggetto. Il motivo si guarda prima del codice, e un corpo
/// illeggibile lascia solo il codice.
pub(crate) fn errore(codice: u16, accesso: bool, corpo: &[u8]) -> ErroreGoogle {
    let corpo = oggetto(corpo).unwrap_or_default();
    if accesso && matches!(codice, 400 | 401) {
        match corpo.get("error").and_then(Value::as_str) {
            Some("invalid_grant") => return ErroreGoogle::ConcessioneScaduta,
            Some("invalid_client" | "unauthorized_client") => return ErroreGoogle::ClientRifiutato,
            _ => {}
        }
    }
    match codice {
        401 => ErroreGoogle::AccessoScaduto,
        429 => ErroreGoogle::TroppeRichieste,
        403 if troppe(&corpo) => ErroreGoogle::TroppeRichieste,
        403 => ErroreGoogle::Negato,
        altro => ErroreGoogle::Servizio(altro),
    }
}

/// Un 403 che è solo un limite, di frequenza o di quota: `error.errors[].reason`.
fn troppe(corpo: &Oggetto) -> bool {
    let motivi = corpo.get("error").and_then(|e| e.get("errors")).and_then(Value::as_array);
    motivi.is_some_and(|m| {
        m.iter().any(|v| {
            let motivo = v.get("reason").and_then(Value::as_str);
            matches!(motivo, Some("rateLimitExceeded" | "userRateLimitExceeded" | "quotaExceeded" | "dailyLimitExceeded"))
        })
    })
}
