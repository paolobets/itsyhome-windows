//! L'aggiornamento di isola visto dall'utente (H4, spec §5.5): quando controllare, le voci in Coda e la
//! sezione «Aggiornamenti» di Impostazioni › Informazioni. Lo scambio dei file lo fa `main`, dopo il
//! ciclo eventi (`sistema::aggiorna`).
//!
//! **Chi fa che cosa.** Rete, firme e impronte stanno su un thread «aggiornamento», un lavoro alla volta
//! (`esegui`): scrive solo i file di una versione scaricata, e manifest e firma di quella installata.
//! `aggiornamento.json` lo scrive questo modulo, sul thread dell'interfaccia. Fa eccezione
//! `prepara_ritorno`, che ne scrive un campo da sé: finché gira qui non si scrive.
//!
//! **Il lucchetto dello scambio** si prende a ogni scrittura e non si aspetta mai. Se lo tiene un'altra
//! isola quello che c'era da scrivere resta in memoria, in ordine (`da_scrivere`), e ci si riprova a ogni
//! giro da 5 s: si applica allo stato riletto allora, quindi le `escluse` e il registro scritti
//! dall'altra restano. «Esci» fa un ultimo tentativo. Se il lucchetto è occupato anche allora si perdono
//! l'ora dell'ultimo controllo, notizie già date, una versione da riscaricare o da installare un'altra
//! volta, e un ritiro: la versione ritirata torna in Coda fino al primo controllo dopo l'avvio.
//!
//! **Prima di ogni scrittura** si chiede `Mezzi::scrivere` (`Sano::si_puo_scrivere`): subito dopo un
//! aggiornamento comanda chi sorveglia la versione nuova. Una volta vero resta vero, quindi basta
//! chiederlo prima di far partire un lavoro e prima di ogni scrittura.
//!
//! **Che cosa si può installare** lo dice `Uso::puo_installare`, vero solo con un `Contesto`: in prova,
//! verso un server finto, si guarda e si scarica in una cartella della prova, e basta.

use super::Ponte;
use crate::attenzione::{
    voce_aggiornamento, voce_aggiornamento_pronto, ID_AGGIORNAMENTO, ID_AGGIORNAMENTO_FALLITO, PULSANTE_INSTALLA, PULSANTE_NOTE,
};
use crate::avvisi::TipoAvviso;
use crate::finestra_impostazioni::{apri_al_punto, Punto, PUNTO_AGGIORNAMENTO};
use crate::orologio::adesso_unix;
use crate::sistema::aggiorna::{self, Contesto, Inerte, Motivo, NonRiuscito};
use crate::{AggiornamentoUi, FinestraImpostazioni};
use aggiornamento::{
    ammessa, completa_propria, prendi_esito, prepara_ritorno, scarica, scrivibile, spazio_libero, togli_pronta, verifica_cartella, Cartelle,
    Client, Elenco, ErroreAggiornamento, ErroreRete, ErroreScambio, Firmato, NonAmmessa, NonScritto, Stato, Versione, CHIAVI,
};
use chrono::{DateTime, Datelike, Local, Timelike};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// Dall'avvio al primo controllo, in secondi (D7).
const PRIMO: i64 = 60;
const OGNI: i64 = 4 * 60 * 60;
/// Dopo un errore che può passare da sé: la rete, o GitHub in difficoltà.
const RIPROVA: i64 = 30 * 60;
/// L'attesa più lunga prima di riscaricare una versione che non si è lasciata scaricare.
const RIMANDO_MASSIMO: i64 = 24 * 60 * 60;

/// Di quanti rilasci più nuovi si chiede il manifest in un controllo: un manifest falso sotto una versione altissima non
/// deve nascondere quello buono, e molti non devono allungare il controllo.
const PROVATI: usize = 3;

/// Il server finto della prova.
#[cfg_attr(not(windows), allow(dead_code))] // la legge solo `main`, su Windows
pub const VAR_FINTO: &str = "ITSYHOME_AGGIORNAMENTO_FINTO";
/// In prova, dentro la cartella di prova: al posto di quella dei programmi.
const APP_FINTA: &str = "isola-finta";

const NON_ATTIVI: &str = "Gli aggiornamenti automatici non sono ancora attivi.";
const DI_SVILUPPO: &str = "Copia di sviluppo: si aggiorna solo quella installata.";
const SPENTI_IN_PROVA: &str = "In prova gli aggiornamenti sono spenti.";
const NON_IN_PROVA: &str = "In prova non si installa.";
const NON_LETTE: &str = "Le impostazioni non si sono lette: per ora non si installa.";
const APPENA_AGGIORNATA: &str = "isola si è appena aggiornata: i controlli riprendono fra poco, o al prossimo avvio.";
const CLAUDE_ASPETTA: &str = "Installa quando Claude non aspetta";
const DISCO_ASPETTA: &str = "Disco sta finendo di spostare un file";
const SI_PERDE: &str = "Perdi le correzioni arrivate dopo, anche di sicurezza.";
const RISPOSTE_APERTE: &str = "Le risposte aperte a Claude si chiudono: rispondi dal terminale.";
const SENZA_RETE: &str = "Non riesco a raggiungere GitHub. Riprovo più tardi.";
const INATTESA: &str = "GitHub non risponde come previsto. Riprovo più tardi.";
const SCARTATO: &str = "Aggiornamento non valido: scartato";
const NON_INSTALLATO: &str = "Aggiornamento non installato";

/// Da dove arrivano i rilasci.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sorgente {
    GitHub,
    /// Un server su 127.0.0.1, solo in prova.
    Finto(String),
}

impl Sorgente {
    fn client(&self) -> Result<Client, ErroreAggiornamento> {
        match self {
            Sorgente::GitHub => Ok(aggiornamento::github()),
            Sorgente::Finto(base) => aggiornamento::finto(base).map_err(|_| ErroreAggiornamento::Rete(ErroreRete::Rete)),
        }
    }
}

/// Dove e con che cosa lavora questa copia. Non cambia finché isola è aperta.
pub struct Uso {
    pub cartelle: Cartelle,
    /// La cartella di `aggiornamento.json`.
    pub dati: PathBuf,
    pub chiavi: Vec<[u8; 32]>,
    pub propria: Versione,
    pub sorgente: Sorgente,
    pub puo_installare: bool,
}

/// Come si aggiorna questa copia, o la frase che dice perché non si aggiorna. `prova`: la cartella della
/// prova, se è una prova; `finto`: la variabile `VAR_FINTO`, che conta solo lì.
pub fn uso(contesto: Result<&Contesto, Inerte>, prova: Option<&Path>, finto: Option<String>) -> Result<Uso, &'static str> {
    let perche = match contesto {
        Ok(c) => {
            return Ok(Uso {
                cartelle: Cartelle::nuova(c.cartelle.app().to_owned()),
                dati: c.dati.clone(),
                chiavi: c.chiavi.to_vec(),
                propria: c.propria,
                sorgente: Sorgente::GitHub,
                puo_installare: true,
            });
        }
        Err(perche) => perche,
    };
    if let Some(prova) = prova {
        // Un indirizzo che non è su questo PC non parte.
        let finto = finto.filter(|base| aggiornamento::finto(base).is_ok()).ok_or(SPENTI_IN_PROVA)?;
        let app = prova.join(APP_FINTA);
        // Se non si crea, isola dirà che la cartella non si scrive: è vero.
        let _ = std::fs::create_dir_all(&app);
        return Ok(Uso {
            cartelle: Cartelle::nuova(app),
            dati: prova.to_owned(),
            chiavi: CHIAVI.to_vec(),
            propria: aggiorna::propria(),
            sorgente: Sorgente::Finto(finto),
            puo_installare: false,
        });
    }
    Err(match perche {
        Inerte::DiSviluppo => DI_SVILUPPO,
        Inerte::InProva => SPENTI_IN_PROVA,
        // Fuori da Windows la pagina ha la sua frase, in `impostazioni.slint`.
        Inerte::SenzaChiavi | Inerte::FuoriDaWindows => NON_ATTIVI,
    })
}

/// Ciò che non si fa sul thread dell'interfaccia.
pub enum Lavoro {
    /// All'avvio: la versione già scaricata e quella di prima ci sono ancora, e sono quelle firmate?
    Riverifica { pronta: Option<Versione>, ritorno: Option<Versione> },
    /// `propria`: anche se i file installati sono quelli del loro rilascio (spec §5.5, 8).
    /// `pronte`: le versioni già scaricate, di cui guardare se il rilascio c'è ancora.
    Controlla { escluse: Vec<Versione>, pronte: Vec<Versione>, propria: bool },
    Scarica(Box<Firmato>),
    /// Prepara il ritorno alla versione di prima.
    Ritorno,
}

/// Che cosa ha trovato un controllo.
pub enum Trovata {
    Aggiornata,
    Nuova(Box<Firmato>),
    /// C'è, ma isola non la può installare da sé: la cartella non si scrive, o la sua versione è troppo
    /// vecchia per saltare a quella.
    AMano(Versione),
    /// C'è, ma non si ripropone.
    Saltata(Versione),
    NonValida(Versione),
}

/// I file installati sono quelli del loro rilascio?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Propria {
    /// Non chiesto, o non si è potuto sapere.
    NonSaputa,
    Torna,
    Diversa,
}

pub enum Esito {
    /// `pronta`: le note, se si verifica.
    Riverificato { pronta: Option<(Versione, Result<String, ErroreAggiornamento>)>, precedente: Option<Versione> },
    /// `scartata`: la più alta che non è valida, se sotto ce n'era una buona (`trovata`). `ritirate`:
    /// quelle, fra le `pronte` chieste, che GitHub non pubblica più.
    Controllato { trovata: Result<Trovata, ErroreAggiornamento>, scartata: Option<Versione>, ritirate: Vec<Versione>, propria: Propria },
    Scaricato { versione: Versione, note: String, esito: Result<(), ErroreAggiornamento> },
    Ritorno(Result<Versione, ErroreScambio>),
}

/// Fa partire un lavoro; l'esito torna **sempre**, una volta, a `Ponte::aggiornamento_arrivato` con lo
/// stesso numero.
pub type AvviaLavoro = dyn Fn(u64, Arc<Uso>, Lavoro);

/// Ciò che il ponte usa del mondo fuori: vero da `main`, finto nei test.
pub struct Mezzi {
    pub uso: Arc<Uso>,
    /// `Sano::si_puo_scrivere`, adesso.
    pub scrivere: Box<dyn Fn() -> bool>,
    pub avvia: Box<AvviaLavoro>,
    /// Ferma il ciclo eventi: `main` poi installa la versione chiesta.
    pub chiudi: Box<dyn Fn()>,
}

/// Le due cose che riavviano isola.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cosa {
    Installa,
    Torna,
}

/// Perché ora non si può installare né tornare indietro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blocco {
    InProva,
    NonLette,
    /// Chi sorveglia la versione nuova non ha ancora finito.
    NonOra,
    /// Claude aspetta un permesso.
    Permesso,
    /// L'agente disco ha un ordine da finire (I2).
    #[cfg_attr(not(windows), allow(dead_code))]
    Disco,
    /// Un lavoro sta usando le stesse cartelle.
    Lavoro,
    /// Isola si sta già chiudendo per installare.
    InUscita,
}

/// L'ultima cosa successa, per la pagina.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Detto {
    #[default]
    Niente,
    Aggiornata,
    AMano(Versione),
    Saltata(Versione),
    /// Saltata perché non è partita: si può riprovare a mano.
    NonPartita(Versione),
    NonValida(Versione),
    /// Non si è lasciata scaricare, e per ora non ci si riprova.
    NonScaricata(Versione),
    SenzaRete,
    /// GitHub ha risposto, ma non come doveva.
    Inattesa,
    SenzaSpazio(Versione),
    NonScritta(Versione),
}

/// Una versione che non si è lasciata scaricare. L'attesa raddoppia a ogni tentativo che isola fa da sola;
/// intanto i controlli continuano, e una versione diversa si scarica subito. Vale finché isola è aperta.
#[derive(Clone, Copy)]
struct Rimandata {
    versione: Versione,
    /// Ora Unix dell'ultimo tentativo.
    da: i64,
    attesa: i64,
    /// Che cosa dice la pagina mentre si aspetta.
    detto: Detto,
}

/// Un cambio di `aggiornamento.json`. Si può applicare più volte: fra una prova e l'altra il file cambia.
type Cambio = Box<dyn Fn(&mut Stato)>;

/// Quale lavoro è in corso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InCorso {
    Riverifica,
    Controllo,
    Scarico(Versione),
    Ritorno,
}

#[derive(Default)]
pub(crate) struct StatoAggiornamento {
    /// `None` = questa copia non si aggiorna: nessun comando fa nulla, e `inerte` dice perché.
    mezzi: RefCell<Option<Rc<Mezzi>>>,
    inerte: Cell<&'static str>,
    numero: Cell<u64>,
    lavoro: Cell<Option<InCorso>>,
    /// Ora Unix del prossimo controllo.
    prossimo: Cell<Option<i64>>,
    /// Le cose da fare una volta, appena si può scrivere.
    cominciato: Cell<bool>,
    ultimo_controllo: Cell<Option<i64>>,
    /// La versione pronta e verificata in questa sessione, con le sue note.
    pronta: RefCell<Option<(Versione, String)>>,
    precedente: Cell<Option<Versione>>,
    detto: Cell<Detto>,
    /// La versione non valida più alta di quella di cui parla `detto`, nell'ultimo controllo.
    piu_alta_scartata: Cell<Option<Versione>>,
    rimandata: Cell<Option<Rimandata>>,
    /// L'ultimo controllo l'ha chiesto Paolo.
    a_mano: Cell<bool>,
    conferma: Cell<Option<Cosa>>,
    /// L'ultima conferma data diceva che le risposte aperte si chiudono.
    risposte_dette: Cell<bool>,
    in_uscita: Cell<bool>,
    /// La versione di cui è già stata messa la voce.
    voce_di: Cell<Option<Versione>>,
    /// La versione scartata già detta, anche se non si è potuta scrivere.
    scartata: Cell<Option<Versione>>,
    /// I file installati non sono quelli del rilascio: già saputo in questa sessione.
    diversa: Cell<bool>,
    /// Quello che si è saputo all'avvio.
    da_avvio: Cell<Option<NonRiuscito>>,
    /// L'ultimo blocco disegnato.
    blocco_visto: Cell<Option<Blocco>>,
    /// I cambi non ancora scritti perché il lucchetto era di un altro.
    da_scrivere: RefCell<Vec<Cambio>>,
    /// Le versioni ritirate di cui togliere i file, a cambi scritti.
    da_togliere: RefCell<Vec<Versione>>,
}

/// Fa il lavoro. Con le sole cartelle di `uso` e la sua sorgente: le prove lo chiamano con un server
/// finto e cartelle temporanee.
pub(crate) fn esegui(uso: &Uso, lavoro: Lavoro) -> Esito {
    match lavoro {
        Lavoro::Riverifica { pronta, ritorno } => Esito::Riverificato {
            pronta: pronta.map(|v| (v, note_della_pronta(uso, v))),
            precedente: precedente(uso, ritorno),
        },
        Lavoro::Controlla { escluse, pronte, propria } => {
            let letto = uso.sorgente.client().and_then(|c| c.elenco().map(|e| (c, e)).map_err(ErroreAggiornamento::Rete));
            let (client, elenco) = match letto {
                Ok(letto) => letto,
                Err(e) => return Esito::Controllato { trovata: Err(e), scartata: None, ritirate: vec![], propria: Propria::NonSaputa },
            };
            let (trovata, scartata) = match trova(uso, &client, &elenco, &escluse) {
                Ok((trovata, scartata)) => (Ok(trovata), scartata),
                Err(e) => (Err(e), None),
            };
            let ritirate = pronte.into_iter().filter(|v| client.ritirata(&elenco, *v, &uso.chiavi)).collect();
            let propria = if propria && trovata.is_ok() { controlla_propria(uso, &client) } else { Propria::NonSaputa };
            Esito::Controllato { trovata, scartata, ritirate, propria }
        }
        Lavoro::Scarica(firmato) => {
            let m = firmato.manifest();
            let cartella = uso.cartelle.pronta(m.versione);
            let esito = uso.sorgente.client().and_then(|c| scarica(&c, &firmato, &cartella, &|p| spazio_libero(p)));
            Esito::Scaricato { versione: m.versione, note: m.note.clone(), esito }
        }
        Lavoro::Ritorno => Esito::Ritorno(prepara_ritorno(&uso.cartelle, &uso.dati, &uso.chiavi)),
    }
}

/// La versione `v` già scaricata, se è ancora quella firmata.
fn scaricata(uso: &Uso, v: Versione) -> Result<Firmato, ErroreAggiornamento> {
    let firmato = verifica_cartella(&uso.cartelle.pronta(v), &uso.chiavi)?;
    if firmato.manifest().versione == v { Ok(firmato) } else { Err(ErroreAggiornamento::NonValido) }
}

/// Le note della versione pronta `v`, se da questa copia ci si arriva. Chi rimette a mano una copia più
/// vecchia può trovarne una che non si installa da lì: `scambia` la rifiuterebbe dopo ogni «Esci».
fn note_della_pronta(uso: &Uso, v: Versione) -> Result<String, ErroreAggiornamento> {
    let firmato = scaricata(uso, v)?;
    ammessa(firmato.manifest(), uso.propria, &[]).map_err(|_| ErroreAggiornamento::NonValido)?;
    Ok(firmato.manifest().note.clone())
}

/// La versione a cui si può tornare: quella di `.precedente`, o quella di un ritorno già cominciato. Le
/// stesse due che `prepara_ritorno` riverificherà al clic.
fn precedente(uso: &Uso, ritorno: Option<Versione>) -> Option<Versione> {
    match verifica_cartella(&uso.cartelle.precedente(), &uso.chiavi) {
        Ok(firmato) => Some(firmato.manifest().versione),
        Err(_) => ritorno.filter(|v| scaricata(uso, *v).is_ok()),
    }
}

/// La versione da proporre e, se una più alta non era valida, quale: la si dice, se no sembrerebbe che
/// non ci fosse. Se una versione valida chiede di passare da un'altra (`minima`) si cerca da quella in giù; se
/// non si trova niente da installare resta lei, la più alta, da scaricare a mano.
fn trova(uso: &Uso, client: &Client, elenco: &Elenco, escluse: &[Versione]) -> Result<(Trovata, Option<Versione>), ErroreAggiornamento> {
    let mut scartata = None;
    // Quella da scaricare a mano, con la scartata sopra di lei; e da dove si riprende a cercare.
    let mut a_mano: Option<(Versione, Option<Versione>)> = None;
    let mut fino_a: Option<Versione> = None;
    let mut chiesti = 0;
    for v in elenco.dalla_piu_alta().into_iter().take_while(|v| *v > uso.propria) {
        if fino_a.is_some_and(|minima| v > minima) {
            continue;
        }
        if chiesti == PROVATI {
            break;
        }
        if escluse.contains(&v) {
            if a_mano.is_some() {
                break;
            }
            return Ok((Trovata::Saltata(v), scartata));
        }
        chiesti += 1;
        let firmato = match client.manifest(v, &uso.chiavi) {
            Ok(firmato) => firmato,
            // Un manifest o una firma oltre il tetto non sono di isola, e un 404 dice che nell'elenco c'è ma il
            // file no: GitHub ha risposto, e non va bene lei. Ogni altro errore di rete ferma la ricerca.
            Err(
                ErroreAggiornamento::Manifest(_)
                | ErroreAggiornamento::NonValido
                | ErroreAggiornamento::Rete(ErroreRete::TroppoGrande | ErroreRete::Servizio(404)),
            ) => {
                scartata = scartata.or(Some(v));
                continue;
            }
            Err(e) => return Err(e),
        };
        let trovata = match ammessa(firmato.manifest(), uso.propria, escluse) {
            // Dove non si può installare niente, cercare sotto non serve.
            Ok(()) | Err(NonAmmessa::TroppoVecchiaLaMia) if !scrivibile(uso.cartelle.app()) => {
                a_mano.get_or_insert((v, scartata));
                break;
            }
            Ok(()) => Trovata::Nuova(Box::new(firmato)),
            Err(NonAmmessa::TroppoVecchiaLaMia) => {
                a_mano.get_or_insert((v, scartata));
                fino_a = Some(firmato.manifest().minima);
                continue;
            }
            Err(NonAmmessa::Esclusa) => Trovata::Saltata(v),
            Err(NonAmmessa::Vecchia) => Trovata::Aggiornata,
        };
        return Ok((trovata, scartata));
    }
    Ok(match a_mano {
        Some((v, scartata)) => (Trovata::AMano(v), scartata),
        None => (scartata.map_or(Trovata::Aggiornata, Trovata::NonValida), None),
    })
}

/// Spec §5.5, 8. «Diversa» solo con un manifest autentico della propria versione e file che non sono i
/// suoi: se il rilascio non si trova, o un file non si legge, non si sa.
fn controlla_propria(uso: &Uso, client: &Client) -> Propria {
    let app = uso.cartelle.app();
    if verifica_cartella(app, &uso.chiavi).is_ok_and(|f| f.manifest().versione == uso.propria) {
        return Propria::Torna;
    }
    match client.manifest(uso.propria, &uso.chiavi).map(|firmato| completa_propria(app, &firmato)) {
        Ok(Ok(())) => Propria::Torna,
        Ok(Err(ErroreAggiornamento::NonValido)) => Propria::Diversa,
        Ok(Err(_)) | Err(_) => Propria::NonSaputa,
    }
}

/// Consegna l'esito di un lavoro una volta sola, comunque vada: se si butta senza consegnarlo (il thread
/// va in panico o non nasce) consegna quello di riserva. Senza, «Installa» resterebbe spento.
struct Consegna<F: FnOnce(Esito)>(Option<(F, Esito)>);

impl<F: FnOnce(Esito)> Consegna<F> {
    fn nuova(lavoro: &Lavoro, consegna: F) -> Consegna<F> {
        let riserva = match lavoro {
            Lavoro::Riverifica { pronta, .. } => {
                Esito::Riverificato { pronta: pronta.map(|v| (v, Err(ErroreAggiornamento::Disco))), precedente: None }
            }
            Lavoro::Controlla { .. } => {
                Esito::Controllato { trovata: Err(ErroreAggiornamento::Rete(ErroreRete::Rete)), scartata: None, ritirate: vec![], propria: Propria::NonSaputa }
            }
            Lavoro::Scarica(f) => {
                Esito::Scaricato { versione: f.manifest().versione, note: String::new(), esito: Err(ErroreAggiornamento::Disco) }
            }
            Lavoro::Ritorno => Esito::Ritorno(Err(ErroreScambio::File)),
        };
        Consegna(Some((consegna, riserva)))
    }

    #[cfg_attr(not(windows), allow(dead_code))] // la chiama il thread vero
    fn fatto(mut self, esito: Esito) {
        if let Some((consegna, _)) = self.0.take() {
            consegna(esito);
        }
    }
}

impl<F: FnOnce(Esito)> Drop for Consegna<F> {
    fn drop(&mut self) {
        if let Some((consegna, riserva)) = self.0.take() {
            consegna(riserva);
        }
    }
}

/// `AvviaLavoro` vero: un thread «aggiornamento» per lavoro, a bassa priorità anche per disco e memoria;
/// l'esito torna sul thread dell'interfaccia.
#[cfg(windows)]
pub fn avvia_lavoro(numero: u64, uso: Arc<Uso>, lavoro: Lavoro) {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    let consegna = Consegna::nuova(&lavoro, move |esito| {
        // Se il ciclo eventi è finito isola si sta chiudendo: nessuno riceve più nulla.
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(p) = super::ponte() {
                p.aggiornamento_arrivato(numero, esito);
            }
        });
    });
    // Se il thread non nasce si butta la chiusura, e con lei `consegna`.
    let _ = std::thread::Builder::new().name("aggiornamento".into()).spawn(move || {
        // SAFETY: la maniglia del thread corrente vale sempre. Se non riesce si lavora a priorità normale.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        consegna.fatto(esegui(&uso, lavoro));
    });
}

/// Che cosa dire di un errore di rete e fra quanto riprovare. «Non raggiungo GitHub» solo se è vero; e
/// presto solo se può passare da sé.
fn senza_risposta(e: ErroreAggiornamento) -> (Detto, i64) {
    match e {
        ErroreAggiornamento::Rete(ErroreRete::Rete) => (Detto::SenzaRete, RIPROVA),
        ErroreAggiornamento::Rete(ErroreRete::Servizio(500..)) => (Detto::Inattesa, RIPROVA),
        _ => (Detto::Inattesa, OGNI),
    }
}

/// «Ultimo controllo alle 14:02», «il 24/12 alle 14:02» se non è oggi.
fn ultimo_controllo(alle: Option<DateTime<Local>>, adesso: DateTime<Local>) -> String {
    let Some(alle) = alle else { return "Non ho ancora controllato.".into() };
    let ora = format!("alle {:02}:{:02}", alle.hour(), alle.minute());
    if alle.date_naive() == adesso.date_naive() {
        format!("Ultimo controllo {ora}")
    } else {
        format!("Ultimo controllo il {}/{} {ora}", alle.day(), alle.month())
    }
}

/// Titolo e dettaglio di un aggiornamento (o di un ritorno) che non è rimasto.
fn frase_non_riuscito(n: NonRiuscito, propria: Versione) -> (String, &'static str) {
    let dettaglio = match n.motivo {
        Motivo::NonPartita => "",
        Motivo::Verifica => "I file da installare non sono più quelli firmati.",
        Motivo::TroppoVecchia => "Da questa versione non ci si arriva: scaricala da GitHub.",
        Motivo::Registro => "Non riesco a scrivere lo stato dell'aggiornamento.",
        Motivo::File => "Non riesco a sostituire i file di isola.",
        Motivo::InSospeso => "Uno scambio di file di prima è rimasto aperto: riprovo al prossimo avvio.",
        Motivo::Incompleto => "Non tutti i file di prima sono tornati al loro posto.",
        Motivo::Sorvegliante => "Non riesco a controllare l'avvio della versione nuova.",
        Motivo::InCorso => "Un altro aggiornamento era già in corso.",
        Motivo::AlLavoro => "isola stava ancora lavorando su un file: la versione nuova resta pronta.",
    };
    let titolo = match (n.versione, n.motivo) {
        (Some(v), Motivo::NonPartita) if v > propria => format!("L'aggiornamento a {v} non è partito: sei tornato alla {propria}."),
        (Some(v), Motivo::NonPartita) => format!("Il ritorno alla {v} non è riuscito: sei ancora alla {propria}."),
        (Some(v), _) if v < propria => format!("Ritorno alla {v} non riuscito"),
        _ => NON_INSTALLATO.to_owned(),
    };
    (titolo, dettaglio)
}

impl Ponte {
    /// Questa copia si aggiorna. Il primo controllo parte dal giro dei servizi.
    pub fn aggiornamento_usa(&self, mezzi: Mezzi) {
        let a = &self.aggiornamento;
        a.ultimo_controllo.set(Stato::leggi(&mezzi.uso.dati).ultimo_controllo);
        *a.mezzi.borrow_mut() = Some(Rc::new(mezzi));
        a.blocco_visto.set(self.aggiornamento_blocco());
        self.aggiornamento_mostra();
    }

    /// Questa copia non si aggiorna: in Informazioni si legge `frase`.
    pub fn aggiornamento_inerte(&self, frase: &'static str) {
        self.aggiornamento.inerte.set(frase);
        self.aggiornamento_mostra();
    }

    fn aggiornamento_mezzi(&self) -> Option<Rc<Mezzi>> {
        self.aggiornamento.mezzi.borrow().clone()
    }

    /// Quello che si sa all'avvio su un aggiornamento che non è rimasto: si dice sempre.
    pub fn aggiornamento_non_riuscito(&self, n: Option<NonRiuscito>) {
        self.aggiornamento.da_avvio.set(n);
        if let Some(n) = n {
            self.aggiornamento_voce_fallito(n);
        }
    }

    fn aggiornamento_voce_fallito(&self, n: NonRiuscito) {
        let propria = self.aggiornamento_mezzi().map_or_else(aggiorna::propria, |m| m.uso.propria);
        let (titolo, dettaglio) = frase_non_riuscito(n, propria);
        self.aggiornamento_notizia(ID_AGGIORNAMENTO_FALLITO, titolo, dettaglio);
    }

    /// Una notizia nuova, non l'aggiornamento di quella che c'era: prima si toglie l'altra.
    fn aggiornamento_notizia(&self, id: &str, titolo: String, dettaglio: &str) {
        let tipo = if id == ID_AGGIORNAMENTO { TipoAvviso::AggiornamentoPronto } else { TipoAvviso::AggiornamentoFallito };
        self.togli_voce(id);
        self.metti_voce_tipo(voce_aggiornamento(id, titolo, dettaglio, Instant::now()), Some(tipo), true);
    }

    /// L'esito lasciato da un'isola che non lo poteva dire: una volta sola. Si guarda appena si può
    /// scrivere, a ogni controllo, e quando un'altra isola suona il campanello.
    pub fn aggiornamento_esito_lasciato(&self) {
        let a = &self.aggiornamento;
        let Some(m) = self.aggiornamento_mezzi() else { return };
        if !(m.scrivere)() || a.lavoro.get() == Some(InCorso::Ritorno) {
            return;
        }
        // Se ora non si può togliere resta lì, e resta anche quello che si sa dall'avvio.
        let Some(esito) = prendi_esito(&m.uso.dati) else { return };
        // Chi è stato riavviato lo sa già dagli argomenti, e l'ha detto: ma solo di quella versione.
        if a.da_avvio.get().is_some_and(|n| n.versione == Some(esito.versione)) {
            a.da_avvio.set(None);
            return;
        }
        // Se è proprio questa versione, alla fine è rimasta lei.
        if esito.versione != m.uso.propria {
            self.aggiornamento_voce_fallito(NonRiuscito { versione: Some(esito.versione), motivo: Motivo::da_parola(&esito.motivo) });
        }
    }

    /// Dal giro da 5 s dei servizi.
    #[cfg_attr(not(windows), allow(dead_code))] // la chiama solo `servizi`, su Windows
    pub fn aggiornamento_giro(&self) {
        self.aggiornamento_giro_alle(adesso_unix());
    }

    pub(crate) fn aggiornamento_giro_alle(&self, unix: i64) {
        let a = &self.aggiornamento;
        let Some(m) = self.aggiornamento_mezzi() else { return };
        // Più lontano di così solo se l'orologio del PC è tornato indietro.
        let prossimo = a.prossimo.get().map_or(unix + PRIMO, |p| p.min(unix + OGNI));
        a.prossimo.set(Some(prossimo));
        // Il blocco può finire anche col solo passare del tempo (`Mezzi::scrivere`).
        self.aggiornamento_segui();
        if !(m.scrivere)() || a.lavoro.get().is_some() {
            return;
        }
        self.aggiornamento_scrivi_rimasti(&m);
        if !a.cominciato.replace(true) {
            self.aggiornamento_comincia(&m);
        }
        if a.lavoro.get().is_none() && unix >= prossimo {
            self.aggiornamento_controlla(&m, false);
        }
    }

    /// Le cose da fare una volta: l'esito lasciato, e che cosa c'è già sul disco.
    fn aggiornamento_comincia(&self, m: &Mezzi) {
        self.aggiornamento_esito_lasciato();
        let stato = Stato::leggi(&m.uso.dati);
        let buona = |v: &Versione| *v > m.uso.propria && !stato.escluse.contains(v);
        if stato.pronta.is_some_and(|v| !buona(&v)) {
            self.aggiornamento_scrivi(m, |s| s.pronta = None);
        }
        let pronta = stato.pronta.filter(buona).filter(|_| self.aggiornamento.pronta.borrow().is_none());
        let indietro = m.uso.puo_installare && (stato.ritorno.is_some() || m.uso.cartelle.precedente().is_dir());
        if pronta.is_some() || indietro {
            self.aggiornamento_avvia(m, InCorso::Riverifica, Lavoro::Riverifica { pronta, ritorno: stato.ritorno });
        }
    }

    pub fn aggiornamento_controlla_ora(&self) {
        let Some(m) = self.aggiornamento_mezzi() else { return };
        if (m.scrivere)() && self.aggiornamento.lavoro.get().is_none() {
            self.aggiornamento_controlla(&m, true);
        }
    }

    /// «Riprova» su una versione non partita: esce dalle escluse solo lei, e il controllo che parte la
    /// tratta come una mai vista, con firma, impronte e prova. Se non parte ancora torna fra le escluse.
    pub fn aggiornamento_riprova(&self) {
        let a = &self.aggiornamento;
        let (Some(m), Detto::NonPartita(v)) = (self.aggiornamento_mezzi(), a.detto.get()) else { return };
        if !(m.scrivere)() || a.lavoro.get().is_some() || a.in_uscita.get() {
            return;
        }
        a.detto.set(Detto::Niente);
        self.aggiornamento_scrivi(&m, move |s| {
            s.escluse.retain(|e| *e != v);
            s.non_partite.retain(|e| *e != v);
        });
        self.aggiornamento_controlla(&m, true);
    }

    /// Lo stato sul disco, coi cambi che aspettano ancora il lucchetto.
    fn aggiornamento_stato(&self, m: &Mezzi) -> Stato {
        let mut stato = Stato::leggi(&m.uso.dati);
        self.aggiornamento.da_scrivere.borrow().iter().for_each(|cambia| cambia(&mut stato));
        stato
    }

    fn aggiornamento_controlla(&self, m: &Mezzi, a_mano: bool) {
        self.aggiornamento.a_mano.set(a_mano);
        let stato = self.aggiornamento_stato(m);
        let pronta = self.aggiornamento_versione(Cosa::Installa);
        let mut pronte: Vec<Versione> = [pronta, stato.pronta, stato.al_prossimo_avvio].into_iter().flatten().collect();
        pronte.sort_unstable();
        pronte.dedup();
        let propria = m.uso.puo_installare && !self.aggiornamento.diversa.get() && stato.propria_verificata != Some(m.uso.propria);
        self.aggiornamento_avvia(m, InCorso::Controllo, Lavoro::Controlla { escluse: stato.escluse, pronte, propria });
    }

    /// Da quando isola si chiude per installare nessun lavoro parte più: `main` sta per scambiare i file.
    fn aggiornamento_avvia(&self, m: &Mezzi, che_cosa: InCorso, lavoro: Lavoro) {
        let a = &self.aggiornamento;
        if a.in_uscita.get() {
            return;
        }
        a.numero.set(a.numero.get() + 1);
        a.lavoro.set(Some(che_cosa));
        (m.avvia)(a.numero.get(), m.uso.clone(), lavoro);
        self.aggiornamento_mostra();
    }

    /// Cambia `aggiornamento.json`, se si può: subito, o appena il lucchetto è libero. Se il disco non
    /// scrive il cambio vale solo per questa sessione.
    fn aggiornamento_scrivi(&self, m: &Mezzi, cambia: impl Fn(&mut Stato) + 'static) {
        if (m.scrivere)() {
            self.aggiornamento.da_scrivere.borrow_mut().push(Box::new(cambia));
            self.aggiornamento_scrivi_rimasti(m);
        }
    }

    /// I cambi in attesa, tutti insieme e nell'ordine in cui sono nati; poi i file delle versioni ritirate.
    fn aggiornamento_scrivi_rimasti(&self, m: &Mezzi) {
        let a = &self.aggiornamento;
        let cambi = a.da_scrivere.take();
        if !cambi.is_empty() {
            match Stato::aggiorna_da_solo(&m.uso.dati, |s| cambi.iter().for_each(|cambia| cambia(s))) {
                Ok(()) => {}
                Err(NonScritto::Occupato) => {
                    *a.da_scrivere.borrow_mut() = cambi;
                    return;
                }
                Err(NonScritto::Disco) => eprintln!("aggiornamento: stato non scritto"),
            }
        }
        // Non mentre se ne scarica una: potrebbe essere la stessa, tornata.
        if a.lavoro.get().is_none() {
            for v in a.da_togliere.take() {
                togli_pronta(&m.uso.cartelle, &m.uso.dati, v);
            }
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))] // la chiama il thread vero
    pub(crate) fn aggiornamento_arrivato(&self, numero: u64, esito: Esito) {
        self.aggiornamento_arrivato_alle(numero, esito, adesso_unix());
    }

    fn aggiornamento_arrivato_alle(&self, numero: u64, esito: Esito, unix: i64) {
        let a = &self.aggiornamento;
        let Some(m) = self.aggiornamento_mezzi() else { return };
        if numero != a.numero.get() || a.lavoro.take().is_none() {
            return;
        }
        match esito {
            Esito::Riverificato { pronta, precedente } => {
                a.precedente.set(precedente);
                match pronta {
                    Some((v, Ok(note))) => self.aggiornamento_pronta(v, note),
                    // Può tornare a leggersi: si riprova al prossimo avvio.
                    None | Some((_, Err(ErroreAggiornamento::Disco))) => {}
                    Some((v, Err(_))) => self.aggiornamento_scrivi(&m, move |s| s.pronta = s.pronta.filter(|p| *p != v)),
                }
            }
            Esito::Controllato { trovata, scartata, ritirate, propria } => {
                for v in ritirate {
                    self.aggiornamento_ritirata(&m, v);
                }
                a.piu_alta_scartata.set(scartata);
                self.aggiornamento_controllato(&m, trovata, propria, unix)
            }
            Esito::Scaricato { versione, esito: Ok(()), note } => {
                a.rimandata.set(None);
                self.aggiornamento_scrivi(&m, move |s| s.pronta = Some(versione));
                self.aggiornamento_pronta(versione, note);
            }
            Esito::Scaricato { versione, esito: Err(e), .. } => self.aggiornamento_non_scaricato(&m, versione, e, unix),
            Esito::Ritorno(Ok(v)) => {
                a.precedente.set(Some(v));
                // Nel frattempo può essere arrivato un permesso: allora si richiede.
                if self.aggiornamento_blocco().is_none() {
                    if self.claude_attese.borrow().is_empty() || a.risposte_dette.get() {
                        self.aggiornamento_riavvia(&m, v);
                    } else {
                        // O una risposta aperta, di cui la conferma non parlava: si riapre, e ora lo dice.
                        a.conferma.set(Some(Cosa::Torna));
                    }
                }
            }
            Esito::Ritorno(Err(e)) => {
                eprintln!("aggiornamento: ritorno non riuscito: {e}");
                self.aggiornamento_voce_fallito(NonRiuscito { versione: a.precedente.take(), motivo: e.into() });
                // Si può ancora tornare? Lo dicono i file.
                let ritorno = Stato::leggi(&m.uso.dati).ritorno;
                self.aggiornamento_avvia(&m, InCorso::Riverifica, Lavoro::Riverifica { pronta: None, ritorno });
            }
        }
        self.aggiornamento_segui();
        self.aggiornamento_mostra();
    }

    fn aggiornamento_controllato(&self, m: &Mezzi, trovata: Result<Trovata, ErroreAggiornamento>, propria: Propria, unix: i64) {
        let a = &self.aggiornamento;
        self.aggiornamento_esito_lasciato();
        let trovata = match trovata {
            Ok(trovata) => trovata,
            Err(e) => {
                eprintln!("aggiornamento: {e}");
                let (detto, fra) = senza_risposta(e);
                a.detto.set(detto);
                a.prossimo.set(Some(unix + fra));
                return;
            }
        };
        a.prossimo.set(Some(unix + OGNI));
        a.ultimo_controllo.set(Some(unix));
        let torna = (propria == Propria::Torna).then_some(m.uso.propria);
        self.aggiornamento_scrivi(m, move |s| {
            s.ultimo_controllo = Some(unix);
            s.propria_verificata = torna.or(s.propria_verificata);
        });
        // Con un aggiornamento non riuscito ancora da leggere si aspetta: le due voci hanno lo stesso
        // posto. Lo si richiede al controllo dopo.
        if propria == Propria::Diversa && !self.attese.borrow().contiene(ID_AGGIORNAMENTO_FALLITO) {
            let mia = m.uso.propria;
            a.diversa.set(true);
            // Una volta per versione installata, anche dopo un riavvio.
            if Stato::leggi(&m.uso.dati).diversa_detta != Some(mia) {
                self.aggiornamento_scrivi(m, move |s| s.diversa_detta = Some(mia));
                self.aggiornamento_notizia(ID_AGGIORNAMENTO_FALLITO, format!("Questa copia di isola non corrisponde al rilascio {mia}"), "");
            }
        }
        // Con una da scaricare la voce sarà la sua.
        if let (Some(v), false) = (a.piu_alta_scartata.get(), matches!(trovata, Trovata::Nuova(_))) {
            self.aggiornamento_voce_scartata(m, v);
        }
        a.detto.set(match trovata {
            Trovata::Aggiornata => Detto::Aggiornata,
            Trovata::AMano(v) => Detto::AMano(v),
            Trovata::Saltata(v) if self.aggiornamento_stato(m).non_partite.contains(&v) => Detto::NonPartita(v),
            Trovata::Saltata(v) => Detto::Saltata(v),
            Trovata::NonValida(v) => {
                self.aggiornamento_voce_scartata(m, v);
                Detto::NonValida(v)
            }
            Trovata::Nuova(firmato) => {
                let v = firmato.manifest().versione;
                // Una pronta più nuova resta: è verificata, anche se il suo rilascio ora non vale più.
                let gia_pronta = a.pronta.borrow().as_ref().is_some_and(|(p, _)| *p >= v);
                // Un'ora passata negativa: l'orologio del PC è tornato indietro, e l'attesa non conta più.
                let aspetta = |r: &Rimandata| r.versione == v && !a.a_mano.get() && (0..r.attesa).contains(&(unix - r.da));
                match a.rimandata.get().filter(aspetta) {
                    _ if gia_pronta => Detto::Niente,
                    Some(r) => r.detto,
                    None => {
                        self.aggiornamento_avvia(m, InCorso::Scarico(v), Lavoro::Scarica(firmato));
                        Detto::Niente
                    }
                }
            }
        });
    }

    /// GitHub non pubblica più `v`, già scaricata: non si propone e non si installa, nemmeno al prossimo
    /// avvio, e i suoi file se ne vanno. Se torna è di nuovo una notizia.
    fn aggiornamento_ritirata(&self, m: &Mezzi, v: Versione) {
        let a = &self.aggiornamento;
        if self.aggiornamento_versione(Cosa::Installa) == Some(v) {
            a.pronta.take();
            if a.conferma.get() == Some(Cosa::Installa) {
                a.conferma.set(None);
            }
            if a.voce_di.take().is_some() {
                self.togli_voce(ID_AGGIORNAMENTO);
            }
        }
        a.da_togliere.borrow_mut().push(v);
        self.aggiornamento_scrivi(m, move |s| {
            s.pronta = s.pronta.filter(|p| *p != v);
            s.al_prossimo_avvio = s.al_prossimo_avvio.filter(|p| *p != v);
        });
    }

    fn aggiornamento_non_scaricato(&self, m: &Mezzi, v: Versione, e: ErroreAggiornamento, unix: i64) {
        eprintln!("aggiornamento: {e}");
        let a = &self.aggiornamento;
        let (detto, fra) = match e {
            ErroreAggiornamento::Rete(_) => senza_risposta(e),
            ErroreAggiornamento::Spazio => (Detto::SenzaSpazio(v), OGNI),
            ErroreAggiornamento::Disco => (Detto::NonScritta(v), OGNI),
            ErroreAggiornamento::Manifest(_) | ErroreAggiornamento::NonValido => {
                self.aggiornamento_voce_scartata(m, v);
                (Detto::NonValida(v), OGNI)
            }
        };
        a.detto.set(detto);
        let attesa = match a.rimandata.get().filter(|r| r.versione == v) {
            None => fra,
            Some(r) if a.a_mano.get() => r.attesa,
            Some(r) => (r.attesa * 2).clamp(fra, RIMANDO_MASSIMO),
        };
        // Al controllo dopo GitHub avrà risposto: non si potrà più dire che non si raggiunge.
        let detto = if matches!(e, ErroreAggiornamento::Rete(_)) { Detto::NonScaricata(v) } else { detto };
        a.rimandata.set(Some(Rimandata { versione: v, da: unix, attesa, detto }));
        a.prossimo.set(Some(unix + attesa.min(OGNI)));
    }

    /// Scartata: la pagina lo dice sempre, la voce una volta per versione (D16). Con un'altra versione
    /// pronta la voce resta la sua, e questa la si dirà se non ce n'è più una.
    fn aggiornamento_voce_scartata(&self, m: &Mezzi, v: Versione) {
        let a = &self.aggiornamento;
        let gia_detta = a.scartata.get() == Some(v) || Stato::leggi(&m.uso.dati).scartata == Some(v);
        if gia_detta || a.pronta.borrow().is_some() {
            return;
        }
        a.scartata.set(Some(v));
        self.aggiornamento_scrivi(m, move |s| s.scartata = Some(v));
        self.aggiornamento_notizia(ID_AGGIORNAMENTO, SCARTATO.into(), "Riprovo al prossimo controllo.");
    }

    /// Scaricata e verificata: la voce, una volta sola per versione.
    fn aggiornamento_pronta(&self, v: Versione, note: String) {
        let a = &self.aggiornamento;
        *a.pronta.borrow_mut() = Some((v, note));
        a.detto.set(Detto::Niente);
        if a.voce_di.replace(Some(v)) != Some(v) {
            self.togli_voce(ID_AGGIORNAMENTO);
            let voce = voce_aggiornamento_pronto(&v.to_string(), self.aggiornamento_installabile(), Instant::now());
            self.metti_voce_tipo(voce, Some(TipoAvviso::AggiornamentoPronto), true);
        }
    }

    /// Perché ora isola non si può riavviare con un'altra versione. Si guarda a ogni disegno, e di nuovo
    /// al clic.
    fn aggiornamento_blocco(&self) -> Option<Blocco> {
        let a = &self.aggiornamento;
        let m = self.aggiornamento_mezzi()?;
        if !m.uso.puo_installare {
            Some(Blocco::InProva)
        } else if a.in_uscita.get() {
            Some(Blocco::InUscita)
        } else if self.casa.impostazioni_non_lette() {
            Some(Blocco::NonLette)
        } else if !(m.scrivere)() {
            Some(Blocco::NonOra)
        } else if !self.claude_permessi.borrow().is_empty() {
            Some(Blocco::Permesso)
        } else if self.disco_da_finire() {
            Some(Blocco::Disco)
        } else {
            a.lavoro.get().map(|_| Blocco::Lavoro)
        }
    }

    fn disco_da_finire(&self) -> bool {
        #[cfg(windows)]
        return self.disco_occupato();
        #[cfg(not(windows))]
        false
    }

    /// Se la voce ha «Installa». Un lavoro in corso dura poco: il clic, se serve, porta alla pagina.
    fn aggiornamento_installabile(&self) -> bool {
        matches!(self.aggiornamento_blocco(), None | Some(Blocco::Lavoro))
    }

    fn aggiornamento_versione(&self, cosa: Cosa) -> Option<Versione> {
        match cosa {
            Cosa::Installa => self.aggiornamento.pronta.borrow().as_ref().map(|(v, _)| *v),
            Cosa::Torna => self.aggiornamento.precedente.get(),
        }
    }

    /// Il clic: parte solo se in questo momento si può. Vero se è partito.
    fn aggiornamento_chiedi(&self, cosa: Cosa, confermato: bool) -> bool {
        let a = &self.aggiornamento;
        let (Some(m), Some(v)) = (self.aggiornamento_mezzi(), self.aggiornamento_versione(cosa)) else { return false };
        match self.aggiornamento_blocco() {
            None => {}
            Some(Blocco::NonLette) => {
                self.impostazioni_non_lette();
                return false;
            }
            Some(_) => return false,
        }
        if !confermato && (cosa == Cosa::Torna || !self.claude_attese.borrow().is_empty()) {
            a.conferma.set(Some(cosa));
            self.aggiornamento_mostra();
            return false;
        }
        a.conferma.set(None);
        a.risposte_dette.set(!self.claude_attese.borrow().is_empty());
        match cosa {
            Cosa::Installa => self.aggiornamento_riavvia(&m, v),
            Cosa::Torna => self.aggiornamento_avvia(&m, InCorso::Ritorno, Lavoro::Ritorno),
        }
        true
    }

    /// Isola si chiude e `main` installa `v`.
    fn aggiornamento_riavvia(&self, m: &Mezzi, v: Versione) {
        self.aggiornamento.in_uscita.set(true);
        aggiorna::chiedi_installazione(v);
        (m.chiudi)();
        self.aggiornamento_mostra();
    }

    /// «Installa»: parte, o apre la conferma se ci sono risposte aperte (D15).
    pub fn aggiornamento_installa(&self) {
        self.aggiornamento_chiedi(Cosa::Installa, false);
    }

    /// «Torna alla …»: apre sempre la conferma.
    pub fn aggiornamento_torna_indietro(&self) {
        self.aggiornamento_chiedi(Cosa::Torna, false);
    }

    /// Il pulsante della conferma aperta.
    pub fn aggiornamento_conferma(&self) {
        if let Some(cosa) = self.aggiornamento.conferma.get() {
            self.aggiornamento_chiedi(cosa, true);
        }
    }

    pub fn aggiornamento_annulla(&self) {
        if self.aggiornamento.conferma.take().is_some() {
            self.aggiornamento_mostra();
        }
    }

    /// «Esci» con una versione pronta: la lascia per il prossimo avvio (spec §5.5, 5). `pronta` resta
    /// scritta accanto al segnaposto: la pulizia dell'avvio tiene solo i suoi file.
    pub fn aggiornamento_all_uscita(&self) {
        let a = &self.aggiornamento;
        let Some(m) = self.aggiornamento_mezzi() else { return };
        if a.lavoro.get() == Some(InCorso::Ritorno) {
            return;
        }
        // Prima quello che aspettava il lucchetto: un altro giro non ci sarà.
        if (m.scrivere)() {
            self.aggiornamento_scrivi_rimasti(&m);
        }
        let Some(v) = self.aggiornamento_versione(Cosa::Installa) else { return };
        if !m.uso.puo_installare || self.casa.impostazioni_non_lette() || a.in_uscita.get() {
            return;
        }
        self.aggiornamento_scrivi(&m, move |s| {
            if s.pronta == Some(v) && !s.escluse.contains(&v) {
                s.al_prossimo_avvio = Some(v);
            }
        });
    }

    /// Un pulsante delle voci dell'aggiornamento.
    pub(crate) fn aggiornamento_azione_voce(&self, voce: &str, pulsante: &str) {
        match pulsante {
            // Se non parte, il perché (o la conferma) è nella pagina.
            PULSANTE_INSTALLA if self.aggiornamento_chiedi(Cosa::Installa, false) => {}
            PULSANTE_INSTALLA | PULSANTE_NOTE => {
                // Se la pagina ora non ha «Installa» nessuno prenderebbe il fuoco, e lo farebbe il
                // pulsante comparendo più tardi.
                let campo = if self.aggiornamento_mostrata().is_some() { PUNTO_AGGIORNAMENTO.campo } else { "" };
                apri_al_punto(Punto { campo, ..PUNTO_AGGIORNAMENTO }, || self.chiedi_impostazioni());
            }
            _ => self.togli_voce(voce),
        }
    }

    /// Dopo ogni cambio delle voci: un permesso arrivato o risolto spegne o riaccende «Installa».
    pub(crate) fn aggiornamento_segui(&self) {
        let a = &self.aggiornamento;
        if a.mezzi.borrow().is_none() {
            return;
        }
        let blocco = self.aggiornamento_blocco();
        if a.blocco_visto.replace(blocco) == blocco && a.conferma.get().is_none() {
            return;
        }
        let voce = self.attese.borrow().voce(ID_AGGIORNAMENTO).filter(|v| v.pulsanti.iter().any(|b| b.id == PULSANTE_NOTE)).cloned();
        if let (Some(voce), Some(v)) = (voce, a.voce_di.get()) {
            let nuova = voce_aggiornamento_pronto(&v.to_string(), self.aggiornamento_installabile(), voce.creata);
            if nuova.pulsanti != voce.pulsanti {
                self.metti_voce_tipo(nuova, Some(TipoAvviso::AggiornamentoPronto), false);
            }
        }
        self.aggiornamento_mostra();
    }

    pub(crate) fn collega_informazioni(&self, f: &FinestraImpostazioni) {
        fn col_ponte(f: impl Fn(&Ponte) + 'static) -> impl Fn() + 'static {
            move || {
                if let Some(p) = super::ponte() {
                    f(&p);
                }
            }
        }
        self.riempi_informazioni(f);
        f.on_aggiornamento_controlla(col_ponte(Ponte::aggiornamento_controlla_ora));
        f.on_aggiornamento_riprova(col_ponte(Ponte::aggiornamento_riprova));
        f.on_aggiornamento_installa(col_ponte(Ponte::aggiornamento_installa));
        f.on_aggiornamento_torna(col_ponte(Ponte::aggiornamento_torna_indietro));
        f.on_aggiornamento_conferma(col_ponte(Ponte::aggiornamento_conferma));
        f.on_aggiornamento_annulla(col_ponte(Ponte::aggiornamento_annulla));
    }

    /// La sezione «Aggiornamenti» della finestra aperta, se c'è.
    fn aggiornamento_mostra(&self) {
        let finestra = self.finestra.borrow().upgrade();
        if let Some(f) = finestra {
            self.riempi_informazioni(&f);
        }
    }

    pub(crate) fn riempi_informazioni(&self, f: &FinestraImpostazioni) {
        super::scrivi_se_cambia(f.get_aggiornamento(), self.aggiornamento_ui(Local::now()), |ui| f.set_aggiornamento(ui));
    }

    /// La versione pronta, con le sue note, come la mostra la pagina: mentre se ne scarica una più nuova
    /// quella aspetta, e «Installa» non c'è.
    fn aggiornamento_mostrata(&self) -> Option<(Versione, String)> {
        let a = &self.aggiornamento;
        a.pronta.borrow().clone().filter(|_| !matches!(a.lavoro.get(), Some(InCorso::Scarico(_))))
    }

    fn aggiornamento_ui(&self, adesso: DateTime<Local>) -> AggiornamentoUi {
        let a = &self.aggiornamento;
        let Some(m) = self.aggiornamento_mezzi() else {
            return AggiornamentoUi { inerte: a.inerte.get().into(), ..Default::default() };
        };
        let (blocco, lavoro, detto) = (self.aggiornamento_blocco(), a.lavoro.get(), a.detto.get());
        let scrivere = (m.scrivere)();
        let pronta = self.aggiornamento_mostrata();
        let precedente = a.precedente.get();
        let riga = match (lavoro, &pronta, detto) {
            (Some(InCorso::Scarico(v)), ..) => format!("Scarico la {v}…"),
            (Some(InCorso::Ritorno), ..) => "Preparo il ritorno…".into(),
            (_, Some((v, _)), _) => format!("{v} è pronta"),
            (_, _, Detto::Aggiornata) => "isola è aggiornata.".into(),
            (_, _, Detto::AMano(v)) => format!("C'è la versione {v}: scaricala da GitHub."),
            (_, _, Detto::Saltata(v)) => format!("La {v} è stata saltata: aspetto la prossima."),
            (_, _, Detto::NonPartita(v)) => format!("La {v} non è partita: aspetto la prossima."),
            _ => String::new(),
        };
        let non_valida = match detto {
            Detto::NonValida(v) => Some(v),
            _ => a.piu_alta_scartata.get(),
        };
        let non_valida = match non_valida {
            None => String::new(),
            // Quella scaricata resta buona: i suoi file sono firmati, e `installa` li riverifica.
            Some(v) if pronta.as_ref().is_some_and(|(p, _)| *p == v) => {
                format!("Su GitHub il rilascio {v} non è più valido. Quella già scaricata è verificata.")
            }
            // Accanto a un'altra versione si deve capire che non è lei.
            Some(v) if !riga.is_empty() => format!("Aggiornamento a {v} non valido: scartato."),
            Some(_) => format!("{SCARTATO}."),
        };
        let avviso = match (blocco, detto) {
            _ if !scrivere => APPENA_AGGIORNATA.into(),
            (Some(Blocco::InProva), _) if pronta.is_some() => NON_IN_PROVA.into(),
            (Some(Blocco::NonLette), _) if pronta.is_some() || precedente.is_some() => NON_LETTE.into(),
            (Some(Blocco::Permesso), _) if pronta.is_none() && precedente.is_some() => {
                "Claude aspetta un permesso: per ora non si torna indietro.".into()
            }
            (Some(Blocco::Disco), _) if pronta.is_some() || precedente.is_some() => format!("{DISCO_ASPETTA}."),
            (_, Detto::SenzaRete) => SENZA_RETE.into(),
            (_, Detto::Inattesa) => INATTESA.into(),
            (_, Detto::SenzaSpazio(v)) => format!("Sul disco non c'è spazio per la {v}. Riprovo più tardi."),
            (_, Detto::NonScaricata(v)) => format!("Non riesco a scaricare la {v}. Riprovo più tardi."),
            (_, Detto::NonScritta(v)) => format!("Non riesco a salvare i file della {v}. Riprovo più tardi."),
            _ => non_valida,
        };
        let aspetta = blocco == Some(Blocco::Permesso);
        let installa = if aspetta { CLAUDE_ASPETTA } else { "Installa" };
        let conferma = a.conferma.get().and_then(|cosa| Some((cosa, self.aggiornamento_versione(cosa)?)));
        let risposte = !self.claude_attese.borrow().is_empty();
        let (domanda, fai) = match conferma {
            None => (String::new(), String::new()),
            // Le risposte possono essersi chiuse mentre la conferma era aperta.
            Some((Cosa::Installa, v)) if !risposte => (format!("isola si riavvia con la {v}."), "Installa".into()),
            Some((Cosa::Installa, _)) => (RISPOSTE_APERTE.into(), "Installa lo stesso".into()),
            Some((Cosa::Torna, v)) => {
                let mut domanda = format!("isola si riavvia con la {v}.");
                for frase in [(v < m.uso.propria).then_some(SI_PERDE), risposte.then_some(RISPOSTE_APERTE)].into_iter().flatten() {
                    domanda = format!("{domanda} {frase}");
                }
                (domanda, format!("Torna alla {v}"))
            }
        };
        let ultimo = match lavoro {
            Some(InCorso::Controllo) => "Controllo…".into(),
            _ => {
                let alle = a.ultimo_controllo.get().and_then(|u| DateTime::from_timestamp(u, 0));
                ultimo_controllo(alle.map(|u| u.with_timezone(&Local)), adesso)
            }
        };
        AggiornamentoUi {
            inerte: "".into(),
            riga: riga.into(),
            riprova: pronta.is_none() && matches!((lavoro, detto), (None | Some(InCorso::Controllo | InCorso::Riverifica), Detto::NonPartita(_))),
            installa: if pronta.is_some() { installa } else { "" }.into(),
            installa_inerte: blocco.is_some(),
            note: pronta.map(|(_, note)| note).unwrap_or_default().into(),
            avviso: avviso.into(),
            ultimo: ultimo.into(),
            controlla_inerte: !scrivere || lavoro.is_some() || a.in_uscita.get(),
            precedente: precedente.map(|v| v.to_string()).unwrap_or_default().into(),
            torna_inerte: blocco.is_some(),
            conferma_fai: if aspetta && !domanda.is_empty() { CLAUDE_ASPETTA.into() } else { fai.into() },
            conferma_inerte: blocco.is_some() && !domanda.is_empty(),
            conferma: domanda.into(),
            conferma_torna: matches!(conferma, Some((Cosa::Torna, _))),
        }
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::attenzione::{Livello, PULSANTE_ARCHIVIA};
    use crate::finestra_impostazioni::punto_in_attesa;
    use crate::ponte::test::{ponte_di_prova, ponte_su, Spegni};
    use aggiornamento::prova::{firma, pubblica, Rilascio, SEME};
    use aggiornamento::server_finto::{Risposta, ServerFinto};
    use aggiornamento::{verifica, FILE, FIRMA, MANIFEST};
    use claude_hook::evento::{EventoHook, TipoEvento};
    use claude_hook::messaggio::RispostaUtente;
    use claude_hook::tubo::Decisione;
    use std::sync::mpsc::{channel, Receiver};

    const T: i64 = 1_798_000_000;
    const ORA: i64 = 3600;

    fn v(s: &str) -> Versione {
        Versione::leggi(s).unwrap()
    }

    fn firmato(versione: &str) -> Box<Firmato> {
        let r = Rilascio::nuovo(versione);
        Box::new(verifica(&r.manifest, std::str::from_utf8(&r.firma).unwrap(), &[pubblica(&SEME)]).unwrap())
    }

    /// Un ponte che si aggiorna: propria 3.0.2, cartelle temporanee, nessun thread e nessuna rete. I
    /// lavori partiti si leggono con `partito`.
    pub(crate) struct Banco {
        pub p: Rc<Ponte>,
        pub uso: Arc<Uso>,
        partiti: Rc<RefCell<Vec<(u64, Lavoro)>>>,
        scrivere: Rc<Cell<bool>>,
        chiusure: Rc<Cell<u32>>,
        _pillola: crate::Pillola,
        _spegni: Spegni,
        _cartella: tempfile::TempDir,
        _base: tempfile::TempDir,
    }

    impl Banco {
        pub(crate) fn nuovo() -> Banco {
            Banco::con(true, |_| {})
        }

        /// `prima`: che cosa c'è sul disco quando isola parte.
        fn con(puo_installare: bool, prima: impl FnOnce(&Uso)) -> Banco {
            let (spegni, p, pillola, cartella) = ponte_di_prova();
            Banco::sopra(spegni, p, pillola, cartella, puo_installare, prima)
        }

        fn sopra(spegni: Spegni, p: Rc<Ponte>, pillola: crate::Pillola, cartella: tempfile::TempDir, puo_installare: bool, prima: impl FnOnce(&Uso)) -> Banco {
            let _ = aggiorna::richiesta();
            let _ = punto_in_attesa();
            let base = tempfile::tempdir().unwrap();
            let app = base.path().join("isola");
            std::fs::create_dir_all(&app).unwrap();
            let uso = Arc::new(Uso {
                cartelle: Cartelle::nuova(app),
                dati: base.path().join("dati"),
                chiavi: vec![pubblica(&SEME)],
                propria: v("3.0.2"),
                sorgente: Sorgente::Finto("http://127.0.0.1:9".into()),
                puo_installare,
            });
            prima(&uso);
            let b = Banco {
                p,
                uso,
                partiti: Rc::default(),
                scrivere: Rc::new(Cell::new(true)),
                chiusure: Rc::default(),
                _pillola: pillola,
                _spegni: spegni,
                _cartella: cartella,
                _base: base,
            };
            let (partiti, scrivere, chiusure) = (b.partiti.clone(), b.scrivere.clone(), b.chiusure.clone());
            b.p.su_apri_impostazioni(|| {});
            b.p.aggiornamento_usa(Mezzi {
                uso: b.uso.clone(),
                scrivere: Box::new(move || scrivere.get()),
                avvia: Box::new(move |n, _, l| partiti.borrow_mut().push((n, l))),
                chiudi: Box::new(move || chiusure.set(chiusure.get() + 1)),
            });
            b
        }

        fn giro(&self, unix: i64) {
            self.p.aggiornamento_giro_alle(unix);
        }

        fn partito(&self) -> Option<(u64, Lavoro)> {
            let mut partiti = self.partiti.borrow_mut();
            assert!(partiti.len() < 2, "due lavori insieme");
            partiti.pop()
        }

        fn arriva(&self, numero: u64, esito: Esito, unix: i64) {
            self.p.aggiornamento_arrivato_alle(numero, esito, unix);
        }

        /// Il controllo partito trova `trovata`.
        fn controllato(&self, trovata: Result<Trovata, ErroreAggiornamento>, unix: i64) {
            self.controllato_dopo_una_scartata(trovata, None, unix);
        }

        /// Come `controllato`, con una più alta non valida.
        fn controllato_dopo_una_scartata(&self, trovata: Result<Trovata, ErroreAggiornamento>, scartata: Option<&str>, unix: i64) {
            let Some((n, Lavoro::Controlla { .. })) = self.partito() else { panic!("nessun controllo") };
            self.arriva(n, Esito::Controllato { trovata, scartata: scartata.map(v), ritirate: vec![], propria: Propria::NonSaputa }, unix);
        }

        /// Al primo controllo trova e scarica `versione`.
        pub(crate) fn pronta(&self, versione: &str) {
            self.p.aggiornamento_controlla_ora();
            self.controllato(Ok(Trovata::Nuova(firmato(versione))), T);
            let Some((n, Lavoro::Scarica(f))) = self.partito() else { panic!("non scarica") };
            assert_eq!(f.manifest().versione, v(versione));
            self.arriva(n, Esito::Scaricato { versione: v(versione), note: "Prova.".into(), esito: Ok(()) }, T);
        }

        /// Il controllo partito trova `trovata`, e che le versioni `ritirate` non ci sono più.
        fn ritirate(&self, ritirate: &[&str], trovata: Result<Trovata, ErroreAggiornamento>, unix: i64) {
            let Some((n, Lavoro::Controlla { pronte, .. })) = self.partito() else { panic!("nessun controllo") };
            let ritirate: Vec<Versione> = ritirate.iter().map(|r| v(r)).collect();
            assert!(ritirate.iter().all(|r| pronte.contains(r)), "non l'ha chiesto");
            self.arriva(n, Esito::Controllato { trovata, scartata: None, ritirate, propria: Propria::NonSaputa }, unix);
        }

        /// Il lucchetto dello scambio, preso da un altro.
        fn lucchetto_altrui(&self) -> std::fs::File {
            std::fs::create_dir_all(&self.uso.dati).unwrap();
            let file = std::fs::File::create(self.uso.dati.join("aggiornamento.lock")).unwrap();
            file.try_lock().unwrap();
            file
        }

        pub(crate) fn stato(&self) -> Stato {
            Stato::leggi(&self.uso.dati)
        }

        pub(crate) fn voce(&self, id: &str) -> Option<(String, Vec<String>)> {
            self.p.attese.borrow().voce(id).map(|v| (v.titolo.clone(), v.pulsanti.iter().map(|b| b.testo.clone()).collect()))
        }

        pub(crate) fn ui(&self) -> AggiornamentoUi {
            let f = FinestraImpostazioni::new().unwrap();
            self.p.riempi_informazioni(&f);
            f.get_aggiornamento()
        }

        /// Un permesso di Claude in attesa: chi lo chiede aspetta su quello che torna.
        pub(crate) fn permesso(&self, id: u64) -> Receiver<Decisione> {
            let (tx, rx) = channel();
            let e = EventoHook {
                sessione: "s".into(),
                tipo: TipoEvento::PermissionRequest,
                cartella: "progetto".into(),
                strumento: Some("PowerShell".into()),
                notifica: None,
                errore: None,
                riassunto: Some("npm test".into()),
            };
            self.p.claude_permesso(id, e, Some(tx), id, Instant::now());
            rx
        }

        pub(crate) fn risposta_aperta(&self) -> Receiver<RispostaUtente> {
            let (tx, rx) = channel();
            self.p.claude_apri_attesa("s".into(), 1, tx, 1, false);
            rx
        }

        /// La versione chiesta a `main`, col ciclo eventi fermato una volta.
        fn chiesta(&self) -> Option<Versione> {
            let chiesta = aggiorna::richiesta();
            assert_eq!(self.chiusure.take(), u32::from(chiesta.is_some()));
            chiesta
        }
    }

    fn metti(cartella: &Path, r: &Rilascio) {
        std::fs::create_dir_all(cartella).unwrap();
        for (nome, byte) in FILE.iter().zip(&r.file).chain([(&MANIFEST, &r.manifest), (&FIRMA, &r.firma)]) {
            std::fs::write(cartella.join(nome), byte).unwrap();
        }
    }

    // ─── Se questa copia si aggiorna ─────────────────────────────────────────

    #[test]
    fn inerte_senza_chiavi() {
        assert_eq!(uso(Err(Inerte::SenzaChiavi), None, None).err(), Some("Gli aggiornamenti automatici non sono ancora attivi."));
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.aggiornamento_inerte(NON_ATTIVI);
        for unix in [T, T + 60, T + 5 * ORA] {
            p.aggiornamento_giro_alle(unix);
        }
        p.aggiornamento_controlla_ora();
        p.aggiornamento_installa();
        p.aggiornamento_torna_indietro();
        p.aggiornamento_conferma();
        p.aggiornamento_all_uscita();
        let f = FinestraImpostazioni::new().unwrap();
        p.riempi_informazioni(&f);
        assert_eq!(f.get_aggiornamento(), AggiornamentoUi { inerte: NON_ATTIVI.into(), ..Default::default() });
        assert!(p.attese.borrow().ordinate().is_empty());
        assert_eq!(aggiorna::richiesta(), None);
    }

    #[test]
    fn copia_di_sviluppo_non_si_aggiorna() {
        assert_eq!(uso(Err(Inerte::DiSviluppo), None, None).err(), Some("Copia di sviluppo: si aggiorna solo quella installata."));
    }

    /// La variabile conta solo in prova, e solo verso 127.0.0.1; anche lì non si installa, e la cartella
    /// dei programmi è una dentro quella della prova. Le chiavi restano quelle vere.
    #[test]
    fn finta_solo_in_prova() {
        let finto = || Some("http://127.0.0.1:4321".to_owned());
        let prova = tempfile::tempdir().unwrap();
        let u = uso(Err(Inerte::InProva), Some(prova.path()), finto()).expect("in prova");
        assert_eq!(u.sorgente, Sorgente::Finto("http://127.0.0.1:4321".into()));
        assert!(!u.puo_installare);
        assert_eq!((u.cartelle.app(), u.dati.as_path()), (prova.path().join("isola-finta").as_path(), prova.path()));
        assert_eq!(u.chiavi, CHIAVI);
        assert!(scrivibile(u.cartelle.app()), "se no in prova non scaricherebbe mai");
        // Senza chiavi, in prova, col finto si controlla lo stesso.
        assert!(uso(Err(Inerte::SenzaChiavi), Some(prova.path()), finto()).is_ok());
        for finto in [None, Some(String::new()), Some("https://github.com".into()), Some("http://192.0.2.1:80".into())] {
            assert_eq!(uso(Err(Inerte::InProva), Some(prova.path()), finto).err(), Some(SPENTI_IN_PROVA));
        }
        // Fuori dalla prova non cambia nulla, né per chi si aggiorna né per chi no.
        for inerte in [Inerte::SenzaChiavi, Inerte::DiSviluppo, Inerte::FuoriDaWindows] {
            assert_eq!(uso(Err(inerte), None, finto()).err(), uso(Err(inerte), None, None).err());
            assert!(uso(Err(inerte), None, finto()).is_err());
        }
        let c = crate::sistema::aggiorna::test::contesto_finto(prova.path());
        let u = uso(Ok(&c), None, finto()).ok().unwrap();
        assert_eq!((u.sorgente, u.puo_installare), (Sorgente::GitHub, true));
    }

    /// In prova col finto si arriva a «pronta», ma niente installa, niente segnaposto, niente ritorno.
    #[test]
    fn col_finto_non_si_installa() {
        let b = Banco::con(false, |u| {
            metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1"));
            Stato { ritorno: Some(v("3.0.1")), ..Stato::default() }.salva(&u.dati).unwrap();
        });
        b.pronta("3.1.0");
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap(), ("isola 3.1.0 è pronta".into(), vec!["Note".to_owned()]));
        let ui = b.ui();
        assert_eq!((ui.installa_inerte, ui.avviso.as_str(), ui.precedente.as_str()), (true, NON_IN_PROVA, ""));
        b.p.aggiornamento_installa();
        b.p.aggiornamento_torna_indietro();
        b.p.aggiornamento_conferma();
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.chiesta(), None);
        assert_eq!(b.stato().al_prossimo_avvio, None);
        assert!(b.partito().is_none());
    }

    #[test]
    fn fuori_da_windows_nessun_tipo_di_avviso() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let f = FinestraImpostazioni::new().unwrap();
        p.collega_avvisi(&f);
        let righe: Vec<crate::RigaAvvisoUi> = slint::Model::iter(&f.get_righe_avvisi()).collect();
        for tipo in [TipoAvviso::AggiornamentoPronto, TipoAvviso::AggiornamentoFallito] {
            assert_eq!(righe.iter().any(|r| r.id == tipo.id()), cfg!(windows), "{tipo:?}");
        }
    }

    // ─── Quando controllare ──────────────────────────────────────────────────

    #[test]
    fn primo_controllo_dopo_60_secondi_poi_ogni_4_ore() {
        let b = Banco::nuovo();
        for s in [0, 5, 59] {
            b.giro(T + s);
            assert!(b.partito().is_none(), "{s} s");
        }
        b.giro(T + 60);
        // Mentre un controllo è in corso non ne parte un altro.
        b.giro(T + 60 + 5 * ORA);
        b.controllato(Ok(Trovata::Aggiornata), T + 70);
        assert_eq!(b.stato().ultimo_controllo, Some(T + 70));
        assert_eq!(b.ui().riga, "isola è aggiornata.");
        b.giro(T + 70 + 4 * ORA - 1);
        assert!(b.partito().is_none());
        b.giro(T + 70 + 4 * ORA);
        b.controllato(Ok(Trovata::Aggiornata), T + 71 + 4 * ORA);
        // «Controlla ora» sposta il prossimo.
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Aggiornata), T + 6 * ORA);
        b.giro(T + 9 * ORA);
        assert!(b.partito().is_none());
        // L'orologio del PC è tornato indietro di giorni: non si aspettano giorni.
        b.giro(T - 100 * ORA);
        b.giro(T - 96 * ORA);
        assert!(b.partito().is_some());
    }

    #[test]
    fn dopo_un_errore_fra_30_minuti() {
        let b = Banco::nuovo();
        b.giro(T);
        b.giro(T + 60);
        b.controllato(Err(ErroreAggiornamento::Rete(ErroreRete::Rete)), T + 80);
        assert_eq!(b.ui().avviso, "Non riesco a raggiungere GitHub. Riprovo più tardi.");
        assert_eq!(b.ui().ultimo, "Non ho ancora controllato.");
        assert_eq!(b.stato().ultimo_controllo, None);
        b.giro(T + 80 + 30 * 60 - 1);
        assert!(b.partito().is_none());
        b.giro(T + 80 + 30 * 60);
        // Lo stesso se cade mentre scarica.
        b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), T + ORA);
        let (n, _) = b.partito().unwrap();
        b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: String::new(), esito: Err(ErroreAggiornamento::Rete(ErroreRete::Rete)) }, T + ORA);
        assert_eq!(b.ui().avviso, SENZA_RETE);
        b.giro(T + ORA + 30 * 60 - 1);
        assert!(b.partito().is_none());
        b.giro(T + ORA + 30 * 60);
        assert!(b.partito().is_some());
        assert!(b.p.attese.borrow().ordinate().is_empty(), "un errore di rete non è una voce");
    }

    /// GitHub ha risposto, ma non come doveva: non è la rete. Si riprova presto solo se può passare da sé.
    #[test]
    fn risposta_inattesa_non_e_la_rete() {
        const INATTESA: &str = "GitHub non risponde come previsto. Riprovo più tardi.";
        let casi = [
            (ErroreRete::Rete, "Non riesco a raggiungere GitHub. Riprovo più tardi.", RIPROVA),
            (ErroreRete::Servizio(503), INATTESA, RIPROVA),
            (ErroreRete::Servizio(404), INATTESA, OGNI),
            (ErroreRete::TroppeRichieste, INATTESA, OGNI),
            (ErroreRete::Formato, INATTESA, OGNI),
            (ErroreRete::Reindirizzamento, INATTESA, OGNI),
            (ErroreRete::TroppoGrande, INATTESA, OGNI),
        ];
        for (errore, frase, fra) in casi {
            for scaricando in [false, true] {
                let b = Banco::nuovo();
                b.p.aggiornamento_controlla_ora();
                let errore = Err(ErroreAggiornamento::Rete(errore));
                if scaricando {
                    b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), T);
                    let (n, _) = b.partito().unwrap();
                    b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: String::new(), esito: errore }, T);
                } else {
                    b.controllato(errore.map(|()| Trovata::Aggiornata), T);
                }
                assert_eq!(b.ui().avviso, frase, "{errore:?}");
                b.giro(T + fra - 1);
                assert!(b.partito().is_none(), "{errore:?}");
                b.giro(T + fra);
                assert!(b.partito().is_some(), "{errore:?}");
                assert!(b.p.attese.borrow().ordinate().is_empty());
            }
        }
    }

    /// Le frasi di quello che non dipende dalla rete.
    #[test]
    fn frasi_di_spazio_disco_e_versione_saltata() {
        for (errore, frase) in [
            (ErroreAggiornamento::Spazio, "Sul disco non c'è spazio per la 3.1.0. Riprovo più tardi."),
            (ErroreAggiornamento::Disco, "Non riesco a salvare i file della 3.1.0. Riprovo più tardi."),
        ] {
            let b = Banco::nuovo();
            b.p.aggiornamento_controlla_ora();
            b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), T);
            let (n, _) = b.partito().unwrap();
            b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: String::new(), esito: Err(errore) }, T);
            assert_eq!((b.ui().avviso.as_str(), b.ui().riga.as_str()), (frase, ""));
            assert_eq!((b.stato().pronta, b.voce(ID_AGGIORNAMENTO)), (None, None));
        }
        let b = Banco::nuovo();
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Saltata(v("3.1.0"))), T);
        assert_eq!((b.ui().riga.as_str(), b.ui().avviso.as_str()), ("La 3.1.0 è stata saltata: aspetto la prossima.", ""));
    }

    #[test]
    fn ritorno_dalla_sospensione_controlla_una_volta() {
        let b = Banco::nuovo();
        b.giro(T);
        b.giro(T + 60);
        b.controllato(Ok(Trovata::Aggiornata), T + 60);
        // Una pausa breve non anticipa niente.
        b.giro(T + ORA);
        assert!(b.partito().is_none());
        // Due giorni: tante scadenze saltate, un controllo solo.
        b.giro(T + 48 * ORA);
        b.controllato(Ok(Trovata::Aggiornata), T + 48 * ORA + 3);
        for s in [5, 10, 600] {
            b.giro(T + 48 * ORA + s);
            assert!(b.partito().is_none());
        }
    }

    /// Finché comanda chi sorveglia la versione nuova non si controlla e non si scrive.
    #[test]
    fn appena_aggiornata_non_tocca_niente() {
        let b = Banco::con(true, |u| {
            aggiornamento::salva_esito(&u.dati, v("3.1.0"), "file");
            Stato::aggiorna(&u.dati, |s| s.pronta = Some(v("3.1.0"))).unwrap();
        });
        let prima = b.stato();
        b.scrivere.set(false);
        for s in [0, 60, 5 * ORA] {
            b.giro(T + s);
        }
        b.p.aggiornamento_controlla_ora();
        b.p.aggiornamento_esito_lasciato();
        b.p.aggiornamento_all_uscita();
        assert!(b.partito().is_none());
        assert_eq!(b.stato(), prima);
        assert!(b.p.attese.borrow().ordinate().is_empty());
        let ui = b.ui();
        assert_eq!((ui.controlla_inerte, ui.avviso.as_str()), (true, APPENA_AGGIORNATA));
        // Da quando si può, tutto riprende.
        b.scrivere.set(true);
        b.giro(T + 6 * ORA);
        assert!(matches!(b.partito(), Some((_, Lavoro::Riverifica { .. }))));
        assert_eq!(b.stato().ultimo_esito, None);
        assert!(b.voce(ID_AGGIORNAMENTO_FALLITO).is_some());
    }

    // ─── Pronta ──────────────────────────────────────────────────────────────

    #[test]
    fn pronta_mette_la_voce_una_volta() {
        let b = Banco::nuovo();
        b.p.aggiornamento_controlla_ora();
        assert_eq!((b.ui().ultimo.as_str(), b.ui().controlla_inerte), ("Controllo…", true));
        b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), T);
        assert_eq!(b.ui().riga, "Scarico la 3.1.0…");
        assert_eq!(b.voce(ID_AGGIORNAMENTO), None);
        let (n, _) = b.partito().unwrap();
        b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: "Prova.".into(), esito: Ok(()) }, T);
        assert_eq!(b.stato().pronta, Some(v("3.1.0")));
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap(), ("isola 3.1.0 è pronta".into(), vec!["Installa".to_owned(), "Note".into()]));
        assert_eq!(b.p.attese.borrow().tipo(ID_AGGIORNAMENTO), Some(TipoAvviso::AggiornamentoPronto));
        let ui = b.ui();
        assert_eq!((ui.riga.as_str(), ui.note.as_str(), ui.installa.as_str(), ui.installa_inerte), ("3.1.0 è pronta", "Prova.", "Installa", false));
        // Ritrovata al controllo dopo: non si riscarica, e la voce tolta non torna.
        b.p.togli_voce(ID_AGGIORNAMENTO);
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), T + 4 * ORA);
        assert!(b.partito().is_none());
        assert_eq!(b.voce(ID_AGGIORNAMENTO), None);
        assert_eq!(b.ui().riga, "3.1.0 è pronta");
        // Una più nuova sì.
        b.pronta("3.2.0");
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().0, "isola 3.2.0 è pronta");
        // Un esito di un lavoro vecchio non conta.
        b.arriva(1, Esito::Scaricato { versione: v("3.9.0"), note: String::new(), esito: Ok(()) }, T);
        assert_eq!(b.stato().pronta, Some(v("3.2.0")));
    }

    /// Windows riavviato senza «Esci»: la versione è ancora lì. Verifica vera, con la chiave di prova.
    #[test]
    fn pronta_sopravvive_al_riavvio() {
        let pronta = |u: &Uso| {
            metti(&u.cartelle.pronta(v("3.1.0")), &Rilascio::nuovo("3.1.0"));
            Stato { pronta: Some(v("3.1.0")), ..Stato::default() }.salva(&u.dati).unwrap();
        };
        let b = Banco::con(true, pronta);
        assert_eq!(b.voce(ID_AGGIORNAMENTO), None, "prima si verifica");
        assert_eq!(b.ui().riga, "");
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().0, "isola 3.1.0 è pronta");
        assert_eq!((b.ui().riga.as_str(), b.ui().note.as_str()), ("3.1.0 è pronta", "Prova."));
        assert_eq!(b.stato().pronta, Some(v("3.1.0")));
        b.giro(T + 5);
        assert!(b.partito().is_none(), "si verifica una volta");

        // Un byte diverso, una versione che gira già, una esclusa: non si propone, e si dimentica.
        for (che_cosa, guasta) in [
            ("byte", &(|u: &Uso| std::fs::write(u.cartelle.pronta(v("3.1.0")).join(FILE[1]), "altro").unwrap()) as &dyn Fn(&Uso)),
            ("vecchia", &|u| Stato::aggiorna(&u.dati, |s| s.pronta = Some(v("3.0.2"))).unwrap()),
            ("esclusa", &|u| Stato::aggiorna(&u.dati, |s| s.escluse = vec![v("3.1.0")]).unwrap()),
        ] {
            let b = Banco::con(true, |u| {
                pronta(u);
                guasta(u);
            });
            b.giro(T);
            if let Some((n, lavoro)) = b.partito() {
                b.arriva(n, esegui(&b.uso, lavoro), T);
            }
            assert_eq!(b.voce(ID_AGGIORNAMENTO), None, "{che_cosa}");
            assert_eq!(b.stato().pronta, None, "{che_cosa}");
        }
    }

    /// Una copia vecchia rimessa a mano accanto a una versione già pronta, che da lì non si può installare: non si
    /// propone, «Esci» non la prepara, e il controllo dopo dice di scaricarla da GitHub.
    #[test]
    fn pronta_troppo_nuova_per_questa_copia() {
        let r = con_minima("3.2.0", "3.1.0");
        let b = Banco::con(true, |u| {
            metti(&u.cartelle.pronta(v("3.2.0")), &r);
            Stato { pronta: Some(v("3.2.0")), ..Stato::default() }.salva(&u.dati).unwrap();
        });
        assert!(verifica_cartella(&b.uso.cartelle.pronta(v("3.2.0")), &b.uso.chiavi).is_ok(), "è firmata e intera");
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        assert_eq!((b.voce(ID_AGGIORNAMENTO), b.ui().riga.as_str(), b.ui().installa.as_str()), (None, "", ""));
        assert_eq!(b.stato().pronta, None, "si dimentica");
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato().al_prossimo_avvio, None);
        let s = server(vec![r], |_| None);
        let u = uso_verso(&s, b._base.path());
        assert!(matches!(controlla(&u, &[]).0, Ok(Trovata::AMano(x)) if x == v("3.2.0")));
    }

    /// Che cosa fa il ponte quando glielo dicono. Che la cartella davvero non si scriva lo prova
    /// `controllo_che_non_va`.
    #[test]
    fn cartella_non_scrivibile_non_scarica() {
        let b = Banco::nuovo();
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::AMano(v("3.1.0"))), T);
        assert!(b.partito().is_none(), "scarica");
        assert_eq!(b.ui().riga, "C'è la versione 3.1.0: scaricala da GitHub.");
        assert_eq!(b.ui().installa, "");
        assert_eq!(b.voce(ID_AGGIORNAMENTO), None);
        assert_eq!(b.stato().ultimo_controllo, Some(T));
    }

    #[test]
    fn non_valido_una_volta_per_versione() {
        let b = Banco::nuovo();
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::NonValida(v("3.1.0"))), T);
        assert_eq!(b.ui().avviso, "Aggiornamento non valido: scartato.");
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap(), ("Aggiornamento non valido: scartato".into(), vec!["Archivia".to_owned()]));
        assert_eq!(b.p.attese.borrow().voce(ID_AGGIORNAMENTO).unwrap().livello, Livello::Informazione);
        b.p.azione(ID_AGGIORNAMENTO, PULSANTE_ARCHIVIA);
        assert_eq!(b.voce(ID_AGGIORNAMENTO), None);
        // La stessa, scartata dopo averla scaricata, al controllo dopo: la pagina lo dice, la voce no.
        b.giro(T + 4 * ORA);
        b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), T + 4 * ORA);
        let (n, _) = b.partito().expect("si riprova");
        b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: String::new(), esito: Err(ErroreAggiornamento::NonValido) }, T + 4 * ORA);
        assert_eq!((b.voce(ID_AGGIORNAMENTO), b.ui().avviso.as_str()), (None, "Aggiornamento non valido: scartato."));
        assert_eq!(b.stato().scartata, Some(v("3.1.0")), "nemmeno al prossimo avvio");
        assert_eq!(b.stato().pronta, None);
        // Un'altra versione è un'altra notizia.
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::NonValida(v("3.2.0"))), T + 5 * ORA);
        assert!(b.voce(ID_AGGIORNAMENTO).is_some());
    }

    /// Con una pronta, una più nuova non valida non le toglie la voce né il pulsante.
    #[test]
    fn non_valido_non_nasconde_la_pronta() {
        let b = Banco::nuovo();
        b.pronta("3.1.0");
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::NonValida(v("3.2.0"))), T);
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().0, "isola 3.1.0 è pronta");
        let ui = b.ui();
        assert_eq!((ui.riga.as_str(), ui.avviso.as_str(), ui.installa_inerte), ("3.1.0 è pronta", "Aggiornamento a 3.2.0 non valido: scartato.", false));
    }

    /// Il manifest della pronta è stato cambiato su GitHub e non vale più: la pagina non dice «scartato»
    /// della stessa versione che propone.
    #[test]
    fn non_valida_proprio_la_pronta() {
        let b = Banco::nuovo();
        b.pronta("3.1.0");
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::NonValida(v("3.1.0"))), T);
        let ui = b.ui();
        assert_eq!((ui.riga.as_str(), ui.installa_inerte), ("3.1.0 è pronta", false));
        assert_eq!(ui.avviso, "Su GitHub il rilascio 3.1.0 non è più valido. Quella già scaricata è verificata.");
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().0, "isola 3.1.0 è pronta");
    }

    /// La più alta non è valida ma sotto ce n'è un'altra: la pagina dice tutte e due le cose, ciascuna con
    /// la sua versione, e mai che isola è aggiornata.
    #[test]
    fn scartata_e_ne_resta_un_altra() {
        const DETTO: &str = "Aggiornamento a 3.9.0 non valido: scartato.";
        for (trovata, riga) in [
            (Trovata::AMano(v("3.1.0")), "C'è la versione 3.1.0: scaricala da GitHub."),
            (Trovata::Saltata(v("3.1.0")), "La 3.1.0 è stata saltata: aspetto la prossima."),
        ] {
            let b = Banco::nuovo();
            b.p.aggiornamento_controlla_ora();
            b.controllato_dopo_una_scartata(Ok(trovata), Some("3.9.0"), T);
            assert_eq!((b.ui().riga.as_str(), b.ui().avviso.as_str()), (riga, DETTO));
            // La voce, una volta per versione.
            assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().0, "Aggiornamento non valido: scartato");
            b.p.azione(ID_AGGIORNAMENTO, PULSANTE_ARCHIVIA);
            b.p.aggiornamento_controlla_ora();
            b.controllato_dopo_una_scartata(Ok(Trovata::AMano(v("3.1.0"))), Some("3.9.0"), T);
            assert_eq!(b.voce(ID_AGGIORNAMENTO), None);
        }
        // Quella buona si scarica, e la voce è la sua.
        let b = Banco::nuovo();
        b.p.aggiornamento_controlla_ora();
        b.controllato_dopo_una_scartata(Ok(Trovata::Nuova(firmato("3.1.0"))), Some("3.9.0"), T);
        assert_eq!((b.ui().riga.as_str(), b.ui().avviso.as_str()), ("Scarico la 3.1.0…", DETTO));
        let (n, _) = b.partito().unwrap();
        b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: String::new(), esito: Ok(()) }, T);
        assert_eq!((b.ui().riga.as_str(), b.ui().avviso.as_str()), ("3.1.0 è pronta", DETTO));
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().0, "isola 3.1.0 è pronta");
        // Al controllo dopo la 3.9.0 non c'è più.
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), T);
        assert_eq!(b.ui().avviso, "");
    }

    /// Il rilascio della pronta non vale più, e sotto ce n'è uno valido: la pronta è verificata e più
    /// nuova, quindi resta lei.
    #[test]
    fn sotto_la_pronta_non_si_scende() {
        let b = Banco::nuovo();
        b.pronta("3.2.0");
        b.p.aggiornamento_controlla_ora();
        b.controllato_dopo_una_scartata(Ok(Trovata::Nuova(firmato("3.1.0"))), Some("3.2.0"), T);
        assert!(b.partito().is_none(), "scarica la 3.1.0");
        let ui = b.ui();
        assert_eq!((ui.riga.as_str(), ui.installa_inerte), ("3.2.0 è pronta", false));
        assert_eq!(ui.avviso, "Su GitHub il rilascio 3.2.0 non è più valido. Quella già scaricata è verificata.");
    }

    /// Quanto passa fra uno scaricamento non riuscito e l'altro, se nessuno tocca niente: `quanti` attese, e
    /// la più lunga fra due controlli.
    fn attese_fra_gli_scaricamenti(errore: ErroreAggiornamento, quanti: usize) -> (Vec<i64>, i64) {
        let b = Banco::nuovo();
        let (mut scaricati, mut controllati) = (Vec::new(), Vec::new());
        let mut unix = T;
        while scaricati.len() <= quanti {
            b.giro(unix);
            if let Some((n, lavoro)) = b.partito() {
                assert!(matches!(lavoro, Lavoro::Controlla { .. }));
                controllati.push(unix);
                b.arriva(n, Esito::Controllato { trovata: Ok(Trovata::Nuova(firmato("3.1.0"))), scartata: None, ritirate: vec![], propria: Propria::NonSaputa }, unix);
                if let Some((n, _)) = b.partito() {
                    scaricati.push(unix);
                    b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: String::new(), esito: Err(errore) }, unix);
                }
            }
            unix += 60;
        }
        let fra = |quando: &[i64]| quando.windows(2).map(|d| d[1] - d[0]).collect::<Vec<_>>();
        (fra(&scaricati), fra(&controllati).into_iter().max().unwrap())
    }

    /// Lo stesso scaricamento che non riesce mai costa sempre meno; intanto si continua a guardare se c'è
    /// una versione nuova.
    #[test]
    fn scaricamento_che_non_riesce_si_dirada() {
        const G: i64 = 24 * ORA;
        let rete = attese_fra_gli_scaricamenti(ErroreAggiornamento::Rete(ErroreRete::Rete), 8);
        assert_eq!(rete, (vec![ORA / 2, ORA, 2 * ORA, 4 * ORA, 8 * ORA, 16 * ORA, G, G], OGNI));
        for errore in [ErroreAggiornamento::NonValido, ErroreAggiornamento::Spazio, ErroreAggiornamento::Disco, ErroreAggiornamento::Rete(ErroreRete::Formato)] {
            assert_eq!(attese_fra_gli_scaricamenti(errore, 5), (vec![4 * ORA, 8 * ORA, 16 * ORA, G, G], OGNI), "{errore:?}");
        }
    }

    /// Chi preme «Controlla ora» non aspetta, e se non riesce non allunga l'attesa; una versione diversa
    /// o uno scaricamento riuscito la azzerano; e con l'orologio tornato indietro non resta sospesa.
    #[test]
    fn attesa_solo_per_la_stessa_versione_e_da_sola() {
        let b = Banco::nuovo();
        let fallisce = |versione: &str, unix: i64| {
            b.controllato(Ok(Trovata::Nuova(firmato(versione))), unix);
            let (n, _) = b.partito().expect("scarica");
            b.arriva(n, Esito::Scaricato { versione: v(versione), note: String::new(), esito: Err(ErroreAggiornamento::Rete(ErroreRete::Rete)) }, unix);
        };
        let prossimo = |da: i64, fra: i64| {
            b.giro(da + fra - 1);
            assert!(b.partito().is_none(), "prima di {fra}");
            b.giro(da + fra);
            assert!(!b.partiti.borrow().is_empty(), "a {fra}");
        };
        b.p.aggiornamento_controlla_ora();
        fallisce("3.1.0", T);
        prossimo(T, ORA / 2);
        fallisce("3.1.0", T + ORA);
        for minuto in 1..4 {
            b.p.aggiornamento_controlla_ora();
            fallisce("3.1.0", T + ORA + minuto * 60);
        }
        let da = T + ORA + 3 * 60;
        prossimo(da, ORA);
        // La 3.2.0 ricomincia da mezz'ora.
        fallisce("3.2.0", da + ORA);
        prossimo(da + ORA, ORA / 2);
        // L'orologio torna indietro di un anno: si scarica lo stesso.
        fallisce("3.2.0", da + ORA - 365 * 24 * ORA);
    }

    /// Mentre l'ultima attesa è lunga la pagina dice perché quella versione non arriva, e non che GitHub
    /// non si raggiunge: ha appena risposto.
    #[test]
    fn mentre_si_aspetta_la_pagina_dice_perche() {
        for (errore, frase) in [
            (ErroreAggiornamento::Rete(ErroreRete::Rete), "Non riesco a scaricare la 3.1.0. Riprovo più tardi."),
            (ErroreAggiornamento::Spazio, "Sul disco non c'è spazio per la 3.1.0. Riprovo più tardi."),
            (ErroreAggiornamento::NonValido, "Aggiornamento non valido: scartato."),
        ] {
            let b = Banco::nuovo();
            b.p.aggiornamento_controlla_ora();
            let mut unix = T;
            for _ in 0..8 {
                b.controllato(Ok(Trovata::Nuova(firmato("3.1.0"))), unix);
                let Some((n, _)) = b.partito() else { break };
                b.arriva(n, Esito::Scaricato { versione: v("3.1.0"), note: String::new(), esito: Err(errore) }, unix);
                unix += 4 * ORA;
                b.giro(unix);
            }
            assert!(b.p.aggiornamento.lavoro.get().is_none(), "ha sempre riscaricato");
            assert_eq!((b.ui().riga.as_str(), b.ui().avviso.as_str()), ("", frase));
        }
    }

    /// Chi è tornato indietro può voler tornare alla più nuova: lì non si perde niente.
    #[test]
    fn verso_una_piu_nuova_non_si_perde_niente() {
        let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.1.0")));
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        b.p.aggiornamento_torna_indietro();
        assert_eq!(b.ui().conferma, "isola si riavvia con la 3.1.0.");
    }

    // ─── Riprova ─────────────────────────────────────────────────────────────

    /// Una versione non partita si può riprovare a mano: solo lei esce dalle escluse, e ripassa dal
    /// controllo e dallo scaricamento come la prima volta. Da sola isola non lo fa mai.
    #[test]
    fn riprova_una_non_partita() {
        let prima = Stato { escluse: vec![v("3.0.9"), v("3.1.0")], non_partite: vec![v("3.0.9"), v("3.1.0")], ..Stato::default() };
        let b = Banco::con(true, |u| prima.salva(&u.dati).unwrap());
        b.giro(T);
        for n in 0..3 {
            b.giro(T + 60 + n * OGNI);
            assert!(matches!(&b.partiti.borrow()[..], [(_, Lavoro::Controlla { escluse, .. })] if *escluse == [v("3.0.9"), v("3.1.0")]));
            b.controllato(Ok(Trovata::Saltata(v("3.1.0"))), T + 60 + n * OGNI);
        }
        let ui = b.ui();
        assert_eq!((ui.riga.as_str(), ui.riprova), ("La 3.1.0 non è partita: aspetto la prossima.", true));
        b.p.aggiornamento_riprova();
        assert_eq!((b.stato().escluse, b.stato().non_partite), (vec![v("3.0.9")], vec![v("3.0.9")]));
        assert_eq!((b.ui().riga.as_str(), b.ui().riprova), ("", false));
        let Some((n, Lavoro::Controlla { escluse, .. })) = b.partito() else { panic!("nessun controllo") };
        assert_eq!(escluse, [v("3.0.9")]);
        b.arriva(n, Esito::Controllato { trovata: Ok(Trovata::Nuova(firmato("3.1.0"))), scartata: None, ritirate: vec![], propria: Propria::NonSaputa }, T);
        assert!(matches!(b.partito(), Some((_, Lavoro::Scarica(f))) if f.manifest().versione == v("3.1.0")));
        // Una seconda volta non c'è niente da riprovare.
        b.p.aggiornamento_riprova();
        assert!(b.partito().is_none());
    }

    /// Una versione abbandonata tornando indietro resta saltata, senza «Riprova».
    #[test]
    fn niente_riprova_per_una_abbandonata() {
        let b = Banco::con(true, |u| Stato { escluse: vec![v("3.1.0")], non_partite: vec![v("3.0.9")], ..Stato::default() }.salva(&u.dati).unwrap());
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Saltata(v("3.1.0"))), T);
        assert_eq!((b.ui().riga.as_str(), b.ui().riprova), ("La 3.1.0 è stata saltata: aspetto la prossima.", false));
        b.p.aggiornamento_riprova();
        assert!(b.partito().is_none());
        assert_eq!(b.stato().escluse, [v("3.1.0")]);
    }

    /// Col lucchetto di un altro il gesto vale lo stesso, e si scrive appena si può; se non si può
    /// scrivere affatto non parte niente.
    #[test]
    fn riprova_col_lucchetto_occupato() {
        let b = Banco::con(true, |u| Stato { escluse: vec![v("3.1.0")], non_partite: vec![v("3.1.0")], ..Stato::default() }.salva(&u.dati).unwrap());
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Saltata(v("3.1.0"))), T);
        b.scrivere.set(false);
        b.p.aggiornamento_riprova();
        assert!(b.partito().is_none() && b.ui().riprova);
        b.scrivere.set(true);
        let altrui = b.lucchetto_altrui();
        b.p.aggiornamento_riprova();
        assert_eq!(b.stato().escluse, [v("3.1.0")]);
        let Some((n, Lavoro::Controlla { escluse, .. })) = b.partito() else { panic!("nessun controllo") };
        assert_eq!(escluse, []);
        drop(altrui);
        b.arriva(n, Esito::Controllato { trovata: Ok(Trovata::Aggiornata), scartata: None, ritirate: vec![], propria: Propria::NonSaputa }, T);
        assert_eq!((b.stato().escluse, b.stato().non_partite), (vec![], vec![]));
    }

    /// Mentre si scarica la 3.2.0 la pagina non ha «Installa»: la voce della 3.1.0 la apre senza chiedere
    /// il fuoco per un pulsante che non c'è, e che comparirebbe dopo.
    #[test]
    fn voce_durante_uno_scaricamento() {
        let b = Banco::nuovo();
        b.pronta("3.1.0");
        b.p.azione(ID_AGGIORNAMENTO, PULSANTE_NOTE);
        assert_eq!(punto_in_attesa(), Some(PUNTO_AGGIORNAMENTO));
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Nuova(firmato("3.2.0"))), T);
        assert_eq!((b.ui().installa.as_str(), b.ui().riga.as_str()), ("", "Scarico la 3.2.0…"));
        for pulsante in [PULSANTE_INSTALLA, PULSANTE_NOTE] {
            b.p.azione(ID_AGGIORNAMENTO, pulsante);
            let punto = punto_in_attesa().expect("la pagina si apre");
            assert_eq!((punto.sezione, punto.campo), (PUNTO_AGGIORNAMENTO.sezione, ""), "{pulsante}");
        }
        assert_eq!(b.chiesta(), None);
    }

    // ─── Ritirata ────────────────────────────────────────────────────────────

    /// Tolta da GitHub dopo averla scaricata: non si propone e non si installa più, nemmeno al prossimo
    /// avvio, e i suoi file se ne vanno.
    #[test]
    fn ritirata_non_si_installa_piu() {
        let b = Banco::nuovo();
        b.pronta("3.1.0");
        let cartella = b.uso.cartelle.pronta(v("3.1.0"));
        metti(&cartella, &Rilascio::nuovo("3.1.0"));
        Stato::aggiorna(&b.uso.dati, |s| s.al_prossimo_avvio = Some(v("3.1.0"))).unwrap();
        // La conferma è aperta sulla pagina.
        let _rx = b.risposta_aperta();
        b.p.aggiornamento_installa();
        assert!(!b.ui().conferma.is_empty());
        b.p.aggiornamento_controlla_ora();
        b.ritirate(&["3.1.0"], Ok(Trovata::Aggiornata), T);
        let ui = b.ui();
        assert_eq!((ui.riga.as_str(), ui.installa.as_str(), ui.conferma.as_str()), ("isola è aggiornata.", "", ""));
        assert_eq!(b.voce(ID_AGGIORNAMENTO), None);
        assert_eq!((b.stato().pronta, b.stato().al_prossimo_avvio), (None, None));
        assert!(!cartella.exists());
        b.p.aggiornamento_conferma();
        b.p.aggiornamento_installa();
        b.p.aggiornamento_all_uscita();
        assert_eq!((b.chiesta(), b.stato().al_prossimo_avvio), (None, None));
        // Se torna è di nuovo una notizia.
        b.pronta("3.1.0");
        assert!(b.voce(ID_AGGIORNAMENTO).is_some());
        assert_eq!(b.ui().conferma, "", "la domanda di prima non torna con lei");
    }

    /// Il segnaposto e la conferma di altre versioni non si toccano; e la 3.2.0 trovata insieme si scarica.
    #[test]
    fn ritirata_solo_lei() {
        let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1")));
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        b.pronta("3.1.0");
        Stato::aggiorna(&b.uso.dati, |s| s.al_prossimo_avvio = Some(v("3.3.0"))).unwrap();
        b.p.aggiornamento_torna_indietro();
        b.p.aggiornamento_controlla_ora();
        b.ritirate(&["3.1.0"], Ok(Trovata::Nuova(firmato("3.2.0"))), T);
        assert!(matches!(b.partito(), Some((_, Lavoro::Scarica(f))) if f.manifest().versione == v("3.2.0")));
        assert_eq!((b.stato().pronta, b.stato().al_prossimo_avvio), (None, Some(v("3.3.0"))));
        assert!(b.ui().conferma_torna, "la conferma del ritorno resta");
    }

    /// Non ancora verificata in questa sessione, ma annotata: si chiede anche di lei. E l'elenco vale
    /// anche se poi il manifest di una più nuova non si legge.
    #[test]
    fn ritirata_dal_solo_disco() {
        let b = Banco::con(true, |u| Stato { pronta: Some(v("3.1.0")), al_prossimo_avvio: Some(v("3.1.0")), ..Stato::default() }.salva(&u.dati).unwrap());
        b.giro(T);
        let (n, _) = b.partito().unwrap();
        b.arriva(n, Esito::Riverificato { pronta: Some((v("3.1.0"), Err(ErroreAggiornamento::Disco))), precedente: None }, T);
        b.p.aggiornamento_controlla_ora();
        b.ritirate(&["3.1.0"], Err(ErroreAggiornamento::Rete(ErroreRete::Rete)), T);
        assert_eq!((b.stato().pronta, b.stato().al_prossimo_avvio), (None, None));
        assert_eq!(b.ui().avviso, SENZA_RETE);
    }

    /// Dal server finto: ritirata solo con un elenco letto e il 404 del manifest.
    #[test]
    fn ritirata_davvero_o_non_si_sa() {
        let base = tempfile::tempdir().unwrap();
        let guarda = |s: &ServerFinto| {
            let lavoro = Lavoro::Controlla { escluse: vec![], pronte: vec![v("3.1.0")], propria: false };
            let Esito::Controllato { ritirate, .. } = esegui(&uso_verso(s, base.path()), lavoro) else { panic!() };
            ritirate
        };
        assert_eq!(guarda(&server(vec![Rilascio::nuovo("3.0.2")], |_| None)), [v("3.1.0")]);
        assert_eq!(guarda(&server(vec![Rilascio::nuovo("3.1.0")], |_| None)), []);
        // Senza chiedere altro, se nell'elenco c'è.
        let elenco = |b: &str| b.starts_with("/repos/");
        for codice in [403, 404, 500] {
            assert_eq!(guarda(&server(vec![], move |b| elenco(b).then(|| Risposta::nuova(codice, "")))), [], "{codice}");
        }
        assert_eq!(guarda(&server(vec![], move |b| elenco(b).then(|| Risposta::ok("[{")))), [], "a metà");
        assert_eq!(guarda(&server(vec![], move |b| (!elenco(b)).then(|| Risposta::nuova(503, "")))), [], "manifest");
    }

    // ─── Il lucchetto dello scambio ──────────────────────────────────────────

    /// Mentre lo tiene un altro non si scrive e non si aspetta: quello che c'era da scrivere si tiene, e
    /// si scrive al giro dopo sopra quello che ha scritto l'altro.
    #[test]
    fn lucchetto_occupato_si_scrive_dopo() {
        let b = Banco::nuovo();
        Stato { escluse: vec![v("3.0.8")], ..Stato::default() }.salva(&b.uso.dati).unwrap();
        let altrui = b.lucchetto_altrui();
        let prima = b.stato();
        b.pronta("3.1.0");
        assert_eq!(b.stato(), prima);
        assert_eq!(b.ui().riga, "3.1.0 è pronta");
        b.giro(T + 5);
        assert_eq!(b.stato(), prima);
        Stato::aggiorna(&b.uso.dati, |s| s.escluse.push(v("3.0.9"))).unwrap();
        drop(altrui);
        b.giro(T + 10);
        let dopo = b.stato();
        assert_eq!((dopo.pronta, dopo.ultimo_controllo, dopo.escluse), (Some(v("3.1.0")), Some(T), vec![v("3.0.8"), v("3.0.9")]));
        // Una volta sola.
        Stato::aggiorna(&b.uso.dati, |s| s.pronta = None).unwrap();
        b.giro(T + 15);
        assert_eq!(b.stato().pronta, None);
    }

    /// Anche il ritiro aspetta, file compresi; e l'ordine di quello che si scrive resta quello.
    #[test]
    fn lucchetto_occupato_durante_un_ritiro() {
        let b = Banco::nuovo();
        let altrui = b.lucchetto_altrui();
        b.pronta("3.1.0");
        let cartella = b.uso.cartelle.pronta(v("3.1.0"));
        metti(&cartella, &Rilascio::nuovo("3.1.0"));
        b.p.aggiornamento_controlla_ora();
        b.ritirate(&["3.1.0"], Ok(Trovata::Aggiornata), T);
        assert_eq!(b.ui().riga, "isola è aggiornata.");
        assert!(cartella.exists());
        drop(altrui);
        b.giro(T + 5);
        assert_eq!(b.stato().pronta, None);
        assert!(!cartella.exists());
    }

    /// «Esci» prima del giro dopo: un ritiro rimasto in attesa si scrive lì, se no al riavvio la versione
    /// ritirata tornerebbe. Non se non si può scrivere, né mentre si prepara il ritorno.
    #[test]
    fn all_uscita_si_scrivono_i_cambi_rimasti() {
        let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1")));
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        b.pronta("3.1.0");
        let cartella = b.uso.cartelle.pronta(v("3.1.0"));
        metti(&cartella, &Rilascio::nuovo("3.1.0"));
        let altrui = b.lucchetto_altrui();
        b.p.aggiornamento_controlla_ora();
        b.ritirate(&["3.1.0"], Ok(Trovata::Aggiornata), T);
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato().pronta, Some(v("3.1.0")), "il lucchetto è di un altro");
        drop(altrui);
        b.scrivere.set(false);
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato().pronta, Some(v("3.1.0")), "non si può scrivere");
        b.scrivere.set(true);
        b.p.aggiornamento_torna_indietro();
        b.p.aggiornamento_conferma();
        let (n, lavoro) = b.partito().unwrap();
        assert!(matches!(lavoro, Lavoro::Ritorno));
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato().pronta, Some(v("3.1.0")), "si prepara il ritorno");
        b.arriva(n, Esito::Ritorno(Err(ErroreScambio::File)), T);
        let _ = b.partito();
        b.p.aggiornamento_all_uscita();
        assert_eq!((b.stato().pronta, b.stato().ultimo_controllo), (None, Some(T)));
    }

    // ─── Installa ────────────────────────────────────────────────────────────

    #[test]
    fn installa_chiude_il_ciclo_con_la_richiesta() {
        for dalla_voce in [false, true] {
            let b = Banco::nuovo();
            b.p.aggiornamento_installa();
            assert_eq!(b.chiesta(), None, "niente è pronto");
            b.pronta("3.1.0");
            let installa = || if dalla_voce { b.p.azione(ID_AGGIORNAMENTO, PULSANTE_INSTALLA) } else { b.p.aggiornamento_installa() };
            installa();
            assert_eq!(b.chiesta(), Some(v("3.1.0")));
            // Un secondo clic mentre si chiude non chiede altro, e all'uscita non si lascia il segnaposto.
            installa();
            assert_eq!(b.chiesta(), None);
            b.p.aggiornamento_all_uscita();
            assert_eq!(b.stato().al_prossimo_avvio, None);
        }
    }

    /// Dopo il clic `main` sta per scambiare i file: da lì nessun lavoro parte, nemmeno se il giro scatta
    /// prima che il ciclo eventi finisca.
    #[test]
    fn nessun_controllo_mentre_si_chiude() {
        let b = Banco::nuovo();
        b.pronta("3.1.0");
        b.p.aggiornamento_installa();
        assert_eq!(b.chiesta(), Some(v("3.1.0")));
        assert!(b.ui().controlla_inerte);
        b.giro(T + 9 * ORA);
        b.p.aggiornamento_controlla_ora();
        assert!(b.partito().is_none());
    }

    /// «Installa» si spegne con un permesso in attesa e si riaccende da solo, comunque si risolva. Il
    /// blocco si riguarda al clic.
    #[test]
    fn permesso_blocca_installa() {
        type Risolve = fn(&Ponte, u64);
        let strade: [(&str, Risolve); 3] = [
            ("deciso", |p, id| p.claude_decidi(id, Decisione::Nega, Instant::now())),
            ("chiuso dal tubo", |p, id| p.claude_permesso_finito(id)),
            ("tubo chiuso", |p, _| p.claude_chiudi_tutti()),
        ];
        for (nome, risolve) in strade {
            let b = Banco::con(true, |u| {
                metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1"));
            });
            b.giro(T);
            let (n, lavoro) = b.partito().unwrap();
            b.arriva(n, esegui(&b.uso, lavoro), T);
            b.pronta("3.1.0");
            let f = FinestraImpostazioni::new().unwrap();
            b.p.collega_finestra(&f);
            let ui = || f.get_aggiornamento();
            assert_eq!((ui().installa.as_str(), ui().installa_inerte, ui().torna_inerte), ("Installa", false, false));

            let rx = b.permesso(1);
            assert_eq!((ui().installa.as_str(), ui().installa_inerte, ui().torna_inerte), ("Installa quando Claude non aspetta", true, true), "{nome}");
            assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().1, ["Note"], "{nome}");
            b.p.aggiornamento_installa();
            b.p.aggiornamento_torna_indietro();
            b.p.aggiornamento_conferma();
            assert_eq!((b.chiesta(), ui().conferma.as_str()), (None, ""), "{nome}");
            assert!(b.partito().is_none());
            // La voce mostrata un attimo prima aveva ancora «Installa»: il clic porta alla spiegazione.
            b.p.azione(ID_AGGIORNAMENTO, PULSANTE_INSTALLA);
            assert_eq!((b.chiesta(), punto_in_attesa()), (None, Some(PUNTO_AGGIORNAMENTO)), "{nome}");

            risolve(&b.p, 1);
            drop(rx);
            assert_eq!((ui().installa.as_str(), ui().installa_inerte, ui().torna_inerte), ("Installa", false, false), "{nome}");
            assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().1, ["Installa", "Note"], "{nome}");
            b.p.aggiornamento_installa();
            assert_eq!(b.chiesta(), Some(v("3.1.0")), "{nome}");
        }
    }

    /// La conferma dice che le risposte si chiudono, dalla pagina e dalla Coda; un permesso arrivato con
    /// la conferma già aperta blocca anche lei.
    #[test]
    fn risposte_aperte_chiedono_conferma() {
        let b = Banco::nuovo();
        b.pronta("3.1.0");
        let _rx = b.risposta_aperta();
        b.p.aggiornamento_installa();
        assert_eq!(b.chiesta(), None);
        let ui = b.ui();
        assert_eq!(ui.conferma, "Le risposte aperte a Claude si chiudono: rispondi dal terminale.");
        assert_eq!((ui.conferma_fai.as_str(), ui.conferma_inerte, ui.conferma_torna), ("Installa lo stesso", false, false));
        b.p.aggiornamento_annulla();
        assert_eq!((b.ui().conferma.as_str(), b.chiesta()), ("", None));
        b.p.aggiornamento_conferma();
        assert_eq!(b.chiesta(), None, "nessuna conferma aperta");

        b.p.azione(ID_AGGIORNAMENTO, PULSANTE_INSTALLA);
        assert_eq!((b.chiesta(), punto_in_attesa()), (None, Some(PUNTO_AGGIORNAMENTO)));
        assert!(!b.ui().conferma.is_empty());
        let _permesso = b.permesso(2);
        assert_eq!((b.ui().conferma_inerte, b.ui().conferma_fai.as_str()), (true, CLAUDE_ASPETTA));
        b.p.aggiornamento_conferma();
        assert_eq!(b.chiesta(), None);
        b.p.claude_permesso_finito(2);
        b.p.aggiornamento_conferma();
        assert_eq!(b.chiesta(), Some(v("3.1.0")));
    }

    /// Decisione b: con le impostazioni non lette non si installa, nemmeno all'uscita, e si dice perché.
    #[test]
    fn impostazioni_non_lette_non_si_installa() {
        let non_letta = crate::ponte::test::cartella_non_letta();
        let (spegni, p, pillola, _arrivati) = ponte_su(non_letta.path());
        let b = Banco::sopra(spegni, p, pillola, non_letta, true, |_| {});
        b.pronta("3.1.0");
        let ui = b.ui();
        assert_eq!((ui.riga.as_str(), ui.installa_inerte, ui.avviso.as_str()), ("3.1.0 è pronta", true, NON_LETTE));
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().1, ["Note"]);
        b.p.aggiornamento_installa();
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.chiesta(), None);
        assert_eq!((b.stato().pronta, b.stato().al_prossimo_avvio), (Some(v("3.1.0")), None));
        assert!(b.voce(crate::attenzione::ID_IMPOSTAZIONI).is_some(), "al clic lo dice anche in Coda");
    }

    // ─── All'uscita ──────────────────────────────────────────────────────────

    /// Decisione c: il segnaposto e la versione pronta restano d'accordo, se no la pulizia dell'avvio
    /// cancellerebbe i file da installare.
    #[test]
    fn all_uscita_scrive_il_segnaposto() {
        let b = Banco::nuovo();
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato(), Stato::default(), "niente di pronto");
        b.pronta("3.1.0");
        metti(&b.uso.cartelle.pronta(v("3.1.0")), &Rilascio::nuovo("3.1.0"));
        b.p.aggiornamento_all_uscita();
        let stato = b.stato();
        assert_eq!((stato.pronta, stato.al_prossimo_avvio), (Some(v("3.1.0")), Some(v("3.1.0"))));
        assert_eq!(b.chiesta(), None);
        aggiornamento::pulisci(&b.uso.cartelle, &b.uso.dati, b.stato().pronta);
        assert_eq!(aggiorna::da_installare_all_avvio(&b.stato(), b.uso.propria, &b.uso.cartelle), Some(v("3.1.0")));
        // Se sul disco la pronta non è più quella, non si lascia niente.
        for cambia in [(|s: &mut Stato| s.pronta = None) as fn(&mut Stato), |s| s.escluse.push(v("3.1.0"))] {
            let b = Banco::nuovo();
            b.pronta("3.1.0");
            Stato::aggiorna(&b.uso.dati, cambia).unwrap();
            b.p.aggiornamento_all_uscita();
            assert_eq!(b.stato().al_prossimo_avvio, None);
        }
    }

    /// Con una versione pronta davvero, «Esci» non scrive finché non si può, né mentre si prepara il
    /// ritorno, che scrive lo stesso file dal suo thread.
    #[test]
    fn all_uscita_non_scrive_quando_non_deve() {
        let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1")));
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        b.pronta("3.1.0");
        let prima = b.stato();
        b.scrivere.set(false);
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato(), prima);
        b.scrivere.set(true);
        b.p.aggiornamento_torna_indietro();
        b.p.aggiornamento_conferma();
        assert!(matches!(b.partito(), Some((_, Lavoro::Ritorno))));
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato(), prima);
    }

    // ─── Ritorno ─────────────────────────────────────────────────────────────

    /// Con la cartella della versione di prima, o con il solo ritorno già annotato; con niente, niente.
    #[test]
    fn ritorno_manuale_solo_se_c_e() {
        let apri = |prima: &dyn Fn(&Uso)| {
            let b = Banco::con(true, |u| prima(u));
            b.giro(T);
            if let Some((n, lavoro)) = b.partito() {
                b.arriva(n, esegui(&b.uso, lavoro), T);
            }
            b
        };
        let vecchio = Rilascio::nuovo("3.0.1");
        let senza_manifest = |u: &Uso| {
            metti(&u.cartelle.precedente(), &vecchio);
            std::fs::remove_file(u.cartelle.precedente().join(MANIFEST)).unwrap();
        };
        for prima in [&(|_: &Uso| ()) as &dyn Fn(&Uso), &senza_manifest] {
            let b = apri(prima);
            assert_eq!(b.ui().precedente, "");
            b.p.aggiornamento_torna_indietro();
            b.p.aggiornamento_conferma();
            assert!(b.partito().is_none());
        }
        let annotata = |u: &Uso| {
            metti(&u.cartelle.pronta(v("3.0.1")), &vecchio);
            Stato { ritorno: Some(v("3.0.1")), ..Stato::default() }.salva(&u.dati).unwrap();
        };
        for prima in [&(|u: &Uso| metti(&u.cartelle.precedente(), &vecchio)) as &dyn Fn(&Uso), &annotata] {
            let b = apri(prima);
            assert_eq!((b.ui().precedente.as_str(), b.ui().torna_inerte), ("3.0.1", false));
            b.p.aggiornamento_torna_indietro();
            assert!(b.partito().is_none(), "prima chiede");
            let ui = b.ui();
            assert_eq!((ui.conferma.as_str(), ui.conferma_fai.as_str(), ui.conferma_torna), ("isola si riavvia con la 3.0.1. Perdi le correzioni arrivate dopo, anche di sicurezza.", "Torna alla 3.0.1", true));
            let _rx = b.risposta_aperta();
            assert_eq!(b.ui().conferma, format!("isola si riavvia con la 3.0.1. {SI_PERDE} {RISPOSTE_APERTE}"));
            b.p.aggiornamento_conferma();
            let (n, lavoro) = b.partito().expect("prepara il ritorno");
            assert!(matches!(lavoro, Lavoro::Ritorno));
            // Mentre si prepara, `aggiornamento.json` lo scrive lui.
            let prima = b.stato();
            b.p.aggiornamento_all_uscita();
            b.p.aggiornamento_esito_lasciato();
            assert_eq!(b.stato(), prima);
            b.arriva(n, esegui(&b.uso, lavoro), T);
            assert_eq!(b.chiesta(), Some(v("3.0.1")));
            assert_eq!(b.stato().ritorno, Some(v("3.0.1")));
        }
    }

    /// Un permesso arrivato mentre il ritorno si prepara: non si riavvia, e il ritorno si può richiedere.
    #[test]
    fn permesso_durante_il_ritorno() {
        let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1")));
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        b.p.aggiornamento_torna_indietro();
        b.p.aggiornamento_conferma();
        let (n, lavoro) = b.partito().unwrap();
        let _rx = b.permesso(1);
        b.arriva(n, esegui(&b.uso, lavoro), T);
        assert_eq!(b.chiesta(), None);
        b.p.claude_permesso_finito(1);
        assert_eq!((b.ui().precedente.as_str(), b.ui().torna_inerte), ("3.0.1", false));
        b.p.aggiornamento_torna_indietro();
        b.p.aggiornamento_conferma();
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        assert_eq!(b.chiesta(), Some(v("3.0.1")));
    }

    /// Claude apre una risposta mentre il ritorno si prepara: la conferma data non ne parlava, quindi si
    /// richiede. Se ne parlava, basta quella.
    #[test]
    fn risposta_aperta_durante_il_ritorno() {
        for ne_parlava in [false, true] {
            let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1")));
            b.giro(T);
            let (n, lavoro) = b.partito().unwrap();
            b.arriva(n, esegui(&b.uso, lavoro), T);
            let prima = ne_parlava.then(|| b.risposta_aperta());
            b.p.aggiornamento_torna_indietro();
            b.p.aggiornamento_conferma();
            let (n, lavoro) = b.partito().unwrap();
            let _durante = prima.is_none().then(|| b.risposta_aperta());
            b.arriva(n, esegui(&b.uso, lavoro), T);
            if !ne_parlava {
                assert_eq!(b.chiesta(), None, "riavvia senza dirlo");
                let ui = b.ui();
                assert_eq!(ui.conferma, format!("isola si riavvia con la 3.0.1. {SI_PERDE} {RISPOSTE_APERTE}"));
                assert_eq!((ui.conferma_fai.as_str(), ui.conferma_inerte), ("Torna alla 3.0.1", false));
                b.p.aggiornamento_conferma();
                let (n, lavoro) = b.partito().unwrap();
                b.arriva(n, esegui(&b.uso, lavoro), T);
            }
            assert_eq!(b.chiesta(), Some(v("3.0.1")));
        }
    }

    /// Con la sola versione di prima, il permesso si spiega sulla pagina.
    #[test]
    fn permesso_e_ritorno_la_frase() {
        let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1")));
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        assert_eq!(b.ui().avviso, "");
        let _rx = b.permesso(1);
        assert_eq!(b.ui().avviso, "Claude aspetta un permesso: per ora non si torna indietro.");
        b.p.claude_permesso_finito(1);
        assert_eq!(b.ui().avviso, "");
    }

    /// I file di prima manomessi dopo l'avvio: non si torna, si dice, e non si ripropone.
    #[test]
    fn ritorno_non_riuscito_si_dice() {
        let b = Banco::con(true, |u| metti(&u.cartelle.precedente(), &Rilascio::nuovo("3.0.1")));
        b.giro(T);
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        std::fs::write(b.uso.cartelle.precedente().join(FILE[2]), "altro").unwrap();
        b.p.aggiornamento_torna_indietro();
        b.p.aggiornamento_conferma();
        let (n, lavoro) = b.partito().unwrap();
        b.arriva(n, esegui(&b.uso, lavoro), T);
        assert_eq!(b.chiesta(), None);
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO).unwrap().0, "Ritorno alla 3.0.1 non riuscito");
        assert_eq!(b.ui().precedente, "");
    }

    // ─── La copia installata ─────────────────────────────────────────────────

    #[test]
    fn propria_versione_non_corrispondente() {
        let b = Banco::nuovo();
        let controlla = |propria| {
            b.p.aggiornamento_controlla_ora();
            let Some((n, Lavoro::Controlla { propria: chiesta, .. })) = b.partito() else { panic!() };
            b.arriva(n, Esito::Controllato { trovata: Ok(Trovata::Aggiornata), scartata: None, ritirate: vec![], propria }, T);
            chiesta
        };
        assert!(controlla(Propria::NonSaputa));
        assert!(b.p.attese.borrow().ordinate().is_empty(), "non si sa: non si accusa");
        assert!(controlla(Propria::Diversa));
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO).unwrap(), ("Questa copia di isola non corrisponde al rilascio 3.0.2".into(), vec!["Archivia".to_owned()]));
        assert_eq!(b.p.attese.borrow().voce(ID_AGGIORNAMENTO_FALLITO).unwrap().livello, Livello::Attenzione);
        assert_eq!(b.p.attese.borrow().tipo(ID_AGGIORNAMENTO_FALLITO), Some(TipoAvviso::AggiornamentoFallito));
        b.p.azione(ID_AGGIORNAMENTO_FALLITO, PULSANTE_ARCHIVIA);
        assert!(!controlla(Propria::NonSaputa), "detto una volta");
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO), None);
        assert_eq!(b.stato().propria_verificata, None);

        let b = Banco::nuovo();
        b.p.aggiornamento_controlla_ora();
        let (n, _) = b.partito().unwrap();
        b.arriva(n, Esito::Controllato { trovata: Ok(Trovata::Aggiornata), scartata: None, ritirate: vec![], propria: Propria::Torna }, T);
        assert_eq!(b.stato().propria_verificata, Some(v("3.0.2")));
        b.p.aggiornamento_controlla_ora();
        assert!(matches!(b.partito(), Some((_, Lavoro::Controlla { propria: false, .. }))));
    }

    /// Una volta per versione installata, anche dopo un riavvio.
    #[test]
    fn copia_diversa_una_volta_per_versione() {
        let avvia = |detta: Option<&str>| {
            let b = Banco::con(true, |u| Stato { diversa_detta: detta.map(v), ..Stato::default() }.salva(&u.dati).unwrap());
            b.p.aggiornamento_controlla_ora();
            let (n, _) = b.partito().unwrap();
            b.arriva(n, Esito::Controllato { trovata: Ok(Trovata::Aggiornata), scartata: None, ritirate: vec![], propria: Propria::Diversa }, T);
            assert_eq!(b.stato().diversa_detta, Some(v("3.0.2")));
            b.voce(ID_AGGIORNAMENTO_FALLITO).is_some()
        };
        assert!(avvia(None));
        assert!(!avvia(Some("3.0.2")), "già detta");
        assert!(avvia(Some("3.0.1")), "un'altra versione è un'altra notizia");
    }

    // ─── Quello che non è andato ─────────────────────────────────────────────

    /// Decisione e: qualunque cosa sia successa all'avvio si legge in Coda, anche dove non ci si aggiorna.
    #[test]
    fn non_riuscito_si_dice_sempre() {
        let casi = [
            (Some("3.1.0"), Motivo::NonPartita, "L'aggiornamento a 3.1.0 non è partito: sei tornato alla 3.0.2.", ""),
            (Some("3.0.1"), Motivo::NonPartita, "Il ritorno alla 3.0.1 non è riuscito: sei ancora alla 3.0.2.", ""),
            (Some("3.1.0"), Motivo::File, "Aggiornamento non installato", "Non riesco a sostituire i file di isola."),
            (None, Motivo::InSospeso, "Aggiornamento non installato", "Uno scambio di file di prima è rimasto aperto: riprovo al prossimo avvio."),
        ];
        for (versione, motivo, titolo, dettaglio) in casi {
            assert_eq!(frase_non_riuscito(NonRiuscito { versione: versione.map(v), motivo }, v("3.0.2")), (titolo.into(), dettaglio));
        }
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.aggiornamento_inerte(NON_ATTIVI);
        p.aggiornamento_non_riuscito(None);
        assert!(p.attese.borrow().ordinate().is_empty());
        p.aggiornamento_non_riuscito(Some(NonRiuscito { versione: None, motivo: Motivo::InSospeso }));
        let voce = p.attese.borrow().voce(ID_AGGIORNAMENTO_FALLITO).cloned().unwrap();
        assert_eq!((voce.titolo.as_str(), voce.livello), (NON_INSTALLATO, Livello::Attenzione));
        assert!(voce.dettaglio.contains("scambio"));
    }

    /// Ogni motivo ha la sua frase.
    #[test]
    fn ogni_motivo_una_frase() {
        let mut frasi: Vec<&str> = Motivo::TUTTI.iter().filter(|m| **m != Motivo::NonPartita).map(|m| frase_non_riuscito(NonRiuscito { versione: None, motivo: *m }, v("3.0.2")).1).collect();
        assert!(frasi.iter().all(|f| f.ends_with('.')), "{frasi:?}");
        frasi.sort_unstable();
        frasi.dedup();
        assert_eq!(frasi.len(), Motivo::TUTTI.len() - 1);
    }

    /// Decisione d: l'esito lasciato da un'isola che è dovuta uscire si legge una volta, all'avvio o
    /// quando un'altra isola suona il campanello.
    #[test]
    fn esito_lasciato_si_dice_una_volta() {
        let titolo = "L'aggiornamento a 3.1.0 non è partito: sei tornato alla 3.0.2.";
        let lascia = |u: &Uso, versione: &str, motivo: &str| assert!(aggiornamento::salva_esito(&u.dati, v(versione), motivo));
        let b = Banco::con(true, |u| lascia(u, "3.1.0", "non-partita"));
        b.p.aggiornamento_non_riuscito(None);
        b.giro(T);
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO).unwrap().0, titolo);
        assert_eq!(b.stato().ultimo_esito, None);
        b.p.azione(ID_AGGIORNAMENTO_FALLITO, PULSANTE_ARCHIVIA);
        b.p.aggiornamento_esito_lasciato();
        b.p.aggiornamento_controlla_ora();
        b.controllato(Ok(Trovata::Aggiornata), T);
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO), None);
        // Lasciato mentre isola è aperta: al campanello.
        lascia(&b.uso, "3.2.0", "una parola nuova");
        b.p.aggiornamento_esito_lasciato();
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO).unwrap().0, titolo.replace("3.1.0", "3.2.0"));

        // Chi è stato riavviato lo sa già dagli argomenti: non si ripete, ma si toglie.
        let b = Banco::con(true, |u| lascia(u, "3.1.0", "file"));
        b.p.aggiornamento_non_riuscito(Some(NonRiuscito { versione: Some(v("3.1.0")), motivo: Motivo::File }));
        b.p.azione(ID_AGGIORNAMENTO_FALLITO, PULSANTE_ARCHIVIA);
        b.giro(T);
        assert_eq!((b.voce(ID_AGGIORNAMENTO_FALLITO), b.stato().ultimo_esito), (None, None));
        // Quella versione è proprio questa: è rimasta lei, non c'è niente da dire.
        let b = Banco::con(true, |u| lascia(u, "3.0.2", "incompleto"));
        b.giro(T);
        assert_eq!((b.voce(ID_AGGIORNAMENTO_FALLITO), b.stato().ultimo_esito), (None, None));
        // All'avvio si sa solo di uno scambio in sospeso: l'esito lasciato dice di più.
        let b = Banco::con(true, |u| lascia(u, "3.1.0", "non-partita"));
        b.p.aggiornamento_non_riuscito(Some(NonRiuscito { versione: None, motivo: Motivo::InSospeso }));
        b.giro(T);
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO).unwrap().0, titolo);
    }

    /// Se ora l'esito non si può togliere, resta anche il ricordo di averlo già detto.
    #[test]
    fn esito_gia_detto_non_si_ripete_col_lucchetto_occupato() {
        let b = Banco::con(true, |u| assert!(aggiornamento::salva_esito(&u.dati, v("3.1.0"), "file")));
        b.p.aggiornamento_non_riuscito(Some(NonRiuscito { versione: Some(v("3.1.0")), motivo: Motivo::File }));
        b.p.azione(ID_AGGIORNAMENTO_FALLITO, PULSANTE_ARCHIVIA);
        let altrui = b.lucchetto_altrui();
        b.p.aggiornamento_esito_lasciato();
        assert!(b.stato().ultimo_esito.is_some());
        drop(altrui);
        b.p.aggiornamento_esito_lasciato();
        assert_eq!((b.voce(ID_AGGIORNAMENTO_FALLITO), b.stato().ultimo_esito), (None, None));
        // Si consuma: lo stesso esito, lasciato di nuovo, è un fatto nuovo.
        assert!(aggiornamento::salva_esito(&b.uso.dati, v("3.1.0"), "file"));
        b.p.aggiornamento_esito_lasciato();
        assert!(b.voce(ID_AGGIORNAMENTO_FALLITO).is_some());
    }

    /// L'esito di un'altra versione non è quello già detto: si dice.
    #[test]
    fn esito_di_un_altra_versione_si_dice() {
        let b = Banco::con(true, |u| assert!(aggiornamento::salva_esito(&u.dati, v("3.2.0"), "non-partita")));
        b.p.aggiornamento_non_riuscito(Some(NonRiuscito { versione: Some(v("3.1.0")), motivo: Motivo::File }));
        b.giro(T);
        assert_eq!(b.voce(ID_AGGIORNAMENTO_FALLITO).unwrap().0, "L'aggiornamento a 3.2.0 non è partito: sei tornato alla 3.0.2.");
        assert_eq!(b.stato().ultimo_esito, None);
    }

    // ─── La pagina ───────────────────────────────────────────────────────────

    #[test]
    fn quando_e_stato_l_ultimo_controllo() {
        let alle = |g: u32, h: u32, m: u32| chrono::TimeZone::with_ymd_and_hms(&Local, 2026, 12, g, h, m, 0).unwrap();
        assert_eq!(ultimo_controllo(Some(alle(28, 14, 2)), alle(28, 23, 59)), "Ultimo controllo alle 14:02");
        assert_eq!(ultimo_controllo(Some(alle(24, 9, 5)), alle(28, 0, 1)), "Ultimo controllo il 24/12 alle 09:05");
        assert_eq!(ultimo_controllo(None, alle(28, 0, 1)), "Non ho ancora controllato.");
    }

    /// L'ultimo controllo si ricorda dopo il riavvio.
    #[test]
    fn ultimo_controllo_dal_disco() {
        let b = Banco::con(true, |u| Stato { ultimo_controllo: Some(T), ..Stato::default() }.salva(&u.dati).unwrap());
        assert!(b.ui().ultimo.starts_with("Ultimo controllo il "), "{}", b.ui().ultimo);
    }

    /// Nessuna stampa nomina percorsi, indirizzi, note o corpi, e nessun `Debug` li fa passare. Le frasi
    /// degli errori sono fisse (`Copy`: non possono portare testo).
    #[test]
    fn nessun_percorso_nei_log() {
        use crate::ponte::con_mail::test::{colpe, dicono, senza_test, sorgenti};
        const PAROLE: [&str; 9] = ["cartell", "percors", "path", "note", "base", "display", "bersagli", "firmato", "stato."];
        assert!(!dicono("eprintln!(\"{}\", uso.cartelle.app().display())", &PAROLE).is_empty());
        let radice = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut miei = sorgenti(&radice.join("../aggiornamento/src"), "rs");
        miei.retain(|(f, _)| !f.ends_with("server_finto.rs") && !f.ends_with("processi_di_prova.rs"));
        miei.extend(sorgenti(&radice.join("src"), "rs").into_iter().filter(|(f, _)| f.ends_with("/con_aggiornamento.rs") || f.ends_with("/aggiorna.rs")));
        assert!(miei.len() > 8, "{}", miei.len());
        for (f, testo) in &miei {
            let codice = senza_test(testo);
            assert_eq!([colpe(codice), dicono(codice, &PAROLE)].concat(), Vec::<String>::new(), "{f}");
        }
        fn fissa<E: Copy + std::error::Error + 'static>() {}
        fissa::<ErroreAggiornamento>();
        fissa::<ErroreScambio>();
    }

    // ─── Il lavoro, contro un server finto ───────────────────────────────────

    /// Un GitHub finto coi `rilasci` dati; `guasto` cambia una risposta.
    fn server(rilasci: Vec<Rilascio>, guasto: impl Fn(&str) -> Option<Risposta> + Send + Sync + 'static) -> ServerFinto {
        ServerFinto::avvia(move |q| {
            if let Some(r) = guasto(&q.bersaglio) {
                return r;
            }
            if q.bersaglio.starts_with("/repos/") {
                let elenco: Vec<_> = rilasci
                    .iter()
                    .map(|r| serde_json::json!({ "tag_name": r.versione.tag(), "draft": false, "prerelease": false, "assets": [{ "name": MANIFEST }, { "name": FIRMA }] }))
                    .collect();
                return Risposta::ok(serde_json::to_vec(&elenco).unwrap());
            }
            let trovati = rilasci.iter().map(|r| r.risposta(&q.bersaglio));
            trovati.into_iter().find(|r| r.codice == 200).unwrap_or_else(|| Risposta::nuova(404, "Not Found"))
        })
    }

    /// Un rilascio che si installa solo da `minima` in su.
    fn con_minima(versione: &str, minima: &str) -> Rilascio {
        let mut r = Rilascio::nuovo(versione);
        let mut manifest: serde_json::Value = serde_json::from_slice(&r.manifest).unwrap();
        manifest["minima"] = minima.into();
        r.manifest = manifest.to_string().into_bytes();
        r.firma = firma(&SEME, &r.manifest).into_bytes();
        r
    }

    fn uso_verso(s: &ServerFinto, base: &Path) -> Uso {
        std::fs::create_dir_all(base.join("isola")).unwrap();
        Uso {
            cartelle: Cartelle::nuova(base.join("isola")),
            dati: base.join("dati"),
            chiavi: vec![pubblica(&SEME)],
            propria: v("3.0.2"),
            sorgente: Sorgente::Finto(s.base()),
            puo_installare: true,
        }
    }

    fn controlla(u: &Uso, escluse: &[&str]) -> (Result<Trovata, ErroreAggiornamento>, Propria) {
        let lavoro = Lavoro::Controlla { escluse: escluse.iter().map(|e| v(e)).collect(), pronte: vec![], propria: true };
        let Esito::Controllato { trovata, propria, .. } = esegui(u, lavoro) else { panic!() };
        (trovata, propria)
    }

    #[test]
    fn controlla_e_scarica_davvero() {
        let base = tempfile::tempdir().unwrap();
        let s = server(vec![Rilascio::nuovo("3.0.1"), Rilascio::nuovo("3.1.0")], |_| None);
        let u = uso_verso(&s, base.path());
        let (Ok(Trovata::Nuova(f)), _) = controlla(&u, &[]) else { panic!("non trovata") };
        let Esito::Scaricato { versione, note, esito } = esegui(&u, Lavoro::Scarica(f)) else { panic!() };
        assert_eq!((versione, note.as_str(), esito), (v("3.1.0"), "Prova.", Ok(())));
        assert!(verifica_cartella(&u.cartelle.pronta(v("3.1.0")), &u.chiavi).is_ok());
        assert!(!u.dati.exists(), "lo stato non lo scrive il thread");
        // Esclusa: non si guarda nemmeno il manifest.
        s.bersagli();
        assert!(matches!(controlla(&u, &["3.1.0"]).0, Ok(Trovata::Saltata(x)) if x == v("3.1.0")));
        assert!(s.bersagli().iter().all(|b| !b.contains("3.1.0")));
        let u = Uso { propria: v("3.1.0"), ..u };
        assert!(matches!(controlla(&u, &[]).0, Ok(Trovata::Aggiornata)));
    }

    /// Un rilascio altissimo e falso non nasconde quelli buoni: si provano i successivi, tre in tutto.
    #[test]
    fn scartata_la_piu_alta_si_prova_la_successiva() {
        let base = tempfile::tempdir().unwrap();
        let falsi = |quali: &'static [&'static str]| {
            let rilasci = ["3.0.1", "3.1.0", "3.2.0", "3.3.0", "3.4.0"].map(Rilascio::nuovo).to_vec();
            server(rilasci, move |b| (b.ends_with(MANIFEST) && quali.iter().any(|f| b.contains(&format!("/v{f}/")))).then(|| Risposta::ok("{}")))
        };
        let guarda = |s: &ServerFinto, escluse: &[&str]| {
            let lavoro = Lavoro::Controlla { escluse: escluse.iter().map(|e| v(e)).collect(), pronte: vec![], propria: false };
            let Esito::Controllato { trovata, scartata, .. } = esegui(&uso_verso(s, base.path()), lavoro) else { panic!() };
            let trovata = match trovata.unwrap() {
                Trovata::Nuova(f) => format!("nuova {}", f.manifest().versione),
                Trovata::Saltata(v) => format!("saltata {v}"),
                Trovata::NonValida(v) => format!("non valida {v}"),
                Trovata::AMano(v) => format!("a mano {v}"),
                Trovata::Aggiornata => "aggiornata".into(),
            };
            let provati = s.bersagli().iter().filter(|b| b.ends_with(MANIFEST)).count();
            (trovata, scartata.map(|v| v.to_string()), provati)
        };
        /// Falsificate, escluse; e poi trovata, scartata, manifest provati.
        type Caso = (&'static [&'static str], &'static [&'static str], &'static str, Option<&'static str>, usize);
        let casi: [Caso; 6] = [
            (&[], &[], "nuova 3.4.0", None, 1),
            (&["3.4.0"], &[], "nuova 3.3.0", Some("3.4.0"), 2),
            (&["3.4.0", "3.3.0"], &[], "nuova 3.2.0", Some("3.4.0"), 3),
            (&["3.4.0", "3.3.0", "3.2.0"], &[], "non valida 3.4.0", None, 3),
            (&["3.4.0"], &["3.3.0"], "saltata 3.3.0", Some("3.4.0"), 1),
            // Un'esclusa più alta di tutte ferma la ricerca, come prima.
            (&["3.3.0"], &["3.4.0"], "saltata 3.4.0", None, 0),
        ];
        for (falsificati, escluse, attesa, scartata, provati) in casi {
            let s = falsi(falsificati);
            assert_eq!(guarda(&s, escluse), (attesa.to_owned(), scartata.map(str::to_owned), provati), "{falsificati:?} {escluse:?}");
        }
        // Finite le più nuove della propria, non si dice che isola è aggiornata.
        let s = server(vec![Rilascio::nuovo("3.0.1"), Rilascio::nuovo("3.1.0")], |b| b.ends_with(MANIFEST).then(|| Risposta::ok("{}")));
        assert_eq!(guarda(&s, &[]), ("non valida 3.1.0".into(), None, 1));
    }

    /// Un rilascio nell'elenco il cui manifest, o la firma, poi non c'è (404: caricato a metà, o tolto) non
    /// nasconde quelli sotto; e se non ce n'è un altro non si dice che isola è aggiornata.
    #[test]
    fn manifest_che_manca_non_nasconde_gli_altri() {
        let base = tempfile::tempdir().unwrap();
        for nome in [MANIFEST, FIRMA] {
            let manca = |quali: &'static [&'static str]| {
                let rilasci = ["3.1.0", "3.2.0"].map(Rilascio::nuovo).to_vec();
                let s = server(rilasci, move |b| (b.ends_with(nome) && quali.iter().any(|f| b.contains(&format!("/v{f}/")))).then(|| Risposta::nuova(404, "")));
                let Esito::Controllato { trovata, scartata, .. } = esegui(&uso_verso(&s, base.path()), Lavoro::Controlla { escluse: vec![], pronte: vec![], propria: false }) else { panic!() };
                (trovata, scartata)
            };
            let (trovata, scartata) = manca(&["3.2.0"]);
            assert!(matches!(trovata, Ok(Trovata::Nuova(f)) if f.manifest().versione == v("3.1.0")), "{nome}");
            assert_eq!(scartata, Some(v("3.2.0")), "{nome}: e la si dice");
            assert!(matches!(manca(&["3.1.0", "3.2.0"]).0, Ok(Trovata::NonValida(x)) if x == v("3.2.0")), "{nome}");
        }
    }

    /// Se la più alta chiede una versione di passaggio si propone quella, senza guardare le versioni in mezzo; e
    /// installata quella, la più alta. Se il passaggio non si trova, la più alta è da scaricare a mano.
    #[test]
    fn versione_di_passaggio() {
        /// Propria, rilasci con la loro minima, falsificati, esclusi; e poi trovata, scartata, manifest chiesti.
        type Caso = (&'static str, &'static [(&'static str, &'static str)], &'static [&'static str], &'static [&'static str], &'static str, Option<&'static str>, &'static [&'static str]);
        const DUE: &[(&str, &str)] = &[("3.1.0", "3.0.0"), ("3.2.0", "3.1.0")];
        const MOLTE: &[(&str, &str)] =
            &[("3.0.9", "3.0.0"), ("3.1.0", "3.0.0"), ("3.1.1", "3.1.0"), ("3.1.2", "3.1.0"), ("3.1.3", "3.1.0"), ("3.1.4", "3.1.0"), ("3.2.0", "3.1.0")];
        const SCALA: &[(&str, &str)] = &[("3.1.0", "3.0.0"), ("3.2.0", "3.1.0"), ("3.3.0", "3.2.0"), ("3.4.0", "3.3.0")];
        let casi: [Caso; 13] = [
            ("3.0.2", DUE, &[], &[], "nuova 3.1.0", None, &["3.2.0", "3.1.0"]),
            ("3.1.0", DUE, &[], &[], "nuova 3.2.0", None, &["3.2.0"]),
            // Quelle in mezzo non si chiedono, e non contano nel tetto. Nemmeno se sono escluse.
            ("3.0.2", MOLTE, &[], &[], "nuova 3.1.0", None, &["3.2.0", "3.1.0"]),
            ("3.0.2", MOLTE, &[], &["3.1.3"], "nuova 3.1.0", None, &["3.2.0", "3.1.0"]),
            // Due passaggi, dentro il tetto; con tre si arriva a chiederne tre e basta.
            ("3.0.2", &[("3.1.0", "3.0.0"), ("3.2.0", "3.1.0"), ("3.3.0", "3.2.0")], &[], &[], "nuova 3.1.0", None, &["3.3.0", "3.2.0", "3.1.0"]),
            ("3.0.2", SCALA, &[], &[], "a mano 3.4.0", None, &["3.4.0", "3.3.0", "3.2.0"]),
            // La minima non c'è: va bene anche una più vecchia, se da qui ci si arriva.
            ("3.0.2", &[("3.0.9", "3.0.0"), ("3.2.0", "3.1.0")], &[], &[], "nuova 3.0.9", None, &["3.2.0", "3.0.9"]),
            // Il passaggio è escluso, manca, non è valido: la più alta, a mano.
            ("3.0.2", MOLTE, &[], &["3.1.0"], "a mano 3.2.0", None, &["3.2.0"]),
            ("3.0.2", &[("3.0.1", "3.0.0"), ("3.2.0", "3.1.0")], &[], &[], "a mano 3.2.0", None, &["3.2.0"]),
            ("3.0.2", DUE, &["3.1.0"], &[], "a mano 3.2.0", None, &["3.2.0", "3.1.0"]),
            // Una non valida si dice, se è più alta di quella di cui si parla.
            ("3.0.2", &[("3.1.0", "3.0.0"), ("3.2.0", "3.1.0"), ("3.3.0", "3.0.0")], &["3.3.0"], &[], "nuova 3.1.0", Some("3.3.0"), &["3.3.0", "3.2.0", "3.1.0"]),
            ("3.0.2", &[("3.2.0", "3.1.0"), ("3.3.0", "3.0.0")], &["3.3.0"], &[], "a mano 3.2.0", Some("3.3.0"), &["3.3.0", "3.2.0"]),
            ("3.0.2", &[("3.0.9", "3.0.0"), ("3.1.0", "3.0.0"), ("3.2.0", "3.1.0")], &["3.1.0"], &[], "nuova 3.0.9", Some("3.1.0"), &["3.2.0", "3.1.0", "3.0.9"]),
        ];
        let base = tempfile::tempdir().unwrap();
        for (propria, rilasci, falsi, esclusi, attesa, scartata, chiesti) in casi {
            let s = server(rilasci.iter().map(|(r, minima)| con_minima(r, minima)).collect(), move |b| {
                (b.ends_with(MANIFEST) && falsi.iter().any(|f| b.contains(&format!("/v{f}/")))).then(|| Risposta::ok("{}"))
            });
            let u = Uso { propria: v(propria), ..uso_verso(&s, base.path()) };
            let lavoro = Lavoro::Controlla { escluse: esclusi.iter().map(|e| v(e)).collect(), pronte: vec![], propria: false };
            let Esito::Controllato { trovata, scartata: detta, .. } = esegui(&u, lavoro) else { panic!() };
            let trovata = match trovata.unwrap() {
                Trovata::Nuova(f) => format!("nuova {}", f.manifest().versione),
                Trovata::AMano(v) => format!("a mano {v}"),
                _ => "altro".into(),
            };
            let visti: Vec<String> = s.bersagli().into_iter().filter(|b| b.ends_with(MANIFEST)).collect();
            let caso = format!("{propria} {rilasci:?} {falsi:?} {esclusi:?}");
            assert_eq!((trovata.as_str(), detta), (attesa, scartata.map(v)), "{caso}");
            assert_eq!(visti.len(), chiesti.len(), "{caso}: {visti:?}");
            assert!(visti.iter().zip(chiesti).all(|(b, c)| b.contains(&format!("/v{c}/"))), "{caso}: {visti:?}");
        }
        // Un errore di rete ferma la ricerca anche qui: al passaggio si riprova presto.
        let s = server(DUE.iter().map(|(r, minima)| con_minima(r, minima)).collect(), |b| (b.contains("/v3.1.0/")).then(|| Risposta::nuova(503, "")));
        assert!(matches!(controlla(&uso_verso(&s, base.path()), &[]).0, Err(ErroreAggiornamento::Rete(_))));
        // La cartella non si scrive: cercare sotto non serve.
        let s = server(DUE.iter().map(|(r, minima)| con_minima(r, minima)).collect(), |_| None);
        let u = uso_verso(&s, base.path());
        std::fs::remove_dir(u.cartelle.app()).unwrap();
        assert!(matches!(controlla(&u, &[]).0, Ok(Trovata::AMano(x)) if x == v("3.2.0")));
        assert!(s.bersagli().iter().all(|b| !b.contains("/v3.1.0/")));
    }

    #[test]
    fn controllo_che_non_va() {
        let base = tempfile::tempdir().unwrap();
        let manifest = |b: &str| b.ends_with(MANIFEST);
        let altro = server(vec![Rilascio::nuovo("3.1.0")], move |b| manifest(b).then(|| Risposta::ok("{}")));
        assert!(matches!(controlla(&uso_verso(&altro, base.path()), &[]).0, Ok(Trovata::NonValida(x)) if x == v("3.1.0")));
        // Oltre il tetto non è un manifest di isola, e nemmeno la firma lo è.
        for nome in [MANIFEST, FIRMA] {
            let enorme = server(vec![Rilascio::nuovo("3.1.0")], move |b| b.ends_with(nome).then(|| Risposta::ok(vec![b' '; 300_000])));
            assert!(matches!(controlla(&uso_verso(&enorme, base.path()), &[]).0, Ok(Trovata::NonValida(x)) if x == v("3.1.0")), "{nome}");
        }
        let elenco_enorme = server(vec![], |_| Some(Risposta::ok(vec![b' '; 2_000_000])));
        assert!(matches!(controlla(&uso_verso(&elenco_enorme, base.path()), &[]).0, Err(ErroreAggiornamento::Rete(ErroreRete::TroppoGrande))));
        let giu = server(vec![], |_| Some(Risposta::nuova(503, "")));
        assert!(matches!(controlla(&uso_verso(&giu, base.path()), &[]).0, Err(ErroreAggiornamento::Rete(_))));
        let a_meta = server(vec![Rilascio::nuovo("3.1.0")], move |b| manifest(b).then(|| Risposta::nuova(503, "")));
        assert!(matches!(controlla(&uso_verso(&a_meta, base.path()), &[]).0, Err(ErroreAggiornamento::Rete(_))));
        // La cartella dei programmi non si scrive (qui non c'è).
        let buono = server(vec![Rilascio::nuovo("3.1.0")], |_| None);
        let u = uso_verso(&buono, base.path());
        std::fs::remove_dir(u.cartelle.app()).unwrap();
        assert!(matches!(controlla(&u, &[]).0, Ok(Trovata::AMano(x)) if x == v("3.1.0")));
        // Più vecchia della minima del rilascio.
        let u = Uso { propria: v("2.0.0"), ..uso_verso(&buono, base.path()) };
        assert!(matches!(controlla(&u, &[]).0, Ok(Trovata::AMano(_))));
    }

    /// Spec §5.5, 8: i file installati si confrontano col loro rilascio, e solo se tornano gli si mette
    /// accanto il manifest. Se il rilascio non si trova non si sa, e non si accusa.
    #[test]
    fn la_copia_installata_e_quella_del_rilascio() {
        let mio = Rilascio::nuovo("3.0.2");
        let base = tempfile::tempdir().unwrap();
        let s = server(vec![mio.clone()], |_| None);
        let u = uso_verso(&s, base.path());
        let app = u.cartelle.app().to_owned();
        let scrivi = |file: &[Vec<u8>; 3]| FILE.iter().zip(file).for_each(|(n, b)| std::fs::write(app.join(n), b).unwrap());
        let mut altri = mio.file.clone();
        altri[2][0] ^= 1;
        scrivi(&altri);
        assert_eq!(controlla(&u, &[]).1, Propria::Diversa);
        assert!(!app.join(MANIFEST).exists());
        scrivi(&mio.file);
        assert_eq!(controlla(&u, &[]).1, Propria::Torna);
        assert!(verifica_cartella(&app, &u.chiavi).is_ok());
        // Ora il manifest c'è: non si richiede.
        s.bersagli();
        assert_eq!(controlla(&u, &[]).1, Propria::Torna);
        assert!(s.bersagli().iter().all(|b| !b.contains(MANIFEST)));
        std::fs::remove_file(app.join(MANIFEST)).unwrap();
        for codice in [404, 503] {
            let senza = server(vec![mio.clone()], move |b| b.contains(MANIFEST).then(|| Risposta::nuova(codice, "")));
            let u = Uso { sorgente: Sorgente::Finto(senza.base()), cartelle: Cartelle::nuova(app.clone()), dati: u.dati.clone(), chiavi: u.chiavi.clone(), ..u };
            assert_eq!(controlla(&u, &[]).1, Propria::NonSaputa, "{codice}");
        }
        // Senza rete non ci si prova nemmeno.
        let giu = server(vec![], |_| Some(Risposta::nuova(503, "")));
        let u = Uso { sorgente: Sorgente::Finto(giu.base()), cartelle: Cartelle::nuova(app), dati: u.dati.clone(), chiavi: u.chiavi.clone(), ..u };
        assert!(controlla(&u, &[]).0.is_err());
        assert_eq!(giu.bersagli().len(), 1);
    }

    /// Se il thread cade l'esito torna lo stesso: se no «Installa» resterebbe spento per sempre.
    #[test]
    fn un_lavoro_perso_torna_lo_stesso() {
        let f = firmato("3.1.0");
        for lavoro in [Lavoro::Riverifica { pronta: Some(v("3.1.0")), ritorno: None }, Lavoro::Controlla { escluse: vec![], pronte: vec![], propria: true }, Lavoro::Scarica(f), Lavoro::Ritorno] {
            let arrivati = Rc::new(Cell::new(0));
            let a = arrivati.clone();
            drop(Consegna::nuova(&lavoro, move |esito| {
                a.set(a.get() + 1);
                match esito {
                    Esito::Controllato { trovata, scartata, ritirate, propria } => assert!(trovata.is_err() && scartata.is_none() && ritirate.is_empty() && propria == Propria::NonSaputa),
                    Esito::Scaricato { esito, .. } => assert!(esito.is_err()),
                    Esito::Ritorno(r) => assert!(r.is_err()),
                    Esito::Riverificato { pronta, precedente } => {
                        assert!(matches!(pronta, Some((_, Err(ErroreAggiornamento::Disco)))) && precedente.is_none());
                    }
                }
            }));
            assert_eq!(arrivati.get(), 1);
        }
    }

    /// Un guasto del disco, o del thread, non fa dimenticare la versione pronta.
    #[test]
    fn pronta_illeggibile_non_si_dimentica() {
        let b = Banco::con(true, |u| Stato { pronta: Some(v("3.1.0")), ..Stato::default() }.salva(&u.dati).unwrap());
        b.giro(T);
        let (n, _) = b.partito().unwrap();
        b.arriva(n, Esito::Riverificato { pronta: Some((v("3.1.0"), Err(ErroreAggiornamento::Disco))), precedente: None }, T);
        assert_eq!((b.stato().pronta, b.voce(ID_AGGIORNAMENTO)), (Some(v("3.1.0")), None));
        b.p.aggiornamento_all_uscita();
        assert_eq!(b.stato().al_prossimo_avvio, None, "non verificata");
    }
}
