//! L'elenco chiuso delle richieste a Google (spec §4.6). Ogni variante costruisce da sé metodo,
//! host, percorso, parametri e tetto della risposta: chi chiama non passa mai un indirizzo.
//!
//! Fonti, lette il 26/12/2026:
//! - https://developers.google.com/identity/protocols/oauth2/native-app: scambio, rinnovo e revoca;
//!   ritorno su `http://127.0.0.1:<porta>`; `client_secret` è facoltativo (D2);
//! - https://developers.google.com/workspace/calendar/api/v3/reference/events/list e
//!   https://developers.google.com/workspace/calendar/api/v3/reference/calendarList/list: parametri;
//!   `maxAttendees=1` rende il solo partecipante; un `fields` errato dà 400;
//! - https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.labels/get: ammesso
//!   con `gmail.labels`.

use crate::segreto::Segreto;
use chrono::{DateTime, SecondsFormat, Utc};
use url::Url;
use zeroize::Zeroizing;

const HOST_ACCESSO: &str = "oauth2.googleapis.com";
const HOST_CALENDARIO: &str = "www.googleapis.com";
const HOST_GMAIL: &str = "gmail.googleapis.com";

/// Tetto della risposta con gli eventi.
const TETTO_EVENTI: u64 = 2 * 1024 * 1024;
/// Tetto di tutte le altre risposte, errori compresi.
pub(crate) const TETTO: u64 = 64 * 1024;

const CAMPI_CALENDARI: &str = "nextPageToken,items(id,summary,summaryOverride,selected,primary)";
const CAMPI_EVENTI: &str =
    "nextPageToken,items(id,summary,start,end,status,eventType,htmlLink,attendees(self,responseStatus))";

/// Il client «Desktop app» di Paolo: l'id e, se il file lo porta, il segreto.
pub struct Client {
    pub id: String,
    pub segreto: Option<Segreto>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("con_segreto", &self.segreto.is_some()).finish_non_exhaustive()
    }
}

/// L'id di un calendario, già controllato. Contiene spesso un indirizzo email: `Debug` non lo dice.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct IdCalendario(String);

impl IdCalendario {
    /// 1–1024 caratteri, nessuno di controllo. «.» e «..» da soli non passano: in un percorso non
    /// sono un nome, e nessuna codifica li farebbe restare un segmento.
    pub fn nuovo(s: &str) -> Option<IdCalendario> {
        let lungo = s.chars().count();
        let valido = (1..=1024).contains(&lungo) && !s.chars().any(char::is_control) && s != "." && s != "..";
        valido.then(|| IdCalendario(s.to_owned()))
    }

    /// L'id com'è, per riconoscere un calendario: spesso è un indirizzo email, mai in un log.
    pub fn testo(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for IdCalendario {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IdCalendario(…)")
    }
}

/// Le etichette di Gmail che si leggono, e nessun'altra.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Etichetta {
    Inbox,
    Personal,
    Updates,
    Promotions,
}

impl Etichetta {
    fn id(self) -> &'static str {
        match self {
            Etichetta::Inbox => "INBOX",
            Etichetta::Personal => "CATEGORY_PERSONAL",
            Etichetta::Updates => "CATEGORY_UPDATES",
            Etichetta::Promotions => "CATEGORY_PROMOTIONS",
        }
    }
}

/// Tutto ciò che isola può chiedere a Google.
pub enum Chiamata<'a> {
    Scambio { client: &'a Client, codice: &'a Segreto, verifier: &'a Segreto, porta: u16 },
    Rinnovo { client: &'a Client, refresh: &'a Segreto },
    Revoca { token: &'a Segreto },
    Calendari { accesso: &'a Segreto, pagina: Option<&'a str> },
    Eventi { accesso: &'a Segreto, calendario: &'a IdCalendario, da: DateTime<Utc>, a: DateTime<Utc>, pagina: Option<&'a str> },
    Etichetta { accesso: &'a Segreto, quale: Etichetta },
}

impl std::fmt::Debug for Chiamata<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Chiamata::Scambio { .. } => f.write_str("Scambio"),
            Chiamata::Rinnovo { .. } => f.write_str("Rinnovo"),
            Chiamata::Revoca { .. } => f.write_str("Revoca"),
            Chiamata::Calendari { .. } => f.write_str("Calendari"),
            Chiamata::Eventi { .. } => f.write_str("Eventi"),
            Chiamata::Etichetta { quale, .. } => f.debug_tuple("Etichetta").field(quale).finish(),
        }
    }
}

/// Come parte una richiesta. Il metodo dipende da qui: solo un modulo va in POST, e i moduli li
/// fanno solo le tre chiamate dell'accesso.
pub(crate) enum Invio<'a> {
    /// GET col token nell'intestazione `Authorization`.
    Lettura(&'a Segreto),
    /// POST col modulo già codificato nel corpo.
    Modulo(Zeroizing<String>),
}

pub(crate) struct Richiesta<'a> {
    /// Sempre `https` e uno dei tre host. Non contiene mai un segreto.
    pub indirizzo: Url,
    pub invio: Invio<'a>,
    pub tetto: u64,
}

impl<'a> Chiamata<'a> {
    /// `None` se un segreto da mettere nel modulo non è testo: la richiesta non parte.
    pub(crate) fn richiesta(&self) -> Option<Richiesta<'a>> {
        match *self {
            Chiamata::Scambio { client, codice, verifier, porta } => {
                let ritorno = format!("http://127.0.0.1:{porta}");
                accesso(
                    "token",
                    &[
                        ("grant_type", Some("authorization_code")),
                        ("code", Some(codice.testo()?)),
                        ("code_verifier", Some(verifier.testo()?)),
                        ("redirect_uri", Some(&ritorno)),
                        ("client_id", Some(&client.id)),
                        ("client_secret", segreto_del_client(client)?),
                    ],
                )
            }
            Chiamata::Rinnovo { client, refresh } => accesso(
                "token",
                &[
                    ("grant_type", Some("refresh_token")),
                    ("refresh_token", Some(refresh.testo()?)),
                    ("client_id", Some(&client.id)),
                    ("client_secret", segreto_del_client(client)?),
                ],
            ),
            Chiamata::Revoca { token } => accesso("revoke", &[("token", Some(token.testo()?))]),
            Chiamata::Calendari { accesso, pagina } => lettura(
                accesso,
                HOST_CALENDARIO,
                &["calendar", "v3", "users", "me", "calendarList"],
                &[("minAccessRole", Some("reader")), ("fields", Some(CAMPI_CALENDARI)), ("pageToken", pagina)],
                TETTO,
            ),
            Chiamata::Eventi { accesso, calendario, da, a, pagina } => lettura(
                accesso,
                HOST_CALENDARIO,
                &["calendar", "v3", "calendars", &calendario.0, "events"],
                &[
                    ("timeMin", Some(&ora(da))),
                    ("timeMax", Some(&ora(a))),
                    ("singleEvents", Some("true")),
                    ("orderBy", Some("startTime")),
                    ("maxResults", Some("50")),
                    ("maxAttendees", Some("1")),
                    ("fields", Some(CAMPI_EVENTI)),
                    ("pageToken", pagina),
                ],
                TETTO_EVENTI,
            ),
            Chiamata::Etichetta { accesso, quale } => lettura(
                accesso,
                HOST_GMAIL,
                &["gmail", "v1", "users", "me", "labels", quale.id()],
                &[("fields", Some("threadsUnread"))],
                TETTO,
            ),
        }
    }
}

/// Un campo o un parametro; con `None` non parte affatto.
type Campo<'c> = (&'static str, Option<&'c str>);

/// RFC 3339 in UTC con la `Z`.
fn ora(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// `Some(None)` se il client non ha un segreto (D2), `None` se non è testo.
fn segreto_del_client(client: &Client) -> Option<Option<&str>> {
    match &client.segreto {
        None => Some(None),
        Some(s) => s.testo().map(Some),
    }
}

fn indirizzo(host: &str, segmenti: &[&str]) -> Option<Url> {
    let mut u = Url::parse(&format!("https://{host}")).ok()?;
    // Ogni voce resta un segmento solo: `/`, `?`, `#`, `%` e `\` vengono codificati.
    u.path_segments_mut().ok()?.extend(segmenti);
    Some(u)
}

fn lettura<'a>(
    accesso: &'a Segreto,
    host: &str,
    segmenti: &[&str],
    parametri: &[Campo],
    tetto: u64,
) -> Option<Richiesta<'a>> {
    let mut indirizzo = indirizzo(host, segmenti)?;
    indirizzo.query_pairs_mut().extend_pairs(parametri.iter().filter_map(|(n, v)| Some((n, (*v)?))));
    Some(Richiesta { indirizzo, invio: Invio::Lettura(accesso), tetto })
}

fn accesso<'a>(percorso: &str, campi: &[Campo]) -> Option<Richiesta<'a>> {
    // Il posto per tutto (al più tre caratteri per byte): un testo che cresce lascerebbe in memoria
    // copie non azzerate.
    let posto = campi.iter().map(|(n, v)| n.len() + 3 * v.map_or(0, str::len) + 2).sum();
    let mut modulo = url::form_urlencoded::Serializer::new(String::with_capacity(posto));
    modulo.extend_pairs(campi.iter().filter_map(|(n, v)| Some((n, (*v)?))));
    Some(Richiesta {
        indirizzo: indirizzo(HOST_ACCESSO, &[percorso])?,
        invio: Invio::Modulo(Zeroizing::new(modulo.finish())),
        tetto: TETTO,
    })
}

#[cfg(test)]
mod test {
    use super::*;
    use chrono::TimeZone;

    fn s(v: &str) -> Segreto {
        Segreto::nuovo(v.as_bytes().to_vec())
    }

    fn quando() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 26, 10, 0, 0).unwrap()
    }

    /// Metodo e indirizzo senza parametri.
    fn dove(c: &Chiamata) -> (&'static str, String) {
        let r = c.richiesta().unwrap();
        let metodo = match r.invio {
            Invio::Lettura(_) => "GET",
            Invio::Modulo(_) => "POST",
        };
        let mut u = r.indirizzo;
        u.set_query(None);
        (metodo, u.to_string())
    }

    /// H3-6: metodo, host e percorso di ogni variante.
    #[test]
    fn solo_indirizzi_in_elenco() {
        let (t, client) = (s("finto"), Client { id: "id".into(), segreto: None });
        let cal = IdCalendario::nuovo("primary").unwrap();
        let get = |p: &str| ("GET", p.to_owned());
        let post = |p: &str| ("POST", p.to_owned());
        let attesi = [
            (Chiamata::Scambio { client: &client, codice: &t, verifier: &t, porta: 1 }, post("https://oauth2.googleapis.com/token")),
            (Chiamata::Rinnovo { client: &client, refresh: &t }, post("https://oauth2.googleapis.com/token")),
            (Chiamata::Revoca { token: &t }, post("https://oauth2.googleapis.com/revoke")),
            (
                Chiamata::Calendari { accesso: &t, pagina: Some("p") },
                get("https://www.googleapis.com/calendar/v3/users/me/calendarList"),
            ),
            (
                Chiamata::Eventi { accesso: &t, calendario: &cal, da: quando(), a: quando(), pagina: None },
                get("https://www.googleapis.com/calendar/v3/calendars/primary/events"),
            ),
            (
                Chiamata::Etichetta { accesso: &t, quale: Etichetta::Inbox },
                get("https://gmail.googleapis.com/gmail/v1/users/me/labels/INBOX"),
            ),
            (
                Chiamata::Etichetta { accesso: &t, quale: Etichetta::Personal },
                get("https://gmail.googleapis.com/gmail/v1/users/me/labels/CATEGORY_PERSONAL"),
            ),
            (
                Chiamata::Etichetta { accesso: &t, quale: Etichetta::Updates },
                get("https://gmail.googleapis.com/gmail/v1/users/me/labels/CATEGORY_UPDATES"),
            ),
            (
                Chiamata::Etichetta { accesso: &t, quale: Etichetta::Promotions },
                get("https://gmail.googleapis.com/gmail/v1/users/me/labels/CATEGORY_PROMOTIONS"),
            ),
        ];
        for (chiamata, atteso) in &attesi {
            assert_eq!(&dove(chiamata), atteso, "{chiamata:?}");
        }
    }

    /// H3-6: la metà di `sorgente_senza_scritture` che guarda le varianti. Il `match` è senza `_`:
    /// una variante nuova non compila finché non si decide qui il suo metodo.
    #[test]
    fn post_solo_per_l_accesso() {
        let (t, client) = (s("finto"), Client { id: "id".into(), segreto: None });
        let cal = IdCalendario::nuovo("primary").unwrap();
        for c in [
            Chiamata::Scambio { client: &client, codice: &t, verifier: &t, porta: 1 },
            Chiamata::Rinnovo { client: &client, refresh: &t },
            Chiamata::Revoca { token: &t },
            Chiamata::Calendari { accesso: &t, pagina: None },
            Chiamata::Eventi { accesso: &t, calendario: &cal, da: quando(), a: quando(), pagina: None },
            Chiamata::Etichetta { accesso: &t, quale: Etichetta::Inbox },
        ] {
            let atteso = match c {
                Chiamata::Scambio { .. } | Chiamata::Rinnovo { .. } | Chiamata::Revoca { .. } => "POST",
                Chiamata::Calendari { .. } | Chiamata::Eventi { .. } | Chiamata::Etichetta { .. } => "GET",
            };
            assert_eq!(dove(&c).0, atteso, "{c:?}");
        }
    }

    /// `%XX` in byte, il resto com'è.
    fn decodifica(s: &str) -> String {
        let mut pezzi = s.split('%');
        let mut byte = pezzi.next().unwrap().as_bytes().to_vec();
        for p in pezzi {
            byte.push(u8::from_str_radix(&p[..2], 16).unwrap());
            byte.extend_from_slice(&p.as_bytes()[2..]);
        }
        String::from_utf8(byte).unwrap()
    }

    /// H3-6: qualunque id resta un segmento solo, sullo stesso host, e si rilegge uguale.
    #[test]
    fn id_ostile_un_solo_segmento() {
        let t = s("finto");
        let stampabili: String = (' '..='~').collect();
        for id in [
            "a/b", "a?b=c", "a#b", "a%2Fb", "../../users/me", "..%2f..", "%2e", "%2e%2e", ".%2E", "x/..", "a\\b", "paolo@example.com",
            "//evil.it/x", "https://evil.it", "a\u{202E}b", "è 日本", "...", stampabili.as_str(),
        ] {
            let cal = IdCalendario::nuovo(id).unwrap_or_else(|| panic!("{id}"));
            let r = Chiamata::Eventi { accesso: &t, calendario: &cal, da: quando(), a: quando(), pagina: None }.richiesta().unwrap();
            assert_eq!((r.indirizzo.scheme(), r.indirizzo.host_str(), r.indirizzo.port()), ("https", Some(HOST_CALENDARIO), None), "{id}");
            let segmenti: Vec<&str> = r.indirizzo.path_segments().unwrap().collect();
            assert_eq!(segmenti.len(), 5, "{id}: {}", r.indirizzo.path());
            assert_eq!((&segmenti[..3], segmenti[4]), (&["calendar", "v3", "calendars"][..], "events"), "{id}");
            assert_eq!(decodifica(segmenti[3]), id);
            assert!(segmenti[3].bytes().all(|b| b.is_ascii_graphic() && !b"/?#\\".contains(&b)), "{}", segmenti[3]);
        }
    }

    #[test]
    fn id_calendario_controllato() {
        for no in ["", ".", "..", "a\nb", "a\0", "\u{7f}", "\u{85}", &"a".repeat(1025)] {
            assert!(IdCalendario::nuovo(no).is_none(), "{no:?}");
        }
        assert!(IdCalendario::nuovo(&"è".repeat(1024)).is_some(), "si contano i caratteri");
    }

    /// Un segreto che non è testo non parte.
    #[test]
    fn segreto_non_testo_non_parte() {
        let (t, rotto) = (s("finto"), Segreto::nuovo(vec![0xFF]));
        let buono = Client { id: "id".into(), segreto: None };
        let cattivo = Client { id: "id".into(), segreto: Some(Segreto::nuovo(vec![0xFF])) };
        for c in [
            Chiamata::Scambio { client: &buono, codice: &rotto, verifier: &t, porta: 1 },
            Chiamata::Scambio { client: &buono, codice: &t, verifier: &rotto, porta: 1 },
            Chiamata::Rinnovo { client: &buono, refresh: &rotto },
            Chiamata::Rinnovo { client: &cattivo, refresh: &t },
            Chiamata::Revoca { token: &rotto },
        ] {
            assert!(c.richiesta().is_none(), "{c:?}");
        }
    }
}
