//! L'account Google nel ponte (H3, Task 4; spec §4.5): Impostazioni › Account Google (file del client,
//! collega, annulla, scollega) e la voce «Ricollega Google».
//!
//! Qui, sul thread dell'interfaccia, si scrivono cassaforte e configurazione (D4). Ciò che aspetta il
//! browser o la rete è un [`LavoroGoogle`] su un thread suo ([`avvia_lavoro`]) e torna come
//! [`EsitoGoogle`]. Un collegamento porta la **generazione** in cui è partito: collegare, annullare,
//! scollegare e cambiare file la portano avanti, e un esito di una generazione vecchia si scarta.
//!
//! **Un accesso che isola non tiene si revoca** (tardivo, non salvato, scartato, sostituito), ma mai
//! se può spegnere l'account che resta collegato: le regole stanno in `google_revoche`. Le revoche
//! hanno un numero loro, non una generazione: se non riescono si dice sempre. In ordine: con una
//! revoca in corso «Collega» aspetta ad aprire il browser, e con un collegamento in corso un accesso
//! tardivo aspetta che quello finisca.
//!
//! **Le letture** (Task 5, D11 e D12) partono dal giro da 5 s dei servizi, quando la loro scadenza è
//! passata, all'apertura del pannello, al ritorno dalla sospensione e con «Riprova». Ne corre una sola
//! alla volta, qualunque sia la generazione: [`Accesso::con`] tiene il lucchetto durante la rete. Il
//! thread legge la cassaforte solo per rinnovare e non la scrive mai; il risultato di una generazione
//! vecchia si butta.
//!
//! **In prova** `ITSYHOME_GOOGLE_BASE` e `ITSYHOME_GOOGLE_TOKEN` mettono al posto di Google un server su
//! 127.0.0.1 ([`Credenziali::Finte`]): quel lavoro non ha con sé né la cassaforte né l'accesso vero.
//!
//! Segreti (H3-5): refresh token e segreto del client solo nella cassaforte, access token solo in
//! memoria. Né loro né l'email o l'indirizzo del consenso (ha lo `state`) vanno in log, `Debug`,
//! Diagnosi o messaggi: le frasi qui sotto sono fisse. Nessun tipo di questo file ha `Debug`.

use super::google_revoche::{decidi, Decisione, EsitoRevoca, Motivo, Revoche};
use super::Ponte;
use crate::attenzione::{voce_google_ricollega, ID_GOOGLE_RICOLLEGA};
use crate::avvisi::TipoAvviso;
use crate::finestra_impostazioni::{apri_al_punto, PUNTO_GOOGLE, SEZIONE_GOOGLE};
use crate::moduli::modulo::attivo;
use crate::moduli::mail::Numeri;
use crate::moduli::{AGENDA, MAIL};
use crate::orologio::adesso_unix;
use crate::sistema::cassaforte::{Cassaforte, ErroreCassaforte, NomeSegreto};
use crate::sistema::scegli_file::ScegliFile;
use crate::umore::DORME_DOPO;
use crate::FinestraImpostazioni;
use api_google::{
    leggi_file_client, Accesso, Attesa, CalendarioLetto, Chiamata, Client, ClientGoogle, Collegato, ErroreGoogle, Etichetta, EventoLetto, Limiti,
    NonCollegato, Scartato, Segreto,
};
use casa_core::config::{Config, ConfigGoogle, FRASE_NON_LETTA};
use chrono::{DateTime, Utc};
use std::cell::{Cell, RefCell};
use std::io::Read;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// I minuti di «Quando avvisarti di un impegno», nell'ordine del selettore.
const MINUTI: [u32; 4] = [0, 5, 10, 15];
/// Quanto si legge al più del file scelto: un byte oltre il tetto di `leggi_file_client`, che lo rifiuta.
const LETTURA_FILE: u64 = 64 * 1024 + 1;

const BROWSER_NO: &str = "Non riesco ad aprire il browser.";
const ANNULLATO: &str = "Collegamento annullato.";
const FILE_NON_LETTO: &str = "Non riesco a leggere il file scelto.";
const FILE_NON_SALVATO: &str = "Non riesco a salvare il file del client: non è cambiato nulla.";
const CLIENT_NON_LETTO: &str = "Non riesco a leggere il file del client salvato. Riprova.";
const CLIENT_ILLEGGIBILE: &str = "Il file del client salvato non si legge più: sceglilo di nuovo.";
const ACCESSO_NON_SALVATO: &str = "Non riesco a salvare l'accesso su questo PC: Google non è collegato.";
const ACCESSO_NON_SALVATO_RESTA: &str = "Non riesco a salvare l'accesso su questo PC: resta collegato l'account di prima.";
const IN_PROVA: &str = "In prova non si collega.";
const ACCESSO_NON_SALVATO_RICOLLEGA: &str = "Non riesco a salvare l'accesso su questo PC: l'account è ancora da ricollegare.";
const FINISCO: &str = "Finisco di togliere l'accesso di prima…";
const COLLEGATO: &str = "Collegato.";
const REVOCO: &str = "Scollegato da isola. Tolgo l'accesso anche da Google…";
const SCOLLEGATO: &str = "Scollegato.";
const SCOLLEGATO_FILE_RIMASTO: &str = "Scollegato. Il file dell'accesso non si è potuto cancellare, ma non vale più.";
const FILE_RIMASTO: &str = "Il file dell'accesso su questo PC non si è potuto cancellare: riprovo al prossimo avvio.";
const MAIL_NO: &str = "Manca il permesso per la Mail. Per averlo, ricollega e lascia spuntata la sua casella.";
const AGENDA_NO: &str = "Manca il permesso per l'Agenda. Per averlo, ricollega e lascia spuntate le sue caselle.";
/// Il 403 di un modulo, detto nella sezione: la causa non è certa, si dice solo che cosa controllare.
pub(crate) const AGENDA_RIFIUTATA: &str = "Google rifiuta la lettura dell'Agenda. Controlla che nel progetto su Google Cloud sia attiva Google Calendar API: isola riprova da sola.";
pub(crate) const MAIL_RIFIUTATA: &str = "Google rifiuta la lettura della Mail. Controlla che nel progetto su Google Cloud sia attiva Gmail API: isola riprova da sola.";
const INTERROTTO: &str = "Il collegamento si è interrotto. Riprova.";

/// Una frase da mostrare: solo costanti, mai un testo che arriva da fuori.
pub struct FraseErrore(pub &'static str);

/// Ciò che non si fa sul thread dell'interfaccia.
pub enum LavoroGoogle {
    /// Aspetta il ritorno del browser (al più 5 minuti, o finché `ferma`) e scambia il codice.
    Collega { client: Client, attesa: Attesa, ferma: Arc<AtomicBool> },
    Revoca { token: Segreto },
    /// Al più uno alla volta. `accesso` è quello della generazione in cui parte (D5).
    Leggi { lettura: Lettura, accesso: Arc<Accesso>, credenziali: Credenziali },
}

/// Che cosa leggere in un giro.
#[derive(Clone, Copy)]
pub struct Lettura {
    /// Il periodo degli eventi.
    pub agenda: Option<(DateTime<Utc>, DateTime<Utc>)>,
    pub mail: bool,
}

/// I calendari accesi, ognuno coi suoi eventi.
#[derive(Default)]
pub struct Impegni {
    pub letti: Vec<(CalendarioLetto, Vec<EventoLetto>)>,
    /// Quanti non si sono potuti leggere; quali non si dice (H3-7).
    pub saltati: usize,
}

/// `None` = non chiesta.
pub struct EsitoLettura {
    pub agenda: Option<Result<Impegni, ErroreGoogle>>,
    /// La cassaforte ha reso `Rotta`: può essere un rifiuto passeggero di Windows.
    pub rotta: bool,
    pub mail: Option<LetturaMail>,
}

/// I numeri della Mail (H3, Task 7).
pub enum LetturaMail {
    /// Schermo bloccato (D21): nessuna richiesta. Non è un errore, si riprova alla scadenza dopo.
    Saltata,
    Letta(Result<Numeri, ErroreGoogle>),
}

/// Con che cosa si presenta una lettura.
pub enum Credenziali {
    /// A Google: la cassaforte si legge solo se l'access token va rinnovato.
    Vere { client_id: String, cassaforte: Arc<dyn Cassaforte> },
    /// Al server finto, solo in prova. `presente`: anche a schermo bloccato si legge.
    Finte { base: String, token: Arc<Segreto>, presente: bool },
}

/// Il server finto della prova.
struct Finta {
    base: String,
    token: Arc<Segreto>,
    /// Paolo vale «presente», anche a schermo bloccato (la misura a riposo del Task 8).
    presente: bool,
}

const VAR_BASE: &str = "ITSYHOME_GOOGLE_BASE";
const VAR_TOKEN: &str = "ITSYHOME_GOOGLE_TOKEN";
const VAR_PRESENTE: &str = "ITSYHOME_GOOGLE_PRESENTE";
/// Come comincia un token finto: ogni altro non parte, può essere uno vero incollato per sbaglio.
const TOKEN_FINTO: &str = "finta-";

/// Il server finto, solo in prova. Basta una delle due variabili: metà configurazione è un errore della
/// lettura, non un motivo per andare da Google.
fn finta(in_prova: bool, base: Option<String>, token: Option<String>) -> Option<(String, Segreto)> {
    let (base, token) = (base.unwrap_or_default(), token.unwrap_or_default());
    (in_prova && !(base.is_empty() && token.is_empty())).then(|| (base, Segreto::nuovo(token.into_bytes())))
}

/// Ogni quanto si legge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passo {
    Agenda,
    MailAttivo,
    MailInattivo,
}

/// Quando rileggere (D12), in secondi Unix: dopo `errori` di fila si riprova prima, poi sempre più di rado.
pub fn scadenza(ultima: i64, errori: u32, passo: Passo) -> i64 {
    let minuti: &[i64] = match passo {
        Passo::Agenda => &[15, 1, 2, 4, 8, 15],
        Passo::MailAttivo => &[2, 2, 4, 8, 10],
        Passo::MailInattivo => &[10],
    };
    ultima + 60 * minuti[(errori as usize).min(minuti.len() - 1)]
}

/// Un salto più lungo di così fra due giri da 5 s: il PC era sospeso.
const SALTO: i64 = 60;
/// Al ritorno dalla sospensione e all'apertura del pannello si rilegge se i dati sono più vecchi di così.
const FRESCA: i64 = 2 * 60;

/// Com'è andata finora la lettura di un modulo.
#[derive(Clone, Copy, Default)]
struct Passate {
    /// Quando è partita l'ultima.
    ultima: Option<i64>,
    errori: u32,
    /// Quando è partita l'ultima riuscita: l'ora dei dati che si vedono.
    buona: Option<i64>,
    /// I calendari che quella non ha potuto leggere.
    saltati: usize,
    errore: Option<ErroreGoogle>,
}

impl Passate {
    /// Va riletta: scaduta, mai letta, o l'orologio del PC è tornato indietro.
    fn dovuta(&self, unix: i64, passo: Passo) -> bool {
        self.ultima.is_none_or(|u| unix < u || unix >= scadenza(u, self.errori, passo))
    }

    fn vecchia(&self, unix: i64) -> bool {
        self.ultima.is_none_or(|u| unix < u || unix - u > FRESCA)
    }
}

pub enum EsitoGoogle {
    /// Se non è riuscito, che cosa dire e l'accesso che Google ha dato lo stesso.
    Collegato(Result<Collegato, (FraseErrore, Option<Scartato>)>),
    Revocato(EsitoRevoca),
    Letto(EsitoLettura),
}

/// Fa partire un lavoro; l'esito torna **sempre**, una volta, a `Ponte::google_arrivato` con lo stesso
/// numero: la generazione di un collegamento o di una lettura, o il numero della revoca.
pub type AvviaLavoro = dyn Fn(u64, LavoroGoogle);

/// Ciò che il ponte usa del mondo fuori: vero da `main`, finto nei test.
struct Mezzi {
    cassaforte: Arc<dyn Cassaforte>,
    scegli: Box<ScegliFile>,
    avvia: Box<AvviaLavoro>,
}

/// Com'è un modulo di Google: la sua carta dipende da qui.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatoGoogle {
    DaCollegare,
    /// Collegato, ma senza il permesso di questo modulo (D6).
    NonAutorizzato,
    DaRicollegare,
    /// Nessuna lettura è ancora finita.
    PrimaLettura,
    /// `saltati`: quanti calendari non si leggono: lo dice la pagina Agenda.
    Buono { alle: i64, saltati: usize },
    /// L'ultima lettura non è riuscita; `alle` è l'ora dei dati che ci sono, se ci sono.
    Fuori { alle: Option<i64>, errore: ErroreGoogle },
}

pub(crate) struct ContoGoogle {
    /// `None` finché nessuno chiama `google_usa` (ogni test che non lo fa): nessun comando fa nulla.
    mezzi: RefCell<Option<Rc<Mezzi>>>,
    generazione: Cell<u64>,
    /// Il segnale che ferma il collegamento in corso; `None` se non ce n'è uno.
    ferma: RefCell<Option<Arc<AtomicBool>>>,
    /// «Collega Google» aspetta che finisca una revoca.
    in_coda: Cell<bool>,
    revoche: RefCell<Revoche>,
    /// Accessi che isola non tiene, arrivati mentre un altro collegamento aspettava.
    tardivi: RefCell<Vec<Scartato>>,
    /// L'access token (D5): uno nuovo per generazione, così un thread rimasto indietro scrive in un
    /// oggetto che nessuno legge più.
    accesso: RefCell<Arc<Accesso>>,
    /// «Ricollega Google» è già stato detto: non si ripete finché non ci si ricollega.
    da_ricollegare: Cell<bool>,
    /// L'esito dell'ultima azione e se è un errore; vuoto = nulla da dire.
    riga: Cell<(&'static str, bool)>,
    /// Scollegando, la cassaforte non ha cancellato il file dell'accesso.
    file_rimasto: Cell<bool>,
    /// La finestra di scelta del file è aperta: non se ne apre un'altra.
    scelta_aperta: Arc<AtomicBool>,
    /// Quando è partita la lettura di cui si aspetta l'esito: un'altra non parte, nemmeno per un account
    /// nuovo.
    in_lettura: Cell<Option<i64>>,
    agenda: Cell<Passate>,
    mail: Cell<Passate>,
    /// Quante letture di fila hanno trovato la cassaforte `Rotta`.
    rotte: Cell<u32>,
    /// Quando è passato l'ultimo giro dei servizi, per accorgersi della sospensione.
    giro: Cell<Option<i64>>,
    finta: RefCell<Option<Finta>>,
}

impl ContoGoogle {
    pub(crate) fn nuovo() -> ContoGoogle {
        ContoGoogle {
            mezzi: RefCell::new(None),
            generazione: Cell::new(0),
            ferma: RefCell::new(None),
            in_coda: Cell::new(false),
            revoche: RefCell::default(),
            tardivi: RefCell::default(),
            accesso: RefCell::new(Arc::new(Accesso::vuoto())),
            da_ricollegare: Cell::new(false),
            riga: Cell::new(("", false)),
            file_rimasto: Cell::new(false),
            scelta_aperta: Arc::new(AtomicBool::new(false)),
            in_lettura: Cell::new(None),
            agenda: Cell::default(),
            mail: Cell::default(),
            rotte: Cell::new(0),
            giro: Cell::new(None),
            finta: RefCell::new(None),
        }
    }

    /// Una generazione nuova, con un access token vuoto: ciò che è partito prima non conta più.
    fn avanti(&self) -> u64 {
        self.generazione.set(self.generazione.get() + 1);
        *self.accesso.borrow_mut() = Arc::new(Accesso::vuoto());
        self.rotte.set(0);
        self.generazione.get()
    }
}

/// Spegne il segnale quando si butta, comunque finisca la scelta del file.
struct Aperta(Arc<AtomicBool>);

impl Drop for Aperta {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Perché lo scambio del codice non è riuscito, detto a chi sta collegando l'account.
fn frase_dello_scambio(e: ErroreGoogle) -> &'static str {
    match e {
        ErroreGoogle::ClientRifiutato => "Google non accetta il file del client: controlla che sia quello giusto.",
        ErroreGoogle::Rete => "Non riesco a raggiungere Google. Riprova.",
        ErroreGoogle::TroppeRichieste => "Troppe richieste a Google. Riprova più tardi.",
        ErroreGoogle::ConcessioneScaduta
        | ErroreGoogle::AccessoScaduto
        | ErroreGoogle::Negato
        | ErroreGoogle::Servizio(_)
        | ErroreGoogle::Formato => "Google non ha completato il collegamento. Riprova.",
    }
}

/// Un token che Google non conosce più (400) non vale già più.
fn revocato(esito: Result<(), ErroreGoogle>) -> EsitoRevoca {
    match esito {
        Ok(()) => EsitoRevoca::Revocato,
        Err(ErroreGoogle::Servizio(400) | ErroreGoogle::ConcessioneScaduta) => EsitoRevoca::GiaNonValido,
        Err(_) => EsitoRevoca::NonRiuscita,
    }
}

/// Una lettura fallita così vuole che Paolo si ricolleghi; ogni altro errore può passare da solo.
pub(super) fn errore_da_ricollegare(e: ErroreGoogle) -> bool {
    matches!(e, ErroreGoogle::ConcessioneScaduta | ErroreGoogle::ClientRifiutato)
}

/// Lo stesso per il refresh token nella cassaforte: assente o illeggibile. Il file illeggibile resta
/// dov'è (può dipendere dal profilo Windows): lo sostituisce solo un collegamento riuscito.
pub(super) fn cassaforte_da_ricollegare(letto: &Result<Option<Segreto>, ErroreCassaforte>) -> bool {
    matches!(letto, Ok(None) | Err(ErroreCassaforte::Rotta))
}

/// I calendari accesi e i loro eventi nel periodo. Uno che Google nega o non trova più (condivisione
/// tolta, cancellato) si salta e si conta: fallirebbe sempre, e fermerebbe gli altri. Se si saltano tutti,
/// o l'errore è un altro, la lettura non è riuscita; l'accesso scaduto deve uscire, o non si rinnova.
fn leggi_agenda(rete: &ClientGoogle, token: &Segreto, (da, a): (DateTime<Utc>, DateTime<Utc>)) -> Result<Impegni, ErroreGoogle> {
    let calendari = rete.calendari(token)?;
    let mut impegni = Impegni::default();
    let mut ultimo = None;
    for c in calendari {
        match rete.eventi(token, &c.id, da, a) {
            Ok(eventi) => impegni.letti.push((c, eventi)),
            Err(e @ (ErroreGoogle::Negato | ErroreGoogle::Servizio(404))) => {
                impegni.saltati += 1;
                ultimo = Some(e);
            }
            Err(e) => return Err(e),
        }
    }
    match ultimo {
        Some(e) if impegni.letti.is_empty() => Err(e),
        _ => Ok(impegni),
    }
}

/// Un segreto del client che non si legge più non torna da solo: va scelto di nuovo il file. `rotta` si
/// accende se la cassaforte ha reso `Rotta`.
fn segreto_del_client(letto: Result<Option<Segreto>, ErroreCassaforte>, rotta: &Cell<bool>) -> Result<Option<Segreto>, ErroreGoogle> {
    rotta.set(rotta.get() || matches!(letto, Err(ErroreCassaforte::Rotta)));
    letto.map_err(|e| if e == ErroreCassaforte::Rotta { ErroreGoogle::ClientRifiutato } else { ErroreGoogle::Rete })
}

/// Un access token nuovo. Il refresh token si legge qui, e solo qui; se manca o non si legge più è come
/// se Google lo rifiutasse, un errore del disco invece può passare.
fn rinnova(
    rete: &ClientGoogle,
    client_id: &str,
    cassaforte: &dyn Cassaforte,
    rotta: &Cell<bool>,
) -> Result<api_google::RispostaToken, ErroreGoogle> {
    let letto = cassaforte.leggi(NomeSegreto::GoogleRefresh);
    rotta.set(rotta.get() || matches!(letto, Err(ErroreCassaforte::Rotta)));
    if cassaforte_da_ricollegare(&letto) {
        return Err(ErroreGoogle::ConcessioneScaduta);
    }
    let Ok(Some(refresh)) = letto else { return Err(ErroreGoogle::Rete) };
    let segreto = segreto_del_client(cassaforte.leggi(NomeSegreto::GoogleClient), rotta)?;
    let client = Client { id: client_id.to_owned(), segreto };
    rete.token(&Chiamata::Rinnovo { client: &client, refresh: &refresh })
}

/// Quante conversazioni sono da leggere (spec §4.8): quattro numeri e nient'altro. Una categoria che Google
/// non trova resta «non si sa», e non ferma le altre; la Posta in arrivo c'è sempre.
fn leggi_mail(rete: &ClientGoogle, token: &Segreto) -> Result<Numeri, ErroreGoogle> {
    let categoria = |quale| match rete.non_lette(token, quale) {
        Err(ErroreGoogle::Servizio(404)) => Ok(None),
        letto => letto,
    };
    Ok(Numeri {
        inbox: rete.non_lette(token, Etichetta::Inbox)?,
        personal: categoria(Etichetta::Personal)?,
        updates: categoria(Etichetta::Updates)?,
        promotions: categoria(Etichetta::Promotions)?,
    })
}

/// Una lettura intera, con un client solo; l'errore di un modulo non ferma l'altro. A schermo bloccato
/// (D21) la Mail si salta prima di ogni richiesta. Con le credenziali finte `rete` (Google) non si usa mai:
/// una base o un token non validi sono un errore.
fn leggi(
    lettura: Lettura,
    accesso: &Accesso,
    credenziali: &Credenziali,
    rete: impl Fn() -> ClientGoogle,
    bloccato: impl Fn() -> bool,
) -> EsitoLettura {
    let presente = matches!(credenziali, Credenziali::Finte { presente: true, .. });
    let saltata = lettura.mail && !presente && bloccato();
    let mut esito = EsitoLettura { agenda: None, rotta: false, mail: saltata.then_some(LetturaMail::Saltata) };
    if lettura.agenda.is_none() && (saltata || !lettura.mail) {
        return esito;
    }
    let google = match credenziali {
        Credenziali::Vere { .. } => Ok(rete()),
        Credenziali::Finte { base, token, .. } if token.testo().is_some_and(|t| t.starts_with(TOKEN_FINTO)) => {
            api_google::finto(base).map_err(|_| ErroreGoogle::Formato)
        }
        Credenziali::Finte { .. } => Err(ErroreGoogle::Formato),
    };
    let rotta = Cell::new(false);
    if let Some(periodo) = lettura.agenda {
        esito.agenda = Some(col_token(&google, accesso, credenziali, &rotta, |rete, token| leggi_agenda(rete, token, periodo)));
    }
    if lettura.mail && !saltata {
        esito.mail = Some(LetturaMail::Letta(col_token(&google, accesso, credenziali, &rotta, leggi_mail)));
    }
    esito.rotta = rotta.get();
    esito
}

/// Usa il client col token: quello vero, rinnovato se serve, o quello finto.
fn col_token<T>(
    google: &Result<ClientGoogle, ErroreGoogle>,
    accesso: &Accesso,
    credenziali: &Credenziali,
    rotta: &Cell<bool>,
    usa: impl Fn(&ClientGoogle, &Segreto) -> Result<T, ErroreGoogle>,
) -> Result<T, ErroreGoogle> {
    let google = google.as_ref().map_err(|e| *e)?;
    match credenziali {
        Credenziali::Finte { token, .. } => usa(google, token),
        Credenziali::Vere { client_id, cassaforte } => {
            accesso.con(adesso_unix(), || rinnova(google, client_id, &**cassaforte, rotta), |token| usa(google, token))
        }
    }
}

/// Il lavoro vero, sul thread «google». Il client della rete nasce solo se serve; `bloccato` dice se lo
/// schermo è bloccato.
pub(super) fn esegui(lavoro: LavoroGoogle, rete: impl Fn() -> ClientGoogle, bloccato: impl Fn() -> bool) -> EsitoGoogle {
    match lavoro {
        LavoroGoogle::Collega { client, attesa, ferma } => {
            let esito = attesa.aspetta(Limiti::VERI, &ferma).map_err(|e| (FraseErrore(e.frase()), None)).and_then(|codice| {
                // «Annulla» insieme al ritorno buono: il codice non si scambia nemmeno.
                if ferma.load(Ordering::SeqCst) {
                    return Err((FraseErrore(ANNULLATO), None));
                }
                api_google::collega(&client, &rete(), codice, adesso_unix())
                    .map_err(|NonCollegato { errore, scartato }| (FraseErrore(frase_dello_scambio(errore)), scartato))
            });
            EsitoGoogle::Collegato(esito)
        }
        LavoroGoogle::Revoca { token } => EsitoGoogle::Revocato(revocato(rete().revoca(&token))),
        LavoroGoogle::Leggi { lettura, accesso, credenziali } => EsitoGoogle::Letto(leggi(lettura, &accesso, &credenziali, rete, bloccato)),
    }
}

/// Consegna l'esito di un lavoro una volta sola, comunque vada: se si butta senza consegnarlo (il thread
/// va in panico o non nasce) consegna quello di riserva. Senza, «Collega» aspetterebbe per sempre.
struct Consegna<F: FnOnce(EsitoGoogle)>(Option<(F, EsitoGoogle)>);

impl<F: FnOnce(EsitoGoogle)> Consegna<F> {
    fn nuova(lavoro: &LavoroGoogle, consegna: F) -> Consegna<F> {
        let riserva = match lavoro {
            LavoroGoogle::Collega { .. } => EsitoGoogle::Collegato(Err((FraseErrore(INTERROTTO), None))),
            LavoroGoogle::Revoca { .. } => EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita),
            LavoroGoogle::Leggi { lettura, .. } => EsitoGoogle::Letto(EsitoLettura {
                agenda: lettura.agenda.map(|_| Err(ErroreGoogle::Rete)),
                rotta: false,
                mail: lettura.mail.then_some(LetturaMail::Letta(Err(ErroreGoogle::Rete))),
            }),
        };
        Consegna(Some((consegna, riserva)))
    }

    fn fatto(mut self, esito: EsitoGoogle) {
        if let Some((consegna, _)) = self.0.take() {
            consegna(esito);
        }
    }
}

impl<F: FnOnce(EsitoGoogle)> Drop for Consegna<F> {
    fn drop(&mut self) {
        if let Some((consegna, riserva)) = self.0.take() {
            consegna(riserva);
        }
    }
}

/// `AvviaLavoro` vero: un thread «google» per lavoro, l'esito torna sul thread dell'interfaccia.
#[cfg(windows)]
pub fn avvia_lavoro(numero: u64, lavoro: LavoroGoogle) {
    let consegna = Consegna::nuova(&lavoro, move |esito| {
        // Se il ciclo eventi è finito isola si sta chiudendo: nessuno riceve più nulla.
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(p) = super::ponte() {
                p.google_arrivato(numero, esito, Instant::now());
            }
        });
    });
    // Se il thread non nasce si butta la chiusura, e con lei `consegna`.
    let _ = std::thread::Builder::new().name("google".into()).spawn(move || consegna.fatto(esegui(lavoro, api_google::google, crate::sistema::schermo_bloccato::bloccato)));
}

/// I primi byte del file scelto; la capacità è esatta, un vettore che cresce lascerebbe copie del
/// segreto del client.
fn leggi_scelto(file: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let mut byte = Zeroizing::new(Vec::with_capacity(LETTURA_FILE as usize));
    std::fs::File::open(file).ok()?.take(LETTURA_FILE).read_to_end(&mut byte).ok()?;
    Some(byte)
}

/// Il permesso di quel modulo è stato dato (D6).
fn permesso(c: &ConfigGoogle, modulo: &str) -> bool {
    match modulo {
        "agenda" => c.agenda,
        "mail" => c.mail,
        _ => false,
    }
}

/// Collegato, ma a un modulo acceso manca il permesso (D6): che cosa fare. Vuoto se non manca nulla.
fn frase_permessi(c: &Config) -> String {
    let mancano = [(c.google.agenda, AGENDA.id, AGENDA_NO), (c.google.mail, MAIL.id, MAIL_NO)];
    let frasi: Vec<&str> = mancano.iter().filter(|(dato, id, _)| c.google.collegato && !dato && attivo(&c.moduli, id)).map(|(_, _, f)| *f).collect();
    frasi.join(" ")
}

fn riga_account(c: &ConfigGoogle, browser: bool, da_ricollegare: bool) -> String {
    if browser {
        return "In attesa del browser… Se Google mostra un errore, premi Annulla.".into();
    }
    if !c.collegato {
        return if c.client_id.is_empty() { "Prima scegli il file del client." } else { "Non collegato" }.into();
    }
    if da_ricollegare {
        return format!("{} · da ricollegare", c.email);
    }
    let segno = |dato: bool| if dato { "✓" } else { "non autorizzata" };
    format!("{} · Agenda {} · Mail {}", c.email, segno(c.agenda), segno(c.mail))
}

impl Ponte {
    /// Il server finto della prova, dalle variabili d'ambiente. Fuori dalla prova non contano.
    pub fn google_usa_ambiente(&self, var: impl Fn(&str) -> Option<String>) {
        let in_prova = var(crate::avvio::VAR_CARTELLA).is_some_and(|v| !v.is_empty());
        let finta = finta(in_prova, var(VAR_BASE), var(VAR_TOKEN));
        let presente = var(VAR_PRESENTE).as_deref() == Some("1");
        *self.google.finta.borrow_mut() = finta.map(|(base, token)| Finta { base, token: Arc::new(token), presente });
    }

    /// Dal giro da 5 s dei servizi (D11). `inattivo`: da quanto Paolo non tocca il PC, se si sa.
    #[cfg_attr(not(windows), allow(dead_code))] // la chiama solo `servizi`, su Windows
    pub fn google_controlla(&self, inattivo: Option<Duration>) {
        self.google_controlla_alle(adesso_unix(), Instant::now(), inattivo);
    }

    pub(crate) fn google_controlla_alle(&self, unix: i64, ora: Instant, inattivo: Option<Duration>) {
        if !self.casa.con_config(|c| c.google.collegato) {
            return;
        }
        let sospeso = self.google.giro.replace(Some(unix)).is_some_and(|prima| unix - prima > SALTO);
        if sospeso {
            // La sveglia singola può essere rimasta indietro col PC.
            self.agenda_segui(ora);
        }
        let mail = if self.google_inattivo(inattivo).is_some_and(|d| d >= DORME_DOPO) { Passo::MailInattivo } else { Passo::MailAttivo };
        let da_leggere = |p: &Cell<Passate>, passo| p.get().dovuta(unix, passo) || sospeso && p.get().vecchia(unix);
        self.google_leggi(unix, da_leggere(&self.google.agenda, Passo::Agenda), da_leggere(&self.google.mail, mail));
    }

    /// Da quanto Paolo è via, per le letture: con la finta può valere sempre presente.
    fn google_inattivo(&self, inattivo: Option<Duration>) -> Option<Duration> {
        let presente = self.google.finta.borrow().as_ref().is_some_and(|f| f.presente);
        if presente { Some(Duration::ZERO) } else { inattivo }
    }

    /// Il pannello si è aperto: si rilegge ciò che ha più di 2 minuti.
    pub(super) fn google_pannello_aperto(&self, unix: i64) {
        if self.casa.con_config(|c| c.google.collegato) {
            self.google_leggi(unix, self.google.agenda.get().vecchia(unix), self.google.mail.get().vecchia(unix));
        }
    }

    /// «Riprova»: subito, senza aspettare la scadenza.
    pub fn google_leggi_adesso(&self, modulo: &str) {
        self.google_leggi(adesso_unix(), modulo == AGENDA.id, modulo == MAIL.id);
    }

    /// Il modulo si può leggere: account collegato, permesso dato, accesso ancora buono, modulo acceso.
    fn google_si_legge(&self, modulo: &str) -> bool {
        !self.google.da_ricollegare.get()
            && self.casa.con_config(|c| c.google.collegato && permesso(&c.google, modulo) && attivo(&c.moduli, modulo))
            && self.moduli_vivi.borrow().iter().any(|m| m.identita().id == modulo)
    }

    /// Fa partire una lettura di ciò che è chiesto e si può leggere; niente se ce n'è già una in corso o
    /// se le impostazioni non si sono lette (l'account in memoria non sarebbe quello di Paolo).
    fn google_leggi(&self, unix: i64, agenda: bool, mail: bool) {
        if !(agenda || mail) || self.google.in_lettura.get().is_some() {
            return;
        }
        let lettura = Lettura {
            agenda: (agenda && self.google_si_legge(AGENDA.id)).then(|| self.agenda_finestra(unix)).flatten(),
            mail: mail && self.google_si_legge(MAIL.id),
        };
        if lettura.agenda.is_none() && !lettura.mail || self.casa.impostazioni_non_lette() {
            return;
        }
        let Some(m) = self.google_mezzi() else { return };
        for (chiesta, p) in [(lettura.agenda.is_some(), &self.google.agenda), (lettura.mail, &self.google.mail)] {
            if chiesta {
                p.set(Passate { ultima: Some(unix), ..p.get() });
            }
        }
        let credenziali = match &*self.google.finta.borrow() {
            Some(f) => Credenziali::Finte { base: f.base.clone(), token: f.token.clone(), presente: f.presente },
            None => Credenziali::Vere {
                client_id: self.casa.con_config(|c| c.google.client_id.clone()),
                cassaforte: m.cassaforte.clone(),
            },
        };
        self.google.in_lettura.set(Some(unix));
        // «Provo…», se la pagina è aperta e Google non risponde.
        self.scrivi_pagina_agenda();
        let accesso = self.google.accesso.borrow().clone();
        (m.avvia)(self.google.generazione.get(), LavoroGoogle::Leggi { lettura, accesso, credenziali });
    }

    /// La lettura in corso si dimentica, e la prossima può partire subito.
    #[cfg(test)]
    pub(super) fn google_fine_lettura_di_prova(&self) {
        self.google.in_lettura.take();
        self.google_ricomincia();
    }

    /// L'esito di una lettura. Di una generazione vecchia, o di un modulo spento intanto, si butta: se
    /// l'account c'è ancora, il prossimo giro rilegge.
    fn google_letto(&self, numero: u64, esito: EsitoLettura, ora: Instant) {
        let partita = self.google.in_lettura.take();
        if numero != self.google.generazione.get() {
            self.google_ricomincia();
            return self.scrivi_pagina_agenda();
        }
        // Windows può rifiutare una volta di aprire la cassaforte e poi riuscirci: la prima `Rotta` è un
        // errore come gli altri, con la sua riprova.
        // Una lettura solo saltata non l'ha toccata: il conto resta.
        if esito.agenda.is_some() || !matches!(esito.mail, Some(LetturaMail::Saltata)) {
            self.google.rotte.set(if esito.rotta { self.google.rotte.get() + 1 } else { 0 });
        }
        let passeggera = self.google.rotte.get() == 1;
        if let Some(agenda) = esito.agenda.filter(|_| self.google_si_legge(AGENDA.id)) {
            match agenda {
                Ok(letti) => {
                    self.google.agenda.set(Passate { ultima: partita, errori: 0, buona: partita, saltati: letti.saltati, errore: None });
                    self.agenda_letta(letti.letti);
                }
                Err(e) => self.google_non_letto(&self.google.agenda, partita, e, passeggera, ora),
            }
            self.agenda_segui(ora);
        }
        // Se l'Agenda ha appena trovato l'accesso morto la Mail non si legge più, e il suo esito si butta.
        if let Some(LetturaMail::Letta(mail)) = esito.mail.filter(|_| self.google_si_legge(MAIL.id)) {
            self.mail_nota(None);
            match mail {
                Ok(numeri) => {
                    self.google.mail.set(Passate { ultima: partita, buona: partita, ..Passate::default() });
                    self.mail_letta(&numeri, ora);
                }
                Err(e) => self.google_non_letto(&self.google.mail, partita, e, passeggera, ora),
            }
            self.mail_segui();
        }
        // «Provo…» se ne va anche se l'Agenda non era nella lettura; la sezione dice se Google rifiuta.
        self.scrivi_pagina_agenda();
        self.google_riempi_aperta();
    }

    /// I moduli che si leggono e che Google rifiuta (403): che cosa controllare. Vuoto se nessuno.
    fn google_frase_rifiuto(&self) -> String {
        let rifiutato = |id| self.google_si_legge(id) && self.google_passate(id).get().errore == Some(ErroreGoogle::Negato);
        let frasi: Vec<&str> = [(AGENDA.id, AGENDA_RIFIUTATA), (MAIL.id, MAIL_RIFIUTATA)].into_iter().filter(|(id, _)| rifiutato(id)).map(|(_, f)| f).collect();
        frasi.join(" ")
    }

    /// Una lettura non riuscita di un modulo: si riprova prima, o si chiede di ricollegare.
    fn google_non_letto(&self, passate: &Cell<Passate>, partita: Option<i64>, e: ErroreGoogle, passeggera: bool, ora: Instant) {
        let e = if passeggera { ErroreGoogle::Rete } else { e };
        let prima = passate.get();
        passate.set(Passate { ultima: partita, errori: prima.errori.saturating_add(1), errore: Some(e), ..prima });
        if errore_da_ricollegare(e) {
            self.google_da_ricollegare(ora);
        }
    }

    /// Il prossimo giro rilegge tutto. I dati che si vedono, se restano, tengono la loro ora.
    pub(super) fn google_ricomincia(&self) {
        for p in [&self.google.agenda, &self.google.mail] {
            p.set(Passate { ultima: None, ..p.get() });
        }
    }

    /// Un modulo di Google acceso o spento: i suoi dati non ci sono più, quindi nemmeno la loro ora. Senza,
    /// riacceso direbbe «Nessun impegno» prima di aver letto.
    pub(super) fn google_modulo_da_capo(&self, modulo: &str) {
        self.google_passate(modulo).take();
    }

    fn google_passate(&self, modulo: &str) -> &Cell<Passate> {
        if modulo == MAIL.id { &self.google.mail } else { &self.google.agenda }
    }

    /// Un account nuovo, o nessuno: letture da capo. `agenda` e `mail` dicono se quei dati restano (lo
    /// stesso account, col permesso di prima); se no vanno via.
    ///
    /// Gli eventi che valgono ancora tengono la loro ora: senza, la pagina direbbe «In attesa di dati»
    /// sopra gli impegni. Se intanto sono scaduti l'ora va via con loro. I numeri della Mail restano con la
    /// loro base: ricollegare non è una mail nuova.
    fn google_account_cambiato(&self, agenda: bool, mail: bool) {
        let prima = self.google.mail.take();
        if mail {
            self.google.mail.set(Passate { buona: prima.buona, ..Passate::default() });
        } else {
            self.mail_dimentica();
        }
        let prima = self.google.agenda.take();
        if !agenda {
            self.agenda_dimentica();
        } else if !self.agenda_scaduta() {
            self.google.agenda.set(Passate { buona: prima.buona, saltati: prima.saltati, ..Passate::default() });
        }
        self.agenda_segui(Instant::now());
        self.mail_segui();
    }

    pub(super) fn google_stato(&self, modulo: &str) -> StatoGoogle {
        let (collegato, dato) = self.casa.con_config(|c| (c.google.collegato, permesso(&c.google, modulo)));
        let p = self.google_passate(modulo).get();
        match (p.errore, p.buona) {
            _ if !collegato => StatoGoogle::DaCollegare,
            _ if !dato => StatoGoogle::NonAutorizzato,
            _ if self.google.da_ricollegare.get() => StatoGoogle::DaRicollegare,
            (Some(errore), alle) => StatoGoogle::Fuori { alle, errore },
            (None, Some(alle)) => StatoGoogle::Buono { alle, saltati: p.saltati },
            (None, None) => StatoGoogle::PrimaLettura,
        }
    }

    /// Da `main` (solo Windows) coi mezzi veri; dai test coi finti. Toglie l'accesso che uno «Scollega»
    /// non è riuscito a cancellare. «Scollega» lascia l'id del client: se manca, la configurazione può
    /// essere di serie perché `assistente.json` non si è letto, e l'accesso può servire ancora.
    pub fn google_usa(&self, cassaforte: Arc<dyn Cassaforte>, scegli: Box<ScegliFile>, avvia: Box<AvviaLavoro>) {
        if self.casa.con_config(|c| !c.google.collegato && !c.google.client_id.is_empty()) {
            let _ = cassaforte.cancella(NomeSegreto::GoogleRefresh);
        }
        *self.google.mezzi.borrow_mut() = Some(Rc::new(Mezzi { cassaforte, scegli, avvia }));
    }

    fn google_mezzi(&self) -> Option<Rc<Mezzi>> {
        self.google.mezzi.borrow().clone()
    }

    /// Il `sub` dell'account che una revoca non deve spegnere (vuoto se non si sa). `None` se non ce n'è
    /// uno, o se il suo accesso non serve già più: va ricollegato, o nella cassaforte non c'è. Una
    /// cassaforte `Rotta` invece può passare da sola: l'account si tratta come uno di cui non si sa il
    /// `sub`, e nel dubbio non si revoca nulla.
    fn google_protetto(&self, m: &Mezzi) -> Option<String> {
        if self.google.da_ricollegare.get() {
            return None;
        }
        let sub = self.casa.con_config(|c| c.google.collegato.then(|| c.google.sub.clone()))?;
        match m.cassaforte.leggi(NomeSegreto::GoogleRefresh) {
            Ok(None) => None,
            Err(ErroreCassaforte::Rotta) => Some(String::new()),
            _ => Some(sub),
        }
    }

    /// Con la finta attiva nessun comando dell'account: si collegherebbe, o revocherebbe, davvero.
    /// A impostazioni non lette nessun comando tocca cassaforte, browser o rete: al riavvio tornano l'id
    /// del client e l'account di prima, che non corrisponderebbero più. Vero = fermarsi, è già detto.
    fn google_bloccato(&self) -> bool {
        let frase = if self.google_in_prova() {
            IN_PROVA
        } else if self.impostazioni_non_lette() {
            FRASE_NON_LETTA
        } else {
            return false;
        };
        self.google_dice(frase, true);
        true
    }

    /// Con la finta attiva neanche un link si apre: porterebbe al Google vero.
    pub(super) fn google_in_prova(&self) -> bool {
        self.google.finta.borrow().is_some()
    }

    pub(super) fn google_in_lettura(&self) -> bool {
        self.google.in_lettura.get().is_some()
    }

    fn google_dice(&self, frase: &'static str, errore: bool) {
        self.google.riga.set((frase, errore));
        self.google_riempi_aperta();
    }

    /// «Scegli il file del client…».
    pub fn google_scegli_file(&self) {
        let Some(m) = self.google_mezzi() else { return };
        if self.google_bloccato() || self.google.scelta_aperta.swap(true, Ordering::SeqCst) {
            return;
        }
        let aperta = Aperta(self.google.scelta_aperta.clone());
        (m.scegli)(Box::new(move |percorso| {
            let _aperta = aperta;
            // Si legge qui, non sul thread dell'interfaccia: una cartella di rete può non rispondere.
            let Some(letto) = percorso.map(|p| leggi_scelto(&p)) else { return };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(p) = super::ponte() {
                    p.google_file_scelto(letto);
                }
            });
        }));
    }

    /// Il file scelto (`None` se non si legge): se non va bene non cambia nulla, nemmeno un collegamento
    /// in corso. Uno buono sostituisce id e segreto e scollega l'account (D3); lo stesso di prima no.
    pub fn google_file_scelto(&self, letto: Option<Zeroizing<Vec<u8>>>) {
        let Some(m) = self.google_mezzi() else { return };
        if self.google_bloccato() {
            return;
        }
        let Some(byte) = letto else { return self.google_dice(FILE_NON_LETTO, true) };
        let Client { id, segreto } = match leggi_file_client(&byte) {
            Ok(client) => client,
            Err(e) => return self.google_dice(e.frase(), true),
        };
        if id == self.casa.con_config(|c| c.google.client_id.clone()) {
            let salvato = m.cassaforte.leggi(NomeSegreto::GoogleClient);
            if salvato.is_ok_and(|s| s.as_ref().map(Segreto::byte) == segreto.as_ref().map(Segreto::byte)) {
                // Via l'errore di un file scelto prima.
                if self.google.riga.get().1 {
                    self.google_dice("", false);
                }
                return;
            }
        }
        // Un file senza segreto è valido (D2): quello di prima si toglie, o partirebbe con l'id nuovo.
        let salvato = match &segreto {
            Some(s) => m.cassaforte.salva(NomeSegreto::GoogleClient, s),
            None => m.cassaforte.cancella(NomeSegreto::GoogleClient),
        };
        if salvato.is_err() {
            return self.google_dice(FILE_NON_SALVATO, true);
        }
        self.google_ferma();
        self.google.avanti();
        self.google.revoche.borrow_mut().lette();
        self.google.riga.set(("", false));
        if self.casa.con_config(|c| c.google.collegato) {
            self.google_scollega_e_revoca(&m);
        }
        self.casa.aggiorna_config(|c| c.google.client_id = id);
        self.google_decidi_tardivi(&m);
        self.google_riempi_aperta();
        // «Ricollega Google» ha la sua riga in Impostazioni › Avvisi da quando c'è un client.
        self.riempi_avvisi_aperta();
    }

    /// «Collega Google» (o «Ricollega»). Una revoca in corso spegnerebbe anche il consenso nuovo: finché
    /// non finisce il browser non si apre, poi si parte da soli.
    pub fn google_collega(&self) {
        let Some(m) = self.google_mezzi() else { return };
        if self.google_bloccato() || self.google_in_attesa() || self.casa.con_config(|c| c.google.client_id.is_empty()) {
            return;
        }
        // Chi preme ha davanti gli avvisi: sono letti.
        let in_corso = {
            let mut revoche = self.google.revoche.borrow_mut();
            revoche.lette();
            revoche.in_corso()
        };
        if in_corso {
            self.google.avanti();
            self.google.in_coda.set(true);
            return self.google_dice(FINISCO, false);
        }
        self.google_apri_consenso(&m);
    }

    /// Un collegamento aspetta il browser, o aspetta di aprirlo.
    fn google_in_attesa(&self) -> bool {
        self.google.in_coda.get() || self.google.ferma.borrow().is_some()
    }

    /// La porta si apre prima del browser (spec §4.5). L'account di prima, se c'è, resta com'è finché quello nuovo non è salvato.
    fn google_apri_consenso(&self, m: &Mezzi) {
        if self.google_bloccato() {
            return;
        }
        let (id, email) = self.casa.con_config(|c| (c.google.client_id.clone(), c.google.email.clone()));
        let segreto = match m.cassaforte.leggi(NomeSegreto::GoogleClient) {
            Ok(segreto) => segreto,
            Err(ErroreCassaforte::Rotta) => return self.google_dice(CLIENT_ILLEGGIBILE, true),
            Err(_) => return self.google_dice(CLIENT_NON_LETTO, true),
        };
        let attesa = match Attesa::apri(&id) {
            Ok(attesa) => attesa,
            Err(e) => return self.google_dice(e.frase(), true),
        };
        let generazione = self.google.avanti();
        let ferma = Arc::new(AtomicBool::new(false));
        *self.google.ferma.borrow_mut() = Some(ferma.clone());
        self.google_dice("", false);
        let apri = self.apri_url.borrow().clone();
        // Ricollegando, Google propone l'account di prima; per usarne un altro c'è «Scollega».
        let indirizzo = if self.google.da_ricollegare.get() { attesa.indirizzo_per(&email) } else { attesa.indirizzo() };
        let aperto = apri(&indirizzo);
        // Aprendo il browser Windows può far girare altri eventi: un «Annulla» arrivato lì vale.
        if generazione != self.google.generazione.get() {
            return;
        }
        // L'errore non si ripete: può nominare l'indirizzo, che ha lo `state`. Senza `attesa` la porta
        // si chiude.
        if aperto.is_err() {
            self.google_ferma();
            self.google.avanti();
            self.google_dice(BROWSER_NO, true);
            return self.google_decidi_tardivi(m);
        }
        (m.avvia)(generazione, LavoroGoogle::Collega { client: Client { id, segreto }, attesa, ferma });
    }

    /// Ferma il collegamento in corso, o quello che aspetta una revoca; falso se non ce n'era uno.
    fn google_ferma(&self) -> bool {
        let in_coda = self.google.in_coda.replace(false);
        let ferma = self.google.ferma.borrow_mut().take();
        if let Some(f) = &ferma {
            f.store(true, Ordering::SeqCst);
        }
        in_coda || ferma.is_some()
    }

    /// «Annulla» durante l'attesa.
    pub fn google_annulla(&self) {
        let Some(m) = self.google_mezzi() else { return };
        if self.google_ferma() {
            self.google.avanti();
            self.google_dice(ANNULLATO, false);
            self.google_decidi_tardivi(&m);
        }
    }

    pub fn google_scollega(&self) {
        let Some(m) = self.google_mezzi() else { return };
        if self.google_bloccato() || !self.casa.con_config(|c| c.google.collegato) {
            return;
        }
        self.google_ferma();
        self.google.revoche.borrow_mut().lette();
        self.google_scollega_e_revoca(&m);
        self.google_decidi_tardivi(&m);
        self.google_fuoco_alla_finestra();
    }

    /// Prima si cancella qui, poi si revoca col token tenuto in memoria (D3, H3-12). Senza un token da
    /// revocare (cassaforte illeggibile) l'accesso può essere ancora buono: si dice dove toglierlo.
    fn google_scollega_e_revoca(&self, m: &Mezzi) {
        let sub = Some(self.casa.con_config(|c| c.google.sub.clone()));
        let token = self.google_dimentica(m);
        let motivo = Motivo::Scollega(self.google.avanti());
        let Some(token) = token else {
            self.google.revoche.borrow_mut().rimasta(motivo, sub);
            return self.google_dice_file_rimasto();
        };
        self.google_dice(REVOCO, false);
        self.google_revoca(m, motivo, sub, token);
    }

    /// L'accesso non si è potuto revocare, e lo dicono gli avvisi: qui solo se è rimasto anche il file.
    fn google_dice_file_rimasto(&self) {
        let rimasto = self.google.file_rimasto.get();
        self.google_dice(if rimasto { FILE_RIMASTO } else { "" }, rimasto);
    }

    fn google_revoca(&self, m: &Mezzi, motivo: Motivo, sub: Option<String>, token: Segreto) {
        let numero = self.google.revoche.borrow_mut().parte(motivo, sub);
        (m.avvia)(numero, LavoroGoogle::Revoca { token });
    }

    /// Via dal PC accesso, account e permessi; restano id e segreto del client (D3). Restituisce il
    /// refresh token che c'era.
    fn google_dimentica(&self, m: &Mezzi) -> Option<Segreto> {
        let token = m.cassaforte.leggi(NomeSegreto::GoogleRefresh).ok().flatten();
        self.google.file_rimasto.set(m.cassaforte.cancella(NomeSegreto::GoogleRefresh).is_err());
        self.casa.aggiorna_config(|c| {
            let g = &mut c.google;
            (g.collegato, g.agenda, g.mail, g.collegato_il) = (false, false, false, 0);
            g.email.clear();
            g.sub.clear();
        });
        self.google.da_ricollegare.set(false);
        self.togli_voce(ID_GOOGLE_RICOLLEGA);
        self.google_account_cambiato(false, false);
        token
    }

    /// L'esito di un lavoro (thread dell'interfaccia).
    pub(crate) fn google_arrivato(&self, numero: u64, esito: EsitoGoogle, ora: Instant) {
        let Some(m) = self.google_mezzi() else { return };
        let esito = match esito {
            EsitoGoogle::Revocato(esito) => return self.google_revocato(&m, numero, esito),
            EsitoGoogle::Letto(esito) => return self.google_letto(numero, esito, ora),
            EsitoGoogle::Collegato(esito) => esito,
        };
        let adesso = numero == self.google.generazione.get();
        let scartato = match esito {
            Ok(c) if adesso && !self.impostazioni_non_lette() => self.google_collegato(&m, c),
            Ok(Collegato { refresh, sub, .. }) => {
                if adesso {
                    self.google.ferma.borrow_mut().take();
                }
                Some(Scartato { token: refresh, sub: Some(sub) })
            }
            Err((FraseErrore(frase), scartato)) => {
                if adesso {
                    self.google.ferma.borrow_mut().take();
                    // Il rifiuto è una scelta di Paolo, come «Annulla».
                    self.google_dice(frase, frase != ANNULLATO);
                }
                scartato
            }
        };
        self.google.tardivi.borrow_mut().extend(scartato);
        self.google_decidi_tardivi(&m);
    }

    /// Una revoca è finita. Se è quella di «Scollega» e nient'altro è successo, l'esito è il suo;
    /// altrimenti si parla solo se non è riuscita, negli avvisi.
    fn google_revocato(&self, m: &Mezzi, numero: u64, esito: EsitoRevoca) {
        let finita = self.google.revoche.borrow_mut().finita(numero, esito);
        let Some(motivo) = finita else { return };
        if motivo == Motivo::Scollega(self.google.generazione.get()) {
            match (esito != EsitoRevoca::NonRiuscita, self.google.file_rimasto.get()) {
                (true, false) => self.google_dice(SCOLLEGATO, false),
                (true, true) => self.google_dice(SCOLLEGATO_FILE_RIMASTO, true),
                (false, _) => self.google_dice_file_rimasto(),
            }
        }
        self.google_riempi_aperta();
        if !self.google.revoche.borrow().in_corso() && self.google.in_coda.replace(false) {
            self.google_apri_consenso(m);
        }
    }

    /// Che cosa fare degli accessi che isola non tiene. Con un collegamento in corso si aspetta: può
    /// essere dello stesso account.
    fn google_decidi_tardivi(&self, m: &Mezzi) {
        if self.google.ferma.borrow().is_some() {
            return;
        }
        let tardivi = self.google.tardivi.take();
        // Revocarli può spegnere l'account vero, che non si sa quale sia: si dice dove toglierli.
        if !tardivi.is_empty() && self.google_bloccato() {
            self.google.revoche.borrow_mut().forse();
            return self.google_riempi_aperta();
        }
        for Scartato { token, sub } in tardivi {
            match decidi(self.google_protetto(m).as_deref(), sub.as_deref()) {
                Decisione::Revoca => self.google_revoca(m, Motivo::Scarto, sub, token),
                Decisione::Tieni => {}
                Decisione::Dubbio => self.google.revoche.borrow_mut().forse(),
            }
        }
        self.google_riempi_aperta();
    }

    /// Prima la cassaforte, poi tutto il resto: senza il refresh token salvato l'account nuovo non è
    /// collegato, quello di prima resta, e l'accesso nuovo si restituisce da scartare. Se l'account è
    /// cambiato, quello di prima si revoca.
    fn google_collegato(&self, m: &Mezzi, c: Collegato) -> Option<Scartato> {
        let Collegato { accesso, refresh, sub, email, agenda, mail } = c;
        self.google.ferma.borrow_mut().take();
        self.google.avanti();
        let prima = self.casa.con_config(|c| c.google.clone());
        let vecchio = m.cassaforte.leggi(NomeSegreto::GoogleRefresh).ok().flatten();
        if m.cassaforte.salva(NomeSegreto::GoogleRefresh, &refresh).is_err() {
            let frase = match (prima.collegato, self.google_protetto(m)) {
                (false, _) => ACCESSO_NON_SALVATO,
                (true, Some(_)) => ACCESSO_NON_SALVATO_RESTA,
                (true, None) => ACCESSO_NON_SALVATO_RICOLLEGA,
            };
            self.google_dice(frase, true);
            return Some(Scartato { token: refresh, sub: Some(sub) });
        }
        *self.google.accesso.borrow_mut() = Arc::new(accesso);
        self.google.revoche.borrow_mut().risolta(Some(&sub));
        let stessa_email = prima.email.to_lowercase() == email.to_lowercase();
        let decisione = decidi(Some(&sub), Some(&prima.sub));
        let stesso = prima.collegato && !prima.sub.is_empty() && prima.sub == sub;
        self.casa.aggiorna_config(|c| {
            let g = &mut c.google;
            (g.collegato, g.sub, g.email, g.agenda, g.mail, g.collegato_il) = (true, sub, email, agenda, mail, adesso_unix());
        });
        self.google.da_ricollegare.set(false);
        self.togli_voce(ID_GOOGLE_RICOLLEGA);
        // Un accesso senza account (configurazione andata persa) non si sa di chi è. Quello rimasto dopo
        // uno «Scollega» invece è già stato revocato, o detto.
        if !prima.collegato && vecchio.is_some() && !self.google.file_rimasto.get() {
            self.google.revoche.borrow_mut().forse();
        }
        if prima.collegato {
            match (decisione, vecchio) {
                (Decisione::Revoca, Some(token)) => self.google_revoca(m, Motivo::Scarto, Some(prima.sub), token),
                (Decisione::Revoca, None) => self.google.revoche.borrow_mut().rimasta(Motivo::Scarto, Some(prima.sub)),
                // Una configurazione senza `sub`: l'email non basta per revocare, basta per il dubbio.
                (Decisione::Dubbio, _) if !stessa_email => self.google.revoche.borrow_mut().forse(),
                _ => {}
            }
        }
        // Ricollegando lo stesso account impegni e numeri restano, e ciò che è già avvisato non si ripete;
        // senza più il loro permesso no.
        self.google_account_cambiato(stesso && agenda, stesso && mail);
        self.google_dice(COLLEGATO, false);
        self.google_fuoco_alla_finestra();
        None
    }

    /// L'accesso non vale più (H3-13): la voce «Ricollega Google», una volta sola finché non ci si
    /// ricollega, anche se Paolo la archivia.
    pub(super) fn google_da_ricollegare(&self, ora: Instant) {
        if !self.casa.con_config(|c| c.google.collegato) || self.google.da_ricollegare.replace(true) {
            return;
        }
        if self.google.riga.get().0 == COLLEGATO {
            self.google.riga.set(("", false));
        }
        self.metti_voce_tipo_alle(voce_google_ricollega(ora), Some(TipoAvviso::GoogleRicollega), true, ora);
        self.agenda_segui(ora);
        self.mail_segui();
        self.google_riempi_aperta();
    }

    /// Un pulsante della voce «Ricollega Google». «Ricollega» la lascia: se ne va da sola quando il
    /// collegamento riesce.
    pub(super) fn google_azione(&self, pulsante: &str) {
        if pulsante == crate::attenzione::PULSANTE_RICOLLEGA {
            apri_al_punto(PUNTO_GOOGLE, || self.chiedi_impostazioni());
        } else {
            self.togli_voce(ID_GOOGLE_RICOLLEGA);
        }
    }

    /// Impostazioni › Account Google: testi, stato e comandi.
    pub(crate) fn collega_google(&self, f: &FinestraImpostazioni) {
        fn col_ponte(f: impl Fn(&Ponte) + 'static) -> impl Fn() + 'static {
            move || {
                if let Some(p) = super::ponte() {
                    f(&p);
                }
            }
        }
        self.google_riempi(f);
        f.on_google_scegli_file(col_ponte(Ponte::google_scegli_file));
        f.on_google_collega(col_ponte(Ponte::google_collega));
        f.on_google_annulla(col_ponte(Ponte::google_annulla));
        f.on_google_chiedi_scollega(col_ponte(Ponte::google_chiedi_scollega));
        f.on_google_scollega(col_ponte(Ponte::google_scollega));
        f.on_google_cambia_avviso(|i| {
            if let Some(p) = super::ponte() {
                p.google_cambia_avviso(i);
            }
        });
    }

    /// «Quando avvisarti di un impegno»: una posizione fuori elenco si ignora.
    fn google_cambia_avviso(&self, posizione: i32) {
        if let Some(minuti) = usize::try_from(posizione).ok().and_then(|i| MINUTI.get(i)) {
            self.casa.aggiorna_config(|c| c.google.avviso_min = *minuti);
            self.agenda_segui(Instant::now());
        }
        self.google_riempi_aperta();
    }

    /// «Scollega»: prima la conferma, se si può scollegare.
    pub fn google_chiedi_scollega(&self) {
        if self.google_bloccato() || !self.casa.con_config(|c| c.google.collegato) {
            return;
        }
        if let Some(f) = self.finestra.borrow().upgrade() {
            f.set_google_conferma(true);
        }
    }

    /// Ridisegna la sezione. Dopo ogni cambiamento dell'account: chiude anche una conferma che non vale più.
    fn google_riempi(&self, f: &FinestraImpostazioni) {
        let (c, permessi) = self.casa.con_config(|c| (c.google.clone(), frase_permessi(c)));
        let attesa = self.google_in_attesa();
        let browser = self.google.ferma.borrow().is_some();
        let da_ricollegare = self.google.da_ricollegare.get();
        // Mentre ci si ricollega il permesso che manca non si ripete, e il rifiuto nemmeno.
        let (permessi, rifiuto) = if attesa { Default::default() } else { (permessi, self.google_frase_rifiuto()) };
        let da_fare = [permessi.as_str(), rifiuto.as_str()].join(" ");
        let (frase, errore) = match self.google.riga.get() {
            ("" | COLLEGATO, _) if !da_fare.trim().is_empty() => (da_fare.trim(), false),
            riga => riga,
        };
        let client = match (c.client_id.is_empty(), c.collegato) {
            (true, _) => "Nessuno. È il file JSON che scarichi da Google Cloud.",
            (false, false) => "Scelto",
            (false, true) => "Scelto. Se ne scegli un altro, l'account si scollega.",
        };
        f.set_google_client(client.into());
        f.set_google_con_client(!c.client_id.is_empty());
        f.set_google_account(riga_account(&c, browser, da_ricollegare).into());
        f.set_google_collegato(c.collegato);
        f.set_google_ricollega(da_ricollegare || !permessi.is_empty());
        f.set_google_scaduto(da_ricollegare);
        f.set_google_attesa(attesa);
        if !c.collegato || attesa {
            f.set_google_conferma(false);
        }
        f.set_google_esito(frase.into());
        f.set_google_esito_errore(errore);
        let revoche = self.google.revoche.borrow();
        f.set_google_rimasto(revoche.frasi(self.google.generazione.get()).into());
        f.set_google_forse(revoche.dubbio().into());
        f.set_google_avviso(MINUTI.iter().position(|m| *m == c.avviso_min).unwrap_or(2) as i32);
    }

    pub(super) fn google_riempi_aperta(&self) {
        if let Some(f) = self.finestra.borrow().upgrade() {
            self.google_riempi(&f);
        }
    }

    /// Collegando e scollegando cambiano i pulsanti: se quello col fuoco è sparito, il fuoco va alla
    /// finestra (Tab ed Esc continuano a funzionare).
    fn google_fuoco_alla_finestra(&self) {
        if let Some(f) = self.finestra.borrow().upgrade() {
            f.invoke_google_fuoco();
        }
    }

    /// La finestra delle Impostazioni si è chiusa: l'esito già letto non si ripete alla prossima. Uno
    /// che arriva dopo resta, perché nessuno l'ha visto; così un accesso rimasto, se la finestra si
    /// chiude da un'altra sezione.
    pub(super) fn google_finestra_chiusa(&self) {
        if self.finestra.borrow().upgrade().is_some_and(|f| f.get_sezione() == SEZIONE_GOOGLE) {
            self.google.revoche.borrow_mut().lette();
        }
        if let Some(f) = self.finestra.borrow().upgrade() {
            f.set_google_conferma(false);
        }
        self.google.riga.set(("", false));
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use api_google::ErroreCollegamento;
    use crate::attenzione::{PULSANTE_HO_CAPITO, PULSANTE_RICOLLEGA};
    use crate::finestra_impostazioni::punto_in_attesa;
    use crate::ponte::google_revoche::{FORSE, RIMASTO, SCOLLEGATO_NO};
    use crate::ponte::test::{ponte_di_prova_con, Spegni};
    use crate::sistema::cassaforte::CassaforteMemoria;
    use slint::{ComponentHandle, Model};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;

    /// Lo schermo non è bloccato; chi lo vuole bloccato chiama `super::esegui`.
    fn esegui(lavoro: LavoroGoogle, rete: impl Fn() -> ClientGoogle) -> EsitoGoogle {
        super::esegui(lavoro, rete, || false)
    }

    const ID: &str = "123-finto.apps.googleusercontent.com";
    const EMAIL: &str = "paolo@example.com";
    const SUB: &str = "1001";
    const ALTRO: &str = "altro@example.com";
    const SUB_ALTRO: &str = "2002";
    const CON_CLIENT: &str = r#"{"google":{"clientId":"123-finto.apps.googleusercontent.com"}}"#;

    fn segreto(v: &str) -> Segreto {
        Segreto::nuovo(v.as_bytes().to_vec())
    }

    fn di(email: &str, refresh: &str) -> EsitoGoogle {
        let sub = if email == EMAIL { SUB } else { SUB_ALTRO };
        EsitoGoogle::Collegato(Ok(Collegato { sub: sub.into(), email: email.into(), ..collegato(refresh, true, true) }))
    }

    fn non_collegato(frase: &'static str, scartato: Option<(&str, Option<&str>)>) -> EsitoGoogle {
        let scartato = scartato.map(|(token, sub)| Scartato { token: segreto(token), sub: sub.map(str::to_owned) });
        EsitoGoogle::Collegato(Err((FraseErrore(frase), scartato)))
    }

    fn collegato(refresh: &str, agenda: bool, mail: bool) -> Collegato {
        let accesso = Accesso::vuoto();
        let risposta = || {
            let accesso = segreto(&format!("ya29.{refresh}"));
            Ok(api_google::RispostaToken { accesso, scade_fra: Some(3600), refresh: None, scope: None, id_token: None })
        };
        accesso.con(0, risposta, |_| Ok(())).unwrap();
        Collegato { accesso, refresh: segreto(refresh), sub: SUB.into(), email: EMAIL.into(), agenda, mail }
    }

    /// Un collegamento riuscito con quell'account e quei permessi, dal ponte di `con_agenda::test`.
    pub(crate) fn ricollega(s: &crate::ponte::con_agenda::test::Prova, email: &str, agenda: bool, mail: bool) {
        let EsitoGoogle::Collegato(Ok(c)) = di(email, "r2") else { panic!("collegato") };
        s.p.google_collegato(&s.p.google_mezzi().unwrap(), Collegato { agenda, mail, ..c });
    }

    /// Com'erano cassaforte e configurazione quando è partito un lavoro.
    struct Foto {
        refresh: Option<String>,
        google: ConfigGoogle,
    }

    type Lavori = Rc<RefCell<Vec<(u64, LavoroGoogle, Foto)>>>;

    /// Un ponte coi mezzi finti: cassaforte in memoria, lavori solo raccolti, un browser che segna
    /// l'indirizzo e controlla che la porta del ritorno sia già aperta, le Impostazioni vere (mai
    /// mostrate) sulla sezione.
    struct Scena {
        p: Rc<Ponte>,
        cassaforte: Arc<CassaforteMemoria>,
        lavori: Lavori,
        aperti: Rc<RefCell<Vec<String>>>,
        f: FinestraImpostazioni,
        cartella: tempfile::TempDir,
        _pillola: crate::Pillola,
        _spegni: Spegni,
    }

    fn porta(indirizzo: &str) -> u16 {
        let resto = indirizzo.split("redirect_uri=http%3A%2F%2F127.0.0.1%3A").nth(1).expect("il ritorno su 127.0.0.1");
        resto.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap()
    }

    fn parametro<'a>(indirizzo: &'a str, nome: &str) -> &'a str {
        let (_, domanda) = indirizzo.split_once('?').unwrap();
        domanda.split('&').find_map(|c| c.strip_prefix(nome)?.strip_prefix('=')).expect("il parametro")
    }

    fn scena(config: &str) -> Scena {
        let (spegni, p, pillola, cartella) = ponte_di_prova_con(Some(config));
        scena_su(spegni, p, pillola, cartella)
    }

    fn scena_su(spegni: Spegni, p: Rc<Ponte>, pillola: crate::Pillola, cartella: tempfile::TempDir) -> Scena {
        let cassaforte = Arc::new(CassaforteMemoria::nuova());
        let lavori = Lavori::default();
        let (l, c, ponte) = (lavori.clone(), cassaforte.clone(), Rc::downgrade(&p));
        p.google_usa(
            cassaforte.clone(),
            Box::new(|_| panic!("nessuna finestra di scelta nei test")),
            Box::new(move |generazione, lavoro| {
                let foto = Foto {
                    refresh: letto(&c, NomeSegreto::GoogleRefresh),
                    google: ponte.upgrade().unwrap().casa.con_config(|c| c.google.clone()),
                };
                l.borrow_mut().push((generazione, lavoro, foto));
            }),
        );
        let aperti = Rc::new(RefCell::new(Vec::new()));
        let a = aperti.clone();
        p.su_apri_url(move |url| {
            TcpStream::connect(("127.0.0.1", porta(url))).expect("la porta è aperta prima del browser");
            a.borrow_mut().push(url.to_owned());
            Ok(())
        });
        let f = FinestraImpostazioni::new().unwrap();
        *p.finestra.borrow_mut() = f.as_weak();
        p.collega_google(&f);
        Scena { p, cassaforte, lavori, aperti, f, cartella, _pillola: pillola, _spegni: spegni }
    }

    fn letto(c: &CassaforteMemoria, nome: NomeSegreto) -> Option<String> {
        c.leggi(nome).ok().flatten().map(|s| s.testo().unwrap().to_owned())
    }

    impl Scena {
        fn refresh(&self) -> Option<String> {
            letto(&self.cassaforte, NomeSegreto::GoogleRefresh)
        }

        fn client(&self) -> Option<String> {
            letto(&self.cassaforte, NomeSegreto::GoogleClient)
        }

        fn google(&self) -> ConfigGoogle {
            self.p.casa.con_config(|c| c.google.clone())
        }

        /// (account, esito, è un errore, in attesa) come li mostra la sezione.
        fn sezione(&self) -> (String, String, bool, bool) {
            let f = &self.f;
            (f.get_google_account().into(), f.get_google_esito().into(), f.get_google_esito_errore(), f.get_google_attesa())
        }

        /// Gli avvisi delle revoche: prima gli errori, poi il dubbio.
        fn rimasto(&self) -> String {
            format!("{} {}", self.f.get_google_rimasto(), self.f.get_google_forse()).trim().to_owned()
        }

        /// L'access token in memoria, se c'è.
        fn accesso(&self) -> Option<String> {
            let accesso = self.p.google.accesso.borrow().clone();
            accesso.con(0, || Err(ErroreGoogle::Rete), |t| Ok(t.testo().unwrap().to_owned())).ok()
        }

        /// Preme «Collega Google» e dà la generazione e il segnale del lavoro partito.
        fn parte(&self) -> (u64, Arc<AtomicBool>) {
            self.f.invoke_google_collega();
            match self.lavori.borrow_mut().pop() {
                Some((g, LavoroGoogle::Collega { ferma, .. }, _)) => (g, ferma),
                _ => panic!("il collegamento non è partito"),
            }
        }

        fn arriva(&self, generazione: u64, esito: EsitoGoogle) {
            self.p.google_arrivato(generazione, esito, Instant::now());
        }

        fn collega(&self, refresh: &str) {
            let (g, _) = self.parte();
            self.arriva(g, EsitoGoogle::Collegato(Ok(collegato(refresh, true, true))));
            assert_eq!(self.refresh().as_deref(), Some(refresh), "collegato");
        }

        /// I token di cui è partita la revoca, con generazione e foto.
        fn revoche(&self) -> Vec<(u64, String, Foto)> {
            let lavori = self.lavori.borrow_mut().drain(..).collect::<Vec<_>>();
            lavori
                .into_iter()
                .map(|(g, l, foto)| match l {
                    LavoroGoogle::Revoca { token } => (g, token.testo().unwrap().to_owned(), foto),
                    _ => panic!("non è una revoca"),
                })
                .collect()
        }

        /// Le revoche partite riescono tutte.
        fn revoca_tutto(&self) {
            for (n, ..) in self.revoche() {
                self.arriva(n, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
            }
        }

        /// Un file del client scritto nella cartella di prova e scelto.
        fn sceglie(&self, testo: &str) {
            let file = self.cartella.path().join("client.json");
            std::fs::write(&file, testo).unwrap();
            self.p.google_file_scelto(leggi_scelto(&file));
        }

        fn voci(&self) -> usize {
            self.p.attese.borrow().ordinate().iter().filter(|v| v.id == ID_GOOGLE_RICOLLEGA).count()
        }

        /// `assistente.json` quando contiene `cercato` (lo scrive il thread della casa).
        fn file_con(&self, cercato: &str) -> String {
            let file = self.cartella.path().join("assistente.json");
            for _ in 0..250 {
                let testo = std::fs::read_to_string(&file).unwrap_or_default();
                if testo.contains(cercato) {
                    return testo;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("«{cercato}» non è arrivato in assistente.json");
        }
    }

    fn file_client(id: &str, segreto: Option<&str>) -> String {
        let segreto = segreto.map(|s| format!(r#","client_secret":"{s}""#)).unwrap_or_default();
        format!(
            r#"{{"installed":{{"client_id":"{id}","auth_uri":"https://accounts.google.com/o/oauth2/auth","token_uri":"https://oauth2.googleapis.com/token"{segreto}}}}}"#
        )
    }

    fn toast() -> usize {
        crate::sistema::notifiche::CHIAMATE_PROVA.with(Cell::get)
    }

    /// Dal file del client all'account: un solo indirizzo di Google aperto, a porta già aperta; il
    /// refresh token solo nella cassaforte, email e permessi nella configurazione.
    #[test]
    fn collegamento_completo() {
        let s = scena("{}");
        let riga_avviso = |s: &Scena| {
            s.p.riempi_avvisi_aperta();
            s.p.righe_avvisi.iter().any(|r| r.id.as_str() == "google-ricollega")
        };
        assert!(!riga_avviso(&s));
        assert_eq!((s.f.get_google_client().as_str(), s.f.get_google_con_client()), ("Nessuno. È il file JSON che scarichi da Google Cloud.", false));
        s.f.invoke_google_collega();
        assert!(s.lavori.borrow().is_empty() && s.aperti.borrow().is_empty(), "senza file del client non parte");

        s.sceglie(&file_client(ID, Some("finto-segreto")));
        assert_eq!((s.f.get_google_client().as_str(), s.f.get_google_con_client()), ("Scelto", true));
        assert_eq!((s.google().client_id.as_str(), s.client().as_deref()), (ID, Some("finto-segreto")));
        assert_eq!(riga_avviso(&s), cfg!(windows), "con un client «Ricollega Google» ha la sua riga in Avvisi");

        s.f.invoke_google_collega();
        assert_eq!(s.sezione(), ("In attesa del browser… Se Google mostra un errore, premi Annulla.".into(), String::new(), false, true));
        s.f.invoke_google_collega();
        assert_eq!(s.aperti.borrow().len(), 1, "una volta sola");
        assert!(s.aperti.borrow()[0].starts_with("https://accounts.google.com/"));
        let (g, lavoro, _) = s.lavori.borrow_mut().pop().unwrap();
        let LavoroGoogle::Collega { client, attesa, ferma } = lavoro else { panic!("un collegamento") };
        assert_eq!((client.id.as_str(), client.segreto.unwrap().testo()), (ID, Some("finto-segreto")));
        assert_eq!(attesa.indirizzo(), s.aperti.borrow()[0]);
        assert!(!ferma.load(Ordering::SeqCst));

        s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("1//finto-refresh", true, true))));
        assert_eq!(s.refresh().as_deref(), Some("1//finto-refresh"));
        let c = s.google();
        assert_eq!((c.collegato, c.email.as_str(), c.agenda, c.mail), (true, EMAIL, true, true));
        assert!(c.collegato_il > 0);
        assert_eq!(s.sezione(), (format!("{EMAIL} · Agenda ✓ · Mail ✓"), "Collegato.".into(), false, false));
        assert!(s.f.get_google_collegato() && !s.f.get_google_ricollega());
        assert!(s.lavori.borrow().is_empty(), "nessuna revoca");
        let file = s.file_con(EMAIL);
        for vietato in ["finto-refresh", "finto-segreto", "ya29"] {
            assert!(!file.contains(vietato), "{vietato} in assistente.json");
            assert!(!format!("{:?}", s.p.casa.config()).contains(vietato), "{vietato} nel Debug");
        }

        s.f.invoke_google_cambia_avviso(3);
        assert_eq!((s.google().avviso_min, s.f.get_google_avviso()), (15, 3));
        s.f.invoke_google_cambia_avviso(4);
        s.f.invoke_google_cambia_avviso(-1);
        assert_eq!(s.google().avviso_min, 15, "fuori elenco non cambia");
    }

    /// Il file scelto: annullare o sbagliare non cambia nulla, nemmeno un collegamento in corso.
    #[test]
    fn file_del_client_rifiutato_non_cambia_nulla() {
        let s = scena(CON_CLIENT);
        s.cassaforte.salva(NomeSegreto::GoogleClient, &segreto("vecchio")).unwrap();
        let (g, ferma) = s.parte();
        s.p.google_file_scelto(leggi_scelto(&s.cartella.path().join("manca.json")));
        assert_eq!((s.sezione().1.as_str(), s.sezione().2), (FILE_NON_LETTO, true));
        s.sceglie("{}");
        assert_eq!(s.sezione().1, api_google::ErroreFile::NonDesktop.frase());
        s.sceglie(&" ".repeat(70 * 1024));
        assert_eq!(s.sezione().1, api_google::ErroreFile::TroppoGrande.frase());
        s.cassaforte.fallisci(Some(ErroreCassaforte::Disco));
        s.sceglie(&file_client("999-altro.apps.googleusercontent.com", Some("nuovo")));
        s.cassaforte.fallisci(None);
        assert_eq!(s.sezione().1, FILE_NON_SALVATO);
        assert_eq!((s.google().client_id.as_str(), s.client().as_deref()), (ID, Some("vecchio")));
        assert!(!ferma.load(Ordering::SeqCst), "il collegamento va avanti");
        s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("r1", true, true))));
        assert_eq!(s.refresh().as_deref(), Some("r1"));
    }

    /// D2 e D3: un file nuovo sostituisce id e segreto (anche con nessun segreto) e scollega.
    #[test]
    fn file_nuovo_scollega_e_toglie_il_segreto_di_prima() {
        let s = scena(CON_CLIENT);
        s.cassaforte.salva(NomeSegreto::GoogleClient, &segreto("vecchio")).unwrap();
        s.collega("r1");
        s.sceglie(&file_client("999-altro.apps.googleusercontent.com", None));
        assert_eq!(s.client(), None);
        let c = s.google();
        assert_eq!((c.client_id.as_str(), c.collegato, c.email.as_str()), ("999-altro.apps.googleusercontent.com", false, ""));
        assert_eq!(s.refresh(), None);
        let revoche = s.revoche();
        assert_eq!(revoche.len(), 1);
        assert_eq!(revoche[0].1, "r1");
    }

    #[test]
    fn browser_che_non_parte() {
        let s = scena(CON_CLIENT);
        let indirizzo = Rc::new(RefCell::new(String::new()));
        let i = indirizzo.clone();
        s.p.su_apri_url(move |url| {
            *i.borrow_mut() = url.to_owned();
            Err(format!("non apro {url}"))
        });
        s.f.invoke_google_collega();
        assert_eq!(s.sezione(), ("Non collegato".into(), "Non riesco ad aprire il browser.".into(), true, false));
        assert!(s.lavori.borrow().is_empty());
        assert!(TcpStream::connect(("127.0.0.1", porta(&indirizzo.borrow()))).is_err(), "la porta è chiusa");
        assert!(s.p.errore_collegamento.borrow().is_none(), "l'indirizzo ha lo `state`: non va in Informazioni");
    }

    /// Senza il refresh token salvato non si è collegati, e l'accesso appena concesso si toglie.
    #[test]
    fn cassaforte_che_non_scrive() {
        let s = scena(CON_CLIENT);
        let (g, _) = s.parte();
        s.cassaforte.fallisci(Some(ErroreCassaforte::Disco));
        s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("fresco", true, true))));
        assert_eq!(s.sezione(), ("Non collegato".into(), ACCESSO_NON_SALVATO.into(), true, false));
        assert!(!s.google().collegato && s.google().email.is_empty());
        let revoche = s.revoche();
        assert_eq!(revoche.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["fresco"]);
        s.arriva(revoche[0].0, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!(s.sezione().1, ACCESSO_NON_SALVATO, "la revoca non copre l'errore");
    }

    /// H3-12: prima via tutto dal PC, poi la revoca; se non riesce si dice dove toglierlo.
    #[test]
    fn scollega_con_revoca_in_errore() {
        let s = scena(CON_CLIENT);
        s.cassaforte.salva(NomeSegreto::GoogleClient, &segreto("finto-segreto")).unwrap();
        s.collega("r1");
        s.f.invoke_google_scollega();
        let mut revoche = s.revoche();
        assert_eq!(revoche.len(), 1);
        let (g, token, foto) = revoche.remove(0);
        assert_eq!(token, "r1");
        assert_eq!(foto.refresh, None, "cassaforte vuota prima della revoca");
        assert_eq!((foto.google.collegato, foto.google.email.as_str(), foto.google.agenda, foto.google.mail), (false, "", false, false));
        assert_eq!((s.sezione().0.as_str(), s.sezione().1.as_str()), ("Non collegato", REVOCO));
        s.arriva(g, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita));
        assert_eq!(
            s.rimasto(),
            SCOLLEGATO_NO
        );
        assert_eq!(s.sezione().1, "", "una frase sola");
        assert_eq!((s.google().client_id.as_str(), s.client().as_deref()), (ID, Some("finto-segreto")), "il client resta");

        s.collega("r2");
        s.f.invoke_google_scollega();
        let g = s.revoche()[0].0;
        s.arriva(g, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!((s.sezione().1.as_str(), s.sezione().2), ("Scollegato.", false));

        // Il file non si cancella: si dice, ma l'accesso non vale più.
        s.collega("r2");
        s.cassaforte.fallisci_cancella(Some(ErroreCassaforte::Disco));
        s.f.invoke_google_scollega();
        s.cassaforte.fallisci_cancella(None);
        let g = s.revoche()[0].0;
        s.arriva(g, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!((s.sezione().1.as_str(), s.google().collegato), (SCOLLEGATO_FILE_RIMASTO, false));

        // Né il file si cancella né la revoca riesce: si dicono tutt'e due.
        s.collega("r2");
        s.cassaforte.fallisci_cancella(Some(ErroreCassaforte::Disco));
        s.f.invoke_google_scollega();
        s.cassaforte.fallisci_cancella(None);
        s.arriva(s.revoche()[0].0, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita));
        assert_eq!((s.sezione().1.as_str(), s.sezione().2, s.rimasto().as_str()), (FILE_RIMASTO, true, SCOLLEGATO_NO));

        // Il token non si legge: nessuna revoca possibile, e non si dice che è andata bene.
        s.collega("r3");
        s.cassaforte.fallisci_leggi(Some(ErroreCassaforte::Rotta));
        s.f.invoke_google_scollega();
        assert!(s.lavori.borrow().is_empty());
        assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str(), s.google().collegato), ("", SCOLLEGATO_NO, false));
    }

    /// Collegandosi con un altro account, quello di prima si revoca: in silenzio se riesce, se no la
    /// sezione dice dove toglierlo (senza l'email).
    #[test]
    fn cambio_di_account_revoca_quello_di_prima() {
        let s = scena(CON_CLIENT);
        s.collega("r1");
        let (g, _) = s.parte();
        s.arriva(g, di(ALTRO, "r2"));
        assert_eq!((s.refresh().as_deref(), s.google().email.as_str(), s.google().sub.as_str()), (Some("r2"), ALTRO, SUB_ALTRO));
        let revoche = s.revoche();
        assert_eq!(revoche.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["r1"]);
        assert_eq!(revoche[0].2.refresh.as_deref(), Some("r2"), "si revoca dopo aver salvato");
        s.arriva(revoche[0].0, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str(), s.google().collegato), ("Collegato.", "", true));

        // Se non riesce si dice, accanto a ciò che manca all'account nuovo (D6).
        let (g, _) = s.parte();
        s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("r3", true, false))));
        s.arriva(s.revoche()[0].0, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita));
        assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str()), (MAIL_NO, RIMASTO));
        assert!(s.google().collegato);
    }

    /// L'account è il `sub`: revocare quello appena collegato spegnerebbe l'accesso nuovo.
    #[test]
    fn stesso_account_non_si_revoca() {
        let s = scena(CON_CLIENT);
        s.collega("r1");
        let con = |sub: &str, email: &str, refresh| {
            let c = Collegato { sub: sub.into(), email: email.into(), ..collegato(refresh, true, true) };
            let (g, _) = s.parte();
            s.arriva(g, EsitoGoogle::Collegato(Ok(c)));
        };
        con(SUB, ALTRO, "r2");
        assert!(s.lavori.borrow().is_empty(), "stesso `sub`, email cambiata");
        assert_eq!((s.refresh().as_deref(), s.rimasto().as_str()), (Some("r2"), ""));
        con(SUB_ALTRO, ALTRO, "r3");
        let revoche = s.revoche();
        assert_eq!(revoche.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["r2"], "stessa email, altro `sub`");
        s.arriva(revoche[0].0, EsitoGoogle::Revocato(EsitoRevoca::Revocato));

        // Una configurazione senza `sub`: non si revoca mai, e nel dubbio si avvisa.
        for (email, avviso) in [("ALTRO@example.com", ""), (EMAIL, FORSE)] {
            s.p.casa.aggiorna_config(|c| c.google.sub.clear());
            con(SUB, email, "r4");
            assert!(s.lavori.borrow().is_empty(), "{email}");
            assert_eq!((s.rimasto().as_str(), s.google().sub.as_str()), (avviso, SUB), "{email}");
            s.p.casa.aggiorna_config(|c| c.google.email = ALTRO.into());
        }
    }

    /// L'accesso di prima non si legge: il collegamento nuovo vale, e si dice dove toglierlo.
    #[test]
    fn cambio_di_account_con_accesso_di_prima_illeggibile() {
        for rotta in [true, false] {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            let (g, _) = s.parte();
            if rotta {
                s.cassaforte.fallisci_leggi(Some(ErroreCassaforte::Rotta));
            } else {
                s.cassaforte.cancella(NomeSegreto::GoogleRefresh).unwrap();
            }
            s.arriva(g, di(ALTRO, "r2"));
            s.cassaforte.fallisci_leggi(None);
            assert!(s.lavori.borrow().is_empty());
            assert_eq!((s.refresh().as_deref(), s.google().email.as_str()), (Some("r2"), ALTRO));
            assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str()), ("Collegato.", RIMASTO));
        }
    }

    /// Il salvataggio fallisce con un account già collegato: quello resta, e il nuovo si revoca solo se
    /// è di un altro account.
    #[test]
    fn cassaforte_che_non_scrive_lascia_l_account_di_prima() {
        for (prima, nuovo, revocati, avviso) in [(SUB, EMAIL, vec![], ""), (SUB, ALTRO, vec!["fresco"], ""), ("", ALTRO, vec![], FORSE)] {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            s.p.casa.aggiorna_config(|c| c.google.sub = prima.into());
            let (g, _) = s.parte();
            s.cassaforte.fallisci(Some(ErroreCassaforte::Disco));
            s.arriva(g, di(nuovo, "fresco"));
            s.cassaforte.fallisci(None);
            assert_eq!((s.refresh().as_deref(), s.google().collegato, s.google().email.as_str()), (Some("r1"), true, EMAIL));
            assert_eq!((s.sezione().1.as_str(), s.sezione().2, s.sezione().3), (ACCESSO_NON_SALVATO_RESTA, true, false));
            assert_eq!(s.revoche().iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), revocati, "«{prima}» → «{nuovo}»");
            assert_eq!(s.rimasto(), avviso, "«{prima}» → «{nuovo}»");
        }
    }

    /// Un accesso tardivo non spegne l'account rimasto collegato.
    #[test]
    fn accesso_tardivo_con_un_account_collegato() {
        for (prima, tardivo, revocati, avviso) in [(SUB, EMAIL, vec![], ""), (SUB, ALTRO, vec!["tardivo"], ""), ("", ALTRO, vec![], FORSE)] {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            s.p.casa.aggiorna_config(|c| c.google.sub = prima.into());
            let (g, _) = s.parte();
            s.f.invoke_google_annulla();
            s.arriva(g, di(tardivo, "tardivo"));
            assert_eq!(s.revoche().iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), revocati, "«{prima}» → «{tardivo}»");
            assert_eq!(s.rimasto(), avviso, "«{prima}» → «{tardivo}»");
            assert_eq!((s.refresh().as_deref(), s.google().collegato), (Some("r1"), true));
        }
    }

    /// Una revoca non riuscita si dice sempre (§4.5, H3-12): qualunque cosa si sia fatto intanto, e
    /// senza dire «Collegato.» o «Scollegato.» quando non è vero.
    #[test]
    fn revoca_non_riuscita_si_dice_sempre() {
        // «Scollega», poi qualcos'altro prima della risposta.
        for poi in ["collega", "annulla", "file"] {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            s.f.invoke_google_scollega();
            let g = s.revoche()[0].0;
            match poi {
                "file" => s.sceglie(&file_client("999-altro.apps.googleusercontent.com", None)),
                _ => s.f.invoke_google_collega(),
            }
            if poi == "annulla" {
                s.f.invoke_google_annulla();
            }
            s.arriva(g, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita));
            assert_eq!(s.rimasto(), RIMASTO, "{poi}");
        }
        // Una revoca in silenzio: un accesso tardivo.
        let s = scena(CON_CLIENT);
        let (g, _) = s.parte();
        s.f.invoke_google_annulla();
        s.arriva(g, di(EMAIL, "tardivo"));
        s.arriva(s.revoche()[0].0, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita));
        assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str()), (ANNULLATO, RIMASTO));
        // Cambio di account e subito «Scollega»: l'esito del secondo non copre l'avviso del primo.
        let s = scena(CON_CLIENT);
        s.collega("r1");
        let (g, _) = s.parte();
        s.arriva(g, di(ALTRO, "r2"));
        let primo = s.revoche()[0].0;
        s.f.invoke_google_scollega();
        let secondo = s.revoche()[0].0;
        s.arriva(primo, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita));
        s.arriva(secondo, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str()), (SCOLLEGATO, RIMASTO));
    }

    /// Con l'account da ricollegare non c'è nessun accesso da proteggere: quello nuovo, se si scarta,
    /// si revoca anche se è dello stesso account.
    #[test]
    fn da_ricollegare_non_protegge_un_accesso_morto() {
        let morto = || {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            s.p.google_da_ricollegare(Instant::now());
            s
        };
        let revocati = |s: &Scena| s.revoche().into_iter().map(|r| r.1).collect::<Vec<_>>();
        // «Annulla» a scambio in corso.
        let s = morto();
        let (g, _) = s.parte();
        s.f.invoke_google_annulla();
        s.arriva(g, di(EMAIL, "r2"));
        assert_eq!(revocati(&s), ["r2"]);
        // La cassaforte non scrive: nessun account «resta collegato».
        let s = morto();
        let (g, _) = s.parte();
        s.cassaforte.fallisci(Some(ErroreCassaforte::Disco));
        s.arriva(g, di(EMAIL, "r2"));
        assert_eq!(revocati(&s), ["r2"]);
        assert_eq!(s.sezione().1, ACCESSO_NON_SALVATO_RICOLLEGA);
        // Una risposta scartata, anche senza sapere di chi è.
        let s = morto();
        let (g, _) = s.parte();
        s.arriva(g, non_collegato("no", Some(("r2", None))));
        assert_eq!((revocati(&s), s.rimasto().as_str()), (vec!["r2".to_owned()], ""));
        // Lo stesso se nella cassaforte l'accesso non c'è più.
        let s = scena(CON_CLIENT);
        s.collega("r1");
        let (g, _) = s.parte();
        s.f.invoke_google_annulla();
        s.cassaforte.cancella(NomeSegreto::GoogleRefresh).unwrap();
        s.arriva(g, di(EMAIL, "r2"));
        assert_eq!(revocati(&s), ["r2"]);
    }

    /// Una cassaforte `Rotta` può passare da sola: l'account collegato vale ancora, e un accesso tardivo,
    /// di chiunque sia, non si revoca. Si avvisa nel dubbio.
    #[test]
    fn accesso_tardivo_con_cassaforte_rotta_resta_nel_dubbio() {
        for (di_chi, da_ricollegare) in [(EMAIL, false), (ALTRO, false), (EMAIL, true)] {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            if da_ricollegare {
                s.p.google_da_ricollegare(Instant::now());
            }
            let (g, _) = s.parte();
            s.f.invoke_google_annulla();
            s.cassaforte.fallisci_leggi(Some(ErroreCassaforte::Rotta));
            s.arriva(g, di(di_chi, "r2"));
            let revocati: Vec<_> = s.revoche().into_iter().map(|r| r.1).collect();
            let (attesi, avviso) = if da_ricollegare { (vec!["r2".to_owned()], "") } else { (vec![], FORSE) };
            assert_eq!((revocati, s.rimasto().as_str()), (attesi, avviso), "{di_chi} {da_ricollegare}");
            assert!(s.google().collegato);
        }
    }

    /// Una revoca in corso toglierebbe anche un consenso dato intanto: il browser si apre dopo.
    #[test]
    fn collega_aspetta_la_revoca_in_corso() {
        for esito in [EsitoRevoca::Revocato, EsitoRevoca::NonRiuscita] {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            s.f.invoke_google_scollega();
            let g = s.revoche()[0].0;
            let prima = s.aperti.borrow().len();
            s.f.invoke_google_collega();
            assert_eq!(s.aperti.borrow().len(), prima, "il browser aspetta");
            assert_eq!(s.sezione(), ("Non collegato".into(), "Finisco di togliere l'accesso di prima…".into(), false, true));
            s.f.invoke_google_collega();
            s.arriva(g, EsitoGoogle::Revocato(esito));
            assert_eq!(s.aperti.borrow().len(), prima + 1, "poi parte da solo");
            assert!(matches!(s.lavori.borrow().last(), Some((_, LavoroGoogle::Collega { .. }, _))));
            assert_eq!(s.sezione(), ("In attesa del browser… Se Google mostra un errore, premi Annulla.".into(), String::new(), false, true));
            assert_eq!(s.rimasto(), if esito == EsitoRevoca::Revocato { "" } else { RIMASTO });
        }
        // «Annulla» anche lì: il browser non si apre più.
        let s = scena(CON_CLIENT);
        s.collega("r1");
        s.f.invoke_google_scollega();
        let g = s.revoche()[0].0;
        s.f.invoke_google_collega();
        s.f.invoke_google_annulla();
        assert_eq!(s.sezione(), ("Non collegato".into(), ANNULLATO.into(), false, false));
        s.arriva(g, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!((s.aperti.borrow().len(), s.sezione().1.as_str()), (1, ANNULLATO));
        // Con due revoche in corso si aspetta l'ultima, di qualunque tipo siano.
        let s = scena(CON_CLIENT);
        s.collega("r1");
        let (g, _) = s.parte();
        s.arriva(g, di(ALTRO, "r2"));
        s.f.invoke_google_scollega();
        let revoche = s.revoche();
        s.f.invoke_google_collega();
        s.arriva(revoche[1].0, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!(s.aperti.borrow().len(), 2);
        s.arriva(revoche[0].0, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!(s.aperti.borrow().len(), 3);
    }

    /// Un accesso tardivo mentre un altro collegamento aspetta: si decide quando quello finisce.
    #[test]
    fn accesso_tardivo_durante_un_altro_collegamento() {
        let s = scena(CON_CLIENT);
        let (vecchia, _) = s.parte();
        s.f.invoke_google_annulla();
        let (nuova, _) = s.parte();
        s.arriva(vecchia, di(EMAIL, "tardivo"));
        assert!(s.lavori.borrow().is_empty(), "si aspetta il secondo");
        s.arriva(nuova, di(EMAIL, "r1"));
        assert!(s.lavori.borrow().is_empty(), "stesso account: la revoca spegnerebbe il secondo");
        assert_eq!(s.refresh().as_deref(), Some("r1"));

        // Se il secondo non riesce o è di un altro account, il tardivo si revoca.
        for secondo in [non_collegato("no", None), di(ALTRO, "r1")] {
            let s = scena(CON_CLIENT);
            let (vecchia, _) = s.parte();
            s.f.invoke_google_annulla();
            let (nuova, _) = s.parte();
            s.arriva(vecchia, di(EMAIL, "tardivo"));
            s.arriva(nuova, secondo);
            assert_eq!(s.revoche().iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["tardivo"]);
        }
    }

    /// Una risposta scartata ma con un token: si revoca se non può spegnere l'account collegato.
    #[test]
    fn risposta_scartata() {
        for (collegato, sub, revocata, avviso) in [
            (false, None, true, ""),
            (true, Some(SUB_ALTRO), true, ""),
            (true, Some(SUB), false, ""),
            (true, None, false, FORSE),
        ] {
            let s = scena(CON_CLIENT);
            if collegato {
                s.collega("r1");
            }
            let (g, _) = s.parte();
            s.arriva(g, non_collegato("no", Some(("scartato", sub))));
            let revoche: Vec<_> = s.revoche().into_iter().map(|r| r.1).collect();
            assert_eq!(revoche, if revocata { vec!["scartato"] } else { vec![] }, "{collegato} {sub:?}");
            assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str()), ("no", avviso), "{collegato} {sub:?}");
        }
    }

    /// L'avviso resta finché non lo si è potuto leggere: chiudere un'altra sezione non basta.
    #[test]
    fn avviso_della_revoca_finche_non_e_letto() {
        let s = scena(CON_CLIENT);
        s.collega("r1");
        s.f.invoke_google_scollega();
        s.arriva(s.revoche()[0].0, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita));
        for (sezione, resta) in [(SEZIONE_GOOGLE - 1, SCOLLEGATO_NO), (SEZIONE_GOOGLE, "")] {
            s.f.set_sezione(sezione);
            *s.p.finestra.borrow_mut() = s.f.as_weak();
            s.p.finestra_chiusa();
            s.p.collega_google(&s.f);
            assert_eq!(s.rimasto(), resta);
        }
    }

    /// L'access token resta in memoria finché l'account è quello, poi si butta.
    #[test]
    fn access_token_in_memoria() {
        let s = scena(CON_CLIENT);
        s.collega("r1");
        assert_eq!(s.accesso().as_deref(), Some("ya29.r1"));
        s.parte();
        s.f.invoke_google_annulla();
        assert_eq!(s.accesso(), None, "Annulla");
        s.collega("r2");
        assert_eq!(s.accesso().as_deref(), Some("ya29.r2"));
        s.f.invoke_google_scollega();
        assert_eq!(s.accesso(), None, "Scollega");
    }

    /// Lo stesso file di prima non scollega e non ferma niente; con un altro segreto sì.
    #[test]
    fn stesso_file_del_client_non_cambia_nulla() {
        let s = scena(CON_CLIENT);
        s.cassaforte.salva(NomeSegreto::GoogleClient, &segreto("uguale")).unwrap();
        s.collega("r1");
        let (_, ferma) = s.parte();
        s.sceglie("{}");
        s.sceglie(&file_client(ID, Some("uguale")));
        assert!(!ferma.load(Ordering::SeqCst) && s.google().collegato && s.lavori.borrow().is_empty());
        assert_eq!(s.sezione().1, "", "l'errore del file di prima se ne va");
        s.sceglie(&file_client(ID, Some("diverso")));
        assert!(ferma.load(Ordering::SeqCst) && !s.google().collegato);
        assert_eq!((s.revoche().len(), s.client().as_deref()), (1, Some("diverso")));
    }

    /// Il segreto del client che non si legge: rovinato si sceglie di nuovo, altrimenti si riprova.
    #[test]
    fn segreto_del_client_non_letto() {
        for (errore, frase) in [(ErroreCassaforte::Rotta, CLIENT_ILLEGGIBILE), (ErroreCassaforte::Disco, CLIENT_NON_LETTO)] {
            let s = scena(CON_CLIENT);
            s.cassaforte.fallisci_leggi(Some(errore));
            s.f.invoke_google_collega();
            assert_eq!(s.sezione(), ("Non collegato".into(), frase.into(), true, false));
            assert!(s.aperti.borrow().is_empty());
        }
    }

    /// All'avvio si toglie l'accesso rimasto dopo uno «Scollega». Quello in uso resta, e resta anche se
    /// la configurazione è di serie perché `assistente.json` manca, è rovinato o non si legge.
    #[test]
    fn all_avvio_via_l_accesso_senza_account() {
        let riavvia = |s: &Scena| s.p.google_usa(s.cassaforte.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        let s = scena(CON_CLIENT);
        s.collega("r1");
        riavvia(&s);
        assert_eq!(s.refresh().as_deref(), Some("r1"), "in uso");
        s.cassaforte.fallisci_cancella(Some(ErroreCassaforte::Disco));
        s.f.invoke_google_scollega();
        s.cassaforte.fallisci_cancella(None);
        assert_eq!(s.refresh().as_deref(), Some("r1"), "rimasto");
        riavvia(&s);
        assert_eq!(s.refresh(), None, "dopo uno «Scollega»");

        for config in ["{}", "{ rovinato"] {
            let s = scena(config);
            s.cassaforte.salva(NomeSegreto::GoogleRefresh, &segreto("r1")).unwrap();
            riavvia(&s);
            assert_eq!(s.refresh().as_deref(), Some("r1"), "{config}");
        }
        // Il file c'è ma dal disco non si legge: al suo posto una cartella.
        let cartella = tempfile::tempdir().unwrap();
        std::fs::create_dir(cartella.path().join("assistente.json")).unwrap();
        let letta = casa_core::config::ConfigStore::apri(cartella.path()).leggi();
        let s = scena(CON_CLIENT);
        s.cassaforte.salva(NomeSegreto::GoogleRefresh, &segreto("r1")).unwrap();
        s.p.casa.aggiorna_config(|c| *c = letta);
        riavvia(&s);
        assert_eq!(s.refresh().as_deref(), Some("r1"), "file illeggibile");
    }

    /// H3, Task 4b (I1): a impostazioni non lette nessun comando tocca cassaforte, browser o rete, e
    /// ognuno dice perché. L'account in memoria oggi non può esserci: qui si mette a mano.
    #[test]
    fn non_lette_nessun_comando_tocca_l_accesso() {
        let cartella = crate::ponte::test::cartella_non_letta();
        let (spegni, p, pillola, _arrivati) = crate::ponte::test::ponte_su(cartella.path());
        let s = scena_su(spegni, p, pillola, tempfile::tempdir().unwrap());
        s.cassaforte.salva(NomeSegreto::GoogleClient, &segreto("client")).unwrap();
        s.cassaforte.salva(NomeSegreto::GoogleRefresh, &segreto("r1")).unwrap();
        s.p.casa.aggiorna_config(|c| {
            (c.google.collegato, c.google.client_id, c.google.sub, c.google.email) = (true, ID.into(), SUB.into(), EMAIL.into());
        });
        let prima = s.google();
        type Comando = fn(&Scena);
        let comandi: [(&str, Comando); 9] = [
            ("scegli il file", |s| s.f.invoke_google_scegli_file()),
            ("file nuovo", |s| s.sceglie(&file_client("999-altro.apps.googleusercontent.com", Some("nuovo")))),
            ("file senza segreto", |s| s.sceglie(&file_client(ID, None))),
            ("collega", |s| s.f.invoke_google_collega()),
            ("collega dopo una revoca", |s| {
                let n = s.p.google.revoche.borrow_mut().parte(Motivo::Scarto, None);
                s.p.google.in_coda.set(true);
                s.arriva(n, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
            }),
            ("collegamento riuscito", |s| {
                *s.p.google.ferma.borrow_mut() = Some(Arc::default());
                s.arriva(s.p.google.generazione.get(), di(ALTRO, "r2"));
                assert_eq!(s.rimasto(), FORSE, "Google l'ha concesso: si dice dove toglierlo");
            }),
            ("collegamento tardivo", |s| s.arriva(u64::MAX, di(ALTRO, "r3"))),
            ("chiedi di scollegare", |s| {
                s.f.invoke_google_chiedi_scollega();
                assert!(!s.f.get_google_conferma(), "la frase esce prima della conferma");
            }),
            ("scollega", |s| s.f.invoke_google_scollega()),
        ];
        for (nome, comando) in comandi {
            s.p.google.riga.set(("", false));
            comando(&s);
            assert_eq!((s.refresh().as_deref(), s.client().as_deref()), (Some("r1"), Some("client")), "{nome}: cassaforte");
            assert!(s.lavori.borrow().is_empty() && s.aperti.borrow().is_empty(), "{nome}: nessuna richiesta");
            assert_eq!(s.google(), prima, "{nome}: configurazione");
            assert_eq!(s.p.google.riga.get(), (FRASE_NON_LETTA, true), "{nome}");
            assert!(!s.f.get_google_attesa() && s.f.get_google_esito() == FRASE_NON_LETTA, "{nome}: la sezione");
        }
        assert_eq!(crate::ponte::test::voci_impostazioni(&s.p).len(), 1);
    }

    /// Un accesso trovato in cassaforte senza un account collegato non si sovrascrive in silenzio. Con la
    /// cassaforte vuota, o dopo uno «Scollega», non c'è nulla da dire.
    #[test]
    fn accesso_senza_account_sovrascritto_si_dice() {
        let s = scena(CON_CLIENT);
        s.cassaforte.salva(NomeSegreto::GoogleRefresh, &segreto("ignoto")).unwrap();
        s.collega("r1");
        assert!(s.lavori.borrow().is_empty(), "di chi è non si sa: niente revoca");
        assert_eq!(s.rimasto(), FORSE);

        let s = scena(CON_CLIENT);
        s.collega("r1");
        assert_eq!(s.rimasto(), "", "cassaforte vuota");
        for file_resta in [false, true] {
            s.cassaforte.fallisci_cancella(file_resta.then_some(ErroreCassaforte::Disco));
            s.f.invoke_google_scollega();
            s.cassaforte.fallisci_cancella(None);
            s.arriva(s.revoche()[0].0, EsitoGoogle::Revocato(revocato(Ok(()))));
            assert_eq!(s.refresh().is_some(), file_resta);
            s.collega("r1");
            assert_eq!(s.rimasto(), "", "dopo «Scollega», file rimasto: {file_resta}");
        }
    }

    /// Un 400 dice solo che quel token non vale: l'avviso di un altro token dello stesso account resta.
    /// Un 200 toglie tutta la concessione, quindi anche l'avviso.
    #[test]
    fn token_gia_non_valido_non_toglie_l_avviso_di_un_altro() {
        for (risposta, resta) in [(Err(ErroreGoogle::Servizio(400)), RIMASTO), (Ok(()), "")] {
            let s = scena(CON_CLIENT);
            s.collega("r1");
            s.p.google_da_ricollegare(Instant::now());
            let (g, _) = s.parte();
            s.f.invoke_google_annulla();
            s.arriva(g, di(EMAIL, "r2"));
            let r2 = s.revoche()[0].0;
            s.f.invoke_google_scollega();
            let r1 = s.revoche()[0].0;
            s.arriva(r2, EsitoGoogle::Revocato(revocato(Err(ErroreGoogle::Rete))));
            s.arriva(r1, EsitoGoogle::Revocato(revocato(risposta)));
            assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str()), (SCOLLEGATO, resta));
        }
    }

    /// Ogni lavoro dà un esito, uno solo, anche se il thread va in panico o non nasce: senza, «Collega»
    /// aspetterebbe la revoca per sempre.
    #[test]
    fn ogni_lavoro_da_un_esito() {
        type Arrivo = Box<dyn FnOnce(EsitoGoogle) + Send>;
        type Corre = fn(Consegna<Arrivo>, LavoroGoogle);
        let prova = |lavoro: LavoroGoogle, corre: Corre| {
            let (manda, riceve) = std::sync::mpsc::channel();
            let consegna = Consegna::nuova(&lavoro, Box::new(move |e| manda.send(e).unwrap()) as Arrivo);
            corre(consegna, lavoro);
            riceve.iter().collect::<Vec<_>>()
        };
        let revoca = || LavoroGoogle::Revoca { token: segreto("r1") };
        let in_panico = prova(revoca(), |consegna, lavoro| {
            let filo = std::thread::spawn(move || consegna.fatto(esegui(lavoro, || panic!("prova: revoca caduta"))));
            assert!(filo.join().is_err());
        });
        assert!(matches!(in_panico[..], [EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita)]));
        let mai_nato = prova(revoca(), |consegna, _| drop(consegna));
        assert!(matches!(mai_nato[..], [EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita)]));
        let riuscito = prova(revoca(), |consegna, _| consegna.fatto(EsitoGoogle::Revocato(EsitoRevoca::Revocato)));
        assert!(matches!(riuscito[..], [EsitoGoogle::Revocato(EsitoRevoca::Revocato)]));
        let client = Client { id: ID.into(), segreto: None };
        let collega = LavoroGoogle::Collega { client, attesa: Attesa::apri(ID).unwrap(), ferma: Arc::default() };
        let mai_nato = prova(collega, |consegna, _| drop(consegna));
        assert!(matches!(mai_nato[..], [EsitoGoogle::Collegato(Err((FraseErrore(INTERROTTO), None)))]));
        // Una lettura senza esito fermerebbe tutte le altre.
        let da = DateTime::from_timestamp(0, 0).unwrap();
        let leggi = LavoroGoogle::Leggi {
            lettura: Lettura { agenda: Some((da, da)), mail: true },
            accesso: Arc::new(Accesso::vuoto()),
            credenziali: Credenziali::Vere { client_id: ID.into(), cassaforte: Arc::new(CassaforteMemoria::nuova()) },
        };
        let mai_nata = prova(leggi, |consegna, _| drop(consegna));
        assert!(matches!(
            mai_nata[..],
            [EsitoGoogle::Letto(EsitoLettura { agenda: Some(Err(ErroreGoogle::Rete)), rotta: false, mail: Some(LetturaMail::Letta(Err(ErroreGoogle::Rete))) })]
        ));
    }

    /// Un esito di una generazione passata non scrive nulla, e il suo accesso si revoca.
    #[test]
    fn scollega_durante_il_collegamento() {
        let s = scena(CON_CLIENT);
        let nulla_di_scritto = |s: &Scena| {
            assert_eq!(s.refresh(), None);
            assert!(!s.google().collegato && s.google().email.is_empty());
        };
        // «Annulla», poi il codice arriva lo stesso.
        let (g, ferma) = s.parte();
        s.f.invoke_google_annulla();
        assert!(ferma.load(Ordering::SeqCst));
        assert_eq!(s.sezione(), ("Non collegato".into(), "Collegamento annullato.".into(), false, false));
        s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("tardivo", true, true))));
        nulla_di_scritto(&s);
        let revoche = s.revoche();
        assert_eq!(revoche.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["tardivo"]);
        s.arriva(revoche[0].0, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        assert_eq!(s.sezione().1, ANNULLATO, "la revoca di un accesso scartato non si racconta");

        // Un errore tardivo non tocca il collegamento che è partito dopo.
        let (vecchia, _) = s.parte();
        s.f.invoke_google_annulla();
        let (nuova, ferma) = s.parte();
        s.arriva(vecchia, non_collegato(ANNULLATO, None));
        assert_eq!(s.sezione(), ("In attesa del browser… Se Google mostra un errore, premi Annulla.".into(), String::new(), false, true));

        // Un file nuovo a metà.
        s.sceglie(&file_client("999-altro.apps.googleusercontent.com", None));
        assert!(ferma.load(Ordering::SeqCst) && !s.sezione().3);
        s.arriva(nuova, EsitoGoogle::Collegato(Ok(collegato("del client vecchio", true, true))));
        nulla_di_scritto(&s);
        let revoche = s.revoche();
        assert_eq!(revoche[0].1, "del client vecchio");
        s.arriva(revoche[0].0, EsitoGoogle::Revocato(EsitoRevoca::Revocato));

        // «Annulla» senza nulla in corso non dice nulla.
        s.collega("r1");
        s.f.invoke_google_annulla();
        assert_eq!((s.sezione().1.as_str(), s.google().collegato), ("Collegato.", true));
    }

    /// Un collegamento che non riesce lascia l'account di prima e lo dice nella sezione.
    #[test]
    fn collegamento_non_riuscito_si_vede() {
        let s = scena(CON_CLIENT);
        s.collega("r1");
        let (g, _) = s.parte();
        s.arriva(g, non_collegato(frase_dello_scambio(ErroreGoogle::Rete), None));
        let (account, esito, errore, attesa) = s.sezione();
        assert_eq!((esito.as_str(), errore, attesa), ("Non riesco a raggiungere Google. Riprova.", true, false));
        assert!(account.starts_with(EMAIL));
        assert_eq!(s.refresh().as_deref(), Some("r1"));
        s.p.google_finestra_chiusa();
        s.p.collega_google(&s.f);
        assert_eq!(s.sezione().1, "", "riaperta, non lo ripete");
    }

    /// H3-13: una voce sola, un toast solo, finché non ci si ricollega.
    #[test]
    fn invalid_grant_chiede_di_ricollegare() {
        let s = scena(CON_CLIENT);
        let ora = Instant::now();
        s.p.google_da_ricollegare(ora);
        assert_eq!(s.voci(), 0, "scollegato: nulla da ricollegare");
        s.collega("r1");
        let prima = toast();
        s.p.google_da_ricollegare(ora);
        s.p.google_da_ricollegare(ora + Duration::from_secs(60));
        assert_eq!((s.voci(), toast() - prima), (1, 1));
        assert_eq!(s.p.attese.borrow().tipo(ID_GOOGLE_RICOLLEGA), Some(TipoAvviso::GoogleRicollega));
        {
            let attese = s.p.attese.borrow();
            let v = attese.voce(ID_GOOGLE_RICOLLEGA).unwrap();
            assert_eq!((v.titolo.as_str(), v.dettaglio.as_str()), ("Ricollega Google", "isola non riesce più a usare l'accesso a Google."));
            assert_eq!((v.livello, v.fonte.modulo(), v.destinazione), (crate::attenzione::Livello::Attenzione, "google", "coda"));
        }
        assert!(s.f.get_google_ricollega());
        assert_eq!(s.sezione().0, format!("{EMAIL} · da ricollegare"));

        let chieste = Rc::new(Cell::new(0));
        let c = chieste.clone();
        s.p.su_apri_impostazioni(move || c.set(c.get() + 1));
        s.p.azione(ID_GOOGLE_RICOLLEGA, PULSANTE_RICOLLEGA);
        assert_eq!((chieste.get(), punto_in_attesa()), (1, Some(PUNTO_GOOGLE)));
        assert_eq!(s.voci(), 1, "resta finché non ci si ricollega");
        s.p.azione(ID_GOOGLE_RICOLLEGA, PULSANTE_HO_CAPITO);
        assert_eq!(s.voci(), 0);
        s.p.google_da_ricollegare(ora + Duration::from_secs(120));
        assert_eq!((s.voci(), toast() - prima), (0, 1), "archiviata non torna");

        s.collega("r2");
        assert!(!s.f.get_google_ricollega());
        s.p.google_da_ricollegare(ora + Duration::from_secs(180));
        assert_eq!(s.voci(), 1, "dopo un collegamento nuovo si ricomincia");
        s.collega("r3");
        assert_eq!(s.voci(), 0, "ricollegato: la voce se ne va");
        s.p.google_da_ricollegare(ora + Duration::from_secs(240));
        s.f.invoke_google_scollega();
        assert_eq!(s.voci(), 0, "scollegato: anche");
    }

    /// Che cosa chiede di ricollegarsi: concessione e client rifiutati, token assente o illeggibile.
    /// Rete, limiti e disco possono passare da soli.
    #[test]
    fn quando_ricollegare() {
        use ErroreGoogle::*;
        assert!([ConcessioneScaduta, ClientRifiutato].into_iter().all(errore_da_ricollegare));
        assert!(![Rete, TroppeRichieste, AccessoScaduto, Negato, Servizio(400), Servizio(500), Formato].into_iter().any(errore_da_ricollegare));
        let c = CassaforteMemoria::nuova();
        assert!(cassaforte_da_ricollegare(&c.leggi(NomeSegreto::GoogleRefresh)), "vuota");
        c.salva(NomeSegreto::GoogleRefresh, &segreto("r1")).unwrap();
        assert!(!cassaforte_da_ricollegare(&c.leggi(NomeSegreto::GoogleRefresh)));
        for (errore, atteso) in [(ErroreCassaforte::Rotta, true), (ErroreCassaforte::Disco, false), (ErroreCassaforte::NonDisponibile, false)] {
            c.fallisci(Some(errore));
            assert_eq!(cassaforte_da_ricollegare(&c.leggi(NomeSegreto::GoogleRefresh)), atteso, "{errore:?}");
        }
    }

    #[test]
    fn permesso_non_dato_si_dice() {
        let mail = "Manca il permesso per la Mail. Per averlo, ricollega e lascia spuntata la sua casella.";
        let agenda = "Manca il permesso per l'Agenda. Per averlo, ricollega e lascia spuntate le sue caselle.";
        let s = scena(CON_CLIENT);
        for (a, m, esito, riga) in [
            (true, false, mail.to_owned(), "Agenda ✓ · Mail non autorizzata"),
            (false, true, agenda.to_owned(), "Agenda non autorizzata · Mail ✓"),
            (false, false, format!("{agenda} {mail}"), "Agenda non autorizzata · Mail non autorizzata"),
        ] {
            let (g, _) = s.parte();
            s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("r1", a, m))));
            assert_eq!(s.sezione(), (format!("{EMAIL} · {riga}"), esito, false, false), "non è un errore");
            assert!(s.f.get_google_ricollega() && s.f.get_google_collegato());
        }
        s.collega("r2");
        assert_eq!(s.sezione().1, "Collegato.");
    }

    /// Un permesso negato apposta, col modulo spento, non si rimprovera: niente frase né «Ricollega». Se il
    /// modulo si riaccende la frase torna, anche sopra «Collegato.».
    #[test]
    fn permesso_di_un_modulo_spento() {
        let s = scena(CON_CLIENT);
        s.p.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &[&crate::moduli::AGENTI, &AGENDA, &MAIL]));
        s.p.cambia_modulo_attivo("mail", false);
        let (g, _) = s.parte();
        s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("r1", true, false))));
        assert_eq!(s.sezione(), (format!("{EMAIL} · Agenda ✓ · Mail non autorizzata"), "Collegato.".into(), false, false));
        assert!(!s.f.get_google_ricollega());
        s.p.cambia_modulo_attivo("mail", true);
        assert_eq!((s.sezione().1.as_str(), s.f.get_google_ricollega()), (MAIL_NO, true));
        s.p.cambia_modulo_attivo("agenda", false);
        assert_eq!(s.sezione().1, MAIL_NO, "l'Agenda il permesso ce l'ha");
        s.p.cambia_modulo_attivo("mail", false);
        assert!(!s.f.get_google_ricollega());
    }

    /// «Collegato.» solo a salvataggio riuscito, e solo finché è vero.
    #[test]
    fn collegato_si_dice_solo_se_e_vero() {
        let s = scena(CON_CLIENT);
        let (g, _) = s.parte();
        s.cassaforte.fallisci(Some(ErroreCassaforte::Disco));
        s.arriva(g, di(EMAIL, "r1"));
        assert_ne!(s.sezione().1, "Collegato.");
        s.cassaforte.fallisci(None);
        s.revoca_tutto();
        s.collega("r1");
        assert_eq!((s.sezione().1.as_str(), s.sezione().2), ("Collegato.", false));
        s.p.google_da_ricollegare(Instant::now());
        assert_eq!(s.sezione().1, "", "da ricollegare: non lo è più");
    }

    /// Ricollegando, Google propone l'account di prima; dopo «Scollega», o senza bisogno di ricollegare, no.
    #[test]
    fn ricollega_propone_l_account() {
        let s = scena(CON_CLIENT);
        s.collega("r1");
        s.parte();
        s.f.invoke_google_annulla();
        s.p.google_da_ricollegare(Instant::now());
        assert!(s.f.get_google_scaduto());
        s.parte();
        s.f.invoke_google_annulla();
        s.f.invoke_google_scollega();
        assert!(!s.f.get_google_scaduto());
        let revoca = s.revoche()[0].0;
        s.arriva(revoca, EsitoGoogle::Revocato(EsitoRevoca::Revocato));
        s.parte();
        let con: Vec<bool> = s.aperti.borrow().iter().map(|u| u.contains("login_hint")).collect();
        assert_eq!(con, [false, false, true, false]);
        let indirizzo = s.aperti.borrow()[2].clone();
        assert_eq!(parametro(&indirizzo, "login_hint"), "paolo%40example.com");
        assert_eq!(crate::sistema::browser::apri(&indirizzo), Err("nessun browser nei test".into()), "il controllo degli indirizzi lo ammette");

        // Se il browser non si apre, l'errore di Windows può ripetere l'indirizzo: isola non lo ripete.
        s.p.google_annulla();
        s.collega("r2");
        s.p.google_da_ricollegare(Instant::now());
        s.p.su_apri_url(|u| Err(format!("non si apre {u}")));
        s.f.invoke_google_collega();
        assert_eq!((s.sezione().1.as_str(), s.sezione().2), (BROWSER_NO, true));
    }

    /// Un rifiuto nella pagina di Google non è un errore; il tempo scaduto sì.
    #[test]
    fn rifiuto_senza_rosa() {
        let s = scena(CON_CLIENT);
        for (e, errore) in [(ErroreCollegamento::Rifiutato, false), (ErroreCollegamento::Scaduto, true)] {
            let (g, _) = s.parte();
            s.arriva(g, non_collegato(e.frase(), None));
            assert_eq!((s.sezione().1.as_str(), s.sezione().2), (e.frase(), errore));
        }
    }

    /// «Scollega» chiede conferma. A impostazioni non lette, o in prova, la frase fissa esce prima.
    #[test]
    fn scollega_chiede_conferma() {
        let s = scena(CON_CLIENT);
        s.f.invoke_google_chiedi_scollega();
        assert!(!s.f.get_google_conferma(), "nulla da scollegare");
        s.collega("r1");
        s.f.invoke_google_chiedi_scollega();
        assert!(s.f.get_google_conferma() && s.google().collegato && s.lavori.borrow().is_empty());
        assert_eq!(s.f.get_google_client(), "Scelto. Se ne scegli un altro, l'account si scollega.");
        s.f.invoke_google_scollega();
        assert!(!s.f.get_google_conferma() && !s.google().collegato);
        assert_eq!((s.lavori.borrow().len(), s.f.get_google_client().as_str()), (1, "Scelto"));

        s.revoca_tutto();
        // Un file nuovo scollega da sé: la conferma aperta non resta in sospeso.
        s.collega("r2");
        s.f.invoke_google_chiedi_scollega();
        s.sceglie(&file_client("999-altro.apps.googleusercontent.com", None));
        assert!(!s.f.get_google_conferma());
        // Chiusa la finestra, nemmeno.
        s.revoca_tutto();
        s.collega("r3");
        s.f.invoke_google_chiedi_scollega();
        s.p.google_finestra_chiusa();
        assert!(!s.f.get_google_conferma());

        s.p.google_usa_ambiente(|n| match n {
            VAR_BASE => Some("http://127.0.0.1:9".into()),
            VAR_TOKEN => Some("finta-1".into()),
            crate::avvio::VAR_CARTELLA => Some("C:/prova".into()),
            _ => None,
        });
        s.f.invoke_google_chiedi_scollega();
        assert_eq!((s.f.get_google_conferma(), s.sezione().1.as_str()), (false, IN_PROVA));
    }

    /// Senza file del client l'account dice che cosa fare prima.
    #[test]
    fn prima_il_file() {
        let s = scena("{}");
        assert_eq!(s.sezione().0, "Prima scegli il file del client.");
        s.sceglie(&file_client(ID, None));
        assert_eq!(s.sezione().0, "Non collegato");
    }

    /// Un server che risponde a `quante` richieste e ne dà il testo intero.
    fn server(quante: usize, stato: u16, corpo: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        server_a_turno(vec![(stato, corpo); quante])
    }

    /// Come `server`, con una risposta per ogni richiesta.
    pub(crate) fn server_a_turno(risposte: Vec<(u16, &'static str)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", ascolto.local_addr().unwrap());
        let filo = std::thread::spawn(move || {
            risposte
                .into_iter()
                .map(|(stato, corpo)| {
                    let (mut c, _) = ascolto.accept().unwrap();
                    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let mut letto = Vec::new();
                    let mut pezzo = [0u8; 4096];
                    loop {
                        let n = c.read(&mut pezzo).unwrap();
                        letto.extend_from_slice(&pezzo[..n]);
                        let testo = String::from_utf8_lossy(&letto).into_owned();
                        if let Some((testa, resto)) = testo.split_once("\r\n\r\n") {
                            let lungo = testa.to_lowercase().split("content-length: ").nth(1).map_or(0, |l| {
                                l.lines().next().unwrap().trim().parse::<usize>().unwrap()
                            });
                            if resto.len() >= lungo {
                                break;
                            }
                        }
                        assert!(n > 0, "richiesta tronca");
                    }
                    write!(c, "HTTP/1.1 {stato} x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corpo}", corpo.len()).unwrap();
                    String::from_utf8(letto).unwrap()
                })
                .collect()
        });
        (base, filo)
    }

    /// Il lavoro vero contro un browser e un Google finti, su 127.0.0.1.
    #[test]
    fn lavoro_collega_e_revoca() {
        // `id_token` con iss, aud = ID, exp lontano, email = EMAIL.
        const RISPOSTA: &str = concat!(
            r#"{"access_token":"ya29.finto","expires_in":3599,"refresh_token":"1//finto","token_type":"Bearer","#,
            r#""scope":"openid email https://www.googleapis.com/auth/calendar.events.readonly https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/gmail.labels","id_token":"a.eyJpc3MiOiAiaHR0cHM6Ly9hY2NvdW50cy5nb29nbGUuY29tIiwgImF1ZCI6ICIxMjMtZmludG8uYXBwcy5nb29nbGV1c2VyY29udGVudC5jb20iLCAiZXhwIjogOTk5OTk5OTk5OSwgInN1YiI6ICIxMDAxIiwgImVtYWlsIjogInBhb2xvQGV4YW1wbGUuY29tIn0.c"}"#
        );
        let (base, google) = server(1, 200, RISPOSTA);
        let attesa = Attesa::apri(ID).unwrap();
        let indirizzo = attesa.indirizzo();
        // Il controllo vero degli indirizzi ammette quello del consenso; il lancio nei test non c'è.
        assert_eq!(crate::sistema::browser::apri(&indirizzo), Err("nessun browser nei test".into()));
        let browser = std::thread::spawn(move || {
            let mut c = TcpStream::connect(("127.0.0.1", porta(&indirizzo))).unwrap();
            let state = parametro(&indirizzo, "state");
            write!(c, "GET /?state={state}&code=finto HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", porta(&indirizzo)).unwrap();
            let mut pagina = String::new();
            let _ = c.read_to_string(&mut pagina);
        });
        let client = Client { id: ID.into(), segreto: None };
        let lavoro = LavoroGoogle::Collega { client, attesa, ferma: Arc::new(AtomicBool::new(false)) };
        let EsitoGoogle::Collegato(Ok(c)) = esegui(lavoro, || api_google::finto(&base).unwrap()) else { panic!("collegato") };
        assert_eq!((c.refresh.testo(), c.sub.as_str(), c.email.as_str(), c.agenda, c.mail), (Some("1//finto"), SUB, EMAIL, true, true));
        browser.join().unwrap();
        assert!(google.join().unwrap()[0].contains("code=finto"));

        // Fermato: il codice non si scambia (nessuna rete).
        let lavoro = LavoroGoogle::Collega {
            client: Client { id: ID.into(), segreto: None },
            attesa: Attesa::apri(ID).unwrap(),
            ferma: Arc::new(AtomicBool::new(true)),
        };
        let EsitoGoogle::Collegato(Err((FraseErrore(frase), None))) = esegui(lavoro, || panic!("niente rete")) else { panic!("fermato") };
        assert_eq!(frase, api_google::ErroreCollegamento::Annullato.frase());

        // La revoca: 400 = Google non lo conosce più, quindi non vale più.
        for (stato, atteso) in [
            (200, EsitoRevoca::Revocato),
            (400, EsitoRevoca::GiaNonValido),
            (500, EsitoRevoca::NonRiuscita),
            (429, EsitoRevoca::NonRiuscita),
        ] {
            let (base, google) = server(1, stato, "{}");
            let esito = esegui(LavoroGoogle::Revoca { token: segreto("r1") }, || api_google::finto(&base).unwrap());
            assert!(matches!(esito, EsitoGoogle::Revocato(v) if v == atteso), "{stato}");
            assert!(google.join().unwrap()[0].starts_with("POST /revoke"));
        }
        let morta = {
            let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", ascolto.local_addr().unwrap())
        };
        let esito = esegui(LavoroGoogle::Revoca { token: segreto("r1") }, || api_google::finto(&morta).unwrap());
        assert!(matches!(esito, EsitoGoogle::Revocato(EsitoRevoca::NonRiuscita)));
    }

    /// D11 e D12: ogni 15 minuti, prima dopo un errore, una alla volta; senza un account, un permesso o il
    /// modulo non parte nulla.
    #[test]
    fn letture_alla_scadenza() {
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        assert_eq!([0, 1, 2, 3, 4, 5, 99].map(|e| scadenza(0, e, Passo::Agenda) / 60), [15, 1, 2, 4, 8, 15, 15]);
        assert_eq!([0, 1, 2, 3, 4, 99].map(|e| scadenza(0, e, Passo::MailAttivo) / 60), [2, 2, 4, 8, 10, 10]);
        assert_eq!([0, 1, 99].map(|e| scadenza(600, e, Passo::MailInattivo) / 60), [20, 20, 20]);

        let s = prova(COLLEGATO);
        let mut t = s.adesso.get();
        s.giro(t);
        let g = s.partita().expect("mai letta: subito");
        for minuti in 1..=60 {
            s.giro(t + minuti * 60 - 30);
            s.p.google_leggi_adesso("agenda");
            s.p.google_pannello_aperto(t + minuti * 60 - 30);
            assert_eq!(s.partita(), None, "mai due insieme");
        }
        s.arriva(g, Ok(vec![]));
        t += 7200;
        for (esito, minuti) in [
            (Ok(vec![]), 15),
            (Err(ErroreGoogle::Rete), 1),
            (Err(ErroreGoogle::TroppeRichieste), 2),
            (Err(ErroreGoogle::Servizio(500)), 4),
            (Err(ErroreGoogle::Negato), 8),
            (Err(ErroreGoogle::Formato), 15),
            (Err(ErroreGoogle::Rete), 15),
            (Ok(vec![]), 15),
        ] {
            // Un giro ogni 5 s, come i servizi: la prima lettura è quella dovuta a `t`.
            s.giro(t);
            let g = s.partita().expect("alla scadenza");
            s.arriva(g, esito);
            for unix in (t + 5..t + minuti * 60).step_by(5) {
                s.giro(unix);
                assert_eq!(s.partita(), None, "{minuti} min: presto a {}", unix - t);
            }
            t += minuti * 60;
        }
        assert_eq!(s.voci_ricollega(), 0, "nessuno di questi errori chiede di ricollegare");
        assert_eq!(s.cassaforte.letture(), 0, "nove letture partite: la cassaforte la legge solo il thread");

        // Il pannello che si apre: solo se i dati hanno più di 2 minuti.
        s.giro(t);
        let g = s.partita().unwrap();
        s.arriva(g, Ok(vec![]));
        s.p.google_pannello_aperto(t + 120);
        assert_eq!(s.partita(), None);
        s.p.google_pannello_aperto(t + 121);
        let g = s.partita().expect("più di 2 minuti");
        s.arriva(g, Ok(vec![]));
        let pannello = crate::Pannello::new().unwrap();
        s.p.pannello_aperto(&pannello);
        assert!(s.partita().is_some(), "l'apertura vera, coi dati del 2020");

        // Zero lavori in un'ora di giri.
        let ferme = |s: &crate::ponte::con_agenda::test::Prova, perche: &str| {
            let t = s.adesso.get();
            for i in 0..720 {
                s.giro(t + i * 5);
            }
            s.p.google_leggi_adesso("agenda");
            s.p.google_leggi_adesso("mail");
            s.p.google_pannello_aperto(t + 7200);
            assert_eq!(s.partita(), None, "{perche}");
        };
        ferme(&prova("{}"), "non collegato");
        ferme(&prova(&COLLEGATO.replace(r#""agenda":true"#, r#""agenda":false"#)), "non autorizzato");
        let s = prova(COLLEGATO);
        s.p.cambia_modulo_attivo("agenda", false);
        ferme(&s, "spento");
        let s = prova(COLLEGATO);
        s.p.google_da_ricollegare(Instant::now());
        ferme(&s, "da ricollegare");
    }

    /// Con le impostazioni non lette l'account in memoria non è quello di Paolo.
    #[test]
    fn non_lette_nessuna_lettura() {
        let cartella = crate::ponte::test::cartella_non_letta();
        let (spegni, p, pillola, _arrivati) = crate::ponte::test::ponte_su(cartella.path());
        let s = scena_su(spegni, p, pillola, cartella);
        s.p.casa.aggiorna_config(|c| (c.google.collegato, c.google.agenda) = (true, true));
        let tempo = crate::ponte::con_agenda::Tempo { adesso: Box::new(|| 0), locale: Box::new(crate::moduli::agenda::test::roma) };
        s.p.installa_agenda(tempo);
        s.p.google_controlla_alle(1_000_000, Instant::now(), None);
        s.p.google_leggi_adesso("agenda");
        assert!(s.lavori.borrow().is_empty());
        assert!(s.p.google_si_legge("agenda"), "le altre condizioni ci sono tutte");
    }

    /// Review 3: al ritorno una lettura sola, e gli avvisi dovuti una volta.
    #[test]
    fn ritorno_dalla_sospensione() {
        use crate::moduli::agenda::test::ore;
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        for (dopo, avvisi) in [(5 * 60, 1), (-60, 0)] {
            let s = prova(COLLEGATO);
            let t = s.adesso.get();
            let ritorno = t + 3 * 3600;
            let evento = || vec![ore("sal", "SAL", ritorno + dopo, 60)];
            s.legge(t, evento());
            assert!(s.voci().is_empty());
            let prima = toast();
            s.giro(ritorno);
            assert_eq!(s.voci().len(), avvisi, "prima ancora di rileggere");
            let g = s.partita().expect("una lettura");
            for i in 1..5 {
                s.giro(ritorno + i * 5);
            }
            s.arriva(g, Ok(evento()));
            s.giro(ritorno + 30);
            assert_eq!((s.partita(), s.voci().len(), toast() - prima), (None, avvisi, avvisi));
        }
        // Un salto corto con dati di 3 minuti: si rilegge; con dati di un minuto no.
        for (salto, legge) in [(180, true), (70, false)] {
            let s = prova(COLLEGATO);
            let t = s.adesso.get();
            s.legge(t, vec![]);
            s.giro(t + salto);
            assert_eq!(s.partita().is_some(), legge, "{salto} s");
        }
    }

    /// Review 2: scollegato mentre si legge, il risultato non rimette nulla.
    #[test]
    fn scollega_a_lettura_in_corso() {
        use crate::moduli::agenda::test::ore;
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.legge(t, vec![ore("sal", "SAL", t + 1200, 60)]);
        s.giro(t + 900);
        assert_eq!(s.voci().len(), 1);
        let (g, lavoro) = s.lavori.borrow_mut().pop().unwrap();
        let LavoroGoogle::Leggi { accesso, .. } = lavoro else { panic!("una lettura") };
        s.p.google_scollega();
        assert!(s.voci().is_empty(), "le voci se ne vanno subito");
        s.lavori.borrow_mut().clear(); // la revoca

        // Il thread rinnova adesso: il token finisce nell'accesso di prima, che non usa più nessuno.
        let nuovo = || Ok(api_google::RispostaToken { accesso: segreto("ya29.tardi"), scade_fra: Some(3600), refresh: None, scope: None, id_token: None });
        accesso.con(0, nuovo, |_| Ok(())).unwrap();
        let ora_accesso = s.p.google.accesso.borrow().clone();
        assert!(!Arc::ptr_eq(&accesso, &ora_accesso));
        assert!(ora_accesso.con(0, || Err(ErroreGoogle::Rete), |_| Ok(())).is_err(), "nessun token");
        s.arriva(g, Ok(vec![ore("sal", "SAL", t + 1200, 60)]));
        assert!(s.voci().is_empty());
        assert_eq!(s.carta().1, "Collega Google ›");
        assert!(s.p.agenda_vuota());
        s.giro(t + 5000);
        assert_eq!(s.partita(), None);

        // Ricollegato con una lettura vecchia in volo: aspetta il suo esito, lo butta e rilegge.
        let s = prova(COLLEGATO);
        s.giro(t);
        let g = s.partita().unwrap();
        s.p.google.avanti();
        s.giro(t + 1000);
        assert_eq!(s.partita(), None, "mai due insieme, nemmeno fra generazioni");
        s.arriva(g, Err(ErroreGoogle::ConcessioneScaduta));
        assert_eq!(s.voci_ricollega(), 0, "l'errore era dell'account di prima");
        assert!(s.p.agenda_vuota());
        assert_eq!(s.carta().1, crate::moduli::registro::MOTIVO_AVVIO, "e nemmeno il suo errore si vede");
        s.giro(t + 1005);
        assert!(s.partita().is_some_and(|nuova| nuova != g));
    }

    /// L'accesso morto trovato da una lettura: una voce sola, letture ferme.
    #[test]
    fn lettura_con_concessione_scaduta() {
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        let s = prova(COLLEGATO);
        let (t, prima) = (s.adesso.get(), toast());
        s.giro(t);
        let g = s.partita().unwrap();
        s.arriva(g, Err(ErroreGoogle::ConcessioneScaduta));
        for i in 1..=720 {
            s.giro(t + i * 5);
        }
        s.p.google_leggi_adesso("agenda");
        assert_eq!((s.partita(), s.voci_ricollega(), toast() - prima), (None, 1, 1));
        assert_eq!(s.carta().1, "Ricollega Google ›");
    }

    /// Ricollegando lo stesso account gli impegni restano e non si riavvisano; con un altro spariscono.
    #[test]
    fn stesso_account_tiene_gli_impegni() {
        use crate::moduli::agenda::test::ore;
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        for (email, restano) in [(EMAIL, true), (ALTRO, false)] {
            let s = prova(COLLEGATO);
            let t = s.adesso.get();
            s.legge(t, vec![ore("sal", "SAL", t + 300, 60)]);
            let prima = toast();
            let EsitoGoogle::Collegato(Ok(c)) = di(email, "r2") else { panic!("collegato") };
            s.p.google_collegato(&s.p.google_mezzi().unwrap(), c);
            assert_eq!((s.voci().len(), !s.p.agenda_vuota(), toast() - prima), (usize::from(restano), restano, 0), "{email}");
        }
        // N2: pochi secondi dopo l'ultima lettura buona si rilegge comunque, al primo giro.
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.legge(t, vec![ore("sal", "SAL", t + 3600, 60)]);
        s.giro(t + 5);
        assert_eq!(s.partita(), None, "appena letta");
        s.p.google_collegato(&s.p.google_mezzi().unwrap(), collegato("r2", true, true));
        s.giro(t + 10);
        assert!(s.partita().is_some(), "ricollegato si rilegge subito");
        // Lo stesso account, ma questa volta senza il permesso dell'Agenda.
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.legge(t, vec![ore("sal", "SAL", t + 300, 60)]);
        s.p.google_collegato(&s.p.google_mezzi().unwrap(), collegato("r2", false, true));
        assert!(s.voci().is_empty() && s.p.agenda_vuota());
        assert_eq!(s.carta().1, "Autorizza l'Agenda ›");
    }

    /// I1: ricollegando lo stesso account a pagina aperta gli impegni tengono la loro ora, e la pagina non
    /// mostra uno stato insieme a loro. La rilettura parte subito; se fallisce si dice, con «Riprova».
    #[test]
    fn ricollegato_la_pagina_tiene_gli_impegni() {
        use crate::moduli::agenda::test::{letti, ore};
        use crate::ponte::con_agenda::test::{prova, sulla_pagina, testata, titoli, COLLEGATO};
        use crate::TipoStatoPaginaUi::{Pieno, PrimoAvvio};
        let ricollega = |s: &crate::ponte::con_agenda::test::Prova| {
            let EsitoGoogle::Collegato(Ok(c)) = di(EMAIL, "r2") else { panic!("collegato") };
            s.p.google_collegato(&s.p.google_mezzi().unwrap(), c);
        };
        // Letti alle 14:00 di Roma, accesso rifiutato alle 14:15, pagina aperta.
        let da_ricollegare = || {
            let s = prova(COLLEGATO);
            let t = s.adesso.get();
            s.giro(t);
            let g = s.partita().unwrap();
            s.esito(g, Ok(Impegni { letti: letti("Lavoro", vec![ore("sal", "SAL", t + 3600, 60), ore("poi", "Poi", t + 20 * 3600, 60)]), saltati: 2 }), false);
            s.giro(t + 900);
            let g = s.partita().unwrap();
            s.arriva(g, Err(ErroreGoogle::ConcessioneScaduta));
            let p = sulla_pagina(&s);
            assert_eq!(testata(&p), "Google da ricollegare  [Ricollega]");
            (s, p, t)
        };
        let (s, p, t) = da_ricollegare();
        ricollega(&s);
        assert_eq!((testata(&p).as_str(), p.get_agenda_stato().tipo), ("1 impegno oggi · prossimo alle 15:00 [Apri Google Calendar]", Pieno));
        assert_eq!(p.get_agenda_nota(), "2 calendari non si leggono");
        assert_eq!(s.p.google_stato("agenda"), StatoGoogle::Buono { alle: t, saltati: 2 });
        s.giro(t + 905);
        let g = s.partita().expect("ricollegato si rilegge al primo giro");
        s.arriva(g, Err(ErroreGoogle::Rete));
        assert_eq!((testata(&p).as_str(), p.get_agenda_stato().tipo), ("Non raggiungo Google · 15 min fa [Riprova]", Pieno));
        assert_eq!(titoli(&p), ["OGGI", "SAL", "DOMANI", "Poi"]);
        assert_eq!(s.carta(), ("15:00".into(), "SAL".into(), Some(crate::moduli::agenda::RIPROVA)));
        // Il conto degli errori era ripartito: un minuto, non di più.
        s.giro(t + 965);
        assert!(s.partita().is_some());

        // Ricollegare non allunga la vita dei dati (M3): dopo la mezzanotte non valgono più, che la sveglia
        // li abbia già tolti o no, e non si dice «Nessun impegno» senza saperlo.
        for sveglia in [true, false] {
            let (s, p, t) = da_ricollegare();
            let mezzanotte = t + 10 * 3600;
            s.adesso.set(mezzanotte);
            if sveglia {
                s.sveglia(mezzanotte);
            }
            ricollega(&s);
            assert_eq!((titoli(&p).len(), p.get_agenda_stato().tipo), (0, PrimoAvvio), "sveglia {sveglia}");
            assert_eq!((s.p.google_stato("agenda"), s.p.agenda_vuota()), (StatoGoogle::PrimaLettura, true));
            s.giro(mezzanotte + 5);
            assert!(s.partita().is_some());
        }
    }

    /// Review 4, test di sicurezza: il server finto vale solo in prova, non riceve mai un token vero e non
    /// lascia mai andare da Google.
    #[test]
    fn finta_solo_in_prova() {
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        let testo = |t: &str| Some(t.to_owned());
        assert!(finta(false, testo("http://127.0.0.1:9"), testo("finta-1")).is_none());
        assert!(finta(true, None, None).is_none() && finta(true, testo(""), testo("")).is_none());
        let (base, token) = finta(true, testo("http://127.0.0.1:9"), testo("finta-1")).unwrap();
        assert_eq!((base.as_str(), token.testo()), ("http://127.0.0.1:9", Some("finta-1")));

        // Le variabili date al ponte; dà il lavoro partito.
        let parte = |variabili: &[(&str, &str)]| {
            let s = prova(COLLEGATO);
            s.p.google_usa_ambiente(|n| variabili.iter().find(|(nome, _)| *nome == n).map(|(_, v)| (*v).to_owned()));
            s.giro(s.adesso.get());
            let (_, lavoro) = s.lavori.borrow_mut().pop().expect("una lettura");
            (s, lavoro)
        };
        let finte = |l: &LavoroGoogle| matches!(l, LavoroGoogle::Leggi { credenziali: Credenziali::Finte { .. }, .. });
        let tutte = |base: &str, token: &str| {
            [("ITSYHOME_ASSISTENTE_DIR", "C:/prova"), (VAR_BASE, base), (VAR_TOKEN, token), (VAR_PRESENTE, "1")].map(|(n, v)| (n, v.to_owned()))
        };
        let via = Some(Duration::from_secs(3600));

        // Fuori dalla prova non contano, nemmeno PRESENTE; con la cartella vuota è come non averla.
        for cartella in [&[][..], &[("ITSYHOME_ASSISTENTE_DIR", "")]] {
            let variabili = [cartella, &[(VAR_BASE, "http://127.0.0.1:9"), (VAR_TOKEN, "finta-1"), (VAR_PRESENTE, "1")]].concat();
            let (s, lavoro) = parte(&variabili);
            assert!(!finte(&lavoro));
            assert_eq!(s.p.google_inattivo(via), via);
        }
        // In prova, PRESENTE senza la finta non cambia nulla.
        let (s, lavoro) = parte(&[("ITSYHOME_ASSISTENTE_DIR", "C:/prova"), (VAR_PRESENTE, "1")]);
        assert!(!finte(&lavoro));
        assert_eq!(s.p.google_inattivo(via), via);

        // In prova si legge dal server finto, col token finto: mai la cassaforte, mai Google.
        let mai_google = || -> ClientGoogle { panic!("prova: andato da Google") };
        let esito = |variabili: [(&str, String); 4]| {
            let variabili: Vec<(&str, &str)> = variabili.iter().map(|(n, v)| (*n, v.as_str())).collect();
            let (s, lavoro) = parte(&variabili);
            assert!(finte(&lavoro));
            assert_eq!(s.p.google_inattivo(via), Some(Duration::ZERO));
            let EsitoGoogle::Letto(EsitoLettura { agenda: Some(agenda), .. }) = esegui(lavoro, mai_google) else { panic!("letto") };
            assert_eq!(s.cassaforte.letture(), 0);
            agenda.map(|a| a.letti.len())
        };
        let (base, google) = server(1, 200, r#"{"items":[]}"#);
        assert_eq!(esito(tutte(&base, "finta-1")), Ok(0));
        let richieste = google.join().unwrap();
        assert!(richieste[0].starts_with("GET /") && richieste[0].contains("Bearer finta-1"));

        // Un token che non è finto non parte: la porta non riceve nessuna connessione.
        let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
        ascolto.set_nonblocking(true).unwrap();
        let base = format!("http://{}", ascolto.local_addr().unwrap());
        for token in ["ya29.vero", "", "Finta-1", " finta-1"] {
            assert_eq!(esito(tutte(&base, token)), Err(ErroreGoogle::Formato), "{token}");
        }
        assert!(ascolto.accept().is_err(), "nessuna connessione");
        // Una base che non è 127.0.0.1 è un errore, non un ripiego su Google.
        for base in ["https://www.googleapis.com", "https://127.0.0.1:9", "http://example.com", "http://127.0.0.1@evil.it", "", "x"] {
            assert_eq!(esito(tutte(base, "finta-1")), Err(ErroreGoogle::Formato), "{base}");
        }
    }

    /// Con l'account vero: la cassaforte si legge solo per rinnovare, e che cosa ne esce se non va.
    #[test]
    fn lettura_vera_rinnova_una_volta() {
        let da = DateTime::from_timestamp(1_600_000_000, 0).unwrap();
        let c = Arc::new(CassaforteMemoria::nuova());
        let accesso = Arc::new(Accesso::vuoto());
        let legge = |base: &str| {
            let lavoro = LavoroGoogle::Leggi {
                lettura: Lettura { agenda: Some((da, da + Duration::from_secs(3600))), mail: true },
                accesso: accesso.clone(),
                credenziali: Credenziali::Vere { client_id: ID.into(), cassaforte: c.clone() },
            };
            let EsitoGoogle::Letto(e) = super::esegui(lavoro, || api_google::finto(base).unwrap(), || true) else { panic!("letto") };
            assert!(matches!(e.mail, Some(LetturaMail::Saltata)), "schermo bloccato: nessuna richiesta a Gmail");
            e.agenda.unwrap().map(|a| a.letti.len())
        };
        let morta = porta_chiusa();
        assert_eq!(legge(&morta), Err(ErroreGoogle::ConcessioneScaduta), "nessun refresh token");
        c.salva(NomeSegreto::GoogleRefresh, &segreto("1//finto")).unwrap();
        c.fallisci(Some(ErroreCassaforte::Disco));
        assert_eq!(legge(&morta), Err(ErroreGoogle::Rete), "il disco può passare");
        c.fallisci(None);
        for (errore, atteso) in [(ErroreCassaforte::Rotta, ErroreGoogle::ClientRifiutato), (ErroreCassaforte::Disco, ErroreGoogle::Rete)] {
            assert_eq!(segreto_del_client(Err(errore), &Cell::new(false)).err(), Some(atteso), "{errore:?}");
        }
        let (base, google) = server(1, 400, r#"{"error":"invalid_grant"}"#);
        assert_eq!(legge(&base), Err(ErroreGoogle::ConcessioneScaduta));
        google.join().unwrap();

        // Rinnova e legge; la seconda volta il token è ancora buono.
        let (base, google) = server(3, 200, r#"{"access_token":"ya29.nuovo","expires_in":3600,"token_type":"Bearer","items":[]}"#);
        assert_eq!(legge(&base), Ok(0));
        let letture = c.letture();
        assert_eq!(legge(&base), Ok(0));
        assert_eq!(c.letture(), letture);
        let richieste = google.join().unwrap();
        assert!(richieste[0].starts_with("POST /token") && richieste[0].contains("grant_type=refresh_token"));
        assert!(richieste[1..].iter().all(|r| r.starts_with("GET /") && r.contains("Bearer ya29.nuovo")));
    }

    /// Un indirizzo di 127.0.0.1 dove non ascolta nessuno.
    fn porta_chiusa() -> String {
        format!("http://{}", TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap())
    }

    /// I1: un calendario che non si legge (condivisione tolta, cancellato) non ferma gli altri.
    #[test]
    fn un_calendario_che_non_si_legge_si_salta() {
        const DUE: (u16, &str) = (200, r#"{"items":[{"id":"uno@x.it","summary":"Uno","selected":true},{"id":"due@x.it","summary":"Due","selected":true}]}"#);
        const VUOTO: (u16, &str) = (200, r#"{"items":[]}"#);
        const TROPPE: (u16, &str) = (403, r#"{"error":{"code":403,"errors":[{"reason":"rateLimitExceeded"}]}}"#);
        const TOKEN: (u16, &str) = (200, r#"{"access_token":"ya29.nuovo","expires_in":3600,"token_type":"Bearer"}"#);
        const NO: &str = r#"{"error":{"code":403,"errors":[{"reason":"forbidden"}]}}"#;
        let da = DateTime::from_timestamp(1_600_000_000, 0).unwrap();
        // (calendari letti, saltati); il server deve ricevere tutte e sole le richieste previste.
        let legge = |risposte: Vec<(u16, &'static str)>| {
            let (base, google) = server_a_turno(risposte);
            let c = Arc::new(CassaforteMemoria::nuova());
            c.salva(NomeSegreto::GoogleRefresh, &segreto("1//finto")).unwrap();
            let lavoro = LavoroGoogle::Leggi {
                lettura: Lettura { agenda: Some((da, da + Duration::from_secs(3600))), mail: false },
                accesso: {
                    let accesso = Accesso::vuoto();
                    let nuovo = || Ok(api_google::RispostaToken { accesso: segreto("ya29.prima"), scade_fra: Some(3600), refresh: None, scope: None, id_token: None });
                    accesso.con(adesso_unix(), nuovo, |_| Ok(())).unwrap();
                    Arc::new(accesso)
                },
                credenziali: Credenziali::Vere { client_id: ID.into(), cassaforte: c },
            };
            let EsitoGoogle::Letto(e) = esegui(lavoro, || api_google::finto(&base).unwrap()) else { panic!("letto") };
            // Una richiesta in meno del previsto lascerebbe il server ad aspettare: le si dà noi.
            let fine = Instant::now() + Duration::from_secs(1);
            while !google.is_finished() {
                std::thread::sleep(Duration::from_millis(5));
                if Instant::now() < fine {
                    continue;
                }
                if let Ok(mut c) = TcpStream::connect(base.trim_start_matches("http://")) {
                    let _ = c.write_all(b"GET /avanzata HTTP/1.1\r\n\r\n");
                    let _ = c.read_to_end(&mut Vec::new());
                }
            }
            assert!(google.join().unwrap().iter().all(|r| !r.contains("/avanzata")), "richieste in meno");
            e.agenda.unwrap().map(|i| (i.letti.iter().map(|(c, _)| c.nome.clone()).collect::<Vec<_>>().join(" "), i.saltati))
        };
        let letti = |nomi: &str, saltati| Ok((nomi.to_owned(), saltati));
        assert_eq!(legge(vec![DUE, VUOTO, VUOTO]), letti("Uno Due", 0));
        assert_eq!(legge(vec![DUE, (403, NO), VUOTO]), letti("Due", 1));
        assert_eq!(legge(vec![DUE, VUOTO, (404, "{}")]), letti("Uno", 1));
        assert_eq!(legge(vec![VUOTO]), letti("", 0), "nessun calendario acceso: vuota e buona");
        // Tutti saltati, l'elenco stesso, un limite, un guasto: è un errore.
        assert_eq!(legge(vec![DUE, (403, NO), (404, "{}")]), Err(ErroreGoogle::Servizio(404)));
        assert_eq!(legge(vec![(403, NO)]), Err(ErroreGoogle::Negato));
        assert_eq!(legge(vec![(404, "{}")]), Err(ErroreGoogle::Servizio(404)));
        assert_eq!(legge(vec![DUE, VUOTO, TROPPE]), Err(ErroreGoogle::TroppeRichieste));
        assert_eq!(legge(vec![DUE, (429, "{}")]), Err(ErroreGoogle::TroppeRichieste));
        assert_eq!(legge(vec![DUE, VUOTO, (500, "{}")]), Err(ErroreGoogle::Servizio(500)));
        assert_eq!(legge(vec![DUE, VUOTO, (200, "no")]), Err(ErroreGoogle::Formato));
        // L'accesso scaduto a metà si rinnova, anche dopo un calendario saltato, e si ricomincia.
        assert_eq!(legge(vec![DUE, VUOTO, (401, "{}"), TOKEN, DUE, VUOTO, VUOTO]), letti("Uno Due", 0));
        assert_eq!(legge(vec![DUE, (403, NO), (401, "{}"), TOKEN, DUE, VUOTO, VUOTO]), letti("Uno Due", 0));
    }

    /// Il conto dei saltati arriva allo stato, per la pagina.
    #[test]
    fn i_calendari_saltati_arrivano_allo_stato() {
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        for (dopo, saltati) in [(0, 2), (900, 0)] {
            s.giro(t + dopo);
            let g = s.partita().unwrap();
            s.esito(g, Ok(Impegni { letti: vec![], saltati }), false);
            assert_eq!(s.p.google_stato("agenda"), StatoGoogle::Buono { alle: t + dopo, saltati });
        }
    }

    /// M1: Windows può rifiutare di aprire la cassaforte una volta sola. Si ricollega alla seconda di fila.
    #[test]
    fn cassaforte_rotta_si_ricollega_alla_seconda() {
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        for errore in [ErroreGoogle::ConcessioneScaduta, ErroreGoogle::ClientRifiutato] {
            let s = prova(COLLEGATO);
            let mut t = s.adesso.get();
            let rotta = |t: i64| {
                s.giro(t);
                let g = s.partita().expect("una lettura");
                s.esito(g, Err(errore), true);
            };
            rotta(t);
            assert_eq!(s.voci_ricollega(), 0, "{errore:?}: la prima può passare");
            assert_eq!(s.p.google_stato("agenda"), StatoGoogle::Fuori { alle: None, errore: ErroreGoogle::Rete });
            // Riprova dopo un minuto; una riuscita, o un altro errore, ricomincia il conto.
            s.giro(t + 59);
            assert_eq!(s.partita(), None);
            t += 60;
            for esito in [Ok(vec![]), Err(ErroreGoogle::Rete)] {
                s.giro(t);
                let g = s.partita().expect("riprova");
                s.arriva(g, esito);
                t += 900;
                rotta(t);
                assert_eq!(s.voci_ricollega(), 0, "{errore:?}: non di fila");
                t += 900;
            }
            rotta(t);
            // Quella prima era `Rotta`: questa è la seconda di fila.
            assert_eq!((s.voci_ricollega(), s.carta().1.as_str()), (1, "Ricollega Google ›"));

            // Una generazione nuova («Collega», poi «Annulla») ricomincia il conto.
            let s = prova(COLLEGATO);
            let t = s.adesso.get();
            for dopo in [0, 900] {
                s.giro(t + dopo);
                let g = s.partita().expect("una lettura");
                s.esito(g, Err(errore), true);
                assert_eq!(s.voci_ricollega(), 0, "{errore:?}: generazione nuova");
                s.p.google.avanti();
            }

            // Senza `Rotta` lo stesso errore vale subito.
            let s = prova(COLLEGATO);
            s.giro(s.adesso.get());
            let g = s.partita().unwrap();
            s.esito(g, Err(errore), false);
            assert_eq!(s.voci_ricollega(), 1);
        }
    }

    /// M1, dalla parte del thread: `Rotta` si dice, token assente e disco no.
    #[test]
    fn la_lettura_dice_se_la_cassaforte_e_rotta() {
        let da = DateTime::from_timestamp(1_600_000_000, 0).unwrap();
        let base = porta_chiusa();
        let legge = |c: &Arc<CassaforteMemoria>| {
            let lavoro = LavoroGoogle::Leggi {
                lettura: Lettura { agenda: Some((da, da + Duration::from_secs(3600))), mail: false },
                accesso: Arc::new(Accesso::vuoto()),
                credenziali: Credenziali::Vere { client_id: ID.into(), cassaforte: c.clone() },
            };
            let EsitoGoogle::Letto(e) = esegui(lavoro, || api_google::finto(&base).unwrap()) else { panic!("letto") };
            (e.rotta, e.agenda.unwrap().map(|i| i.letti.len()))
        };
        let c = Arc::new(CassaforteMemoria::nuova());
        assert_eq!(legge(&c), (false, Err(ErroreGoogle::ConcessioneScaduta)), "token assente");
        c.salva(NomeSegreto::GoogleRefresh, &segreto("1//finto")).unwrap();
        assert_eq!(legge(&c), (false, Err(ErroreGoogle::Rete)));
        for (errore, atteso) in [
            (ErroreCassaforte::Rotta, (true, Err(ErroreGoogle::ConcessioneScaduta))),
            (ErroreCassaforte::Disco, (false, Err(ErroreGoogle::Rete))),
        ] {
            c.fallisci_leggi(Some(errore));
            assert_eq!(legge(&c), atteso, "{errore:?}");
        }
        let rotta = Cell::new(false);
        assert!(segreto_del_client(Err(ErroreCassaforte::Rotta), &rotta).is_err() && rotta.get(), "anche il segreto del client");
        let rotta = Cell::new(false);
        assert!(segreto_del_client(Err(ErroreCassaforte::Disco), &rotta).is_err() && !rotta.get());
    }

    /// M3: con l'accesso morto gli impegni valgono fino alla mezzanotte del giorno in cui si sono letti.
    #[test]
    fn da_ricollegare_i_dati_scadono_a_mezzanotte() {
        use crate::moduli::agenda::test::ore;
        use crate::ponte::con_agenda::test::{prova, COLLEGATO};
        let s = prova(COLLEGATO);
        // Le 14:00 a Roma: la mezzanotte è fra 10 ore.
        let t = s.adesso.get();
        let mezzanotte = t + 10 * 3600;
        let lunga = || vec![ore("oggi", "Oggi", t + 3600, 60), ore("notte", "Notte", mezzanotte - 600, 120)];
        s.legge(t, lunga());
        s.giro(t + 900);
        let g = s.partita().unwrap();
        s.arriva(g, Err(ErroreGoogle::ConcessioneScaduta));
        assert_eq!(s.voci_ricollega(), 1);
        // La carta tiene l'impegno, e invita a ricollegare.
        assert_eq!(s.carta(), ("15:00".into(), "Oggi".into(), Some(crate::moduli::agenda::COLLEGA)));
        s.sveglia(t + 3000);
        assert_eq!(s.voci().len(), 1, "e avvisa ancora");
        s.sveglia(mezzanotte - 1);
        assert_eq!((s.voci().len(), s.in_pillola()), (0, true));
        assert_eq!(s.carta().0, "23:50");
        s.sveglia(mezzanotte);
        assert!(s.p.agenda_vuota() && !s.in_pillola());
        assert_eq!(s.carta(), ("—".into(), "Ricollega Google ›".into(), Some(crate::moduli::agenda::COLLEGA)));

        // Col solo errore di rete restano, anche dopo mezzanotte.
        let s = prova(COLLEGATO);
        s.legge(t, lunga());
        s.giro(t + 900);
        let g = s.partita().unwrap();
        s.arriva(g, Err(ErroreGoogle::Rete));
        s.sveglia(mezzanotte);
        assert!(s.in_pillola());
    }

    /// M6: con la finta attiva i comandi dell'account non toccano browser, rete né cassaforte.
    #[test]
    fn in_prova_non_si_collega() {
        let s = scena(crate::ponte::con_agenda::test::COLLEGATO);
        s.cassaforte.salva(NomeSegreto::GoogleRefresh, &segreto("1//vero")).unwrap();
        s.p.google_usa_ambiente(|n| match n {
            VAR_BASE => Some("http://127.0.0.1:9".into()),
            VAR_TOKEN => Some("finta-1".into()),
            crate::avvio::VAR_CARTELLA => Some("C:/prova".into()),
            _ => None,
        });
        let letture = s.cassaforte.letture();
        let prima = s.google();
        let comandi: [(&str, &dyn Fn()); 4] = [
            ("collega", &|| s.f.invoke_google_collega()),
            ("scollega", &|| s.f.invoke_google_scollega()),
            ("scegli", &|| s.f.invoke_google_scegli_file()),
            ("file", &|| s.p.google_file_scelto(Some(Zeroizing::new(file_client("999-altro.apps.googleusercontent.com", None).into_bytes())))),
        ];
        for (nome, comando) in comandi {
            s.p.google_dice("", false);
            comando();
            assert_eq!(s.sezione().1, "In prova non si collega.", "{nome}");
            assert!(s.lavori.borrow().is_empty() && s.aperti.borrow().is_empty(), "{nome}");
            assert!(s.google() == prima, "{nome}: la configurazione resta");
        }
        assert_eq!(s.cassaforte.letture(), letture);
        assert_eq!(s.refresh().as_deref(), Some("1//vero"));
        // Senza la finta «Scollega» revoca davvero.
        s.p.google_usa_ambiente(|_| None);
        s.f.invoke_google_scollega();
        assert_eq!(s.revoche().len(), 1);
    }

    /// Una finestra di scelta alla volta; se il thread non nasce (richiamo buttato) si può riprovare.
    #[test]
    fn una_scelta_del_file_alla_volta() {
        let s = scena("{}");
        type Richiamo = Box<dyn FnOnce(Option<PathBuf>) + Send>;
        let richiami = Rc::new(RefCell::new(Vec::<Richiamo>::new()));
        let r = richiami.clone();
        s.p.google_usa(s.cassaforte.clone(), Box::new(move |fatto| r.borrow_mut().push(fatto)), Box::new(|_, _| {}));
        s.f.invoke_google_scegli_file();
        s.f.invoke_google_scegli_file();
        assert_eq!(richiami.borrow().len(), 1);
        richiami.borrow_mut().clear();
        s.f.invoke_google_scegli_file();
        assert_eq!(richiami.borrow().len(), 1, "buttato il richiamo si riapre");
    }
}
