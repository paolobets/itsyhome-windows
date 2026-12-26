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
//! Segreti (H3-5): refresh token e segreto del client solo nella cassaforte, access token solo in
//! memoria. Né loro né l'email o l'indirizzo del consenso (ha lo `state`) vanno in log, `Debug`,
//! Diagnosi o messaggi: le frasi qui sotto sono fisse. Nessun tipo di questo file ha `Debug`.

use super::google_revoche::{decidi, Decisione, EsitoRevoca, Motivo, Revoche};
use super::Ponte;
use crate::attenzione::{voce_google_ricollega, ID_GOOGLE_RICOLLEGA};
use crate::avvisi::TipoAvviso;
use crate::finestra_impostazioni::{apri_al_punto, PUNTO_GOOGLE, SEZIONE_GOOGLE};
use crate::orologio::adesso_unix;
use crate::sistema::cassaforte::{Cassaforte, ErroreCassaforte, NomeSegreto};
use crate::sistema::scegli_file::ScegliFile;
use crate::FinestraImpostazioni;
use api_google::{leggi_file_client, Accesso, Attesa, Client, ClientGoogle, Collegato, ErroreGoogle, Limiti, NonCollegato, Scartato, Segreto};
use casa_core::config::{ConfigGoogle, FRASE_NON_LETTA};
use std::cell::{Cell, RefCell};
use std::io::Read;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use zeroize::Zeroizing;

/// I minuti di «Avvisami prima di un impegno», nell'ordine del selettore.
const MINUTI: [u32; 4] = [0, 5, 10, 15];
/// Quanto si legge al più del file scelto: un byte oltre il tetto di `leggi_file_client`, che lo rifiuta.
const LETTURA_FILE: u64 = 64 * 1024 + 1;

const BROWSER_NO: &str = "Non riesco ad aprire il browser.";
const ANNULLATO: &str = "Hai annullato il collegamento.";
const FILE_NON_LETTO: &str = "Non riesco a leggere il file scelto.";
const FILE_NON_SALVATO: &str = "Non riesco a salvare il file del client: non è cambiato nulla.";
const CLIENT_NON_LETTO: &str = "Non riesco a leggere il file del client salvato. Riprova.";
const CLIENT_ILLEGGIBILE: &str = "Il file del client salvato non si legge più: sceglilo di nuovo.";
const ACCESSO_NON_SALVATO: &str = "Non riesco a salvare l'accesso su questo PC: Google non è collegato.";
const ACCESSO_NON_SALVATO_RESTA: &str = "Non riesco a salvare l'accesso su questo PC: resta collegato l'account di prima.";
const ACCESSO_NON_SALVATO_RICOLLEGA: &str = "Non riesco a salvare l'accesso su questo PC: l'account è ancora da ricollegare.";
const FINISCO: &str = "Finisco di togliere l'accesso di prima…";
const REVOCO: &str = "Scollegato da isola. Tolgo l'accesso anche da Google…";
const SCOLLEGATO: &str = "Scollegato.";
const SCOLLEGATO_FILE_RIMASTO: &str = "Scollegato. Il file dell'accesso non si è potuto cancellare, ma non vale più.";
const FILE_RIMASTO: &str = "Il file dell'accesso su questo PC non si è potuto cancellare: riprovo al prossimo avvio.";
const MAIL_NO: &str = "La Mail non è stata autorizzata: ricollega e lascia la casella spuntata.";
const AGENDA_NO: &str = "L'Agenda non è stata autorizzata: ricollega e lascia le caselle spuntate.";
const INTERROTTO: &str = "Il collegamento si è interrotto. Riprova.";

/// Una frase da mostrare: solo costanti, mai un testo che arriva da fuori.
pub struct FraseErrore(pub &'static str);

/// Ciò che non si fa sul thread dell'interfaccia.
pub enum LavoroGoogle {
    /// Aspetta il ritorno del browser (al più 5 minuti, o finché `ferma`) e scambia il codice.
    Collega { client: Client, attesa: Attesa, ferma: Arc<AtomicBool> },
    Revoca { token: Segreto },
}

pub enum EsitoGoogle {
    /// Se non è riuscito, che cosa dire e l'accesso che Google ha dato lo stesso.
    Collegato(Result<Collegato, (FraseErrore, Option<Scartato>)>),
    Revocato(EsitoRevoca),
}

/// Fa partire un lavoro; l'esito torna **sempre**, una volta, a `Ponte::google_arrivato` con lo stesso
/// numero: la generazione di un collegamento, o il numero della revoca.
pub type AvviaLavoro = dyn Fn(u64, LavoroGoogle);

/// Ciò che il ponte usa del mondo fuori: vero da `main`, finto nei test.
struct Mezzi {
    cassaforte: Arc<dyn Cassaforte>,
    scegli: Box<ScegliFile>,
    avvia: Box<AvviaLavoro>,
}

pub(crate) struct StatoGoogle {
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
}

impl StatoGoogle {
    pub(crate) fn nuovo() -> StatoGoogle {
        StatoGoogle {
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
        }
    }

    /// Una generazione nuova, con un access token vuoto: ciò che è partito prima non conta più.
    fn avanti(&self) -> u64 {
        self.generazione.set(self.generazione.get() + 1);
        *self.accesso.borrow_mut() = Arc::new(Accesso::vuoto());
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
#[allow(dead_code)] // tolto in H3, Task 5
pub(super) fn errore_da_ricollegare(e: ErroreGoogle) -> bool {
    matches!(e, ErroreGoogle::ConcessioneScaduta | ErroreGoogle::ClientRifiutato)
}

/// Lo stesso per il refresh token nella cassaforte: assente o illeggibile. Il file illeggibile resta
/// dov'è (può dipendere dal profilo Windows): lo sostituisce solo un collegamento riuscito.
pub(super) fn cassaforte_da_ricollegare(letto: &Result<Option<Segreto>, ErroreCassaforte>) -> bool {
    matches!(letto, Ok(None) | Err(ErroreCassaforte::Rotta))
}

/// Il lavoro vero, sul thread «google». Il client della rete nasce solo se serve.
fn esegui(lavoro: LavoroGoogle, rete: impl Fn() -> ClientGoogle) -> EsitoGoogle {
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
    let _ = std::thread::Builder::new().name("google".into()).spawn(move || consegna.fatto(esegui(lavoro, api_google::google)));
}

/// I primi byte del file scelto; la capacità è esatta, un vettore che cresce lascerebbe copie del
/// segreto del client.
fn leggi_scelto(file: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let mut byte = Zeroizing::new(Vec::with_capacity(LETTURA_FILE as usize));
    std::fs::File::open(file).ok()?.take(LETTURA_FILE).read_to_end(&mut byte).ok()?;
    Some(byte)
}

/// Collegato, ma manca un permesso (D6): che cosa fare. Vuoto se non manca nulla.
fn frase_permessi(c: &ConfigGoogle) -> String {
    let mancano = [(c.agenda, AGENDA_NO), (c.mail, MAIL_NO)];
    let frasi: Vec<&str> = mancano.iter().filter(|(dato, _)| c.collegato && !dato).map(|(_, f)| *f).collect();
    frasi.join(" ")
}

fn riga_account(c: &ConfigGoogle, browser: bool, da_ricollegare: bool) -> String {
    if browser {
        return "In attesa del browser…".into();
    }
    if !c.collegato {
        return "Non collegato".into();
    }
    if da_ricollegare {
        return format!("{} · da ricollegare", c.email);
    }
    let segno = |dato: bool| if dato { "✓" } else { "non autorizzata" };
    format!("{} · Agenda {} · Mail {}", c.email, segno(c.agenda), segno(c.mail))
}

impl Ponte {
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
    /// uno, o se il suo accesso non serve già più: va ricollegato, o la cassaforte non lo rende.
    fn google_protetto(&self, m: &Mezzi) -> Option<String> {
        if self.google.da_ricollegare.get() {
            return None;
        }
        let sub = self.casa.con_config(|c| c.google.collegato.then(|| c.google.sub.clone()))?;
        (!cassaforte_da_ricollegare(&m.cassaforte.leggi(NomeSegreto::GoogleRefresh))).then_some(sub)
    }

    /// A impostazioni non lette nessun comando tocca cassaforte, browser o rete: al riavvio tornano l'id
    /// del client e l'account di prima, che non corrisponderebbero più. Vero = fermarsi, è già detto.
    fn google_bloccato(&self) -> bool {
        let si = self.impostazioni_non_lette();
        if si {
            self.google_dice(FRASE_NON_LETTA, true);
        }
        si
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
        let id = self.casa.con_config(|c| c.google.client_id.clone());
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
        let aperto = apri(&attesa.indirizzo());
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
        token
    }

    /// L'esito di un lavoro (thread dell'interfaccia).
    pub(crate) fn google_arrivato(&self, numero: u64, esito: EsitoGoogle, _ora: Instant) {
        let Some(m) = self.google_mezzi() else { return };
        let esito = match esito {
            EsitoGoogle::Revocato(esito) => return self.google_revocato(&m, numero, esito),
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
                    self.google_dice(frase, true);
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
        self.google_dice("", false);
        self.google_fuoco_alla_finestra();
        None
    }

    /// L'accesso non vale più (H3-13): la voce «Ricollega Google», una volta sola finché non ci si
    /// ricollega, anche se Paolo la archivia.
    #[cfg_attr(not(test), allow(dead_code))] // tolto in H3, Task 5
    pub(super) fn google_da_ricollegare(&self, ora: Instant) {
        if !self.casa.con_config(|c| c.google.collegato) || self.google.da_ricollegare.replace(true) {
            return;
        }
        self.metti_voce_tipo_alle(voce_google_ricollega(ora), Some(TipoAvviso::GoogleRicollega), true, ora);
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
        f.on_google_scollega(col_ponte(Ponte::google_scollega));
        f.on_google_cambia_avviso(|i| {
            if let Some(p) = super::ponte() {
                p.google_cambia_avviso(i);
            }
        });
    }

    /// «Avvisami prima di un impegno»: una posizione fuori elenco si ignora.
    fn google_cambia_avviso(&self, posizione: i32) {
        if let Some(minuti) = usize::try_from(posizione).ok().and_then(|i| MINUTI.get(i)) {
            self.casa.aggiorna_config(|c| c.google.avviso_min = *minuti);
        }
        self.google_riempi_aperta();
    }

    fn google_riempi(&self, f: &FinestraImpostazioni) {
        let c = self.casa.con_config(|c| c.google.clone());
        let attesa = self.google_in_attesa();
        let browser = self.google.ferma.borrow().is_some();
        let da_ricollegare = self.google.da_ricollegare.get();
        // Mentre ci si ricollega il permesso che manca non si ripete.
        let permessi = if attesa { String::new() } else { frase_permessi(&c) };
        let (frase, errore) = match self.google.riga.get() {
            ("", _) => (permessi.as_str(), !permessi.is_empty()),
            riga => riga,
        };
        f.set_google_client(if c.client_id.is_empty() { "Nessuno" } else { "Scelto" }.into());
        f.set_google_con_client(!c.client_id.is_empty());
        f.set_google_account(riga_account(&c, browser, da_ricollegare).into());
        f.set_google_collegato(c.collegato);
        f.set_google_ricollega(da_ricollegare || !permessi.is_empty());
        f.set_google_attesa(attesa);
        f.set_google_esito(frase.into());
        f.set_google_esito_errore(errore);
        f.set_google_rimasto(self.google.revoche.borrow().frasi(self.google.generazione.get()).into());
        f.set_google_avviso(MINUTI.iter().position(|m| *m == c.avviso_min).unwrap_or(2) as i32);
    }

    fn google_riempi_aperta(&self) {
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
        self.google.riga.set(("", false));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::attenzione::{PULSANTE_HO_CAPITO, PULSANTE_RICOLLEGA};
    use crate::finestra_impostazioni::punto_in_attesa;
    use crate::ponte::google_revoche::{FORSE, RIMASTO, SCOLLEGATO_NO};
    use crate::ponte::test::{ponte_di_prova_con, Spegni};
    use crate::sistema::cassaforte::CassaforteMemoria;
    use slint::{ComponentHandle, Model};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::time::Duration;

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

        fn rimasto(&self) -> String {
            self.f.get_google_rimasto().into()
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
                    LavoroGoogle::Collega { .. } => panic!("un collegamento, non una revoca"),
                })
                .collect()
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
        assert_eq!((s.f.get_google_client().as_str(), s.f.get_google_con_client()), ("Nessuno", false));
        s.f.invoke_google_collega();
        assert!(s.lavori.borrow().is_empty() && s.aperti.borrow().is_empty(), "senza file del client non parte");

        s.sceglie(&file_client(ID, Some("finto-segreto")));
        assert_eq!((s.f.get_google_client().as_str(), s.f.get_google_con_client()), ("Scelto", true));
        assert_eq!((s.google().client_id.as_str(), s.client().as_deref()), (ID, Some("finto-segreto")));
        assert_eq!(riga_avviso(&s), cfg!(windows), "con un client «Ricollega Google» ha la sua riga in Avvisi");

        s.f.invoke_google_collega();
        assert_eq!(s.sezione(), ("In attesa del browser…".into(), String::new(), false, true));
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
        assert_eq!(s.sezione(), (format!("{EMAIL} · Agenda ✓ · Mail ✓"), String::new(), false, false));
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
            "Scollegato da isola. Non sono riuscito a revocare l'accesso: toglilo da myaccount.google.com › Sicurezza › App di terze parti."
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
        assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str(), s.google().collegato), ("", "", true));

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
            assert_eq!((s.sezione().1.as_str(), s.rimasto().as_str()), ("", RIMASTO));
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
        // Lo stesso se è la cassaforte a non rendere più l'accesso.
        let s = scena(CON_CLIENT);
        s.collega("r1");
        let (g, _) = s.parte();
        s.f.invoke_google_annulla();
        s.cassaforte.fallisci_leggi(Some(ErroreCassaforte::Rotta));
        s.arriva(g, di(EMAIL, "r2"));
        assert_eq!(revocati(&s), ["r2"]);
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
            assert_eq!(s.sezione(), ("In attesa del browser…".into(), String::new(), false, true));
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
        let comandi: [(&str, Comando); 8] = [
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
        assert_eq!(s.sezione(), ("Non collegato".into(), "Hai annullato il collegamento.".into(), false, false));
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
        assert_eq!(s.sezione(), ("In attesa del browser…".into(), String::new(), false, true));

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
        assert_eq!((s.sezione().1.as_str(), s.google().collegato), ("", true));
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
            assert_eq!((v.titolo.as_str(), v.dettaglio.as_str()), ("Ricollega Google", "L'accesso a Google è scaduto o è stato tolto."));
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
        let mail = "La Mail non è stata autorizzata: ricollega e lascia la casella spuntata.";
        let agenda = "L'Agenda non è stata autorizzata: ricollega e lascia le caselle spuntate.";
        let s = scena(CON_CLIENT);
        for (a, m, esito, riga) in [
            (true, false, mail.to_owned(), "Agenda ✓ · Mail non autorizzata"),
            (false, true, agenda.to_owned(), "Agenda non autorizzata · Mail ✓"),
            (false, false, format!("{agenda} {mail}"), "Agenda non autorizzata · Mail non autorizzata"),
        ] {
            let (g, _) = s.parte();
            s.arriva(g, EsitoGoogle::Collegato(Ok(collegato("r1", a, m))));
            assert_eq!(s.sezione(), (format!("{EMAIL} · {riga}"), esito, true, false));
            assert!(s.f.get_google_ricollega() && s.f.get_google_collegato());
        }
        s.collega("r2");
        assert_eq!(s.sezione().1, "");
    }

    /// Un server che risponde a `quante` richieste e ne dà il testo intero.
    fn server(quante: usize, stato: u16, corpo: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", ascolto.local_addr().unwrap());
        let filo = std::thread::spawn(move || {
            (0..quante)
                .map(|_| {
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
