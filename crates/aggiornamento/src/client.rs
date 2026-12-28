//! Il client HTTP: UN solo punto di rete, `chiedi`, che esegue soltanto le letture di `Richiesta`.
//! Il test `sorgente_una_sola_lettura` (in `lib.rs`) controlla che in questo file ci sia una sola
//! lettura e nessun altro metodo, e che la rete non si usi altrove.
//!
//! Solo HTTPS, certificato verificato con le radici del sistema (o con quelle di `SSL_CERT_FILE` e
//! `SSL_CERT_DIR`, se impostate), nessun proxy dall'ambiente, nessun token, tetto e scadenza a ogni
//! risposta. I reindirizzamenti si seguono a mano, solo dove dice `prossimo`.
//!
//! Dalle pagine ufficiali, lette il 26/12/2026:
//! - elenco dei rilasci: `GET /repos/{owner}/{repo}/releases`, `per_page` ≤ 100; `draft`,
//!   `prerelease`, `tag_name`, `assets[].name`; le bozze le vede solo chi può scrivere
//!   (https://docs.github.com/en/rest/releases/releases);
//! - un rilascio pubblicato, dal tag: `GET /repos/{owner}/{repo}/releases/tags/{tag}`, con
//!   `assets[].name` (stessa pagina, letta il 28/12/2026);
//! - `Accept: application/vnd.github+json`, `X-GitHub-Api-Version: 2026-03-10`
//!   (https://docs.github.com/en/rest/about-the-rest-api/api-versions);
//! - User-Agent obbligatorio
//!   (https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api);
//! - senza token 60 richieste l'ora per IP, oltre 403 o 429
//!   (https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api);
//! - gli asset stanno su `release-assets.githubusercontent.com`
//!   (https://docs.github.com/en/actions/reference/runners/self-hosted-runners);
//!   `objects.githubusercontent.com` lo chiede la spec (D6), non quella pagina.

use crate::manifest::{verifica, ErroreManifest, Firmato};
use crate::versione::{nome_zip, Versione, FILE, FIRMA, MANIFEST, TETTO_MANIFEST};
use serde::Deserialize;
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::{Position, Url};

const USER_AGENT: &str = "isola";
const API: &str = "api.github.com";
/// Il repository pubblico da cui viene ogni rilascio.
pub const REPO: &str = "paolobets/itsyhome-windows";
/// Dove può portare un reindirizzamento (D6).
const HOST_AMMESSI: [&str; 3] = ["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"];
const MAX_SALTI: usize = 3;
const TETTO_ELENCO: usize = 1 << 20;
/// Una firma Ed25519 in base64 è di 88 caratteri.
const TETTO_FIRMA: usize = 1024;

/// Perché una richiesta non è riuscita. Le frasi sono fisse: mai un indirizzo o il corpo della
/// risposta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreRete {
    /// Irraggiungibile, scaduta o caduta a metà.
    Rete,
    TroppeRichieste,
    Servizio(u16),
    Formato,
    /// Verso un indirizzo non ammesso, o uno di troppo.
    Reindirizzamento,
    TroppoGrande,
}

impl std::fmt::Display for ErroreRete {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErroreRete::Rete => "non riesco a raggiungere GitHub",
            ErroreRete::TroppeRichieste => "troppe richieste a GitHub",
            ErroreRete::Servizio(codice) => return write!(f, "GitHub ha risposto con un errore ({codice})"),
            ErroreRete::Formato => "la risposta di GitHub non è nel formato atteso",
            ErroreRete::Reindirizzamento => "GitHub rimanda a un indirizzo non ammesso",
            ErroreRete::TroppoGrande => "la risposta di GitHub è troppo grande",
        })
    }
}

impl std::error::Error for ErroreRete {}

/// Perché un rilascio non si è letto o scaricato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreAggiornamento {
    Rete(ErroreRete),
    Manifest(ErroreManifest),
    /// Il contenuto non è quello firmato, o il manifest è di un'altra versione.
    NonValido,
    Spazio,
    Disco,
}

impl std::fmt::Display for ErroreAggiornamento {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErroreAggiornamento::Rete(e) => e.fmt(f),
            ErroreAggiornamento::Manifest(e) => e.fmt(f),
            ErroreAggiornamento::NonValido => f.write_str("aggiornamento non valido"),
            ErroreAggiornamento::Spazio => f.write_str("spazio su disco insufficiente"),
            ErroreAggiornamento::Disco => f.write_str("non riesco a scrivere i file dell'aggiornamento"),
        }
    }
}

impl std::error::Error for ErroreAggiornamento {}

impl From<ErroreRete> for ErroreAggiornamento {
    fn from(e: ErroreRete) -> Self {
        ErroreAggiornamento::Rete(e)
    }
}

/// Quanto può durare in tutto un'operazione, reindirizzamenti compresi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limiti {
    /// L'elenco; il manifest con la firma.
    pub breve: Duration,
    /// I file di uno scaricamento, tutti insieme.
    pub lungo: Duration,
}

const LIMITI: Limiti = Limiti { breve: Duration::from_secs(20), lungo: Duration::from_secs(15 * 60) };

/// Le sole richieste possibili, e l'unico posto che ne scrive l'indirizzo.
enum Richiesta {
    /// Quanti rilasci, dal più recente: al più 100.
    Elenco(u8),
    /// Un rilascio pubblicato, coi nomi di tutti i suoi file.
    Rilascio(Versione),
    Manifest(Versione),
    Firma(Versione),
    /// Uno dei nomi di `FILE`.
    Eseguibile(Versione, &'static str),
    Zip(Versione),
}

impl Richiesta {
    fn indirizzo(&self) -> Result<Url, ErroreRete> {
        let asset = |v: &Versione, nome: &str| format!("https://github.com/{REPO}/releases/download/{}/{nome}", v.tag());
        let indirizzo = match self {
            Richiesta::Elenco(quanti) => format!("https://{API}/repos/{REPO}/releases?per_page={quanti}"),
            Richiesta::Rilascio(v) => format!("https://{API}/repos/{REPO}/releases/tags/{}", v.tag()),
            Richiesta::Manifest(v) => asset(v, MANIFEST),
            Richiesta::Firma(v) => asset(v, FIRMA),
            Richiesta::Eseguibile(v, nome) => asset(v, nome),
            Richiesta::Zip(v) => asset(v, &nome_zip(*v)),
        };
        Url::parse(&indirizzo).map_err(|_| ErroreRete::Formato)
    }
}

/// Dove porta un reindirizzamento da `da`: solo https, solo verso `HOST_AMMESSI`, sulla porta 443 e
/// senza credenziali. `location` può essere relativo.
fn prossimo(da: &Url, location: &str) -> Result<Url, ErroreRete> {
    let url = da.join(location).map_err(|_| ErroreRete::Reindirizzamento)?;
    let ammesso = url.scheme() == "https"
        && url.host_str().is_some_and(|h| HOST_AMMESSI.contains(&h))
        && url.port().is_none() // la 443, per https
        && url.username().is_empty()
        && url.password().is_none();
    if ammesso { Ok(url) } else { Err(ErroreRete::Reindirizzamento) }
}

pub struct Client {
    agente: ureq::Agent,
    /// La porta del server finto; `None` per GitHub.
    finto: Option<u16>,
    limiti: Limiti,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("finto", &self.finto.is_some()).finish_non_exhaustive()
    }
}

/// Le radici dei certificati del sistema (come `api-google`); quelle illeggibili si saltano. Se
/// `SSL_CERT_FILE` o `SSL_CERT_DIR` sono impostate, `load_native_certs` legge quelle **al posto**
/// dell'archivio del sistema: il contenuto resta comunque protetto dalla firma.
fn radici_del_sistema() -> ureq::tls::RootCerts {
    let trovate = rustls_native_certs::load_native_certs();
    let certificati: Vec<ureq::tls::Certificate<'static>> =
        trovate.certs.iter().map(|c| ureq::tls::Certificate::from_der(c.as_ref()).to_owned()).collect();
    ureq::tls::RootCerts::Specific(Arc::new(certificati))
}

fn agente(solo_https: bool) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(radici_del_sistema())
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::config::Config::builder()
        .https_only(solo_https)
        // I reindirizzamenti si leggono come risposte: li segue `chiedi`, se `prossimo` vuole.
        .max_redirects(0)
        .max_redirects_will_error(false)
        // Le risposte di errore le leggiamo noi dal codice di stato.
        .http_status_as_error(false)
        // Niente proxy dall'ambiente (spec §1.4).
        .proxy(None)
        .user_agent(USER_AGENT)
        .tls_config(tls)
        .build()
        .new_agent()
}

/// Il client vero: solo HTTPS, solo GitHub.
pub fn github() -> Client {
    Client { agente: agente(true), finto: None, limiti: LIMITI }
}

/// Il client di prova: le stesse richieste e le stesse regole sui reindirizzamenti, ma ogni
/// connessione va a `http://127.0.0.1:<porta>`.
pub fn finto(base: &str) -> Result<Client, String> {
    let porta = base
        .trim()
        .trim_end_matches('/')
        .strip_prefix("http://127.0.0.1:")
        .ok_or("l'indirizzo di prova deve essere http://127.0.0.1:<porta>")?;
    // Solo cifre: `parse` da solo accetterebbe anche «+1».
    let cifre = porta.bytes().all(|b| b.is_ascii_digit());
    match porta.parse::<u16>() {
        Ok(porta) if cifre && porta != 0 => Ok(Client { agente: agente(false), finto: Some(porta), limiti: LIMITI }),
        _ => Err("la porta dell'indirizzo di prova non è valida".to_owned()),
    }
}

/// Un rilascio dell'elenco, nei soli campi che servono.
#[derive(Deserialize)]
struct Rilascio {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// L'elenco dei rilasci: la prima pagina, i 100 più recenti (o i 20, vedi `Client::elenco`).
pub struct Elenco(Vec<(Versione, Pubblicata)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pubblicata {
    /// Con manifest e firma: si può proporre.
    Si,
    /// Manca il manifest o la firma: per esempio mentre si sostituiscono i file del rilascio.
    SenzaManifest,
    /// Tornata bozza, o messa fra le anteprime.
    No,
}

impl Elenco {
    /// Le versioni che si possono proporre (pubblicate, con manifest e firma), dalla più alta.
    pub fn dalla_piu_alta(&self) -> Vec<Versione> {
        let mut versioni: Vec<Versione> = self.0.iter().filter(|(_, p)| *p == Pubblicata::Si).map(|(v, _)| *v).collect();
        versioni.sort_unstable_by(|a, b| b.cmp(a));
        versioni.dedup();
        versioni
    }
}

impl Client {
    /// I rilasci più recenti. Ogni rilascio porta con sé la descrizione di tutti i suoi file: se cento non
    /// stanno nel tetto ne bastano venti, se no isola smetterebbe di aggiornarsi.
    pub fn elenco(&self) -> Result<Elenco, ErroreRete> {
        let pagina = |quanti| self.chiedi(&Richiesta::Elenco(quanti), self.entro_breve())?.tutto(TETTO_ELENCO);
        let byte = match pagina(100) {
            Err(ErroreRete::TroppoGrande) => pagina(20)?,
            letti => letti?,
        };
        let rilasci: Vec<Rilascio> = serde_json::from_slice(&byte).map_err(|_| ErroreRete::Formato)?;
        let completo = |r: &Rilascio| [MANIFEST, FIRMA].iter().all(|nome| r.assets.iter().any(|a| a.name == *nome));
        let pubblicata = |r: &Rilascio| match (r.draft || r.prerelease, completo(r)) {
            (true, _) => Pubblicata::No,
            (false, true) => Pubblicata::Si,
            (false, false) => Pubblicata::SenzaManifest,
        };
        Ok(Elenco(rilasci.iter().filter_map(|r| Some((Versione::da_tag(&r.tag_name)?, pubblicata(r)))).collect()))
    }

    /// I nomi di tutti i file del rilascio pubblicato `v`. Serve solo a `isola-firma`, per vedere se ce n'è
    /// uno che non dovrebbe esserci.
    pub fn nomi_dei_file(&self, v: Versione) -> Result<Vec<String>, ErroreRete> {
        let byte = self.chiedi(&Richiesta::Rilascio(v), self.entro_breve())?.tutto(TETTO_ELENCO)?;
        let r: Rilascio = serde_json::from_slice(&byte).map_err(|_| ErroreRete::Formato)?;
        if Versione::da_tag(&r.tag_name) != Some(v) {
            return Err(ErroreRete::Formato);
        }
        Ok(r.assets.into_iter().map(|a| a.name).collect())
    }

    /// GitHub non pubblica più `v`? Falso anche quando non si sa. Un'assenza nell'elenco non basta: può
    /// essere più in là della prima pagina. Allora si chiede il suo manifest, e conta solo un 404. Se invece è
    /// nell'elenco ma senza manifest non si conclude niente: i suoi file si possono star sostituendo.
    pub fn ritirata(&self, elenco: &Elenco, v: Versione, chiavi: &[[u8; 32]]) -> bool {
        match elenco.0.iter().find(|(altra, _)| *altra == v) {
            Some((_, pubblicata)) => *pubblicata == Pubblicata::No,
            None => matches!(self.manifest(v, chiavi), Err(ErroreAggiornamento::Rete(ErroreRete::Servizio(404)))),
        }
    }

    /// Il manifest del rilascio `v`, verificato. Un manifest autentico di un'altra versione è
    /// `NonValido`: qualcuno l'ha messo sotto il tag sbagliato.
    pub fn manifest(&self, v: Versione, chiavi: &[[u8; 32]]) -> Result<Firmato, ErroreAggiornamento> {
        let entro = self.entro_breve();
        let byte = self.chiedi(&Richiesta::Manifest(v), entro)?.tutto(TETTO_MANIFEST)?;
        let firma = self.chiedi(&Richiesta::Firma(v), entro)?.tutto(TETTO_FIRMA)?;
        let firma = std::str::from_utf8(&firma).map_err(|_| ErroreAggiornamento::Manifest(ErroreManifest::Firma))?;
        let firmato = verifica(&byte, firma, chiavi).map_err(ErroreAggiornamento::Manifest)?;
        if firmato.manifest().versione != v {
            return Err(ErroreAggiornamento::NonValido);
        }
        Ok(firmato)
    }

    /// Un eseguibile del rilascio; un nome fuori da `FILE` è `Formato`, e non parte nulla.
    pub(crate) fn eseguibile(&self, v: Versione, nome: &str, entro: Instant) -> Result<Corpo, ErroreRete> {
        let nome = FILE.into_iter().find(|f| *f == nome).ok_or(ErroreRete::Formato)?;
        self.chiedi(&Richiesta::Eseguibile(v, nome), entro)
    }

    pub(crate) fn zip(&self, v: Versione, entro: Instant) -> Result<Corpo, ErroreRete> {
        self.chiedi(&Richiesta::Zip(v), entro)
    }

    /// La scadenza di uno scaricamento che comincia adesso, una per tutti i suoi file.
    pub(crate) fn entro_lungo(&self) -> Instant {
        Instant::now() + self.limiti.lungo
    }

    fn entro_breve(&self) -> Instant {
        Instant::now() + self.limiti.breve
    }

    /// L'unico punto di rete: la risposta 200, dopo al più `MAX_SALTI` reindirizzamenti. La scadenza
    /// è una sola: a ogni salto si dà alla richiesta quello che resta, e vale anche per leggere il
    /// corpo.
    fn chiedi(&self, r: &Richiesta, entro: Instant) -> Result<Corpo, ErroreRete> {
        let mut url = r.indirizzo()?;
        for _ in 0..=MAX_SALTI {
            let resto = entro.saturating_duration_since(Instant::now());
            let mut lettura = self.agente.get(self.dove(&url));
            if url.host_str() == Some(API) {
                lettura = lettura.header("accept", "application/vnd.github+json").header("x-github-api-version", "2026-03-10");
            }
            let risposta = lettura.config().timeout_global(Some(resto)).build().call().map_err(|_| ErroreRete::Rete)?;
            match risposta.status().as_u16() {
                200 => {
                    let corpo = risposta.into_body();
                    return Ok(Corpo { dichiarata: corpo.content_length(), lettore: corpo.into_reader() });
                }
                301 | 302 | 303 | 307 | 308 => {
                    // Si scorrono le intestazioni invece di chiederla per nome: quel metodo si chiama
                    // come la lettura HTTP, e `sorgente_una_sola_lettura` ne ammette una nel file.
                    let location = risposta.headers().iter().find(|(nome, _)| nome.as_str() == "location");
                    let location = location.and_then(|(_, dove)| dove.to_str().ok()).ok_or(ErroreRete::Reindirizzamento)?;
                    url = prossimo(&url, location)?;
                }
                429 => return Err(ErroreRete::TroppeRichieste),
                // Solo per l'API un 403 vuole dire «limite superato».
                403 if url.host_str() == Some(API) => return Err(ErroreRete::TroppeRichieste),
                codice => return Err(ErroreRete::Servizio(codice)),
            }
        }
        Err(ErroreRete::Reindirizzamento)
    }

    /// L'indirizzo com'è, oppure lo stesso percorso sul server finto.
    fn dove(&self, indirizzo: &Url) -> String {
        match self.finto {
            None => indirizzo.as_str().to_owned(),
            Some(porta) => format!("http://127.0.0.1:{porta}{}", &indirizzo[Position::BeforePath..]),
        }
    }
}

/// Il corpo di una risposta, da leggere a pezzi. Se il server ha dichiarato una lunghezza e la
/// connessione cade prima, la lettura dà errore: un corpo a metà non passa per intero.
pub(crate) struct Corpo {
    lettore: ureq::BodyReader<'static>,
    dichiarata: Option<u64>,
}

impl Corpo {
    /// Il `Content-Length`, se c'è.
    pub fn dichiarata(&self) -> Option<u64> {
        self.dichiarata
    }

    /// Tutto il corpo in memoria, al più `tetto` byte.
    fn tutto(self, tetto: usize) -> Result<Vec<u8>, ErroreRete> {
        if self.dichiarata.is_some_and(|n| n > tetto as u64) {
            return Err(ErroreRete::TroppoGrande);
        }
        let mut byte = Vec::new();
        self.take(tetto as u64 + 1).read_to_end(&mut byte).map_err(|_| ErroreRete::Rete)?;
        if byte.len() > tetto {
            return Err(ErroreRete::TroppoGrande);
        }
        Ok(byte)
    }
}

impl Read for Corpo {
    fn read(&mut self, dove: &mut [u8]) -> std::io::Result<usize> {
        self.lettore.read(dove)
    }
}

#[cfg(test)]
impl Client {
    /// Il client verso un server finto, con le scadenze accorciate.
    pub(crate) fn di_prova(base: &str, limiti: Limiti) -> Client {
        Client { limiti, ..finto(base).unwrap() }
    }

    fn piu_recente(&self) -> Result<Option<Versione>, ErroreRete> {
        self.elenco().map(|e| e.dalla_piu_alta().first().copied())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::prova::{firma, pubblica, Rilascio, ALTRO_SEME, SEME};
    use crate::server_finto::{Andatura, Risposta, ServerFinto};
    use serde_json::{json, Value};

    fn v(s: &str) -> Versione {
        Versione::leggi(s).unwrap()
    }

    fn cliente(s: &ServerFinto) -> Client {
        breve(s, 10_000)
    }

    fn breve(s: &ServerFinto, millis: u64) -> Client {
        Client::di_prova(&s.base(), Limiti { breve: Duration::from_millis(millis), lungo: Duration::from_secs(10) })
    }

    /// Un rilascio dell'elenco, coi due asset del manifest.
    fn voce(tag: &str) -> Value {
        json!({ "tag_name": tag, "draft": false, "prerelease": false, "body": "x",
            "assets": [{ "name": "assistente.exe" }, { "name": MANIFEST, "size": 1 }, { "name": FIRMA }] })
    }

    fn con(tag: &str, campo: &str, valore: Value) -> Value {
        let mut r = voce(tag);
        r[campo] = valore;
        r
    }

    fn da_elenco(corpo: impl Into<Vec<u8>>) -> Result<Option<Versione>, ErroreRete> {
        let corpo = corpo.into();
        let s = ServerFinto::avvia(move |_| Risposta::ok(corpo.clone()));
        cliente(&s).piu_recente()
    }

    /// Ritirata: bozza o anteprima nell'elenco, o assente e col manifest che non c'è più (404). Assente e
    /// basta può voler dire più in là della prima pagina; ogni altro errore vuol dire che non si sa.
    #[test]
    fn ritirata_solo_se_lo_dice_github() {
        let manifest = |codice: u16| move |r: &Rilascio, b: &str| if codice == 200 { r.risposta(b) } else { Risposta::nuova(codice, "") };
        let cento: Vec<Value> = (0..100).map(|n| voce(&format!("v3.2.{n}"))).collect();
        let casi = [
            ("c'è", json!([voce("v3.1.0")]), 404, false),
            ("senza manifest", json!([con("v3.1.0", "assets", json!([]))]), 404, false),
            ("bozza", json!([con("v3.1.0", "draft", json!(true))]), 200, true),
            ("anteprima", json!([con("v3.1.0", "prerelease", json!(true))]), 200, true),
            ("tolta", json!([voce("v3.0.9")]), 404, true),
            ("tolta, ed era l'unica", json!([]), 404, true),
            ("oltre i primi 100", json!(cento), 200, false),
            ("tolta, con 100 più nuove", json!(cento), 404, true),
            ("il manifest non risponde", json!([]), 503, false),
            ("troppe richieste", json!([]), 429, false),
        ];
        for (caso, elenco, codice, attesa) in casi {
            let r = Rilascio::nuovo("3.1.0");
            let risponde = manifest(codice);
            let s = ServerFinto::avvia(move |q| if q.bersaglio.starts_with("/repos/") { Risposta::ok(elenco.to_string()) } else { risponde(&r, &q.bersaglio) });
            let c = cliente(&s);
            let elenco = c.elenco().unwrap();
            assert_eq!(c.ritirata(&elenco, v("3.1.0"), &[pubblica(&SEME)]), attesa, "{caso}");
        }
    }

    #[test]
    fn sceglie_la_piu_alta() {
        let elenco = json!([
            voce("v1.4.0"),
            voce("v2.1.2"),
            con("v3.11.0", "draft", json!(true)),
            con("v3.12.0", "prerelease", json!(true)),
            con("v3.13.0", "assets", json!([{ "name": MANIFEST }])),
            con("v3.14.0", "assets", json!([{ "name": FIRMA }])),
            voce("v3.15.0-beta"),
            voce("v4.0.0"),
            voce("v3.9.0"),
            voce("v3.10.0"),
            voce("v3.8.0"),
            voce("v3.9.0"),
        ]);
        let s = ServerFinto::avvia(move |_| Risposta::ok(elenco.to_string()));
        assert_eq!(cliente(&s).elenco().unwrap().dalla_piu_alta(), [v("3.10.0"), v("3.9.0"), v("3.8.0")]);
        let richieste = s.richieste();
        assert_eq!(richieste.len(), 1);
        let r = &richieste[0];
        assert_eq!((r.metodo.as_str(), r.bersaglio.as_str()), ("GET", "/repos/paolobets/itsyhome-windows/releases?per_page=100"));
        assert_eq!(r.intestazione("accept"), Some("application/vnd.github+json"));
        assert_eq!(r.intestazione("x-github-api-version"), Some("2026-03-10"));
        assert_eq!(r.intestazione("user-agent"), Some("isola"));
        assert_eq!(r.intestazione("authorization"), None);
        assert_eq!(da_elenco("[]"), Ok(None));
        assert_eq!(da_elenco(json!([voce("v2.1.2")]).to_string()), Ok(None));
    }

    #[test]
    fn nomi_di_un_rilascio() {
        let s = ServerFinto::avvia(|q| match q.bersaglio.as_str() {
            "/repos/paolobets/itsyhome-windows/releases/tags/v3.1.0" => Risposta::ok(voce("v3.1.0").to_string()),
            "/repos/paolobets/itsyhome-windows/releases/tags/v3.2.0" => Risposta::ok(voce("v3.1.0").to_string()),
            _ => Risposta::nuova(404, "{}"),
        });
        let c = cliente(&s);
        assert_eq!(c.nomi_dei_file(v("3.1.0")).unwrap(), ["assistente.exe", MANIFEST, FIRMA]);
        assert_eq!(s.richieste()[0].intestazione("authorization"), None);
        assert_eq!(c.nomi_dei_file(v("3.2.0")), Err(ErroreRete::Formato), "il rilascio di un altro tag");
        assert_eq!(c.nomi_dei_file(v("3.3.0")), Err(ErroreRete::Servizio(404)));
    }

    /// Una pagina da 100 oltre il tetto non lascia isola senza aggiornamenti: si chiede quella corta. Ogni
    /// altro errore resta quello che è.
    #[test]
    fn elenco_lungo_si_accorcia() {
        let s = ServerFinto::avvia(|q| {
            if q.bersaglio.ends_with("per_page=100") {
                Risposta::ok(vec![b' '; TETTO_ELENCO + 1])
            } else {
                Risposta::ok(json!([voce("v3.1.0")]).to_string())
            }
        });
        assert_eq!(cliente(&s).piu_recente(), Ok(Some(v("3.1.0"))));
        let chiesti = s.bersagli();
        assert_eq!(chiesti.len(), 2);
        assert!(chiesti[1].ends_with("/releases?per_page=20"));
        let s = ServerFinto::avvia(|_| Risposta::nuova(503, ""));
        assert_eq!(cliente(&s).piu_recente(), Err(ErroreRete::Servizio(503)));
        assert_eq!(s.bersagli().len(), 1);
    }

    #[test]
    fn elenco_ostile() {
        let mut lungo = json!([voce("v3.1.0")]).to_string().into_bytes();
        lungo.resize(TETTO_ELENCO, b' ');
        assert_eq!(da_elenco(lungo.clone()), Ok(Some(v("3.1.0"))), "1 MB esatto si legge");
        lungo.push(b' ');
        assert_eq!(da_elenco(lungo), Err(ErroreRete::TroppoGrande));
        let rotti = [
            Vec::new(),
            b"<html>".to_vec(),
            b"\xff\xfe".to_vec(),
            b"{}".to_vec(),
            b"null".to_vec(),
            b"[1]".to_vec(),
            b"[{}]".to_vec(),
            vec![b'['; 500_000],
            json!([con("v3.1.0", "tag_name", json!(3))]).to_string().into_bytes(),
            json!([con("v3.1.0", "draft", json!("no"))]).to_string().into_bytes(),
            json!([con("v3.1.0", "assets", json!({}))]).to_string().into_bytes(),
            json!([con("v3.1.0", "assets", json!([{ "name": null }]))]).to_string().into_bytes(),
        ];
        for rotto in rotti {
            let inizio = String::from_utf8_lossy(&rotto[..rotto.len().min(80)]).into_owned();
            assert_eq!(da_elenco(rotto), Err(ErroreRete::Formato), "{inizio}");
        }
        let tanti: Vec<Value> = (0..200).map(|n| voce(&format!("v3.0.{n}"))).collect();
        assert_eq!(da_elenco(json!(tanti).to_string()), Ok(Some(v("3.0.199"))));
        // Un campo che non si usa può essere annidato a piacere.
        let annidato = format!(r#"[{{"x":{}{},"tag_name":"v3.1.0","draft":false,"prerelease":false,"assets":[]}}]"#, "[".repeat(100_000), "]".repeat(100_000));
        assert_eq!(da_elenco(annidato), Ok(None));
    }

    #[test]
    fn limite_raggiunto() {
        for (codice, atteso) in [(403, ErroreRete::TroppeRichieste), (429, ErroreRete::TroppeRichieste), (404, ErroreRete::Servizio(404)), (500, ErroreRete::Servizio(500)), (204, ErroreRete::Servizio(204)), (304, ErroreRete::Servizio(304))] {
            // Il corpo è un elenco buono: decide il codice.
            let s = ServerFinto::avvia(move |_| if codice == 204 || codice == 304 { Risposta { lunghezza: None, ..Risposta::nuova(codice, "") } } else { Risposta::nuova(codice, "[]") });
            assert_eq!(cliente(&s).piu_recente(), Err(atteso), "{codice}");
            // Il limite di richieste è dell'API: un 403 di `github.com` è un rifiuto qualunque.
            let atteso = if codice == 403 { ErroreRete::Servizio(403) } else { atteso };
            assert_eq!(cliente(&s).manifest(v("3.1.0"), &[pubblica(&SEME)]).unwrap_err(), ErroreAggiornamento::Rete(atteso), "{codice}");
        }
    }

    #[test]
    fn manifest_letto_e_verificato() {
        let r = Rilascio::nuovo("3.1.0");
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| dato.risposta(&q.bersaglio));
        let firmato = cliente(&s).manifest(v("3.1.0"), &[pubblica(&SEME)]).unwrap();
        assert_eq!((firmato.byte(), firmato.manifest().versione), (r.manifest.as_slice(), v("3.1.0")));
        assert_eq!(s.bersagli(), [r.percorso(MANIFEST), r.percorso(FIRMA)]);
        assert_eq!(cliente(&s).manifest(v("3.1.0"), &[pubblica(&ALTRO_SEME)]).unwrap_err(), ErroreAggiornamento::Manifest(ErroreManifest::Firma));
        // Una firma che non è nemmeno testo.
        let mut rotta = r.clone();
        rotta.firma = vec![0xff; 64];
        let s = ServerFinto::avvia(move |q| rotta.risposta(&q.bersaglio));
        assert_eq!(cliente(&s).manifest(v("3.1.0"), &[pubblica(&SEME)]).unwrap_err(), ErroreAggiornamento::Manifest(ErroreManifest::Firma));
    }

    #[test]
    fn eseguibile_fuori_elenco() {
        let s = ServerFinto::avvia(|_| Risposta::ok("x"));
        let c = cliente(&s);
        for nome in ["altro.exe", "Assistente.exe", "../assistente.exe", MANIFEST, ""] {
            assert_eq!(c.eseguibile(v("3.1.0"), nome, c.entro_lungo()).err(), Some(ErroreRete::Formato), "{nome}");
        }
        assert!(s.richieste().is_empty(), "nessuna richiesta parte");
        assert!(c.eseguibile(v("3.1.0"), FILE[0], c.entro_lungo()).is_ok());
    }

    /// Un manifest autentico ma di un altro rilascio, messo sotto il tag `v3.2.0`: la firma è buona,
    /// e proprio per questo si controlla la versione.
    #[test]
    fn manifest_di_un_altra_versione() {
        let vecchio = Rilascio::nuovo("3.1.0");
        assert_eq!(vecchio.firma, format!("{}\n", firma(&SEME, &vecchio.manifest)).into_bytes());
        let messo = Rilascio { versione: v("3.2.0"), ..vecchio };
        let s = ServerFinto::avvia(move |q| messo.risposta(&q.bersaglio));
        assert_eq!(cliente(&s).manifest(v("3.2.0"), &[pubblica(&SEME)]).unwrap_err(), ErroreAggiornamento::NonValido);
        assert_eq!(s.bersagli().len(), 2);
    }

    /// Un corpo dichiarato troppo grande non si legge; uno che non finisce si ferma al tetto. Senza
    /// il tetto le prove finirebbero alla scadenza, con `Rete`.
    #[test]
    fn tetti_di_dimensione() {
        let prove: [fn() -> Risposta; 2] = [Risposta::senza_fine, || Risposta { lunghezza: Some(1 << 40), ..Risposta::ok("[]") }];
        for prova in prove {
            let s = ServerFinto::avvia(move |_| prova());
            assert_eq!(breve(&s, 3_000).piu_recente(), Err(ErroreRete::TroppoGrande));
            assert_eq!(breve(&s, 3_000).manifest(v("3.1.0"), &[]).unwrap_err(), ErroreAggiornamento::Rete(ErroreRete::TroppoGrande));
        }
        // Il manifest ha il suo tetto e la firma il suo, ciascuno al byte.
        for (nome, tetto, atteso) in [(MANIFEST, TETTO_MANIFEST, ErroreManifest::Firma), (FIRMA, TETTO_FIRMA, ErroreManifest::Firma)] {
            let prova = |lungo: usize| {
                let r = Rilascio::nuovo("3.1.0");
                let s = ServerFinto::avvia(move |q| if q.bersaglio == r.percorso(nome) { Risposta::ok(vec![b'A'; lungo]) } else { r.risposta(&q.bersaglio) });
                cliente(&s).manifest(v("3.1.0"), &[pubblica(&SEME)]).unwrap_err()
            };
            assert_eq!(prova(tetto), ErroreAggiornamento::Manifest(atteso), "{nome}");
            assert_eq!(prova(tetto + 1), ErroreAggiornamento::Rete(ErroreRete::TroppoGrande), "{nome}");
        }
    }

    #[test]
    fn server_lento_scade() {
        let scade = |gestore: fn(&str) -> Risposta| {
            let s = ServerFinto::avvia(move |q| gestore(&q.bersaglio));
            let inizio = Instant::now();
            assert_eq!(breve(&s, 500).piu_recente(), Err(ErroreRete::Rete));
            assert!(inizio.elapsed() < Duration::from_secs(5), "{:?}", inizio.elapsed());
        };
        scade(|_| Risposta { attesa: Duration::from_secs(10), ..Risposta::ok("[]") });
        // A goccia: ogni byte arriva in tempo, il corpo intero no.
        scade(|_| Risposta { andatura: Andatura::Goccia(Duration::from_millis(10)), ..Risposta::ok([b"[]".to_vec(), vec![b' '; 2_000]].concat()) });
        // Un salto non fa ripartire l'orologio: ognuno da solo starebbe nella scadenza.
        scade(|dove| {
            let risposta = if dove == "/a" { Risposta::ok("[]") } else { Risposta::rinvio("https://github.com/a") };
            Risposta { attesa: Duration::from_millis(350), ..risposta }
        });
        // Nessuno in ascolto.
        let s = ServerFinto::avvia(|_| Risposta::ok("[]"));
        let c = cliente(&s);
        let porta = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(Client { finto: Some(porta), ..c }.piu_recente(), Err(ErroreRete::Rete));
    }

    #[test]
    fn reindirizzamenti_solo_in_elenco() {
        let da = Url::parse("https://github.com/paolobets/x/releases/download/v3.1.0/a.exe").unwrap();
        for (location, atteso) in [
            ("https://release-assets.githubusercontent.com/a/b?sp=r&sig=x%2Fy%3D", "https://release-assets.githubusercontent.com/a/b?sp=r&sig=x%2Fy%3D"),
            ("https://objects.githubusercontent.com/a", "https://objects.githubusercontent.com/a"),
            ("https://github.com:443/a", "https://github.com/a"),
            ("HTTPS://GitHub.com/a", "https://github.com/a"),
            ("/altro/b.exe?x=1", "https://github.com/altro/b.exe?x=1"),
            ("b.exe", "https://github.com/paolobets/x/releases/download/v3.1.0/b.exe"),
        ] {
            assert_eq!(prossimo(&da, location).map(String::from), Ok(atteso.to_owned()), "{location}");
        }
        for location in [
            "http://github.com/a",
            "http://github.com:443/a",
            "https://evil.example/a",
            "//evil.example/a",
            r"\\evil.example\a",
            "https://github.com.evil.example/a",
            "https://evilgithub.com/a",
            "https://x.github.com/a",
            "https://github.com./a",
            "https://github.com@evil.example/a",
            "https://utente@github.com/a",
            "https://utente:segreto@github.com/a",
            "https://:segreto@github.com/a",
            "https://github.com:8443/a",
            "https://api.github.com/a",
            "https://127.0.0.1/a",
            "file:///C:/a",
            "ftp://github.com/a",
            "https://",
        ] {
            assert_eq!(prossimo(&da, location), Err(ErroreRete::Reindirizzamento), "{location}");
        }
    }

    /// Le stesse regole nel giro vero: tre salti sì, il quarto no, e verso un host estraneo non parte
    /// nulla. L'indirizzo resta quello di GitHub, cambia solo la porta a cui si bussa.
    #[test]
    fn salti_contati_nel_giro() {
        let salti = |quanti: usize| {
            let r = Rilascio::nuovo("3.1.0");
            let s = ServerFinto::avvia(move |q| {
                let (percorso, fatti) = q.bersaglio.split_once("?salto=").map_or((q.bersaglio.as_str(), 0), |(p, n)| (p, n.parse().unwrap()));
                if percorso.ends_with(FIRMA) || fatti == quanti { r.risposta(percorso) } else { Risposta::rinvio(&format!("https://objects.githubusercontent.com{percorso}?salto={}", fatti + 1)) }
            });
            let esito = cliente(&s).manifest(v("3.1.0"), &[pubblica(&SEME)]).map(|_| ());
            (esito, s.richieste().len())
        };
        assert_eq!(salti(3), (Ok(()), 5));
        assert_eq!(salti(4), (Err(ErroreAggiornamento::Rete(ErroreRete::Reindirizzamento)), 4));
        for location in ["https://evil.example/x", "http://github.com/x", "https://api.github.com/x", "/x"] {
            let s = ServerFinto::avvia(move |_| Risposta::rinvio(location));
            assert_eq!(cliente(&s).piu_recente(), Err(ErroreRete::Reindirizzamento), "{location}");
            assert_eq!(s.richieste().len(), 1, "{location}");
        }
        let s = ServerFinto::avvia(|_| Risposta::nuova(302, "[]"));
        assert_eq!(cliente(&s).piu_recente(), Err(ErroreRete::Reindirizzamento), "senza indirizzo");
        // Le intestazioni dell'API si fermano ad `api.github.com`.
        let s = ServerFinto::avvia(|q| if q.bersaglio == "/x" { Risposta::ok("[]") } else { Risposta::rinvio("https://github.com/x") });
        assert_eq!(cliente(&s).piu_recente(), Ok(None));
        let versioni: Vec<bool> = s.richieste().iter().map(|r| r.intestazione("x-github-api-version").is_some()).collect();
        assert_eq!(versioni, [true, false]);
    }

    #[test]
    fn finto_solo_su_127() {
        assert!(finto("http://127.0.0.1:8099").is_ok() && finto(" http://127.0.0.1:8099/ ").is_ok());
        for no in ["", "https://127.0.0.1:8099", "http://127.0.0.1", "http://127.0.0.1:0", "http://127.0.0.1:+80", "http://127.0.0.1:99999", "http://localhost:80", "http://127.0.0.1:80@evil.example", "http://127.0.0.1:80/x", "https://github.com"] {
            assert!(finto(no).is_err(), "{no}");
        }
    }

    #[test]
    fn debug_senza_indirizzi() {
        for c in [github(), finto("http://127.0.0.1:8099").unwrap()] {
            let testo = format!("{c:?}");
            assert!(testo.starts_with("Client"), "{testo}");
            assert!(!["127", "8099", "github", "http"].iter().any(|p| testo.contains(p)), "{testo}");
        }
    }

    /// La configurazione del client vero, che le prove col server finto non toccano.
    #[test]
    fn client_vero_configurato() {
        let g = github();
        let c = g.agente.config();
        assert!(c.https_only(), "solo HTTPS");
        assert!(c.proxy().is_none(), "nessun proxy, nemmeno dall'ambiente");
        assert_eq!((c.max_redirects(), c.max_redirects_will_error()), (0, false));
        assert!(!c.http_status_as_error());
        assert_eq!((g.limiti.breve, g.limiti.lungo), (Duration::from_secs(20), Duration::from_secs(900)));
        assert_eq!((TETTO_ELENCO, TETTO_MANIFEST), (1_048_576, 65_536));
        assert!(!c.tls_config().disable_verification(), "il certificato si verifica");
        // Le radici dipendono dall'archivio della macchina: si pretendono solo dove gira isola.
        #[cfg(windows)]
        assert!(matches!(c.tls_config().root_certs(), ureq::tls::RootCerts::Specific(r) if !r.is_empty()), "nessuna radice");
        let u = Url::parse("https://github.com/x/y?a=b%20c").unwrap();
        assert_eq!(g.dove(&u), "https://github.com/x/y?a=b%20c", "mai verso il server finto");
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
