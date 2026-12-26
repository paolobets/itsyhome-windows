//! Il client HTTP: UN solo punto di rete, `manda`, che esegue soltanto le richieste costruite da
//! `chiamate::Chiamata`. Il test `sorgente_senza_scritture` (in `lib.rs`) controlla che in questo
//! file ci siano una sola lettura e una sola POST, e che la rete non si usi altrove.
//!
//! Solo HTTPS, certificato verificato con le radici del sistema (o con quelle di `SSL_CERT_FILE` e
//! `SSL_CERT_DIR`, se impostate), nessun reindirizzamento seguito, nessun proxy dall'ambiente, tetto a
//! ogni risposta. Il client si crea per un giro di letture e si
//! lascia andare subito dopo.

use crate::chiamate::{Chiamata, Etichetta, IdCalendario, Invio, TETTO};
use crate::modello::{self, CalendarioLetto, EventoLetto, Pagina, RispostaToken};
use crate::segreto::Segreto;
use chrono::{DateTime, Utc};
use std::sync::Arc;
use std::time::Duration;
use url::{Position, Url};
use zeroize::Zeroizing;

const USER_AGENT: &str = "ItsyHome-Assistente";
const TIMEOUT: Duration = Duration::from_secs(15);
/// Quante pagine si seguono al più, per un calendario o per l'elenco dei calendari (D13).
const MAX_PAGINE: usize = 4;
/// Quanti calendari si leggono al più.
const MAX_CALENDARI: usize = 10;

/// Perché una richiesta non è riuscita. Le frasi sono fisse: mai un segreto, un indirizzo o il corpo
/// della risposta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreGoogle {
    /// Il refresh token (o il codice) non vale più: si ricollega.
    ConcessioneScaduta,
    /// Google non accetta id o segreto del client.
    ClientRifiutato,
    /// L'access token non vale più: si rinnova.
    AccessoScaduto,
    Negato,
    TroppeRichieste,
    Rete,
    Servizio(u16),
    /// La risposta non torna, oppure la richiesta non è mai partita: un segreto che non può stare in
    /// un'intestazione o in un modulo, o una chiamata che non è di `token`.
    Formato,
}

impl std::fmt::Display for ErroreGoogle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErroreGoogle::ConcessioneScaduta => "Il collegamento con Google è scaduto o è stato revocato: ricollega l'account.",
            ErroreGoogle::ClientRifiutato => "Google non accetta il file del client: controlla che sia quello giusto.",
            ErroreGoogle::AccessoScaduto => "L'accesso a Google non è più valido.",
            ErroreGoogle::Negato => {
                "Google ha rifiutato la lettura: controlla che le API Calendar e Gmail siano attive nel progetto."
            }
            ErroreGoogle::TroppeRichieste => "Troppe richieste a Google: riprovo più tardi.",
            ErroreGoogle::Rete => "Non riesco a raggiungere Google.",
            ErroreGoogle::Servizio(codice) => return write!(f, "Google ha risposto con un errore ({codice})."),
            ErroreGoogle::Formato => "La risposta di Google non è nel formato atteso.",
        })
    }
}

impl std::error::Error for ErroreGoogle {}

pub struct ClientGoogle {
    agente: ureq::Agent,
    /// La porta del server finto; `None` per Google.
    finto: Option<u16>,
}

impl std::fmt::Debug for ClientGoogle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientGoogle").field("finto", &self.finto).finish_non_exhaustive()
    }
}

/// Le radici dei certificati del sistema (come `api-claude`); quelle illeggibili si saltano. Se
/// `SSL_CERT_FILE` o `SSL_CERT_DIR` sono impostate, `load_native_certs` legge quelle **al posto**
/// dell'archivio del sistema.
fn radici_del_sistema() -> ureq::tls::RootCerts {
    let trovate = rustls_native_certs::load_native_certs();
    let certificati: Vec<ureq::tls::Certificate<'static>> =
        trovate.certs.iter().map(|c| ureq::tls::Certificate::from_der(c.as_ref()).to_owned()).collect();
    ureq::tls::RootCerts::Specific(Arc::new(certificati))
}

/// ATTENZIONE: `ureq` a livello TRACE scrive nei log percorsi, intestazioni e corpi: token e id dei
/// calendari (spesso email) compresi.
/// Qualunque logger futuro deve tenere `ureq` sotto TRACE.
fn agente(solo_https: bool) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(radici_del_sistema())
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::config::Config::builder()
        .https_only(solo_https)
        // Un reindirizzamento non si segue mai (porterebbe i token altrove): si legge come risposta.
        .max_redirects(0)
        .max_redirects_will_error(false)
        // Le risposte di errore le leggiamo noi dal codice di stato.
        .http_status_as_error(false)
        // Niente proxy dall'ambiente: i token vanno dritti a Google.
        .proxy(None)
        .timeout_global(Some(TIMEOUT))
        .user_agent(USER_AGENT)
        .tls_config(tls)
        .build()
        .new_agent()
}

/// Il client vero: gli host di `chiamate`, solo HTTPS.
pub fn google() -> ClientGoogle {
    ClientGoogle { agente: agente(true), finto: None }
}

/// Il client di prova: le stesse richieste, ma tutte verso `http://127.0.0.1:<porta>`.
pub fn finto(base: &str) -> Result<ClientGoogle, String> {
    let porta = base
        .trim()
        .trim_end_matches('/')
        .strip_prefix("http://127.0.0.1:")
        .ok_or("l'indirizzo di prova deve essere http://127.0.0.1:<porta>")?;
    // Solo cifre: `parse` da solo accetterebbe anche «+1».
    let cifre = porta.bytes().all(|b| b.is_ascii_digit());
    match porta.parse::<u16>() {
        Ok(porta) if cifre && porta != 0 => Ok(ClientGoogle { agente: agente(false), finto: Some(porta) }),
        _ => Err("la porta dell'indirizzo di prova non è valida".to_owned()),
    }
}

impl ClientGoogle {
    /// Scambio del codice o rinnovo. Ogni altra chiamata è `Formato`, e non parte.
    pub fn token(&self, c: &Chiamata) -> Result<RispostaToken, ErroreGoogle> {
        self.token_o_resto(c).map_err(|(e, _)| e)
    }

    /// Come [`ClientGoogle::token`]; con l'errore torna il token di una risposta scartata, se c'era.
    pub(crate) fn token_o_resto(&self, c: &Chiamata) -> Result<RispostaToken, (ErroreGoogle, Option<Segreto>)> {
        if !matches!(c, Chiamata::Scambio { .. } | Chiamata::Rinnovo { .. }) {
            return Err((ErroreGoogle::Formato, None));
        }
        modello::leggi_token(&self.manda(c).map_err(|e| (e, None))?)
    }

    /// Basta il codice 2xx: il corpo non si legge, l'accesso è già revocato.
    pub fn revoca(&self, token: &Segreto) -> Result<(), ErroreGoogle> {
        self.manda(&Chiamata::Revoca { token }).map(|_| ())
    }

    /// I calendari che Paolo tiene accesi, al più 10; il principale per primo, così non resta fuori.
    pub fn calendari(&self, accesso: &Segreto) -> Result<Vec<CalendarioLetto>, ErroreGoogle> {
        let mut tutti =
            pagine(|pagina| modello::leggi_calendari(&self.manda(&Chiamata::Calendari { accesso, pagina })?))?;
        tutti.sort_by_key(|(principale, _)| !principale);
        tutti.truncate(MAX_CALENDARI);
        Ok(tutti.into_iter().map(|(_, c)| c).collect())
    }

    pub fn eventi(
        &self,
        accesso: &Segreto,
        c: &IdCalendario,
        da: DateTime<Utc>,
        a: DateTime<Utc>,
    ) -> Result<Vec<EventoLetto>, ErroreGoogle> {
        pagine(|pagina| {
            modello::leggi_eventi(&self.manda(&Chiamata::Eventi { accesso, calendario: c, da, a, pagina })?)
        })
    }

    /// Le conversazioni non lette; `None` se Google non dice il numero.
    pub fn non_lette(&self, accesso: &Segreto, e: Etichetta) -> Result<Option<u32>, ErroreGoogle> {
        modello::leggi_non_lette(&self.manda(&Chiamata::Etichetta { accesso, quale: e })?)
    }

    /// L'unico punto di rete. Restituisce il corpo di una risposta 2xx (vuoto per la revoca).
    fn manda(&self, c: &Chiamata) -> Result<Zeroizing<Vec<u8>>, ErroreGoogle> {
        let r = c.richiesta().ok_or(ErroreGoogle::Formato)?;
        let indirizzo = self.dove(&r.indirizzo);
        let (esito, accesso) = match &r.invio {
            Invio::Lettura(token) => {
                let token = intestazione(token).ok_or(ErroreGoogle::Formato)?;
                (self.agente.get(indirizzo).header("authorization", token.as_str()).call(), false)
            }
            Invio::Modulo(modulo) => {
                let post = self.agente.post(indirizzo).header("content-type", "application/x-www-form-urlencoded");
                (post.send(modulo.as_bytes()), true)
            }
        };
        let mut risposta = esito.map_err(|_| ErroreGoogle::Rete)?;
        let codice = risposta.status().as_u16();
        let riuscita = (200..=299).contains(&codice);
        if riuscita && matches!(c, Chiamata::Revoca { .. }) {
            return Ok(Zeroizing::default());
        }
        let tetto = if riuscita { r.tetto } else { TETTO };
        let corpo = risposta.body_mut().with_config().limit(tetto).read_to_vec().map(Zeroizing::new);
        if !riuscita {
            return Err(modello::errore(codice, accesso, &corpo.unwrap_or_default()));
        }
        corpo.map_err(|e| match e {
            ureq::Error::BodyExceedsLimit(_) => ErroreGoogle::Formato,
            _ => ErroreGoogle::Rete,
        })
    }

    /// L'indirizzo com'è, oppure lo stesso percorso sul server finto.
    fn dove(&self, indirizzo: &Url) -> String {
        match self.finto {
            None => indirizzo.as_str().to_owned(),
            Some(porta) => format!("http://127.0.0.1:{porta}{}", &indirizzo[Position::BeforePath..]),
        }
    }
}

/// `Bearer <token>`; `None` se il token non può stare in un'intestazione.
fn intestazione(token: &Segreto) -> Option<Zeroizing<String>> {
    let token = token.testo().filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))?;
    Some(Zeroizing::new(format!("Bearer {token}")))
}

/// Segue le pagine, al più [`MAX_PAGINE`]. Una che fallisce fa fallire tutto: mai un elenco a metà
/// preso per intero.
fn pagine<T>(una: impl Fn(Option<&str>) -> Result<Pagina<T>, ErroreGoogle>) -> Result<Vec<T>, ErroreGoogle> {
    let mut tutti = Vec::new();
    let mut prossima: Option<String> = None;
    for _ in 0..MAX_PAGINE {
        let letta = una(prossima.as_deref())?;
        tutti.extend(letta.elementi);
        prossima = letta.prossima;
        if prossima.is_none() {
            break;
        }
    }
    Ok(tutti)
}

#[cfg(test)]
mod test {
    use super::*;

    /// H3-8: la configurazione del client vero, che le prove col server finto non toccano.
    #[test]
    fn client_vero_configurato() {
        let g = google();
        let c = g.agente.config();
        assert!(c.https_only(), "solo HTTPS");
        assert!(c.proxy().is_none(), "nessun proxy, nemmeno dall'ambiente");
        assert_eq!((c.max_redirects(), c.max_redirects_will_error()), (0, false));
        assert!(!c.http_status_as_error());
        assert_eq!(c.timeouts().global, Some(Duration::from_secs(15)));
        assert!(!c.tls_config().disable_verification(), "il certificato si verifica");
        // Le radici dipendono dall'archivio della macchina: si pretendono solo dove gira isola.
        #[cfg(windows)]
        assert!(matches!(c.tls_config().root_certs(), ureq::tls::RootCerts::Specific(r) if !r.is_empty()), "nessuna radice");
        let u = Url::parse("https://www.googleapis.com/calendar/v3/x?a=b%20c").unwrap();
        assert_eq!(g.dove(&u), "https://www.googleapis.com/calendar/v3/x?a=b%20c", "mai verso il server finto");
    }

    /// Senza un proxy nell'ambiente la prova qui sopra passerebbe anche con la configurazione di serie:
    /// la si ripete in un processo che ne ha uno.
    #[test]
    fn proxy_dell_ambiente_ignorato() {
        let esito = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "client::test::client_vero_configurato"])
            .envs(["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY"].map(|n| (n, "http://127.0.0.1:9")))
            .output()
            .unwrap();
        let testo = String::from_utf8_lossy(&esito.stdout);
        assert!(esito.status.success() && testo.contains("1 passed"), "{testo}");
    }
}
