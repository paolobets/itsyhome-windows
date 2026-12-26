//! Il collegamento dell'account (spec §4.5): si apre una porta su 127.0.0.1, il browser va alla
//! pagina di consenso di Google, il codice torna su quella porta e si scambia coi token.
//!
//! È l'unico punto di isola che apre una porta. Difese: porta scelta dal sistema e aperta prima del
//! browser, solo su 127.0.0.1; PKCE S256 (H3-1); `state` casuale confrontato a tempo costante e
//! ascoltatore chiuso al primo codice valido (H3-2); `Host` esatto, una sola forma di richiesta,
//! tetti di tempo, connessioni e byte (H3-3); pagine costanti, che non ripetono nulla di ciò che
//! arriva (H3-4).
//!
//! Fonti, lette il 26/12/2026:
//! - https://developers.google.com/identity/protocols/oauth2/native-app: ritorno su
//!   `http://127.0.0.1:<porta>` per «Desktop app»; verifier di 43–128 caratteri; S256; `state`;
//! - https://developers.google.com/identity/protocols/oauth2/web-server: `access_type`, `prompt`;
//! - https://openid.net/specs/openid-connect-core-1_0.html (§3.1.3.7) e
//!   https://developers.google.com/identity/openid-connect/openid-connect: la firma dell'`id_token`
//!   si può non verificare se arriva dal token endpoint su TLS; restano `iss`, `aud`, `azp`, `exp`.

use crate::chiamate::{Chiamata, Client};
use crate::client::{ClientGoogle, ErroreGoogle};
use crate::modello::RispostaToken;
use crate::segreto::Segreto;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::rand::SecureRandom;
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use url::{form_urlencoded, Url};
use zeroize::Zeroizing;

const CONSENSO: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const SCOPE_CALENDARIO: [&str; 2] = [
    "https://www.googleapis.com/auth/calendar.events.readonly",
    "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
];
/// Permetterebbe anche di modificare le etichette: `Chiamata` non ha nulla che lo faccia (H3-6).
const SCOPE_MAIL: &str = "https://www.googleapis.com/auth/gmail.labels";

/// Ogni quanto si guardano porta, dati in arrivo, «Annulla» e scadenze. Solo durante il collegamento.
const PASSO: Duration = Duration::from_millis(20);
const MAX_CODICE: usize = 2048;
const MAX_ID_TOKEN: usize = 16 * 1024;
const MAX_EMAIL: usize = 254;
/// OpenID Connect Core §2: al più 255 caratteri ASCII.
const MAX_SUB: usize = 255;
/// Un token che scade entro tanti secondi si rinnova prima di usarlo.
const MARGINE: i64 = 60;

const PAGINA_COLLEGATO: &str = "<!doctype html>\n<html lang=\"it\"><head><meta charset=\"utf-8\"><title>isola</title></head>\
<body><p>Google ha risposto. Torna a isola per vedere se il collegamento è riuscito. Puoi chiudere questa scheda.</p></body></html>\n";
const PAGINA_RIFIUTATO: &str = "<!doctype html>\n<html lang=\"it\"><head><meta charset=\"utf-8\"><title>isola</title></head>\
<body><p>Collegamento annullato. Puoi chiudere questa scheda.</p></body></html>\n";
const PAGINA_NON_COMPLETATO: &str = "<!doctype html>\n<html lang=\"it\"><head><meta charset=\"utf-8\"><title>isola</title></head>\
<body><p>Google non ha completato il collegamento. Puoi chiudere questa scheda e riprovare da isola.</p></body></html>\n";
const PAGINA_NO: &str = "<!doctype html>\n<html lang=\"it\"><head><meta charset=\"utf-8\"><title>isola</title></head>\
<body><p>Richiesta non valida.</p></body></html>\n";

/// Perché il collegamento non è riuscito. Le frasi sono fisse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreCollegamento {
    /// Fermato da isola («Annulla» o chiusura).
    Annullato,
    /// Negato nella pagina di Google.
    Rifiutato,
    /// Google è tornato con un altro errore. Quale, non si dice: il valore arriva da fuori.
    NonCompletato,
    Scaduto,
    TroppeConnessioni,
    Porta,
    Casuale,
}

impl ErroreCollegamento {
    pub fn frase(self) -> &'static str {
        match self {
            ErroreCollegamento::Annullato => "Collegamento interrotto.",
            ErroreCollegamento::Rifiutato => "Collegamento annullato.",
            ErroreCollegamento::NonCompletato => "Google non ha completato il collegamento. Riprova.",
            ErroreCollegamento::Scaduto => {
                "Dal browser non è arrivata risposta. Se Google ha bloccato l'accesso, aggiungi il tuo indirizzo agli utenti di test del progetto, poi riprova."
            }
            ErroreCollegamento::TroppeConnessioni => {
                "Troppe richieste estranee durante il collegamento: l'ho interrotto. Riprova."
            }
            ErroreCollegamento::Porta | ErroreCollegamento::Casuale => {
                "Non riesco a preparare il collegamento. Riprova; se succede ancora, riavvia il PC."
            }
        }
    }
}

impl std::fmt::Display for ErroreCollegamento {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.frase())
    }
}

impl std::error::Error for ErroreCollegamento {}

/// Quanto vive l'ascoltatore e quanto accetta.
#[derive(Debug, Clone, Copy)]
pub struct Limiti {
    pub in_tutto: Duration,
    pub connessioni: u32,
    /// Per l'intera connessione, non per ogni lettura.
    pub per_connessione: Duration,
    /// Richiesta e intestazioni insieme.
    pub byte: usize,
}

impl Limiti {
    pub const VERI: Limiti =
        Limiti { in_tutto: Duration::from_secs(300), connessioni: 20, per_connessione: Duration::from_secs(2), byte: 8192 };
}

/// La porta aperta e i valori casuali di un collegamento.
pub struct Attesa {
    ascolto: TcpListener,
    porta: u16,
    client_id: String,
    state: Segreto,
    verifier: Segreto,
}

impl std::fmt::Debug for Attesa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Attesa(…)")
    }
}

/// Il codice tornato dal browser, con ciò che serve per scambiarlo.
pub struct Codice {
    pub codice: Segreto,
    pub verifier: Segreto,
    pub porta: u16,
}

impl std::fmt::Debug for Codice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Codice(…)")
    }
}

/// L'account collegato. `agenda` e `mail` dicono che cosa è stato concesso davvero (D6).
pub struct Collegato {
    pub accesso: Accesso,
    pub refresh: Segreto,
    /// Chi è l'account: l'email può cambiare, questo no. Non si mostra e non si scrive nei log.
    pub sub: String,
    pub email: String,
    pub agenda: bool,
    pub mail: bool,
}

impl std::fmt::Debug for Collegato {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Collegato").field("agenda", &self.agenda).field("mail", &self.mail).finish_non_exhaustive()
    }
}

/// L'access token e l'ora Unix in cui scade: solo in memoria.
pub struct Accesso(Mutex<Option<(Segreto, i64)>>);

impl std::fmt::Debug for Accesso {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Accesso(…)")
    }
}

impl Attesa {
    /// Apre la porta e prepara i valori casuali. Il browser si apre dopo, con [`Attesa::indirizzo`].
    pub fn apri(client_id: &str) -> Result<Attesa, ErroreCollegamento> {
        let ascolto = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| ErroreCollegamento::Porta)?;
        ascolto.set_nonblocking(true).map_err(|_| ErroreCollegamento::Porta)?;
        let porta = ascolto.local_addr().map_err(|_| ErroreCollegamento::Porta)?.port();
        // 48 byte fanno 64 caratteri di base64url, tutti ammessi in un verifier.
        let (state, verifier) = (casuale::<32>()?, casuale::<48>()?);
        Ok(Attesa { ascolto, porta, client_id: client_id.to_owned(), state, verifier })
    }

    pub fn porta(&self) -> u16 {
        self.porta
    }

    /// L'indirizzo per il browser. Contiene `state`: mai in un log.
    pub fn indirizzo(&self) -> String {
        let scope = ["openid", "email", SCOPE_CALENDARIO[0], SCOPE_CALENDARIO[1], SCOPE_MAIL].join(" ");
        let mut u = Url::parse(CONSENSO).expect("indirizzo costante");
        u.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            // Lo stesso testo dello scambio (`Chiamata::Scambio`): Google li confronta.
            .append_pair("redirect_uri", &format!("http://127.0.0.1:{}", self.porta))
            .append_pair("response_type", "code")
            .append_pair("scope", &scope)
            .append_pair("state", self.state.testo().expect("base64url"))
            .append_pair("code_challenge", &sfida(self.verifier.byte()))
            .append_pair("code_challenge_method", "S256")
            // Per avere il refresh token, anche ricollegando.
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent");
        u.into()
    }

    /// Come [`Attesa::indirizzo`], per ricollegare l'account `email`: anche questo mai in un log.
    pub fn indirizzo_per(&self, email: &str) -> String {
        let mut u = Url::parse(&self.indirizzo()).expect("indirizzo costante");
        if !email.is_empty() {
            u.query_pairs_mut().append_pair("login_hint", email);
        }
        u.into()
    }

    /// Aspetta il browser. Una richiesta estranea riceve 400, si conta, e si continua. Consuma
    /// l'attesa: la porta si chiude prima ancora di rispondere al codice valido o all'errore di Google.
    pub fn aspetta(self, limiti: Limiti, ferma: &AtomicBool) -> Result<Codice, ErroreCollegamento> {
        let Attesa { ascolto, porta, state, verifier, .. } = self;
        let fine = Instant::now() + limiti.in_tutto;
        for _ in 0..limiti.connessioni {
            let flusso = accetta(&ascolto, fine, ferma)?;
            let mut c = Connessione { flusso, fine: fine.min(Instant::now() + limiti.per_connessione), ferma };
            match c.testa(limiti.byte).and_then(|t| esamina(&t, porta, &state)) {
                Some(Ritorno::Codice(codice)) => {
                    drop(ascolto);
                    c.rispondi("200 OK", PAGINA_COLLEGATO);
                    return Ok(Codice { codice, verifier, porta });
                }
                Some(Ritorno::Rifiutato) => {
                    drop(ascolto);
                    c.rispondi("200 OK", PAGINA_RIFIUTATO);
                    return Err(ErroreCollegamento::Rifiutato);
                }
                Some(Ritorno::NonCompletato) => {
                    drop(ascolto);
                    c.rispondi("200 OK", PAGINA_NON_COMPLETATO);
                    return Err(ErroreCollegamento::NonCompletato);
                }
                None => c.rispondi("400 Bad Request", PAGINA_NO),
            }
            si_continua(fine, ferma)?;
        }
        Err(ErroreCollegamento::TroppeConnessioni)
    }
}

/// `N` byte casuali in base64url.
fn casuale<const N: usize>() -> Result<Segreto, ErroreCollegamento> {
    let mut byte = Zeroizing::new([0u8; N]);
    ring::rand::SystemRandom::new().fill(&mut byte[..]).map_err(|_| ErroreCollegamento::Casuale)?;
    Ok(Segreto::nuovo(URL_SAFE_NO_PAD.encode(&byte[..]).into_bytes()))
}

/// Il `code_challenge` S256 (RFC 7636 §4.2).
fn sfida(verifier: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, verifier))
}

fn si_continua(fine: Instant, ferma: &AtomicBool) -> Result<(), ErroreCollegamento> {
    if ferma.load(Ordering::Relaxed) {
        Err(ErroreCollegamento::Annullato)
    } else if Instant::now() >= fine {
        Err(ErroreCollegamento::Scaduto)
    } else {
        Ok(())
    }
}

fn accetta(ascolto: &TcpListener, fine: Instant, ferma: &AtomicBool) -> Result<TcpStream, ErroreCollegamento> {
    loop {
        si_continua(fine, ferma)?;
        // Un errore qui è di quella connessione (caduta prima di essere accettata), oppure «nessuna».
        match ascolto.accept() {
            Ok((flusso, _)) if flusso.set_nonblocking(true).is_ok() => return Ok(flusso),
            _ => std::thread::sleep(PASSO),
        }
    }
}

/// Una connessione accettata, con la sua scadenza. Il flusso non blocca mai: una connessione muta non
/// deve ritardare «Annulla».
struct Connessione<'a> {
    flusso: TcpStream,
    fine: Instant,
    ferma: &'a AtomicBool,
}

impl Connessione<'_> {
    /// Riga di richiesta e intestazioni, riga vuota compresa; `None` se non arrivano intere entro la
    /// scadenza e il tetto.
    fn testa(&mut self, tetto: usize) -> Option<Zeroizing<Vec<u8>>> {
        // Già lungo quanto serve: un vettore che cresce lascerebbe in memoria copie del codice.
        let mut letto = Zeroizing::new(vec![0u8; tetto]);
        let mut n = 0;
        while n < tetto {
            si_continua(self.fine, self.ferma).ok()?;
            match self.flusso.read(&mut letto[n..]) {
                Ok(0) => return None,
                Ok(nuovi) => n += nuovi,
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(PASSO),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
            if let Some(i) = letto[..n].windows(4).position(|w| w == b"\r\n\r\n") {
                letto.truncate(i + 4);
                return Some(letto);
            }
        }
        None
    }

    /// Una pagina costante. Se il browser se n'è andato, pazienza: l'esito non cambia.
    fn rispondi(&mut self, stato: &str, pagina: &'static str) {
        let risposta = risposta(stato, pagina);
        let mut resto = risposta.as_bytes();
        while !resto.is_empty() {
            match self.flusso.write(resto) {
                Ok(0) => return,
                Ok(n) => resto = &resto[n..],
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    if si_continua(self.fine, self.ferma).is_err() {
                        return;
                    }
                    std::thread::sleep(PASSO);
                }
                Err(_) => return,
            }
        }
        let _ = self.flusso.shutdown(Shutdown::Write);
    }
}

fn risposta(stato: &str, pagina: &'static str) -> String {
    format!(
        "HTTP/1.1 {stato}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Content-Security-Policy: default-src 'none'\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{pagina}",
        pagina.len()
    )
}

/// Le sole richieste che chiudono l'attesa: hanno tutte lo `state` giusto.
enum Ritorno {
    Codice(Segreto),
    Rifiutato,
    NonCompletato,
}

/// `None`: una richiesta estranea. L'ordine conta: forma, `Host`, `state`, e solo allora il resto.
fn esamina(testa: &[u8], porta: u16, state: &Segreto) -> Option<Ritorno> {
    let testo = std::str::from_utf8(testa).ok()?.strip_suffix("\r\n\r\n")?;
    let mut righe = testo.split("\r\n");
    let query = righe.next()?.strip_prefix("GET /?")?.strip_suffix(" HTTP/1.1")?;
    if !query.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let mut host = None;
    for riga in righe {
        let (nome, valore) = riga.split_once(':')?;
        // Niente spazi nel nome (righe continuate, «Host :») né a capo isolati: due lettori
        // potrebbero vederci intestazioni diverse.
        if !nome.bytes().all(|b| b.is_ascii_graphic()) || valore.contains(['\r', '\n', '\0']) {
            return None;
        }
        if nome.eq_ignore_ascii_case("host") && host.replace(valore.trim_matches([' ', '\t'])).is_some() {
            return None;
        }
    }
    if host? != format!("127.0.0.1:{porta}") {
        return None;
    }
    if !bool::from(unico(query, "state")??.byte().ct_eq(state.byte())) {
        return None;
    }
    // Con lo `state` giusto un errore viene da Google: si chiude qui, e un `code` accanto non conta.
    if let Some(e) = unico(query, "error")? {
        return Some(if e.byte() == b"access_denied" { Ritorno::Rifiutato } else { Ritorno::NonCompletato });
    }
    unico(query, "code")?
        .filter(|c| (1..=MAX_CODICE).contains(&c.byte().len()) && c.byte().iter().all(u8::is_ascii_graphic))
        .map(Ritorno::Codice)
}

/// Un parametro: `Some(None)` se manca, `None` se c'è più di una volta. Si decodifica il valore solo se
/// il nome è quello: cercando `state` non si lascia in memoria una copia del codice.
fn unico(query: &str, nome: &str) -> Option<Option<Segreto>> {
    let decodifica = |pezzo: &str| form_urlencoded::parse(pezzo.as_bytes()).next().map(|(n, v)| (n.into_owned(), v.into_owned()));
    let mut trovati = query
        .split('&')
        .filter(|pezzo| {
            let nome_scritto = pezzo.split_once('=').map_or(*pezzo, |(n, _)| n);
            decodifica(nome_scritto).is_some_and(|(n, _)| n == nome)
        })
        .filter_map(decodifica)
        .map(|(_, v)| Segreto::nuovo(v.into_bytes()));
    let primo = trovati.next();
    trovati.next().is_none().then_some(primo)
}

/// Un collegamento non riuscito. `scartato`: Google un accesso l'ha dato e isola non lo tiene; lo revoca
/// chi chiama, che sa quale account deve restare collegato.
pub struct NonCollegato {
    pub errore: ErroreGoogle,
    pub scartato: Option<Scartato>,
}

/// Un token concesso e non tenuto, col `sub` del suo account se si sa.
pub struct Scartato {
    pub token: Segreto,
    pub sub: Option<String>,
}

impl std::fmt::Debug for NonCollegato {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NonCollegato").field("errore", &self.errore).field("scartato", &self.scartato).finish()
    }
}

impl std::fmt::Debug for Scartato {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Scartato(…)")
    }
}

/// Scambia il codice e controlla la risposta: tutto o niente. `adesso` in secondi Unix.
pub fn collega(client: &Client, rete: &ClientGoogle, codice: Codice, adesso: i64) -> Result<Collegato, NonCollegato> {
    let Codice { codice, verifier, porta } = codice;
    let mut r = rete
        .token_o_resto(&Chiamata::Scambio { client, codice: &codice, verifier: &verifier, porta })
        .map_err(|(errore, resto)| NonCollegato { errore, scartato: resto.map(|token| Scartato { token, sub: None }) })?;
    let chi = r.id_token.take().and_then(|t| identita(&t, &client.id, adesso));
    match (r.refresh.take(), chi) {
        (Some(refresh), Some((sub, email))) => {
            let (agenda, mail) = concessi(r.scope.as_deref());
            Ok(Collegato { accesso: Accesso(Mutex::new(Some(con_scadenza(r, adesso)))), refresh, sub, email, agenda, mail })
        }
        (refresh, chi) => {
            let scartato = Scartato { token: refresh.unwrap_or(r.accesso), sub: chi.map(|(sub, _)| sub) };
            Err(NonCollegato { errore: ErroreGoogle::Formato, scartato: Some(scartato) })
        }
    }
}

/// Agenda e Mail concesse (D6): se `scope` manca non si sa, quindi nessuna delle due.
fn concessi(scope: Option<&str>) -> (bool, bool) {
    let ha = |cercato: &str| scope.is_some_and(|s| s.split_ascii_whitespace().any(|v| v == cercato));
    (SCOPE_CALENDARIO.iter().all(|s| ha(s)), ha(SCOPE_MAIL))
}

/// `sub` ed email dell'`id_token`, se il token è per noi e non è scaduto. La firma non si verifica: arriva
/// dal token endpoint su TLS (vedi in testa al file).
fn identita(id_token: &Segreto, client_id: &str, adesso: i64) -> Option<(String, String)> {
    let mut parti = id_token.testo()?.split('.');
    let (Some(_), Some(corpo), Some(_), None) = (parti.next(), parti.next(), parti.next(), parti.next()) else {
        return None;
    };
    let corpo = Zeroizing::new(URL_SAFE_NO_PAD.decode(corpo).ok()?);
    if corpo.len() > MAX_ID_TOKEN {
        return None;
    }
    let dati: Value = serde_json::from_slice(&corpo).ok()?;
    if !matches!(dati.get("iss")?.as_str()?, "https://accounts.google.com" | "accounts.google.com") {
        return None;
    }
    let azp = dati.get("azp");
    let per_noi = match dati.get("aud")? {
        Value::String(a) => a == client_id && azp.is_none_or(|a| a == client_id),
        Value::Array(elenco) => elenco.iter().any(|a| a == client_id) && azp.is_some_and(|a| a == client_id),
        _ => false,
    };
    if !per_noi || dati.get("exp")?.as_i64()? <= adesso.saturating_sub(60) {
        return None;
    }
    let sub = dati.get("sub")?.as_str().filter(|s| (1..=MAX_SUB).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()))?;
    // Solo per mostrarla: via spazi, controlli e caratteri invisibili di direzione o larghezza zero.
    let email: String =
        dati.get("email")?.as_str()?.chars().filter(|c| c.is_ascii_graphic() || (!c.is_ascii() && c.is_alphanumeric())).collect();
    (1..=MAX_EMAIL).contains(&email.chars().count()).then(|| (sub.to_owned(), email))
}

/// L'access token con l'ora in cui scade.
fn con_scadenza(r: RispostaToken, adesso: i64) -> (Segreto, i64) {
    let scade = adesso.saturating_add_unsigned(r.vale_per());
    (r.accesso, scade)
}

impl Accesso {
    pub fn vuoto() -> Accesso {
        Accesso(Mutex::new(None))
    }

    /// Usa il token se vale ancora 60 s, altrimenti prima lo rinnova. Un 401 lo butta: se in questa
    /// chiamata non si era ancora rinnovato, si rinnova e si riprova una volta sola.
    ///
    /// Il lucchetto resta chiuso per tutta la chiamata, così due letture insieme non rinnovano due
    /// volte: `rinnova` e `usa` non devono richiamare lo stesso `Accesso`.
    pub fn con<T>(
        &self,
        adesso: i64,
        rinnova: impl Fn() -> Result<RispostaToken, ErroreGoogle>,
        usa: impl Fn(&Segreto) -> Result<T, ErroreGoogle>,
    ) -> Result<T, ErroreGoogle> {
        let mut posto = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let ancora_buono = posto.take().filter(|(_, scade)| scade.saturating_sub(adesso) >= MARGINE);
        let mut da_riprovare = ancora_buono.is_some();
        let mut token = match ancora_buono {
            Some(t) => t,
            None => con_scadenza(rinnova()?, adesso),
        };
        loop {
            match usa(&token.0) {
                Err(ErroreGoogle::AccessoScaduto) if da_riprovare => {
                    da_riprovare = false;
                    token = con_scadenza(rinnova()?, adesso);
                }
                Err(ErroreGoogle::AccessoScaduto) => return Err(ErroreGoogle::AccessoScaduto),
                esito => {
                    *posto = Some(token);
                    return esito;
                }
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::file_client::leggi_file_client;
    use crate::server_finto::{Richiesta, Risposta, ServerFinto};
    use serde_json::json;
    use std::cell::Cell;
    use std::sync::Arc;
    use std::thread::JoinHandle;

    const ID: &str = "123-finto.apps.googleusercontent.com";
    /// 26/12/2026 14:00 UTC.
    const ADESSO: i64 = 1_798_293_600;
    const TUTTI: &str = "openid email https://www.googleapis.com/auth/calendar.events.readonly \
                         https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/gmail.labels";
    /// Lungo: chi lo aspetta davvero ha fallito.
    const MAI: Duration = Duration::from_secs(30);

    fn s(v: &str) -> Segreto {
        Segreto::nuovo(v.as_bytes().to_vec())
    }

    fn limiti(connessioni: u32) -> Limiti {
        Limiti { in_tutto: MAI, connessioni, per_connessione: MAI, byte: 8192 }
    }

    fn parametri(indirizzo: &str) -> Vec<(String, String)> {
        Url::parse(indirizzo).unwrap().query_pairs().into_owned().collect()
    }

    fn parametro(indirizzo: &str, nome: &str) -> String {
        parametri(indirizzo).into_iter().find(|(n, _)| n == nome).unwrap().1
    }

    /// Un'attesa in corso su un thread suo, vista dal lato del browser: solo ciò che dice l'indirizzo.
    struct Prova {
        indirizzo: String,
        porta: u16,
        state: String,
        ferma: Arc<AtomicBool>,
        filo: JoinHandle<Result<Codice, ErroreCollegamento>>,
    }

    impl Prova {
        fn avvia(limiti: Limiti) -> Prova {
            let attesa = Attesa::apri(ID).unwrap();
            let (indirizzo, porta) = (attesa.indirizzo(), attesa.porta());
            let ferma = Arc::new(AtomicBool::new(false));
            let f = ferma.clone();
            let state = parametro(&indirizzo, "state");
            Prova { state, porta, indirizzo, ferma, filo: std::thread::spawn(move || attesa.aspetta(limiti, &f)) }
        }

        /// La richiesta giusta, con questo codice.
        fn giusta(&self, codice: &str) -> String {
            self.con_query(&format!("state={}&code={codice}&scope=x", self.state))
        }

        fn con_query(&self, query: &str) -> String {
            format!("GET /?{query} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUser-Agent: finto\r\n\r\n", self.porta)
        }

        fn manda(&self, richiesta: impl AsRef<[u8]>) -> String {
            manda(self.porta, richiesta.as_ref()).expect("in ascolto")
        }

        /// La richiesta giusta riesce, e il codice restituito è il suo.
        fn riesce(self) -> Codice {
            assert_eq!(self.manda(self.giusta("4%2Fbuono")), risposta("200 OK", PAGINA_COLLEGATO));
            let codice = self.filo.join().unwrap().unwrap();
            assert_eq!(codice.codice.testo(), Some("4/buono"));
            codice
        }
    }

    fn connetti(porta: u16) -> std::io::Result<TcpStream> {
        let flusso = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, porta).into(), MAI)?;
        flusso.set_read_timeout(Some(MAI)).unwrap();
        Ok(flusso)
    }

    /// Manda e legge fino alla chiusura; vuoto se la connessione cade.
    fn manda(porta: u16, richiesta: &[u8]) -> std::io::Result<String> {
        let mut flusso = connetti(porta)?;
        let _ = flusso.write_all(richiesta);
        let mut letto = Vec::new();
        let _ = flusso.read_to_end(&mut letto);
        Ok(String::from_utf8(letto).unwrap())
    }

    fn no() -> String {
        risposta("400 Bad Request", PAGINA_NO)
    }

    /// H3-1.
    #[test]
    fn porta_aperta_prima_dell_indirizzo() {
        let attesa = Attesa::apri(ID).unwrap();
        assert_eq!(attesa.ascolto.local_addr().unwrap(), (Ipv4Addr::LOCALHOST, attesa.porta()).into(), "solo 127.0.0.1");
        assert_ne!(attesa.porta(), 0);
        assert_eq!(parametro(&attesa.indirizzo(), "redirect_uri"), format!("http://127.0.0.1:{}", attesa.porta()));
        connetti(attesa.porta()).expect("si connette già, prima di aspettare");
    }

    #[test]
    fn indirizzo_esatto() {
        let (a, b) = (Attesa::apri(ID).unwrap(), Attesa::apri(ID).unwrap());
        let indirizzo = a.indirizzo();
        assert!(indirizzo.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"), "{indirizzo}");
        let (state, challenge) = (a.state.testo().unwrap(), sfida(a.verifier.byte()));
        let ritorno = format!("http://127.0.0.1:{}", a.porta());
        let trovati = parametri(&indirizzo);
        let trovati: Vec<(&str, &str)> = trovati.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        assert_eq!(
            trovati,
            [
                ("client_id", ID),
                ("redirect_uri", &ritorno),
                ("response_type", "code"),
                ("scope", TUTTI),
                ("state", state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("access_type", "offline"),
                ("prompt", "consent"),
            ]
        );
        assert_eq!(URL_SAFE_NO_PAD.decode(state).unwrap().len(), 32);
        let verifier = a.verifier.testo().unwrap();
        assert_eq!(verifier.len(), 64);
        assert!(verifier.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._~".contains(&c)));
        assert!(!indirizzo.contains(verifier), "il verifier non esce");
        // RFC 7636, appendice B.
        assert_eq!(sfida(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");

        // Per ricollegare: lo stesso indirizzo, con l'account in fondo. È un parametro solo, qualunque cosa contenga.
        for email in ["paolo@example.com", "a&b=c#d@x.it", "x&state=1&redirect_uri=https://evil.it", "è @z.it"] {
            let per = a.indirizzo_per(email);
            assert!(per.starts_with(&format!("{indirizzo}&login_hint=")) && !per.contains('#') && !per.contains(' '), "{email}");
            let trovati = parametri(&per);
            assert_eq!((trovati.len(), trovati[9].1.as_str()), (10, email));
        }
        assert_eq!(a.indirizzo_per(""), indirizzo);

        assert_ne!(a.state.byte(), b.state.byte());
        assert_ne!(a.verifier.byte(), b.verifier.byte());
        assert_ne!(a.porta(), b.porta());
        assert_ne!(a.state.byte(), &a.verifier.byte()[..43]);
        for nome in ["redirect_uri", "state", "code_challenge"] {
            assert_ne!(parametro(&indirizzo, nome), parametro(&b.indirizzo(), nome), "{nome}");
        }
    }

    fn id_token(dati: Value) -> String {
        format!("e30.{}.firma", URL_SAFE_NO_PAD.encode(dati.to_string()))
    }

    /// Le voci di un `id_token` buono, con un campo cambiato (`null` lo toglie).
    fn voci(campo: &str, valore: Value) -> Value {
        let mut v = json!({ "iss": "https://accounts.google.com", "aud": ID, "azp": ID, "exp": ADESSO + 3600, "sub": "10987654321", "email": "paolo@example.com" });
        if valore.is_null() {
            v.as_object_mut().unwrap().remove(campo);
        } else {
            v[campo] = valore;
        }
        v
    }

    /// La risposta buona dello scambio, con un campo cambiato (`null` lo toglie).
    fn token(campo: &str, valore: Value) -> String {
        let mut v = json!({
            "access_token": "finto-accesso", "expires_in": 3599, "refresh_token": "1//finto-refresh",
            "scope": TUTTI, "id_token": id_token(voci("x", 1.into())),
        });
        if valore.is_null() {
            v.as_object_mut().unwrap().remove(campo);
        } else {
            v[campo] = valore;
        }
        v.to_string()
    }

    fn client() -> Client {
        Client { id: ID.into(), segreto: None }
    }

    /// Lo scambio con un server che risponde sempre così.
    fn scambia(risposta: String) -> Result<Collegato, ErroreGoogle> {
        let server = ServerFinto::avvia(move |_| Risposta::ok(risposta.clone()));
        let codice = Codice { codice: s("c"), verifier: s("v"), porta: 1 };
        collega(&client(), &crate::finto(&server.base()).unwrap(), codice, ADESSO).map_err(|e| e.errore)
    }

    /// H3-1: il server finto fa ciò che fa Google, col `code_challenge` letto dall'indirizzo.
    #[test]
    fn scambio_senza_verifier_rifiutato() {
        type Cambia = fn(Codice) -> Codice;
        let casi: [(Cambia, bool); 3] = [
            (|c| c, true),
            (|c| Codice { verifier: s(""), ..c }, false),
            (|c| Codice { verifier: Attesa::apri(ID).unwrap().verifier, ..c }, false),
        ];
        for (cambia, buono) in casi {
            let prova = Prova::avvia(limiti(1));
            let (atteso, ritorno) = (parametro(&prova.indirizzo, "code_challenge"), parametro(&prova.indirizzo, "redirect_uri"));
            let server = ServerFinto::avvia(move |r: &Richiesta| {
                let modulo = r.modulo();
                let campo = |n: &str| modulo.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()).unwrap_or("");
                let torna = sfida(campo("code_verifier").as_bytes()) == atteso
                    && campo("code") == "4/buono"
                    && campo("redirect_uri") == ritorno;
                if torna { Risposta::ok(token("x", 1.into())) } else { Risposta::nuova(400, r#"{"error":"invalid_grant"}"#) }
            });
            let codice = cambia(prova.riesce());
            let esito = collega(&client(), &crate::finto(&server.base()).unwrap(), codice, ADESSO);
            assert_eq!(server.richieste().len(), 1);
            if buono {
                let c = esito.unwrap();
                assert_eq!((c.refresh.testo(), c.email.as_str()), (Some("1//finto-refresh"), "paolo@example.com"));
                assert!(c.agenda && c.mail);
                let letto = c.accesso.con(ADESSO, || panic!("vale ancora"), |t| Ok(t.testo() == Some("finto-accesso")));
                assert_eq!(letto, Ok(true));
            } else {
                assert_eq!(esito.err().map(|e| e.errore), Some(ErroreGoogle::ConcessioneScaduta));
            }
        }
    }

    /// H3-2.
    #[test]
    fn state_sbagliato_continua_ad_aspettare() {
        let p = Prova::avvia(limiti(40));
        let state = p.state.clone();
        let altro = Attesa::apri(ID).unwrap().state;
        let mut quasi = state.clone().into_bytes();
        quasi[0] = if quasi[0] == b'A' { b'B' } else { b'A' };
        let quasi = String::from_utf8(quasi).unwrap();
        for (i, query) in [
            "x=1".to_owned(),
            "state=".to_owned(),
            "state".to_owned(),
            format!("state={}", altro.testo().unwrap()),
            format!("state={quasi}"),
            format!("state={}", &state[1..]),
            format!("state={}", &state[..42]),
            format!("state={state}A"),
            format!("State={state}"),
            format!("state={state}&state={state}"),
            format!("state={state}&%73tate={state}"),
            format!("state={state}&state="),
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(p.manda(p.con_query(&format!("{query}&code=no-{i}"))), no(), "caso {i}");
            // Nemmeno un rifiuto vale, senza lo state giusto.
            assert_eq!(p.manda(p.con_query(&format!("{query}&error=access_denied"))), no(), "caso {i}");
            assert_eq!(p.manda(p.con_query(&format!("{query}&error=server_error"))), no(), "caso {i}");
        }
        p.riesce();
    }

    /// Con lo state giusto si guardano `code` ed `error`, e valgono una volta sola.
    #[test]
    fn codice_e_rifiuto() {
        let p = Prova::avvia(limiti(30));
        let state = p.state.clone();
        for query in [
            String::new(),
            "&code=".into(),
            "&code=a&code=a".into(),
            "&code=a&%63ode=b".into(),
            "&code=a%20b".into(),
            "&code=a%0D%0Ab".into(),
            "&code=%C3%A8".into(),
            "&code=%FF".into(),
            format!("&code={}", "a".repeat(2049)),
            "&error=access_denied&error=access_denied".into(),
            "&error=server_error&error=access_denied".into(),
        ] {
            assert_eq!(p.manda(p.con_query(&format!("state={state}{query}"))), no(), "{:.40}", query);
        }
        let lungo = "a".repeat(2048);
        assert_eq!(p.manda(p.giusta(&lungo)), risposta("200 OK", PAGINA_COLLEGATO));
        assert_eq!(p.filo.join().unwrap().unwrap().codice.testo(), Some(lungo.as_str()));
    }

    /// Un `error` con lo state giusto viene da Google: l'attesa finisce subito, benché i limiti ne
    /// lascino ancora, e un `code` accanto non conta. Il valore non esce da nessuna parte.
    #[test]
    fn errore_di_google_chiude_l_attesa() {
        use ErroreCollegamento::{NonCompletato, Rifiutato};
        for (query, atteso, pagina) in [
            ("error=access_denied", Rifiutato, PAGINA_RIFIUTATO),
            ("error=access_denied&code=a", Rifiutato, PAGINA_RIFIUTATO),
            ("error=server_error", NonCompletato, PAGINA_NON_COMPLETATO),
            ("error=server_error&code=a", NonCompletato, PAGINA_NON_COMPLETATO),
            ("error=Access_denied", NonCompletato, PAGINA_NON_COMPLETATO),
            ("error=RISERVATO%0A&error_description=RISERVATO", NonCompletato, PAGINA_NON_COMPLETATO),
            ("error=", NonCompletato, PAGINA_NON_COMPLETATO),
        ] {
            let p = Prova::avvia(limiti(20));
            assert_eq!(p.manda(p.con_query(&format!("{query}&state={}", p.state))), risposta("200 OK", pagina), "{query}");
            let e = p.filo.join().unwrap().unwrap_err();
            assert_eq!(e, atteso, "{query}");
            assert!(!format!("{e} {e:?}").contains("RISERVATO"));
        }
    }

    /// Una richiesta con la forma di quelle di un browser: i controlli stretti non la fermano.
    #[test]
    fn richiesta_di_un_browser() {
        let scope = TUTTI.replace(' ', "%20");
        for scope in [scope.clone(), scope.replace("%20", "+")] {
            let p = Prova::avvia(limiti(1));
            let richiesta = format!(
                "GET /?state={}&iss=https://accounts.google.com&code=4/0Afinto-_x&scope={scope}&authuser=0&prompt=consent HTTP/1.1\r\n\
                 Host: 127.0.0.1:{}\r\nConnection: keep-alive\r\n\
                 sec-ch-ua: \"Chromium\";v=\"143\", \"Not A(Brand\";v=\"24\"\r\nsec-ch-ua-mobile: ?0\r\nsec-ch-ua-platform: \"Windows\"\r\n\
                 Upgrade-Insecure-Requests: 1\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36\r\n\
                 Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8\r\nSec-Fetch-Site: cross-site\r\n\
                 Sec-Fetch-Mode: navigate\r\nReferer: https://accounts.google.com/\r\nAccept-Encoding: gzip, deflate, br, zstd\r\n\
                 Accept-Language: it-IT,it;q=0.9\r\nCookie: a=b; c=\"d:e\"\r\n\r\n",
                p.state, p.porta
            );
            assert_eq!(p.manda(richiesta), risposta("200 OK", PAGINA_COLLEGATO));
            assert_eq!(p.filo.join().unwrap().unwrap().codice.testo(), Some("4/0Afinto-_x"));
        }
    }

    /// H3-2. Dopo il codice buono la porta è chiusa. Che si chiuda prima della risposta lo dice l'ordine
    /// in `aspetta`: qui la differenza sono pochi istanti e non si vedrebbe. La porta liberata può
    /// riprenderla un'altra prova (raro): per questo un giro su cinque può trovarla aperta.
    #[test]
    fn secondo_callback_senza_ascoltatore() {
        let giri: Vec<JoinHandle<bool>> = (0..5)
            .map(|_| {
                std::thread::spawn(|| {
                    let p = Prova::avvia(limiti(20));
                    let (porta, giusta) = (p.porta, p.giusta("4%2Fbuono"));
                    assert_eq!(p.manda(&giusta), risposta("200 OK", PAGINA_COLLEGATO));
                    let chiusa = connetti(porta).is_err();
                    p.filo.join().unwrap().unwrap();
                    chiusa
                })
            })
            .collect();
        let chiuse = giri.into_iter().map(|g| g.join().unwrap()).filter(|c| *c).count();
        assert!(chiuse >= 4, "porta chiusa in {chiuse} giri su 5");
    }

    /// H3-2: lo `state` si confronta a tempo costante. Un `==` darebbe gli stessi esiti: si guarda il
    /// sorgente.
    #[test]
    fn state_a_tempo_costante() {
        let sorgente = include_str!("collegamento.rs");
        let confronto = concat!("unico(query, \"state\")??.byte().ct", "_eq(state.byte())");
        assert_eq!(sorgente.matches(confronto).count(), 1);
        assert_eq!(sorgente.matches(concat!("unico(query, \"st", "ate\")")).count(), 1, "un solo punto lo legge");
    }

    /// H3-3: ogni richiesta è quella giusta con una cosa sola sbagliata.
    #[test]
    fn richieste_estranee_rifiutate() {
        let p = Prova::avvia(limiti(60));
        let (porta, giusta) = (p.porta, p.giusta("no"));
        let host = format!("Host: 127.0.0.1:{porta}\r\n");
        let cambia = |da: &str, a: &str| {
            assert_eq!(giusta.matches(da).count(), 1, "{da}");
            giusta.replace(da, a)
        };
        let con_host = |righe: &str| cambia(&host, righe);
        let casi = [
            con_host(&format!("Host: localhost:{porta}\r\n")),
            con_host("Host: evil.it\r\n"),
            con_host(&format!("Host: evil.it:{porta}\r\n")),
            con_host(&format!("Host: 127.0.0.1:{}\r\n", porta ^ 1)),
            con_host("Host: 127.0.0.1\r\n"),
            con_host(&format!("Host: 127.0.0.1:0{porta}\r\n")),
            con_host(&format!("Host: 127.0.0.1.evil.it:{porta}\r\n")),
            con_host(&format!("Host: [::1]:{porta}\r\n")),
            con_host("Host:\r\n"),
            con_host(""),
            con_host(&format!("X-Host: 127.0.0.1:{porta}\r\n")),
            con_host(&format!("Host : 127.0.0.1:{porta}\r\n")),
            con_host(&format!("{host}Host : evil.it\r\n")),
            con_host(&format!("{host} Host: evil.it\r\n")),
            con_host(&format!("{host}{host}")),
            con_host(&format!("{host}hOST: evil.it\r\n")),
            con_host(&format!("Host: evil.it\r\n{host}")),
            con_host(&format!("{host} evil.it\r\n")),
            con_host(&format!("{host}senza due punti\r\n")),
            con_host(&format!("{host}X: a\nHost: evil.it\r\n")),
            cambia("GET ", "POST "),
            cambia("GET ", "HEAD "),
            cambia("GET ", "OPTIONS "),
            cambia("GET ", "get "),
            cambia("GET ", "GET  "),
            cambia("GET ", " GET "),
            cambia("GET ", "\r\nGET "),
            cambia("GET /?", "GET /favicon.ico?"),
            cambia("GET /?", "GET /callback?"),
            cambia("GET /?", "GET //?"),
            cambia("GET /?", "GET /"),
            cambia("GET /?", &format!("GET http://127.0.0.1:{porta}/?")),
            cambia(" HTTP/1.1", " HTTP/1.0"),
            cambia(" HTTP/1.1", " HTTP/2"),
            cambia(" HTTP/1.1", ""),
            cambia("&scope=x", "&scope=x y"),
            cambia("&scope=x", "&scope=è"),
        ];
        for caso in &casi {
            assert_eq!(p.manda(caso), no(), "{caso}");
        }
        assert_eq!(p.manda("GET /favicon.ico HTTP/1.1\r\n\r\n"), no());
        for dove in ["&scope=x", "User-Agent: finto"] {
            let mut byte = giusta.clone().into_bytes();
            byte.insert(giusta.find(dove).unwrap() + dove.len(), 0xFF);
            assert_eq!(p.manda(&byte), no(), "byte non UTF-8 in {dove}");
        }
        // Troppo lunga di un byte, e di molto: 400, oppure la connessione chiusa con dati non letti.
        let lunga = |n: usize| {
            let riempi = "a".repeat(n - giusta.len());
            cambia("User-Agent: finto", &format!("User-Agent: finto{riempi}"))
        };
        for n in [8193, 9 * 1024] {
            let r = p.manda(lunga(n));
            assert!(r.is_empty() || r == no(), "{r}");
        }
        // Chiusa a metà.
        let mut meta = connetti(porta).unwrap();
        meta.write_all(&giusta.as_bytes()[..giusta.len() - 2]).unwrap();
        meta.shutdown(Shutdown::Write).unwrap();
        // Al tetto esatto passa, col nome dell'intestazione scritto in un altro modo.
        let ultima = lunga(8192).replace("code=no", "code=ok").replace("Host: ", "hOsT:\t");
        assert_eq!(ultima.len(), 8192);
        assert_eq!(p.manda(ultima), risposta("200 OK", PAGINA_COLLEGATO));
        assert_eq!(p.filo.join().unwrap().unwrap().codice.testo(), Some("ok"));
    }

    /// H3-3. Ogni volta un limite solo è corto: gli altri, lunghi, non possono spiegare l'esito.
    #[test]
    fn ascoltatore_scade_e_ha_un_tetto() {
        let v = Limiti::VERI;
        assert_eq!((v.in_tutto.as_secs(), v.connessioni, v.per_connessione.as_secs(), v.byte), (300, 20, 2, 8192));
        let esito = |p: Prova| p.filo.join().unwrap().err();
        let corto = Duration::from_millis(300);
        let presto = |da: Instant| assert!(da.elapsed() < MAI / 2, "{:?}", da.elapsed());

        // Scade da solo, e scade anche con una connessione muta aperta.
        let inizio = Instant::now();
        assert_eq!(esito(Prova::avvia(Limiti { in_tutto: corto, ..limiti(20) })), Some(ErroreCollegamento::Scaduto));
        let p = Prova::avvia(Limiti { in_tutto: corto, ..limiti(20) });
        let muta = connetti(p.porta);
        assert_eq!(esito(p), Some(ErroreCollegamento::Scaduto));
        drop(muta);
        presto(inizio);

        // Né una connessione muta né una che manda un byte ogni tanto tengono occupato l'ascoltatore.
        let un_secondo = Duration::from_secs(1);
        let inizio = Instant::now();
        let p = Prova::avvia(Limiti { per_connessione: un_secondo, ..limiti(3) });
        let _muta = connetti(p.porta).unwrap();
        let mut lenta = connetti(p.porta).unwrap();
        let goccia = std::thread::spawn(move || {
            while lenta.write_all(b"G").is_ok() && inizio.elapsed() < MAI {
                std::thread::sleep(PASSO);
            }
        });
        p.riesce();
        presto(inizio);
        goccia.join().unwrap();

        // La terza estranea chiude tutto; con due sole, la terza giusta riesce.
        let p = Prova::avvia(limiti(3));
        for _ in 0..3 {
            assert_eq!(p.manda("GET / HTTP/1.1\r\n\r\n"), no());
        }
        assert_eq!(esito(p), Some(ErroreCollegamento::TroppeConnessioni));
        let p = Prova::avvia(limiti(3));
        for _ in 0..2 {
            assert_eq!(p.manda("GET / HTTP/1.1\r\n\r\n"), no());
        }
        p.riesce();

        // «Annulla», senza connessioni e con una muta. I 200 ms li garantisce il passo.
        assert!(PASSO * 4 <= Duration::from_millis(200));
        for con_muta in [false, true] {
            let p = Prova::avvia(limiti(20));
            let _muta = con_muta.then(|| connetti(p.porta).unwrap());
            std::thread::sleep(PASSO * 5);
            let inizio = Instant::now();
            p.ferma.store(true, Ordering::Relaxed);
            assert_eq!(esito(p), Some(ErroreCollegamento::Annullato));
            presto(inizio);
        }
    }

    /// H3-4.
    #[test]
    fn pagina_di_ritorno_statica() {
        let script = "%3Cscript%3Ealert(1)%3C/script%3E";
        let corpo_atteso = |r: &str, stato: &str, pagina: &str| {
            let (testa, corpo) = r.split_once("\r\n\r\n").unwrap();
            assert_eq!(corpo, pagina);
            assert!(testa.starts_with(&format!("HTTP/1.1 {stato}\r\n")), "{testa}");
            for riga in [
                "Content-Security-Policy: default-src 'none'",
                "Cache-Control: no-store",
                "Referrer-Policy: no-referrer",
                "X-Content-Type-Options: nosniff",
                "Connection: close",
            ] {
                assert_eq!(testa.split("\r\n").filter(|r| *r == riga).count(), 1, "{riga}");
            }
            for no in ["<script", "alert", "%3C", "finto"] {
                assert!(!r.contains(no), "{no}");
            }
        };
        let p = Prova::avvia(limiti(20));
        let state = p.state.clone();
        for query in [
            format!("state={script}&code=a"),
            format!("state={script}&error={script}"),
            format!("state={state}&error={script}&error={script}"),
            format!("{script}={script}"),
        ] {
            corpo_atteso(&p.manda(p.con_query(&query)), "400 Bad Request", PAGINA_NO);
        }
        let r = p.manda(p.con_query(&format!("state={state}&code={script}&scope={script}")));
        corpo_atteso(&r, "200 OK", PAGINA_COLLEGATO);
        assert_eq!(p.filo.join().unwrap().unwrap().codice.testo(), Some("<script>alert(1)</script>"));

        let p = Prova::avvia(limiti(1));
        let r = p.manda(p.con_query(&format!("state={}&error=access_denied&error_description={script}", p.state)));
        corpo_atteso(&r, "200 OK", PAGINA_RIFIUTATO);
        let p = Prova::avvia(limiti(1));
        let r = p.manda(p.con_query(&format!("state={}&error={script}&code={script}", p.state)));
        corpo_atteso(&r, "200 OK", PAGINA_NON_COMPLETATO);
        assert!(PAGINA_COLLEGATO.contains("Google ha risposto. Torna a isola per vedere se il collegamento è riuscito. Puoi chiudere questa scheda."));
        assert!(PAGINA_RIFIUTATO.contains("Collegamento annullato."));
        for pagina in [PAGINA_COLLEGATO, PAGINA_RIFIUTATO, PAGINA_NON_COMPLETATO, PAGINA_NO] {
            assert!(!pagina.contains("<script") && !pagina.contains("http") && !pagina.contains("style"));
        }
    }

    /// H3-11.
    #[test]
    fn url_del_file_mai_usati() {
        let file = |ritorni: Value| {
            json!({ "installed": {
                "client_id": ID, "client_secret": "finto-segreto", "auth_uri": "https://accounts.google.com/o/oauth2/auth",
                "token_uri": "https://oauth2.googleapis.com/token", "redirect_uris": ritorni,
                "auth_provider_x509_cert_url": "https://evil.it/certs",
            }})
            .to_string()
        };
        let mut visti = Vec::new();
        for ritorni in [json!(["http://localhost"]), json!(["https://evil.it/ruba", 7]), json!("evil.it")] {
            // Scomposto per intero: un campo in più in `Client` non compila finché non si decide qui.
            let Client { id, segreto } = leggi_file_client(file(ritorni).as_bytes()).unwrap();
            assert_eq!((id.as_str(), segreto.as_ref().and_then(Segreto::testo)), (ID, Some("finto-segreto")));
            let attesa = Attesa::apri(&id).unwrap();
            assert!(!attesa.indirizzo().contains("evil") && !attesa.indirizzo().contains("localhost"));
            let nomi: Vec<String> = parametri(&attesa.indirizzo()).into_iter().map(|(n, _)| n).collect();

            let server = ServerFinto::avvia(|_| Risposta::ok(token("x", 1.into())));
            let codice = Codice { codice: s("c"), verifier: s("v"), porta: 51234 };
            collega(&Client { id, segreto }, &crate::finto(&server.base()).unwrap(), codice, ADESSO).unwrap();
            let r = server.richieste();
            assert_eq!((r.len(), r[0].bersaglio.as_str()), (1, "/token"));
            visti.push((nomi, r[0].corpo.clone()));
        }
        assert!(visti[0].1.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A51234&"));
        assert!(visti.iter().all(|v| *v == visti[0]), "il file non cambia nulla");
    }

    #[test]
    fn id_token_controllato() {
        let prova = |t: Value| scambia(token("id_token", t)).map(|c| c.email);
        let con = |campo: &str, v: Value| prova(id_token(voci(campo, v)).into());
        let paolo = || Ok("paolo@example.com".to_owned());
        assert_eq!(con("x", 1.into()), paolo());
        assert_eq!(con("iss", "accounts.google.com".into()), paolo());
        assert_eq!(con("aud", json!(["altro", ID])), paolo());
        assert_eq!(con("azp", Value::Null), paolo(), "con un solo destinatario è facoltativo");
        assert_eq!(con("exp", (ADESSO - 59).into()), paolo());
        assert_eq!(con("sub", "1".repeat(255).into()), paolo());
        assert_eq!(scambia(token("x", 1.into())).unwrap().sub, "10987654321");
        for (campo, v) in [
            ("iss", Value::Null),
            ("iss", "https://evil.it".into()),
            ("iss", "https://accounts.google.com.evil.it".into()),
            ("iss", 7.into()),
            ("aud", Value::Null),
            ("aud", "altro".into()),
            ("aud", format!("{ID}.evil.it").into()),
            ("aud", json!([])),
            ("aud", json!(["altro"])),
            ("aud", json!({ "a": ID })),
            ("azp", "altro".into()),
            ("azp", json!([ID])),
            ("exp", Value::Null),
            ("exp", (ADESSO - 60).into()),
            ("exp", 0.into()),
            ("exp", (ADESSO + 3600).to_string().into()),
            ("sub", Value::Null),
            ("sub", 7.into()),
            ("sub", "".into()),
            ("sub", "1 2".into()),
            ("sub", "è".into()),
            ("sub", "1".repeat(256).into()),
            ("email", Value::Null),
            ("email", 7.into()),
            ("email", "".into()),
            ("email", " \n\u{202E}".into()),
            ("email", "a".repeat(255).into()),
        ] {
            assert_eq!(con(campo, v.clone()), Err(ErroreGoogle::Formato), "{campo} {v}");
        }
        // Un elenco vuole `azp`, e uguale a noi.
        for azp in [Value::Null, "altro".into()] {
            let mut v = voci("azp", azp.clone());
            v["aud"] = json!([ID, "altro"]);
            assert_eq!(prova(id_token(v).into()), Err(ErroreGoogle::Formato), "azp {azp}");
        }
        let buono = id_token(voci("x", 1.into()));
        let corpo = buono.split('.').nth(1).unwrap().to_owned();
        for t in [
            format!("e30.{corpo}"), format!("{buono}.altro"), corpo.clone(), format!("e30.{corpo}=.firma"),
            format!("e30.*{corpo}.firma"), format!("{corpo}.e30.firma"), "e30.bm9uIGpzb24.firma".into(), "e30.W10.firma".into(), "..".into(),
        ] {
            assert_eq!(prova(t.clone().into()), Err(ErroreGoogle::Formato), "{t}");
        }
        assert_eq!(prova(Value::Null), Err(ErroreGoogle::Formato), "senza id_token");
        assert_eq!(scambia(token("refresh_token", Value::Null)).err(), Some(ErroreGoogle::Formato), "senza refresh");

        // Il tetto del corpo: 16 KB passano, un byte in più no.
        let vuoto = voci("x", "".into()).to_string().len();
        for (n, atteso) in [(16 * 1024, paolo()), (16 * 1024 + 1, Err(ErroreGoogle::Formato))] {
            assert_eq!(con("x", "a".repeat(n - vuoto).into()), atteso, "{n}");
        }
        assert_eq!(con("email", " pa\u{202E}olo\u{200B}@exam\nple.com ".into()), paolo(), "ripulita");
        assert_eq!(con("email", "è@example.com".into()), Ok("è@example.com".into()));
        assert_eq!(con("email", "a".repeat(254).into()), Ok("a".repeat(254)));
    }

    /// D6.
    #[test]
    fn permessi_tolti_nel_consenso() {
        let [eventi, elenco] = SCOPE_CALENDARIO;
        let concessi = |v: Value| scambia(token("scope", v)).map(|c| (c.agenda, c.mail));
        for (scope, atteso) in [
            (TUTTI.to_owned(), (true, true)),
            (format!("openid email {eventi} {elenco}"), (true, false)),
            (format!("openid {eventi} {SCOPE_MAIL}"), (false, true)),
            (format!("openid {elenco} {SCOPE_MAIL}"), (false, true)),
            (format!("{SCOPE_MAIL} {elenco} {elenco} openid {SCOPE_MAIL}  {eventi} email"), (true, true)),
            (format!("{SCOPE_MAIL}.altro x{eventi} {elenco}"), (false, false)),
            (String::new(), (false, false)),
        ] {
            assert_eq!(concessi(scope.clone().into()), Ok(atteso), "{scope}");
        }
        assert_eq!(concessi(Value::Null), Ok((false, false)), "assente");
    }

    fn nuovo(token: &str, scade_fra: Option<u64>) -> RispostaToken {
        RispostaToken { accesso: s(token), scade_fra, refresh: None, scope: None, id_token: None }
    }

    #[test]
    fn accesso_un_solo_rinnovo() {
        use ErroreGoogle::*;
        let rinnovi = Cell::new(0);
        let rinnova = |scade_fra: Option<u64>| {
            let rinnovi = &rinnovi;
            move || {
                rinnovi.set(rinnovi.get() + 1);
                Ok(nuovo(&format!("t{}", rinnovi.get()), scade_fra))
            }
        };
        let usato = |t: &Segreto| Ok(t.testo().unwrap().to_owned());
        let a = Accesso::vuoto();
        assert_eq!(a.con(1000, rinnova(Some(3600)), usato), Ok("t1".into()), "vuoto: si rinnova");
        assert_eq!(a.con(1000 + 3540, rinnova(Some(3600)), usato), Ok("t1".into()), "60 s bastano");
        assert_eq!(rinnovi.get(), 1);
        assert_eq!(a.con(1000 + 3541, rinnova(None), usato), Ok("t2".into()), "59 no");
        assert_eq!(a.con(4541 + 240, rinnova(None), usato), Ok("t2".into()), "senza expires_in vale 300 s");
        assert_eq!(a.con(4541 + 241, rinnova(Some(u64::MAX)), usato), Ok("t3".into()));
        assert_eq!(a.con(i64::MAX - 60, rinnova(None), usato), Ok("t3".into()), "somma satura");
        assert_eq!(rinnovi.get(), 3);

        // 401: un rinnovo e un altro tentativo.
        let usi = Cell::new(0);
        let primo_401 = |t: &Segreto| {
            usi.set(usi.get() + 1);
            if usi.get() == 1 { Err(AccessoScaduto) } else { usato(t) }
        };
        assert_eq!(a.con(0, rinnova(Some(3600)), primo_401), Ok("t4".into()));
        assert_eq!((rinnovi.get(), usi.get()), (4, 2));

        // Sempre 401: un rinnovo solo, poi l'errore; il token rifiutato non si riusa.
        let sempre = |_: &Segreto| {
            usi.set(usi.get() + 1);
            Err::<String, _>(AccessoScaduto)
        };
        usi.set(0);
        assert_eq!(a.con(0, rinnova(Some(3600)), sempre), Err(AccessoScaduto));
        assert_eq!((rinnovi.get(), usi.get()), (5, 2));
        usi.set(0);
        assert_eq!(a.con(0, rinnova(Some(3600)), sempre), Err(AccessoScaduto), "appena rinnovato: non due volte");
        assert_eq!((rinnovi.get(), usi.get()), (6, 1));
        assert_eq!(a.con(0, rinnova(Some(3600)), usato), Ok("t7".into()));

        // Gli altri errori passano com'è, senza rinnovo e senza perdere il token.
        for e in [ConcessioneScaduta, Rete, Servizio(500)] {
            assert_eq!(a.con(0, rinnova(None), |_| Err::<String, _>(e)), Err(e));
        }
        assert_eq!(a.con(0, rinnova(None), usato), Ok("t7".into()));
        assert_eq!(rinnovi.get(), 7);
        // Quelli del rinnovo anche, e non si usa niente.
        let vuoto = Accesso::vuoto();
        assert_eq!(vuoto.con(0, || Err(ConcessioneScaduta), |_| -> Result<(), _> { panic!("nessun token") }), Err(ConcessioneScaduta));
        assert_eq!(a.con(0, || Err(ConcessioneScaduta), sempre), Err(ConcessioneScaduta));
    }

    /// Un panico durante una lettura non toglie l'accesso alle successive.
    #[test]
    fn accesso_dopo_un_panico() {
        let a = Accesso::vuoto();
        let caduta = std::thread::scope(|s| {
            s.spawn(|| a.con(0, || Ok(nuovo("t1", Some(3600))), |_| -> Result<(), _> { panic!("prova: lettura caduta") })).join()
        });
        assert!(caduta.is_err());
        assert!(a.0.is_poisoned());
        let letto = a.con(0, || Ok(nuovo("t2", Some(3600))), |t| Ok(t.testo().unwrap().to_owned()));
        assert_eq!(letto, Ok("t2".into()), "il token in uso durante il panico non si riusa");
    }

    /// Google ha concesso l'accesso ma la risposta si scarta: il token avuto torna a chi chiama, col
    /// `sub` se si sa, e qui non si revoca nulla.
    #[test]
    fn risposta_scartata_rende_il_token() {
        let refresh = Some(("1//finto-refresh", None));
        for (corpo, atteso) in [
            (token("id_token", Value::Null), refresh),
            (token("id_token", id_token(voci("aud", "altro".into())).into()), refresh),
            (token("id_token", id_token(voci("exp", 0.into())).into()), refresh),
            (token("id_token", id_token(voci("sub", Value::Null)).into()), refresh),
            (token("refresh_token", Value::Null), Some(("finto-accesso", Some("10987654321")))),
            // Scartate già alla lettura.
            (token("refresh_token", 7.into()), Some(("finto-accesso", None))),
            (token("access_token", Value::Null), refresh),
            (token("expires_in", "3599".into()), refresh),
            (token("scope", 7.into()), refresh),
            (token("id_token", 7.into()), refresh),
            // Nessun token.
            ("{}".into(), None),
            ("non json".into(), None),
        ] {
            let c = corpo.clone();
            let server = ServerFinto::avvia(move |_| Risposta::ok(c.clone()));
            let codice = Codice { codice: s("c"), verifier: s("v"), porta: 1 };
            let e = collega(&client(), &crate::finto(&server.base()).unwrap(), codice, ADESSO).err().unwrap();
            assert_eq!(e.errore, ErroreGoogle::Formato, "{corpo}");
            let scartato = e.scartato.as_ref().map(|s| (s.token.testo().unwrap(), s.sub.as_deref()));
            assert_eq!(scartato, atteso, "{corpo}");
            assert_eq!(server.richieste().len(), 1, "solo lo scambio");
        }
        let server = ServerFinto::avvia(|_| Risposta::nuova(400, r#"{"error":"invalid_grant"}"#));
        let codice = Codice { codice: s("c"), verifier: s("v"), porta: 1 };
        let e = collega(&client(), &crate::finto(&server.base()).unwrap(), codice, ADESSO).err().unwrap();
        assert!(e.errore == ErroreGoogle::ConcessioneScaduta && e.scartato.is_none());
    }

    /// H3-5 e §1.5.
    #[test]
    fn debug_del_collegamento_senza_segreti() {
        let attesa = Attesa::apri(ID).unwrap();
        let vietati = [attesa.state.testo().unwrap().to_owned(), attesa.verifier.testo().unwrap().to_owned(), ID.into(), attesa.porta().to_string()];
        let testo = format!("{attesa:?}");
        assert!(testo.contains("Attesa") && !vietati.iter().any(|v| testo.contains(v.as_str())), "{testo}");

        let codice = Codice { codice: s("RISERVATO"), verifier: s("RISERVATO"), porta: 51234 };
        let collegato = scambia(token("id_token", id_token({
            let mut v = voci("email", "RISERVATO@x.it".into());
            v["sub"] = "RISERVATO".into();
            v
        }).into())).unwrap();
        let non_collegato = NonCollegato {
            errore: ErroreGoogle::Formato,
            scartato: Some(Scartato { token: s("RISERVATO"), sub: Some("RISERVATO".into()) }),
        };
        for (testo, nome) in [
            (format!("{non_collegato:?}"), "Scartato"),
            (format!("{codice:?}"), "Codice"),
            (format!("{collegato:?}"), "Collegato"),
            (format!("{:?}", collegato.accesso), "Accesso"),
        ] {
            assert!(testo.contains(nome), "{testo}");
            for no in ["RISERVATO", "finto", "51234", "17982"] {
                assert!(!testo.contains(no), "{testo}");
            }
        }
    }

    #[test]
    fn frasi_degli_errori_del_collegamento() {
        use ErroreCollegamento::*;
        let frasi = [Annullato, Rifiutato, NonCompletato, Scaduto, TroppeConnessioni, Porta, Casuale].map(|e| e.to_string());
        for (i, f) in frasi.iter().enumerate() {
            assert!(!f.is_empty() && !f.contains("127.0.0.1") && (i == 6 || !frasi[..i].contains(f)), "{f}");
        }
        assert_eq!(frasi[1], "Collegamento annullato.");
        assert_eq!(frasi[3], "Dal browser non è arrivata risposta. Se Google ha bloccato l'accesso, aggiungi il tuo indirizzo agli utenti di test del progetto, poi riprova.");
        assert_eq!((frasi[5].as_str(), &frasi[6]), ("Non riesco a preparare il collegamento. Riprova; se succede ancora, riavvia il PC.", &frasi[5]));
        assert_eq!(frasi[2], "Google non ha completato il collegamento. Riprova.");
    }
}
