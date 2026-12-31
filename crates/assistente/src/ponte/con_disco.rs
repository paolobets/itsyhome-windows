//! L'agente disco nel ponte (I2, Task 7): tiene insieme configurazione, giri, proposte, azioni e avvisi. Solo Windows.
//!
//! **Sul thread dell'interfaccia** c'è solo ciò che si vede ([`Disco`]). Dischi, file e processi li tocca un thread solo,
//! [`Lavorante`], una cosa per volta: legge la configurazione, avvia e chiude il giro, prepara le proposte, dà gli ordini. Le
//! risposte tornano da [`Ponte::disco_arrivato`] col numero dell'accensione: di un modulo spento, o riacceso, si buttano.
//!
//! **Spento** non c'è nessun thread e non si legge niente. Fa eccezione, solo se è già stato configurato, uno sguardo
//! all'avvio alle azioni rimaste a metà: un file della persona può essere in un posto che nessuno le ha detto.
//!
//! **Nessun timer**: quando partire lo si chiede dal giro da 5 s dei servizi, e quasi sempre è un confronto.
//!
//! **Un sì** vale solo per la proposta che si vede, e una volta sola. Dove i file vanno nel Cestino ne servono due:
//! [`Ponte::disco_risposta`] apre la conferma, e solo [`Ponte::disco_conferma`] ordina. Prima dell'ordine il giro si chiude, la
//! configurazione si rilegge e la proposta si ricalcola: se non è più la stessa non si tocca niente.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use disco_protocollo::azioni::{GenereLotto, Lotto, Prova};
use disco_protocollo::{Codice, Contatori, Esito, Quale};

use super::Ponte;
use crate::agente_disco::azioni::{self, Azioni, NovitaAzioni, PercheNo};
use crate::agente_disco::config::{allinea_confermata, leggi_con, ConfigDisco, Letta, Lettura, MotivoFermo, Quando, Visto};
use crate::agente_disco::processi::{prepara, Avviatore, Giro, Modi, NonParte, NovitaGiro, QuestoProgramma, Turno, PAZIENZA};
use crate::agente_disco::proposte::{nome_a_schermo, proposte, quanto, Genere, Intorno, Programma, Proposta, Risposta, Risposte};
use crate::agente_disco::quando::{mossa, GiroInCorso, Mossa, Situazione, Sospeso, Storia};
use crate::agente_disco::registro::StatoAzione;
use crate::agente_disco::{cartella_dati, processi, ErroreDati, Sistema, SistemaVero};
use crate::attenzione::{
    voce_disco, Livello, ID_DISCO_PROPOSTE, ID_DISCO_RITROVATO, ID_DISCO_SPAZIO, PULSANTE_APRI, PULSANTE_IMPOSTAZIONI,
};
use crate::avvisi::TipoAvviso;
use crate::moduli::disco::{self as carta, Punto, QualeCartella, Vista};
use crate::moduli::modulo::{attivo, Modulo};
use crate::moduli::{Identita, Riassunto, DISCO};
use crate::orologio::adesso_unix;
use crate::sistema::risorse::{self, Spazio};
use crate::{StatoPaginaUi, TipoStatoPaginaUi};

/// Ogni quanto si guarda lo spazio, in secondi.
const OGNI_SPAZIO: i64 = 3600;
/// Quanto si aspetta se il posto è di un processo che non è nostro da chiudere, in secondi.
const ASPETTA: i64 = 60;
/// L'attesa più lunga che [`mossa`] chiede, con un margine: oltre è cambiato l'orologio.
const ATTESA_MASSIMA: i64 = 3700;
/// Quanti esiti si tengono da mostrare.
const ESITI: usize = 100;

fn blocca<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Le azioni di isola, una sola per volta, anche dopo che il ponte non c'è più: un file cominciato va finito.
#[derive(Default)]
pub struct Posto {
    azioni: Option<Arc<Azioni>>,
    /// isola si chiude: non se ne avviano altre.
    chiuso: bool,
}

type PostoComune = Arc<Mutex<Posto>>;

fn posto() -> PostoComune {
    static POSTO: std::sync::OnceLock<PostoComune> = std::sync::OnceLock::new();
    POSTO.get_or_init(PostoComune::default).clone()
}

/// All'uscita, prima di `Turno::chiudi`: `true` = le azioni hanno finito, registro compreso. Si può richiamare.
pub fn chiudi_azioni(entro: Duration) -> bool {
    chiudi_posto(&posto(), entro)
}

fn chiudi_posto(posto: &PostoComune, entro: Duration) -> bool {
    let azioni = {
        let mut p = blocca(posto);
        p.chiuso = true;
        p.azioni.clone()
    };
    azioni.is_none_or(|a| a.chiudi(entro))
}

type CreaSistema = dyn Fn() -> Box<dyn Sistema> + Send + Sync;
type GuardaPc = dyn Fn() -> (Option<bool>, Option<u64>) + Send + Sync;
type GuardaSpazio = dyn Fn(&Path) -> Option<Spazio> + Send + Sync;
type TrovaDati = dyn Fn(&dyn Sistema) -> Result<PathBuf, ErroreDati> + Send + Sync;

/// Ciò che serve al thread dei lavori. Nelle prove è finto.
pub struct Mezzi {
    /// Si crea a ogni lavoro: le cartelle di Windows possono essersi spostate.
    pub sistema: Arc<CreaSistema>,
    pub dati: Box<TrovaDati>,
    pub programmi: fn() -> Option<Vec<Programma>>,
    pub spazio: Box<GuardaSpazio>,
    pub avviatore: Arc<dyn Avviatore>,
    pub turno: Turno,
    pub posto: PostoComune,
    /// In secondi Unix.
    pub adesso: Box<dyn Fn() -> i64 + Send + Sync>,
    /// Corrente e memoria libera, solo quando servono.
    pub pc: Box<GuardaPc>,
    /// Porta una notizia a [`Ponte::disco_arrivato`]. Gira su ogni thread.
    pub torna: Box<dyn Fn(u64, Notizia) + Send + Sync>,
}

impl Mezzi {
    pub fn veri() -> Self {
        Self {
            sistema: Arc::new(|| Box::new(SistemaVero::default())),
            dati: Box::new(cartella_dati),
            programmi: || crate::sistema::programmi::installati(&crate::sistema::programmi::ElencoVero),
            spazio: Box::new(risorse::spazio),
            avviatore: Arc::new(QuestoProgramma),
            turno: processi::turno(),
            posto: posto(),
            adesso: Box::new(adesso_unix),
            pc: Box::new(|| (risorse::a_corrente(), risorse::ram_libera())),
            torna: Box::new(|accensione, notizia| {
                // Dopo la fine del ciclo eventi non c'è più nessuno a cui dirlo.
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(p) = super::ponte() {
                        p.disco_arrivato(accensione, notizia);
                    }
                });
            }),
        }
    }
}

/// Che cosa risponde la persona, dalla pagina.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // tolto in I2, Task 8
pub enum RispostaDisco {
    /// `tieni`: per i doppioni, quale copia resta fra i file della proposta.
    Si { tieni: Option<usize> },
    No,
    PiuTardi,
}

/// Che cosa ne è stato di una risposta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accolta {
    /// Fatto, o in coda se il posto è occupato.
    Si,
    /// Manca il secondo sì.
    DaConfermare,
    /// Quella proposta non c'è più, o non è quella che si stava confermando: non succede niente.
    NonCePiu,
    /// Non toglierebbe niente, o toglierebbe ciò che non si può.
    NonSiPuo,
}

/// A che punto sono le impostazioni. `Debug` non mostra nomi.
#[derive(Clone, PartialEq)]
pub enum Stato {
    DaImpostare,
    Leggo,
    SenzaDati(ErroreDati),
    /// [`Visto`] serve a confermare ciò che si è mostrato.
    Ferma(MotivoFermo, #[allow(dead_code)] Visto), // tolto in I2, Task 8
    /// Il motore non accetta una cartella. Il nome è da mostrare.
    Rifiutata(Option<(QualeCartella, String)>),
    Pronta,
}

impl fmt::Debug for Stato {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DaImpostare => f.write_str("DaImpostare"),
            Self::Leggo => f.write_str("Leggo"),
            Self::SenzaDati(e) => f.debug_tuple("SenzaDati").field(e).finish(),
            Self::Ferma(m, _) => f.debug_tuple("Ferma").field(m).finish(),
            Self::Rifiutata(q) => f.debug_tuple("Rifiutata").field(&q.as_ref().map(|(q, _)| q)).finish(),
            Self::Pronta => f.write_str("Pronta"),
        }
    }
}

/// Quello che si dice dell'ultimo giro.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Visita {
    completo: bool,
    doppioni: usize,
    contatori: Contatori,
    /// Le cartelle che non si trovano, da mostrare.
    saltate: Vec<String>,
}

impl fmt::Debug for Visita {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { completo, doppioni, contatori, saltate } = self;
        f.debug_tuple("Visita").field(completo).field(doppioni).field(contatori).field(&saltate.len()).finish()
    }
}

/// Ciò che dice il thread dei lavori.
#[derive(Debug)]
pub enum Notizia {
    Stato { stato: Stato, storia: Storia, quando: Option<Quando> },
    /// `avvisa`: è la prima volta oggi.
    Spazio { spazio: Option<Spazio>, poco: bool, avvisa: bool },
    GiroNonParte(NonParte),
    /// Chiuso da isola: è ancora da fare.
    GiroChiuso,
    Avanza(u64),
    GiroFinito { visita: Option<Visita>, storia: Storia, rifiutata: Option<Stato> },
    /// Le cartelle sono cambiate: l'ultimo controllo non vale più.
    DaRifare,
    /// `nuovo`: sono quelle di un giro appena finito.
    Proposte { proposte: Vec<Proposta>, nuovo: bool },
    /// Col numero dell'ordine.
    Ordine(u64, ComeVa),
    /// Col numero dell'ultimo ordine accettato: conta solo per `Finita` e `NonPartita`.
    Azioni(u64, NovitaAzioni),
    /// A modulo spento: di qualche file la persona dovrebbe sapere. Si risponde quando la voce è in Coda, e solo allora lo si segna.
    Ritrovati(Sender<()>),
}

/// Che ne è dell'ordine dato al thread dei lavori.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComeVa {
    /// Il posto è occupato: si ritenta.
    Aspetta,
    /// Non si fa, e nessun file è stato toccato.
    No(&'static str),
}

/// Un ordine approvato.
#[derive(Clone, PartialEq, Eq)]
enum Ordine {
    /// Con la copia che resta.
    Proposta(Box<Proposta>, Option<usize>),
    /// `nome` è da mostrare.
    Rimetti { id: u64, nome: String },
}

struct GiroVisto {
    sospeso: Option<Sospeso>,
    file: u64,
}

/// Com'è andata con un file, o con un ordine che non è partito, da mostrare.
#[derive(Clone, PartialEq, Eq)]
pub struct EsitoFile {
    /// L'azione del registro, se ce n'è una.
    pub id: Option<u64>,
    pub nome: String,
    pub frase: String,
}

/// L'inattività senza salti all'indietro: l'ora dell'ultimo input può tornare indietro (`sistema::inattivita`), e il PC
/// sembrerebbe fermo da più del vero.
#[derive(Default)]
struct Inattivita {
    ultima: Option<(Instant, Duration)>,
    /// Da quando si conta, dopo un salto.
    da: Option<Instant>,
}

impl Inattivita {
    fn vera(&mut self, letta: Option<Duration>, ora: Instant) -> Option<Duration> {
        let Some(letta) = letta else {
            *self = Self::default();
            return None;
        };
        if let Some((quando, era)) = self.ultima.replace((ora, letta)) {
            if letta > era + ora.saturating_duration_since(quando) + Duration::from_secs(1) {
                self.da = Some(ora);
            }
        }
        Some(self.da.map_or(letta, |da| letta.min(ora.saturating_duration_since(da))))
    }
}

/// Il thread dei lavori, visto da qui. Lasciandolo cadere smette: il giro si ferma, e di un'azione si finisce il file in mano.
struct Officina {
    invio: Sender<Lavoro>,
    vivo: Arc<AtomicBool>,
    filo: JoinHandle<()>,
}

impl Officina {
    /// Falso se il thread non c'è più.
    fn chiedi(&self, l: Lavoro) -> bool {
        self.invio.send(l).is_ok()
    }

    /// Il thread è finito da solo: la cartella dei dati non va bene, o un errore di isola.
    fn finita(&self) -> bool {
        self.filo.is_finished()
    }
}

impl Drop for Officina {
    fn drop(&mut self) {
        self.vivo.store(false, Ordering::SeqCst);
        self.chiedi(Lavoro::Smetti);
    }
}

/// Ciò che si vede.
struct Dentro {
    officina: Option<Officina>,
    stato: Stato,
    storia: Storia,
    proposte: Vec<Proposta>,
    visita: Option<Visita>,
    giro: Option<GiroVisto>,
    quando: Option<Quando>,
    /// «Controlla ora».
    chiesto: bool,
    /// Fino a quando non serve chiedere a [`mossa`].
    riguarda: i64,
    spazio: Option<Spazio>,
    poco: bool,
    spazio_letto: i64,
    /// Gli ordini approvati, nell'ordine; il primo è quello in corso se `in_corso`.
    coda: VecDeque<(u64, Ordine)>,
    /// Il numero dell'ultimo ordine: una risposta tardiva non deve chiuderne un altro.
    numero: u64,
    in_corso: bool,
    /// Al giro prima chi doveva eseguirlo non c'era più.
    muto: bool,
    /// Quando ritentare il primo.
    ritenta: i64,
    /// I thread sono da riavviare, appena non c'è più niente in mano.
    riparti: bool,
    /// La proposta e la copia di cui si aspetta il secondo sì.
    conferma: Option<(String, Option<usize>)>,
    esiti: Vec<EsitoFile>,
    /// Le azioni che si stanno rimettendo a posto: se tornano `Fatta` non ci si è riusciti.
    indietro: HashSet<u64>,
    /// L'ultima cosa da dire, se qualcosa non è andata.
    nota: &'static str,
    /// Si sta cercando un file di un'azione rimasta a metà.
    verifico: bool,
    inattivita: Inattivita,
    /// Inattività e schermo intero, come al giro prima.
    letture: (Option<Duration>, Option<bool>),
}

impl Default for Dentro {
    fn default() -> Self {
        Self {
            officina: None,
            stato: Stato::DaImpostare,
            storia: Storia::default(),
            proposte: Vec::new(),
            visita: None,
            giro: None,
            quando: None,
            chiesto: false,
            riguarda: 0,
            spazio: None,
            poco: false,
            spazio_letto: 0,
            coda: VecDeque::new(),
            numero: 0,
            in_corso: false,
            muto: false,
            ritenta: 0,
            riparti: false,
            conferma: None,
            esiti: Vec::new(),
            indietro: HashSet::new(),
            nota: "",
            verifico: false,
            inattivita: Inattivita::default(),
            letture: (None, None),
        }
    }
}

impl Dentro {
    /// Falso se non c'è nessuno a cui chiederlo.
    fn chiedi(&self, l: Lavoro) -> bool {
        self.officina.as_ref().is_some_and(|o| o.chiedi(l))
    }

    fn accoda(&mut self, o: Ordine) {
        if self.coda.is_empty() {
            self.nota = "";
        }
        self.numero += 1;
        self.coda.push_back((self.numero, o));
    }

    /// `numero`: di quale ordine si parla. `None` = quello in corso, se c'è.
    fn e_in_corso(&self, numero: Option<u64>) -> bool {
        self.in_corso && self.coda.front().is_some_and(|(n, _)| numero.is_none_or(|x| x == *n))
    }

    fn aggiungi_esito(&mut self, e: EsitoFile) {
        self.esiti.retain(|x| *x != e);
        if self.esiti.len() == ESITI {
            self.esiti.remove(0);
        }
        self.esiti.push(e);
    }

    /// Un ordine che non si è fatto: quali file, e perché. Ciò che si sapeva prima di quei file resta.
    fn non_fatto(&mut self, o: &Ordine, frase: &str) {
        let (id, nome) = match o {
            Ordine::Rimetti { id, nome } => (Some(*id), nome.clone()),
            Ordine::Proposta(p, tieni) => {
                let file = da_togliere(p, *tieni).map(|(f, _)| f).unwrap_or_default();
                (None, carta::quali_file(&file.iter().map(|f| nome_a_schermo(&f.percorso)).collect::<Vec<_>>()))
            }
        };
        self.aggiungi_esito(EsitoFile { id, nome, frase: frase.into() });
    }

    fn vista(&self) -> Vista {
        Vista {
            punto: match self.stato {
                Stato::DaImpostare => Punto::DaImpostare,
                Stato::Leggo => Punto::Leggo,
                Stato::Pronta if self.storia.fermo() => Punto::Fermo,
                Stato::Pronta => Punto::Pronto,
                Stato::SenzaDati(_) | Stato::Ferma(..) | Stato::Rifiutata(_) => Punto::Fermo,
            },
            proposte: self.proposte.len(),
            spazio: self.spazio,
            poco: self.poco,
            controllato: self.visita.is_some(),
            giro: self.giro.as_ref().map(|g| g.sospeso.is_some()),
            azione: !self.coda.is_empty(),
        }
    }
}

/// L'agente disco del ponte. Senza mezzi (nelle prove degli altri) non fa niente.
#[derive(Default)]
pub struct Disco {
    mezzi: RefCell<Option<Arc<Mezzi>>>,
    /// Cresce a ogni accensione e spegnimento.
    accensione: Cell<u64>,
    dentro: RefCell<Dentro>,
}

/// Il modulo fra quelli vivi: la carta, già pronta.
pub struct ModuloDisco {
    acceso: bool,
    carta: Riassunto,
}

impl Modulo for ModuloDisco {
    fn identita(&self) -> &'static Identita {
        &DISCO
    }

    fn avvia(&mut self) {
        self.acceso = true;
    }

    fn ferma(&mut self) {
        self.acceso = false;
    }

    fn riassunto(&self, _ora: Instant) -> Riassunto {
        self.carta.clone()
    }

    /// Le azioni le esegue il ponte (`disco_azione`).
    fn azione(&mut self, _id: &str) -> bool {
        false
    }
}

/// Ciò che si chiede al thread dei lavori.
enum Lavoro {
    /// Rilegge le impostazioni. Il giro in corso si chiude: le cartelle possono essere cambiate.
    Leggi,
    Giro,
    Pausa,
    Riprendi,
    Ferma,
    /// Com'è finito il giro col numero.
    Finito(u64, NovitaGiro),
    Esegui(u64, Ordine),
    /// L'ordine dato è finito; `toccati`: i suoi file non sono più da proporre.
    Eseguito { toccati: bool },
    Rispondi(Box<Proposta>, Risposta),
    Spazio,
    Smetti,
}

/// Il thread dei lavori.
struct Lavorante {
    m: Arc<Mezzi>,
    accensione: u64,
    vivo: Arc<AtomicBool>,
    /// Per chi segue il giro.
    invio: Sender<Lavoro>,
    dati: PathBuf,
    azioni: Option<Arc<Azioni>>,
    /// L'ordine che le azioni hanno accettato per ultimo.
    accettato: Arc<Mutex<u64>>,
    storia: Storia,
    risposte: Risposte,
    /// L'ultima configurazione letta, con le cartelle che si trovano.
    config: Option<(ConfigDisco, Vec<String>)>,
    giro: Option<Giro>,
    quale_giro: u64,
    saltate: Vec<String>,
    esito: Option<Esito>,
    /// Le cartelle guardate, escluse e nel cloud del giro che l'ha dato: con altre non dice più niente.
    perimetro: [Vec<String>; 3],
    /// I file dell'ordine in corso.
    in_mano: Vec<String>,
    /// Perché il motore ha rifiutato l'ultimo giro: resta finché non ne finisce uno, o cambiano le impostazioni.
    rifiutata: Option<Stato>,
}

impl Lavorante {
    fn avvia(m: Arc<Mezzi>, accensione: u64) -> Option<Officina> {
        let (invio, lavori) = mpsc::channel();
        let vivo = Arc::new(AtomicBool::new(true));
        let l = Lavorante {
            m,
            accensione,
            vivo: vivo.clone(),
            invio: invio.clone(),
            dati: PathBuf::new(),
            azioni: None,
            accettato: Arc::default(),
            storia: Storia::default(),
            risposte: Risposte::default(),
            config: None,
            giro: None,
            quale_giro: 0,
            saltate: Vec::new(),
            esito: None,
            perimetro: Default::default(),
            in_mano: Vec::new(),
            rifiutata: None,
        };
        let filo = std::thread::Builder::new().name("disco-lavori".into()).spawn(move || l.lavora(&lavori)).ok()?;
        Some(Officina { invio, vivo, filo })
    }

    fn di(&self, n: Notizia) {
        (self.m.torna)(self.accensione, n);
    }

    fn di_stato(&self, stato: Stato) {
        let quando = self.config.as_ref().map(|(c, _)| c.quando.clone());
        self.di(Notizia::Stato { stato, storia: self.storia, quando });
    }

    fn vivo(&self) -> bool {
        self.vivo.load(Ordering::SeqCst)
    }

    fn lavora(mut self, lavori: &Receiver<Lavoro>) {
        if self.comincia() {
            for lavoro in lavori {
                if !self.vivo() {
                    break;
                }
                self.fai(lavoro);
            }
        } else {
            // Chi ha chiesto intanto non aspetti per sempre.
            for l in lavori.try_iter() {
                if let Lavoro::Esegui(n, _) = l {
                    self.di(Notizia::Ordine(n, ComeVa::No(carta::NON_LAVORO)));
                }
            }
        }
        // Il giro cade con `self`, e il motore si ferma. Le azioni finiscono il file che hanno in mano.
        if let Some(a) = &self.azioni {
            a.chiudi(Duration::ZERO);
        }
    }

    /// La cartella dei dati, ciò che c'è dentro e il thread delle azioni. Falso se non si può o non serve più.
    fn comincia(&mut self) -> bool {
        let s = (self.m.sistema)();
        self.dati = match (self.m.dati)(&*s) {
            Ok(dati) => dati,
            Err(e) => {
                self.di_stato(Stato::SenzaDati(e));
                return false;
            }
        };
        self.storia = Storia::leggi(&self.dati);
        self.risposte = Risposte::leggi(&self.dati, (self.m.adesso)());
        while self.vivo() {
            // Quelle dell'accensione prima, o dello sguardo, possono avere ancora un file in mano.
            let prima = blocca(&self.m.posto).azioni.clone();
            if prima.is_some_and(|a| !a.chiudi(Duration::from_millis(500))) {
                continue;
            }
            let (m, accensione, accettato) = (self.m.clone(), self.accensione, self.accettato.clone());
            let al_novita = move |n| {
                let numero = *blocca(&accettato);
                (m.torna)(accensione, Notizia::Azioni(numero, n));
            };
            match metti_azioni(&self.m, &self.dati, al_novita) {
                Ok(a) => {
                    self.azioni = Some(a);
                    return true;
                }
                Err(NonMesse::CeNeSono) => {}
                Err(NonMesse::NonPartono) => {
                    self.di_stato(Stato::SenzaDati(ErroreDati::NonSiCrea));
                    return false;
                }
            }
        }
        false
    }

    fn fai(&mut self, lavoro: Lavoro) {
        match lavoro {
            Lavoro::Leggi => {
                self.chiudi_giro();
                self.rifiutata = None;
                let s = (self.m.sistema)();
                if self.leggi(&*s).is_some() {
                    self.ridi(&*s, false);
                    self.spazio();
                }
            }
            Lavoro::Giro => self.avvia_giro(),
            Lavoro::Pausa => self.al_giro(Giro::pausa),
            Lavoro::Riprendi => self.al_giro(Giro::riprendi),
            Lavoro::Ferma => self.al_giro(Giro::ferma),
            Lavoro::Finito(quale, n) => {
                if quale == self.quale_giro {
                    self.finito(n);
                }
            }
            Lavoro::Esegui(n, o) => {
                if let Err(come) = self.ordina(n, o) {
                    self.di(Notizia::Ordine(n, come));
                }
            }
            Lavoro::Eseguito { toccati } => {
                let file = std::mem::take(&mut self.in_mano);
                if let Some(e) = self.esito.as_mut().filter(|_| toccati) {
                    dimentica(e, &file.into_iter().collect());
                }
                self.ridi(&*(self.m.sistema)(), false);
                self.spazio();
            }
            Lavoro::Rispondi(p, risposta) => {
                self.risposte.rispondi(&p, risposta, (self.m.adesso)());
                // Se non si salva vale finché isola è aperta.
                let _ = self.risposte.salva(&self.dati);
                self.ridi(&*(self.m.sistema)(), false);
            }
            Lavoro::Spazio => self.spazio(),
            Lavoro::Smetti => {}
        }
    }

    fn al_giro(&self, che_cosa: fn(&Giro)) {
        if let Some(g) = &self.giro {
            che_cosa(g);
        }
    }

    /// Un giro chiuso resta da fare. Va chiuso anche se sembra finito: dopo l'esito il motore riordina l'indice, e il posto è suo.
    fn chiudi_giro(&mut self) {
        if let Some(g) = self.giro.take() {
            g.chiudi(PAZIENZA);
            self.di(Notizia::GiroChiuso);
        }
    }

    /// Rilegge la configurazione, sempre prima di un giro e di un ordine. `None` = non si può lavorare, e lo si è detto.
    fn leggi(&mut self, s: &dyn Sistema) -> Option<Letta> {
        let (stato, letta) = match leggi_con(&self.dati, true, s) {
            Lettura::Pronta(l) => {
                // Se non riesce, la confermata resta più severa: al più si chiede una conferma in più.
                let _ = allinea_confermata(&self.dati, &l);
                (self.rifiutata.clone().unwrap_or(Stato::Pronta), Some(l))
            }
            Lettura::Ferma(motivo, visto) => (Stato::Ferma(motivo, visto), None),
            Lettura::MaiConfigurato => (Stato::DaImpostare, None),
        };
        self.config = letta.as_ref().map(|l| (l.config().clone(), l.guarda().into_iter().flatten().map(str::to_owned).collect()));
        self.di_stato(stato);
        if letta.as_ref().is_some_and(|l| self.esito.is_some() && perimetro(l.config()) != self.perimetro) {
            self.esito = None;
            self.di(Notizia::DaRifare);
        }
        letta
    }

    fn avvia_giro(&mut self) {
        if self.giro.is_some() {
            return;
        }
        let s = (self.m.sistema)();
        let Some(letta) = self.leggi(&*s) else { return self.di(Notizia::GiroChiuso) };
        let p = prepara(&letta, &self.dati, &*s);
        self.saltate = p.saltate.iter().filter_map(|i| letta.config().guarda.get(*i)).map(|c| nome_a_schermo(c)).collect();
        if self.esito.is_none() {
            self.perimetro = perimetro(letta.config());
        }
        self.quale_giro += 1;
        let (quale, invio, m, accensione) = (self.quale_giro, self.invio.clone(), self.m.clone(), self.accensione);
        let al_novita = move |n| match n {
            NovitaGiro::Avanzamento { file, .. } => (m.torna)(accensione, Notizia::Avanza(file)),
            n => drop(invio.send(Lavoro::Finito(quale, n))),
        };
        match Giro::avvia(&self.m.turno, &*self.m.avviatore, p, Modi::default(), al_novita) {
            Ok(g) => self.giro = Some(g),
            Err(no) => {
                if !matches!(no, NonParte::Occupato(_) | NonParte::Chiuso) {
                    self.storia.non_partito((self.m.adesso)());
                    let _ = self.storia.salva(&self.dati);
                }
                self.di_stato(self.rifiutata.clone().unwrap_or(Stato::Pronta));
                self.di(Notizia::GiroNonParte(no));
            }
        }
    }

    fn finito(&mut self, n: NovitaGiro) {
        self.giro = None;
        self.storia.segna(&n, (self.m.adesso)());
        let _ = self.storia.salva(&self.dati);
        let mut visita = None;
        let rifiutata = match n {
            NovitaGiro::Rifiutato { codice: Codice::RadiceRifiutata, quale } => Some(Stato::Rifiutata(quale.and_then(|q| self.nome_di(q)))),
            NovitaGiro::Rifiutato { codice: Codice::DatiNonScrivibili, .. } => Some(Stato::SenzaDati(ErroreDati::NonAmmessa)),
            NovitaGiro::Esito(e) => {
                visita = Some(Visita { completo: e.completo, doppioni: e.doppioni.len(), contatori: e.contatori, saltate: self.saltate.clone() });
                self.esito = Some(e);
                None
            }
            _ => None,
        };
        // Un giro interrotto non dice niente delle cartelle.
        if visita.is_some() || rifiutata.is_some() {
            self.rifiutata = rifiutata.clone();
        }
        if rifiutata.is_some() {
            // A modulo fermo non si propone più niente.
            self.esito = None;
        }
        let nuovo = visita.is_some();
        self.di(Notizia::GiroFinito { visita, storia: self.storia, rifiutata });
        if nuovo {
            self.ridi(&*(self.m.sistema)(), true);
            self.spazio();
        }
    }

    /// Una cartella delle impostazioni, da mostrare. Il posto è già quello nella configurazione.
    fn nome_di(&self, quale: Quale) -> Option<(QualeCartella, String)> {
        let (c, _) = self.config.as_ref()?;
        let (tipo, elenco, i) = match quale {
            Quale::Radice(i) => (QualeCartella::Guardata, &c.guarda, i),
            Quale::Esclusa(i) => (QualeCartella::Esclusa, &c.escluse, i),
            Quale::Cloud(i) => (QualeCartella::Cloud, &c.cloud, i),
            Quale::Scaricati(_) | Quale::Sistema => return None,
        };
        elenco.get(i as usize).map(|p| (tipo, nome_a_schermo(p)))
    }

    /// Lo spazio dei dischi guardati, per lettera.
    fn dischi(&self) -> Vec<(char, Spazio)> {
        let mut visti: Vec<(char, Spazio)> = Vec::new();
        for cartella in self.config.iter().flat_map(|(_, guarda)| guarda) {
            let Some(l) = cartella.chars().next().map(|l| l.to_ascii_uppercase()) else { continue };
            if !visti.iter().any(|(v, _)| *v == l) {
                visti.extend((self.m.spazio)(Path::new(cartella)).map(|s| (l, s)));
            }
        }
        visti
    }

    fn calcola(&self, s: &dyn Sistema) -> Vec<Proposta> {
        let (Some(e), Some((c, _))) = (&self.esito, &self.config) else { return Vec::new() };
        let libero = self.dischi().into_iter().map(|(l, s)| (l, s.percento())).collect();
        // Se non si sa che cosa è installato non si propone nessun installer.
        let programmi = (self.m.programmi)().unwrap_or_default();
        proposte(e, c, &self.risposte, &programmi, (self.m.adesso)(), &Intorno::di(c, s, libero))
    }

    fn ridi(&self, s: &dyn Sistema, nuovo: bool) {
        if self.esito.is_some() && self.config.is_some() {
            self.di(Notizia::Proposte { proposte: self.calcola(s), nuovo });
        }
    }

    fn spazio(&mut self) {
        let Some(soglia) = self.config.as_ref().map(|(c, _)| c.soglie.spazio_percento) else { return };
        let meno = self.dischi().into_iter().map(|(_, s)| s).min_by_key(|s| s.percento());
        let poco = meno.is_some_and(|s| s.percento() < soglia);
        let prima = self.storia;
        let mut avvisa = poco && self.storia.avvisa_spazio((self.m.adesso)());
        if avvisa && self.storia.salva(&self.dati).is_err() {
            // Senza poterlo ricordare tornerebbe a ogni apertura: lo dice solo la carta, e si riprova al prossimo sguardo.
            (self.storia, avvisa) = (prima, false);
        }
        self.di(Notizia::Spazio { spazio: meno, poco, avvisa });
    }

    /// Un ordine approvato. Se parte, com'è andata lo dicono le azioni.
    fn ordina(&mut self, numero: u64, o: Ordine) -> Result<(), ComeVa> {
        self.chiudi_giro();
        let s = (self.m.sistema)();
        let letta = self.leggi(&*s).ok_or(ComeVa::No("Le impostazioni di Disco sono cambiate: non ho toccato niente."))?;
        let perimetro = prepara(&letta, &self.dati, &*s).richiesta;
        let azioni = self.azioni.clone().ok_or(ComeVa::No(carta::non_partita(PercheNo::Fermato)))?;
        // Finché il numero non è scritto le azioni non possono rispondere.
        let accettato = self.accettato.clone();
        let mut accettato = blocca(&accettato);
        let dato = match o {
            Ordine::Rimetti { id, .. } => {
                self.in_mano.clear();
                azioni.rimetti(vec![id], perimetro)
            }
            Ordine::Proposta(vista, tieni) => {
                // Ricalcolata adesso: se non esce proprio lei non è più ciò che la persona ha visto.
                let uguale = |p: &Proposta| (&p.chiave, p.genere, &p.file, &p.nel_cloud, &p.dove) == (&vista.chiave, vista.genere, &vista.file, &vista.nel_cloud, &vista.dove);
                let Some((p, (file, resta))) = self.calcola(&*s).into_iter().find(uguale).and_then(|p| da_togliere(&p, tieni).map(|f| (p, f))) else {
                    self.ridi(&*s, false);
                    return Err(ComeVa::No(carta::CAMBIATA));
                };
                self.in_mano = file.iter().map(|f| f.percorso.clone()).collect();
                let lotto = Lotto { file, resta, perimetro };
                match (p.genere, p.dove) {
                    (Genere::Installer, _) => azioni.cestina(GenereLotto::Installer, lotto),
                    (Genere::Doppioni, _) => azioni.cestina(GenereLotto::Doppioni, lotto),
                    (Genere::Sposta, Some(d)) => azioni.sposta(lotto, d.cartella),
                    (Genere::Sposta, None) | (Genere::Versioni, _) => return Err(ComeVa::No(carta::CAMBIATA)),
                }
            }
        };
        if dato.is_ok() {
            *accettato = numero;
        }
        dato.map_err(|no| match no {
            NonParte::Occupato(_) => ComeVa::Aspetta,
            no => ComeVa::No(carta::non_partita(no.into())),
        })
    }
}

fn perimetro(c: &ConfigDisco) -> [Vec<String>; 3] {
    [&c.guarda, &c.escluse, &c.cloud].map(Clone::clone)
}

enum NonMesse {
    /// Altre non hanno ancora finito: due insieme scriverebbero lo stesso registro.
    CeNeSono,
    /// isola si chiude, o il thread non parte.
    NonPartono,
}

/// Avvia le azioni e le mette al loro posto.
fn metti_azioni(m: &Mezzi, dati: &Path, al_novita: impl Fn(NovitaAzioni) + Send + 'static) -> Result<Arc<Azioni>, NonMesse> {
    // Tenendo il posto: chi sta chiudendo isola o le trova, o non partono.
    let mut posto = blocca(&m.posto);
    if posto.chiuso {
        return Err(NonMesse::NonPartono);
    }
    if posto.azioni.as_ref().is_some_and(|a| !a.uscita()) {
        return Err(NonMesse::CeNeSono);
    }
    let sistema = m.sistema.clone();
    let mezzi = azioni::Mezzi {
        dati: dati.to_owned(),
        sistema: Box::new(move || sistema()),
        avviatore: m.avviatore.clone(),
        turno: m.turno.clone(),
        adesso: adesso_unix,
        riprova: azioni::RIPROVA,
        insisti: azioni::INSISTI,
    };
    let azioni = Azioni::avvia(mezzi, al_novita).map(Arc::new).map_err(|_| NonMesse::NonPartono)?;
    posto.azioni = Some(azioni.clone());
    Ok(azioni)
}

/// I file da muovere, e quello che resta. `None` se non si può: niente da togliere, o la copia scelta non può restare. Ciò che
/// sta nel cloud non si tocca mai.
fn da_togliere(p: &Proposta, tieni: Option<usize>) -> Option<(Vec<Prova>, Option<Prova>)> {
    let nel_cloud = |i: usize| p.nel_cloud.contains(&i);
    let resta = match p.genere {
        Genere::Versioni => return None,
        Genere::Doppioni => Some(tieni.or(p.tieni).filter(|i| *i < p.file.len() && !nel_cloud(*i))?),
        Genere::Installer | Genere::Sposta => None,
    };
    let file: Vec<_> = p.file.iter().enumerate().filter(|(i, _)| Some(*i) != resta && !nel_cloud(*i)).map(|(_, f)| f.clone()).collect();
    (!file.is_empty()).then(|| (file, resta.and_then(|i| p.file.get(i).cloned())))
}

/// Toglie dall'esito i file già mossi, o di cui si è appena detto perché no: fino al giro dopo non si ripropongono.
fn dimentica(e: &mut Esito, file: &HashSet<String>) {
    for gruppi in [&mut e.doppioni, &mut e.versioni] {
        gruppi.iter_mut().for_each(|g| g.file.retain(|f| !file.contains(&f.percorso)));
        gruppi.retain(|g| g.file.len() > 1);
    }
    e.scaricati.retain(|s| !file.contains(&s.file.percorso));
}

/// Lo sguardo a modulo spento: scioglie le azioni rimaste a metà, e poi non resta niente.
fn sguardo(m: &Arc<Mezzi>, accensione: u64) {
    let Ok(dati) = (m.dati)(&*(m.sistema)()) else { return };
    let (visto, aspetta) = mpsc::channel();
    let di = m.clone();
    // Se ce ne sono già, il modulo è stato acceso intanto: ci pensa lui.
    let Ok(azioni) = metti_azioni(m, &dati, move |n| match n {
        NovitaAzioni::DaAvvisare(a) => drop(visto.send(a)),
        // Risponde dopo che si è finito di scrivere.
        NovitaAzioni::Elenco(_) => drop(visto.send(Vec::new())),
        _ => {}
    }) else {
        return;
    };
    // La risposta arriva dopo che le azioni a metà sono sciolte. Se intanto qualcuno le chiude, arriva la fine del canale.
    azioni.da_avvisare();
    let trovate = aspetta.recv().unwrap_or_default();
    if !trovate.is_empty() {
        let (in_coda, detto) = mpsc::channel();
        (di.torna)(accensione, Notizia::Ritrovati(in_coda));
        // Se isola si chiude prima, o il modulo si accende, non risponde nessuno: resta da dire.
        if detto.recv().is_ok() {
            azioni.avvisate(trovate);
            azioni.elenco();
            let _ = aspetta.recv();
        }
    }
    azioni.chiudi(Duration::ZERO);
}

impl Ponte {
    /// Da `main`, prima di [`avvia_disco`](Self::avvia_disco).
    pub fn disco_usa(&self, mezzi: Mezzi) {
        *self.disco.mezzi.borrow_mut() = Some(Arc::new(mezzi));
    }

    /// All'avvio: il modulo fra quelli vivi, e al lavoro solo se è acceso.
    pub fn avvia_disco(&self) {
        self.moduli_vivi.borrow_mut().push(Box::new(ModuloDisco { acceso: false, carta: carta::riassunto(&Vista::default()) }));
        if self.casa.con_config(|c| attivo(&c.moduli, DISCO.id)) {
            self.avvia_o_ferma(DISCO.id, true);
            self.disco_modulo(true);
        } else if self.casa.con_config(|c| c.disco_configurato) {
            let Some(m) = self.disco.mezzi.borrow().clone() else { return };
            let accensione = self.disco.accensione.get();
            // Se non parte, ci si guarda la prossima volta.
            let _ = std::thread::Builder::new().name("disco-sguardo".into()).spawn(move || sguardo(&m, accensione));
        }
    }

    /// Acceso o spento, sempre da capo. Senza configurazione non parte niente.
    pub(super) fn disco_modulo(&self, acceso: bool) {
        let accensione = self.disco.accensione.get() + 1;
        self.disco.accensione.set(accensione);
        // Cade qui l'officina di prima, e il suo thread smette.
        *self.disco.dentro.borrow_mut() = Dentro::default();
        for id in [ID_DISCO_PROPOSTE, ID_DISCO_SPAZIO] {
            self.togli_voce(id);
        }
        if acceso {
            self.togli_voce(ID_DISCO_RITROVATO);
            let mezzi = self.disco.mezzi.borrow().clone().filter(|_| self.casa.con_config(|c| c.disco_configurato));
            if let Some(m) = mezzi {
                let officina = Lavorante::avvia(m, accensione);
                let mut d = self.disco.dentro.borrow_mut();
                d.stato = if officina.is_some() { Stato::Leggo } else { Stato::SenzaDati(ErroreDati::NonSiCrea) };
                d.officina = officina;
                d.chiedi(Lavoro::Leggi);
            }
        }
        self.disco_mostra();
        self.aggiornamento_segui();
    }

    /// Le impostazioni di Disco sono cambiate, o sono state confermate: si rileggono.
    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_impostato(&self) {
        if !self.casa.con_config(|c| attivo(&c.moduli, DISCO.id)) {
            return;
        }
        let al_lavoro = {
            let mut d = self.disco.dentro.borrow_mut();
            d.riguarda = 0;
            d.chiedi(Lavoro::Leggi)
        };
        if !al_lavoro {
            self.disco_da_capo();
            self.disco_mostra();
        }
    }

    /// I thread hanno smesso, o vanno rifatti. Gli ordini che non si possono più dare si chiudono; quello in corso si aspetta,
    /// perché com'è andata lo può ancora dire.
    fn disco_da_capo(&self) {
        {
            let mut d = self.disco.dentro.borrow_mut();
            (d.riparti, d.ritenta) = (true, 0);
        }
        self.disco_prossimo_ordine();
        self.disco_riparti();
    }

    /// Riavvia i thread, se serve e se non c'è più niente in mano. Gli esiti e la richiesta di un controllo restano.
    fn disco_riparti(&self) {
        if !self.disco.dentro.borrow().riparti || self.disco_occupato() {
            return;
        }
        let (esiti, chiesto) = {
            let mut d = self.disco.dentro.borrow_mut();
            (std::mem::take(&mut d.esiti), d.chiesto)
        };
        self.disco_modulo(true);
        let mut d = self.disco.dentro.borrow_mut();
        (d.esiti, d.chiesto) = (esiti, chiesto);
    }

    /// C'è un ordine da finire: niente giri e niente aggiornamenti.
    pub(super) fn disco_occupato(&self) -> bool {
        let in_coda = !self.disco.dentro.borrow().coda.is_empty();
        // Anche a modulo spento: il file in mano si finisce.
        in_coda || self.disco.mezzi.borrow().as_ref().is_some_and(|m| blocca(&m.posto).azioni.as_ref().is_some_and(|a| a.occupata()))
    }

    /// Il giro dei 5 s. `inattivo`: da quanto non si toccano tastiera e mouse. A modulo spento è un confronto.
    pub fn disco_giro(&self, inattivo: Option<Duration>, schermo_intero: Option<bool>) {
        let Some(m) = self.disco_al_lavoro() else { return };
        let ora = (m.adesso)();
        {
            let mut d = self.disco.dentro.borrow_mut();
            let vera = d.inattivita.vera(inattivo, Instant::now());
            d.letture = (vera, schermo_intero);
            if d.stato == Stato::Pronta && !(0..OGNI_SPAZIO).contains(&(ora - d.spazio_letto)) {
                d.spazio_letto = ora;
                d.chiedi(Lavoro::Spazio);
            }
        }
        self.disco_senza_risposta();
        self.disco_prossimo_ordine();
        self.disco_riparti();
        self.disco_muovi();
    }

    /// Chi eseguiva l'ordine in corso non c'è più, e nessuno dirà com'è andata. Si aspettano due giri: può essere già in arrivo.
    fn disco_senza_risposta(&self) {
        let (occupate, uscite) = self.disco.mezzi.borrow().as_ref().map_or((false, false), |m| {
            // Se non ci sono ancora, le sta avviando il thread dei lavori.
            blocca(&m.posto).azioni.as_ref().map_or((false, false), |a| (a.occupata(), a.uscita()))
        });
        // Finché si legge possono essere quelle dell'accensione prima, o dello sguardo: l'ordine non l'hanno mai avuto.
        let uscite = uscite && self.disco.dentro.borrow().stato != Stato::Leggo;
        let perso = {
            let mut d = self.disco.dentro.borrow_mut();
            let muto = d.in_corso && !occupate && (uscite || d.officina.as_ref().is_none_or(Officina::finita));
            std::mem::replace(&mut d.muto, muto) && muto
        };
        if perso {
            self.disco.dentro.borrow_mut().muto = false;
            self.disco_ordine_finito(None, None, carta::NON_SO);
            self.disco_mostra();
        }
    }

    fn disco_al_lavoro(&self) -> Option<Arc<Mezzi>> {
        self.disco.dentro.borrow().officina.as_ref()?;
        self.disco.mezzi.borrow().clone()
    }

    /// Avvia, sospende o riprende il giro, se è il momento.
    fn disco_muovi(&self) {
        let Some(m) = self.disco_al_lavoro() else { return };
        let ora = (m.adesso)();
        {
            let d = self.disco.dentro.borrow();
            let manca = d.riguarda - ora;
            if !matches!(d.stato, Stato::Pronta | Stato::Rifiutata(_)) || d.giro.is_none() && (1..=ATTESA_MASSIMA).contains(&manca) {
                return;
            }
        }
        let azione = self.disco_occupato();
        let focus = Some(self.focus_in_corso());
        let (a_corrente, ram_libera) = (m.pc)();
        let cambiato = {
            let mut d = self.disco.dentro.borrow_mut();
            let (inattivo, schermo_intero) = d.letture;
            let giro = d.giro.as_ref().map(|g| GiroInCorso { sospeso: g.sospeso });
            let Some(quando) = &d.quando else { return };
            let s = Situazione { quando, storia: &d.storia, inattivo, a_corrente, focus, schermo_intero, ram_libera, chiesto: d.chiesto, giro, azione };
            let (lavoro, sospeso) = match mossa(&s, ora) {
                Mossa::Niente { fino } => {
                    d.riguarda = ora.saturating_add(fino.as_secs() as i64);
                    return;
                }
                Mossa::Avvia => {
                    d.giro = Some(GiroVisto { sospeso: None, file: 0 });
                    (Lavoro::Giro, None)
                }
                Mossa::Pausa => (Lavoro::Pausa, Some(Sospeso::DaSolo)),
                Mossa::Riprendi => (Lavoro::Riprendi, None),
            };
            if let Some(g) = &mut d.giro {
                g.sospeso = sospeso;
            }
            if !d.chiedi(lavoro) {
                (d.giro, d.chiesto, d.riguarda, d.nota) = (None, false, ora + ASPETTA, carta::giro_non_parte(NonParte::NonAvviato));
            }
            true
        };
        if cambiato {
            self.disco_mostra();
        }
    }

    /// «Controlla ora».
    pub fn disco_controlla_ora(&self) {
        let morte = self.disco.mezzi.borrow().as_ref().is_some_and(|m| blocca(&m.posto).azioni.as_ref().is_some_and(|a| a.uscita()));
        let da_capo = {
            let mut d = self.disco.dentro.borrow_mut();
            d.nota = "";
            d.riguarda = 0;
            d.chiesto = true;
            if matches!(d.stato, Stato::Ferma(..) | Stato::Rifiutata(_)) {
                d.chiedi(Lavoro::Leggi);
            }
            // Uno dei due thread non c'è più, o la cartella dei dati può essere tornata a posto. Mentre si legge le azioni uscite
            // sono quelle di prima.
            d.officina.as_ref().is_some_and(|o| o.finita() || morte && d.stato != Stato::Leggo) || matches!(d.stato, Stato::SenzaDati(_))
        };
        if da_capo {
            self.disco_da_capo();
        }
        self.disco_muovi();
        self.disco_mostra();
    }

    /// La persona sospende il giro in corso: riprende solo lei.
    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_sospendi(&self) {
        {
            let mut d = self.disco.dentro.borrow_mut();
            let Some(g) = &mut d.giro else { return };
            g.sospeso = Some(Sospeso::DallaPersona);
            d.chiesto = false;
            d.chiedi(Lavoro::Pausa);
        }
        self.disco_mostra();
    }

    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_riprendi(&self) {
        self.disco_controlla_ora();
    }

    /// Il giro finisce con ciò che ha trovato finora.
    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_ferma(&self) {
        let mut d = self.disco.dentro.borrow_mut();
        d.chiesto = false;
        d.chiedi(Lavoro::Ferma);
    }

    /// La risposta della persona a una proposta che vede, data dalla pagina e solo da lì.
    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_risposta(&self, chiave: &str, risposta: RispostaDisco) -> Accolta {
        let ora = self.disco.mezzi.borrow().as_ref().map_or(0, |m| (m.adesso)());
        let esito = {
            let mut d = self.disco.dentro.borrow_mut();
            d.conferma = None;
            let trovata = d.proposte.iter().position(|p| p.chiave == chiave);
            match (trovata, risposta) {
                (None, _) => Accolta::NonCePiu,
                (Some(i), RispostaDisco::Si { tieni }) => {
                    let p = &d.proposte[i];
                    let tieni = tieni.or(p.tieni);
                    if da_togliere(p, tieni).is_none() {
                        Accolta::NonSiPuo
                    } else if p.genere == Genere::Sposta {
                        let p = d.proposte.remove(i);
                        d.accoda(Ordine::Proposta(Box::new(p), None));
                        Accolta::Si
                    } else {
                        d.conferma = Some((chiave.to_owned(), tieni));
                        Accolta::DaConfermare
                    }
                }
                (Some(i), no) => {
                    let r = if no == RispostaDisco::No { Risposta::No } else { Risposta::piu_tardi(ora) };
                    if d.chiedi(Lavoro::Rispondi(Box::new(d.proposte[i].clone()), r)) {
                        d.proposte.remove(i);
                        Accolta::Si
                    } else {
                        d.nota = carta::RISPOSTA_NON_PRESA;
                        Accolta::NonSiPuo
                    }
                }
            }
        };
        self.disco_accolta();
        esito
    }

    /// Il secondo sì, per i file che vanno nel Cestino: vale solo per la proposta e la copia di cui si è appena chiesto.
    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_conferma(&self, chiave: &str, tieni: Option<usize>) -> Accolta {
        let esito = {
            let mut d = self.disco.dentro.borrow_mut();
            let chiesta = d.conferma.take();
            let trovata = d.proposte.iter().position(|p| p.chiave == chiave);
            match (chiesta, trovata) {
                (Some((c, t)), Some(i)) if c == chiave && t == tieni.or(d.proposte[i].tieni) => {
                    let p = d.proposte.remove(i);
                    d.accoda(Ordine::Proposta(Box::new(p), t));
                    Accolta::Si
                }
                _ => Accolta::NonCePiu,
            }
        };
        self.disco_accolta();
        esito
    }

    /// La persona ci ripensa.
    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_annulla(&self) {
        self.disco.dentro.borrow_mut().conferma = None;
        self.disco_mostra();
    }

    /// Rimette a posto un'azione del registro; `da` è il suo. Se non si può, non parte niente e lo si dice.
    #[allow(dead_code)] // tolto in I2, Task 8
    pub fn disco_rimetti(&self, id: u64, da: &str) {
        {
            let mut d = self.disco.dentro.borrow_mut();
            let ordine = Ordine::Rimetti { id, nome: nome_a_schermo(da) };
            if d.coda.iter().any(|(_, o)| *o == ordine) {
                return;
            }
            if d.officina.is_some() {
                d.accoda(ordine);
            } else {
                d.non_fatto(&ordine, carta::NON_LAVORO);
                d.nota = carta::NON_LAVORO;
            }
        }
        self.disco_accolta();
    }

    fn disco_accolta(&self) {
        self.disco_prossimo_ordine();
        self.disco_voce_proposte(false);
        self.disco_mostra();
        self.aggiornamento_segui();
    }

    /// Dà il primo ordine in coda, se non ce n'è uno in corso.
    fn disco_prossimo_ordine(&self) {
        let Some(m) = self.disco_al_lavoro() else { return };
        let ora = (m.adesso)();
        let dato = {
            let mut d = self.disco.dentro.borrow_mut();
            // Più lontano di così è cambiato l'orologio.
            if d.in_corso || (1..=ASPETTA).contains(&(d.ritenta - ora)) {
                return;
            }
            let Some((n, o)) = d.coda.front().cloned() else { return };
            (d.in_corso, d.muto) = (true, false);
            // Perché non si è fatto quello prima resta: lo si deve poter leggere.
            if d.nota == carta::ASPETTO {
                d.nota = "";
            }
            d.chiedi(Lavoro::Esegui(n, o))
        };
        if !dato {
            self.disco_ordine_finito(None, None, carta::NON_LAVORO);
        }
    }

    /// Una notizia dal thread dei lavori.
    pub fn disco_arrivato(&self, accensione: u64, n: Notizia) {
        if accensione != self.disco.accensione.get() {
            // Di prima dello spegnimento. «Installa» però può aspettare che quel file sia finito.
            if matches!(n, Notizia::Azioni(_, NovitaAzioni::Finita { .. } | NovitaAzioni::NonPartita(_))) {
                self.aggiornamento_segui();
            }
            return;
        }
        let ora = self.disco.mezzi.borrow().as_ref().map_or(0, |m| (m.adesso)());
        match n {
            Notizia::Stato { stato, storia, quando } => {
                let mut d = self.disco.dentro.borrow_mut();
                (d.stato, d.storia) = (stato, storia);
                d.quando = quando.or(d.quando.take());
                if !matches!(d.stato, Stato::Pronta | Stato::Rifiutata(_)) {
                    // Ciò che si proponeva veniva da impostazioni che non valgono più.
                    d.proposte.clear();
                    (d.conferma, d.chiesto) = (None, false);
                }
                drop(d);
                self.disco_voce_proposte(false);
            }
            Notizia::Spazio { spazio, poco, avvisa } => self.disco_spazio(spazio, poco, avvisa, ora),
            Notizia::GiroNonParte(no) => {
                let mut d = self.disco.dentro.borrow_mut();
                d.giro = None;
                if matches!(no, NonParte::Occupato(_) | NonParte::Chiuso) {
                    d.riguarda = ora + ASPETTA;
                } else {
                    (d.chiesto, d.riguarda, d.nota) = (false, 0, carta::giro_non_parte(no));
                }
            }
            Notizia::GiroChiuso => {
                let mut d = self.disco.dentro.borrow_mut();
                (d.giro, d.riguarda) = (None, 0);
            }
            Notizia::Avanza(file) => {
                match &mut self.disco.dentro.borrow_mut().giro {
                    Some(g) => g.file = file,
                    None => return,
                }
                return self.scrivi_pagina_disco();
            }
            Notizia::GiroFinito { visita, storia, rifiutata } => {
                let mut d = self.disco.dentro.borrow_mut();
                if d.chiesto && visita.is_none() && rifiutata.is_none() {
                    d.nota = carta::NON_FINITO;
                }
                (d.giro, d.chiesto, d.riguarda, d.storia) = (None, false, 0, storia);
                if let Some(v) = visita {
                    (d.visita, d.nota) = (Some(v), "");
                    if matches!(d.stato, Stato::Rifiutata(_)) {
                        d.stato = Stato::Pronta;
                    }
                }
                if let Some(s) = rifiutata {
                    d.stato = s;
                    d.proposte.clear();
                    (d.visita, d.conferma) = (None, None);
                    drop(d);
                    self.disco_voce_proposte(false);
                }
            }
            Notizia::DaRifare => {
                {
                    let mut d = self.disco.dentro.borrow_mut();
                    d.proposte.clear();
                    (d.visita, d.conferma) = (None, None);
                }
                self.disco_voce_proposte(false);
            }
            Notizia::Proposte { proposte, nuovo } => {
                {
                    let mut d = self.disco.dentro.borrow_mut();
                    // Quelle già approvate non si chiedono di nuovo.
                    let da_chiedere = proposte.into_iter().filter(|p| !d.coda.iter().any(|o| matches!(o, (_, Ordine::Proposta(q, _)) if q.chiave == p.chiave)));
                    d.proposte = da_chiedere.collect();
                    let c_e = d.conferma.as_ref().is_none_or(|(c, _)| d.proposte.iter().any(|p| p.chiave == *c));
                    if !c_e {
                        d.conferma = None;
                    }
                }
                self.disco_voce_proposte(nuovo);
            }
            Notizia::Ordine(n, ComeVa::Aspetta) | Notizia::Azioni(n, NovitaAzioni::NonPartita(PercheNo::NonParte(NonParte::Occupato(_)))) => {
                let mut d = self.disco.dentro.borrow_mut();
                if !d.e_in_corso(Some(n)) {
                    return;
                }
                (d.in_corso, d.ritenta, d.nota) = (false, ora + ASPETTA, carta::ASPETTO);
            }
            Notizia::Ordine(n, ComeVa::No(perche)) => self.disco_ordine_finito(Some(n), None, perche),
            Notizia::Azioni(n, a) => self.disco_azioni(n, a),
            Notizia::Ritrovati(in_coda) => {
                let (titolo, dettaglio) = ("Un file toccato da Disco è da controllare", "Accendi Disco per sapere che cosa gli è successo.");
                let v = voce_disco(ID_DISCO_RITROVATO, Livello::Attenzione, titolo.into(), dettaglio.into(), Instant::now());
                self.metti_voce_tipo(v, Some(TipoAvviso::DiscoProposte), true);
                if self.attese.borrow().contiene(ID_DISCO_RITROVATO) {
                    let _ = in_coda.send(());
                }
                return;
            }
        }
        self.disco_riparti();
        self.disco_muovi();
        self.disco_mostra();
    }

    fn disco_azioni(&self, numero: u64, n: NovitaAzioni) {
        let mut d = self.disco.dentro.borrow_mut();
        match n {
            NovitaAzioni::Cambiata { azione, evento } => {
                d.verifico = false;
                let rimettevo = d.indietro.remove(&azione.id);
                if azione.indietro {
                    d.indietro.insert(azione.id);
                }
                if [carta::NON_SI_SCRIVE, carta::RICEVUTA_NON_SI_LEGGE].contains(&d.nota) {
                    d.nota = "";
                }
                let interrotto = rimettevo && azione.stato == StatoAzione::Fatta && evento.is_none();
                let frase = if interrotto { Some(carta::NON_RIMESSO.into()) } else { carta::com_e_andata(&azione, evento.as_ref()) };
                if let Some(frase) = frase {
                    let nome = nome_a_schermo(azione.da.rsplit('\\').next().unwrap_or_default());
                    d.esiti.retain(|e| e.id != Some(azione.id));
                    d.aggiungi_esito(EsitoFile { id: Some(azione.id), nome, frase });
                }
            }
            NovitaAzioni::RegistroNonSiScrive { .. } => d.nota = carta::NON_SI_SCRIVE,
            NovitaAzioni::RicevutaNonSiLegge(_) => d.nota = carta::RICEVUTA_NON_SI_LEGGE,
            NovitaAzioni::Verifico(a) => {
                d.verifico = true;
                if a.indietro {
                    d.indietro.insert(a.id);
                }
            }
            NovitaAzioni::Finita { intera } => {
                drop(d);
                self.disco_ordine_finito(Some(numero), Some(true), if intera { "" } else { carta::INTERROTTO });
            }
            NovitaAzioni::NonPartita(p) => {
                drop(d);
                self.disco_ordine_finito(Some(numero), Some(false), carta::non_partita(p));
            }
            NovitaAzioni::Elenco(_) | NovitaAzioni::DaAvvisare(_) => {}
        }
    }

    /// L'ordine in corso non lo è più. `numero`: quello di chi risponde; `None` = lo decide isola. `toccati`: vero se era partito, e di ogni suo file si è detto com'è andata; se no la
    /// `nota` resta anche fra gli esiti, coi suoi file.
    fn disco_ordine_finito(&self, numero: Option<u64>, toccati: Option<bool>, nota: &'static str) {
        {
            let mut d = self.disco.dentro.borrow_mut();
            if !d.e_in_corso(numero) {
                // Una risposta arrivata quando non la si aspettava più.
                return;
            }
            if let Some((_, o)) = d.coda.pop_front().filter(|_| toccati != Some(true)) {
                d.non_fatto(&o, nota);
            }
            (d.in_corso, d.riguarda) = (false, 0);
            if !nota.is_empty() {
                d.nota = nota;
            }
            if let Some(toccati) = toccati {
                d.chiedi(Lavoro::Eseguito { toccati });
            }
        }
        self.disco_prossimo_ordine();
        self.aggiornamento_segui();
    }

    fn disco_spazio(&self, spazio: Option<Spazio>, poco: bool, avvisa: bool, ora: i64) {
        {
            let mut d = self.disco.dentro.borrow_mut();
            (d.spazio, d.poco, d.spazio_letto) = (spazio, poco, ora);
        }
        if !poco {
            self.togli_voce(ID_DISCO_SPAZIO);
        }
        if let Some(s) = spazio.filter(|_| avvisa) {
            self.togli_voce(ID_DISCO_SPAZIO);
            let v = voce_disco(ID_DISCO_SPAZIO, Livello::Attenzione, "Spazio quasi finito".into(), format!("Restano {} liberi.", quanto(s.libero)), Instant::now());
            self.metti_voce_tipo(v, Some(TipoAvviso::DiscoSpazio), true);
        }
    }

    /// La voce in Coda: una per giro. Fra un giro e l'altro cala soltanto, e tolta dalla persona non torna.
    fn disco_voce_proposte(&self, nuovo: bool) {
        let (n, byte) = {
            let d = self.disco.dentro.borrow();
            let libera = |p: &&Proposta| matches!(p.genere, Genere::Installer | Genere::Doppioni);
            (d.proposte.len(), d.proposte.iter().filter(libera).map(|p| p.byte).sum::<u64>())
        };
        if nuovo || n == 0 {
            self.togli_voce(ID_DISCO_PROPOSTE);
        }
        let c_e = self.attese.borrow().contiene(ID_DISCO_PROPOSTE);
        if n > 0 && (nuovo || c_e) {
            let dettaglio = if byte > 0 { format!("Puoi liberare {}.", quanto(byte)) } else { "Guardale quando vuoi.".into() };
            let v = voce_disco(ID_DISCO_PROPOSTE, Livello::Informazione, carta::quante(n), dettaglio, Instant::now());
            self.metti_voce_tipo(v, Some(TipoAvviso::DiscoProposte), nuovo);
        }
    }

    /// La carta e, se è aperta, la pagina.
    fn disco_mostra(&self) {
        let nuova = carta::riassunto(&self.disco.dentro.borrow().vista());
        for m in self.moduli_vivi.borrow_mut().iter_mut() {
            if let Some(d) = (m.as_mut() as &mut dyn Any).downcast_mut::<ModuloDisco>() {
                d.carta = nuova.clone();
            }
        }
        self.moduli_aggiorna(DISCO.id);
        self.scrivi_pagina_disco();
    }

    /// Un'azione della carta o della pagina.
    pub(super) fn disco_azione(&self, azione: &str) {
        match azione {
            carta::IMPOSTA => {
                self.chiedi_impostazioni();
            }
            carta::CONTROLLA => self.disco_controlla_ora(),
            _ => eprintln!("azione di Disco sconosciuta"),
        }
    }

    /// Un pulsante di una voce: apre, o toglie. Non approva mai niente.
    pub(super) fn disco_azione_voce(&self, voce: &str, pulsante: &str) {
        match pulsante {
            PULSANTE_IMPOSTAZIONI => {
                self.chiedi_impostazioni();
            }
            PULSANTE_APRI => {
                let pannello = self.pannello.borrow().upgrade();
                if let Some(p) = pannello {
                    p.invoke_vai_alla_vista(DISCO.id.into());
                }
            }
            _ => {}
        }
        self.togli_voce(voce);
    }

    pub(super) fn risposte_disco(&self) -> Vec<crate::ricerca::Risposta> {
        let d = self.disco.dentro.borrow();
        if d.officina.is_none() || d.proposte.is_empty() {
            return Vec::new();
        }
        vec![crate::ricerca::Risposta { modulo: DISCO.id, parole: &["proposte", "doppioni", "pulizia"], testo: format!("Disco: {}", carta::quante(d.proposte.len())) }]
    }

    /// La pagina si apre o si chiude.
    pub(super) fn disco_pagina_da_capo(&self) {
        if let Some(p) = self.pannello.borrow().upgrade().filter(|p| !p.get_disco_sintesi().titolo.is_empty()) {
            p.set_disco_sintesi(Default::default());
            p.set_disco_stato(Default::default());
        }
        self.scrivi_pagina_disco();
    }

    fn scrivi_pagina_disco(&self) {
        if self.pagina_aperta.get() != Some(DISCO.id) {
            return;
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return };
        let (sintesi, stato) = {
            let d = self.disco.dentro.borrow();
            (carta::sintesi(&d.vista()), pagina(&d))
        };
        if p.get_disco_sintesi() != sintesi {
            p.set_disco_sintesi(sintesi);
        }
        if p.get_disco_stato() != stato {
            p.set_disco_stato(stato);
        }
    }
}

/// La pagina, finché non ci sono le proposte da guardare (Task 8): a che punto è, e che cosa manca.
fn pagina(d: &Dentro) -> StatoPaginaUi {
    let imposta = Some((carta::IMPOSTA, "Apri Impostazioni"));
    let guasto = |(frase, sotto): (String, String)| carta::centro(TipoStatoPaginaUi::FuoriServizio, &frase, format!("{sotto} {}", d.nota).trim_end(), imposta);
    let vuoto = |frase: &str, sotto: &str| {
        let verifico = if d.verifico { "Sto cercando un file di un'azione rimasta a metà." } else { "" };
        let sotto: Vec<_> = [sotto, d.nota, verifico].into_iter().filter(|s| !s.is_empty()).collect();
        carta::centro(TipoStatoPaginaUi::Vuoto, frase, &sotto.join(" "), None)
    };
    match &d.stato {
        Stato::DaImpostare => carta::centro(
            TipoStatoPaginaUi::PrimoAvvio,
            "Disco non è ancora impostato",
            "Finché non scegli le cartelle da guardare non leggo niente.",
            imposta,
        ),
        Stato::Leggo => vuoto("Leggo le impostazioni", ""),
        Stato::SenzaDati(e) => guasto(carta::dati_rifiutati(*e)),
        Stato::Ferma(m, _) => guasto(carta::perche_fermo(m)),
        Stato::Rifiutata(quale) => guasto(carta::cartella_rifiutata(quale.clone())),
        Stato::Pronta if !d.coda.is_empty() => vuoto(if d.in_corso { "Sistemo i file" } else { "I file aspettano" }, ""),
        Stato::Pronta if d.giro.is_some() => {
            let g = d.giro.as_ref().map_or((None, 0), |g| (g.sospeso, g.file));
            vuoto(if g.0.is_some() { "Controllo sospeso" } else { "Controllo in corso" }, &format!("{} file guardati.", g.1))
        }
        Stato::Pronta if d.storia.fermo() => vuoto("Gli ultimi controlli non sono arrivati in fondo", "Non ne comincio altri da solo: premi «Controlla ora» per riprovare."),
        Stato::Pronta => match &d.visita {
            None => vuoto("Ancora da controllare", "Lo faccio da solo quando non usi il PC, oppure premi «Controlla ora»."),
            Some(v) => {
                let visto = carta::visto(v.completo, v.doppioni, &v.contatori, &v.saltate);
                match d.proposte.len() {
                    0 => vuoto("Niente da proporre", &visto),
                    n => vuoto(&carta::quante(n), &format!("Per ora qui vedi solo quante sono: non ho toccato niente. {visto}")),
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agente_disco::config::Destinazione;
    use crate::agente_disco::processi::prove::{letta, Finti, Parte, LARGO};
    use crate::agente_disco::prove::Banco;
    use crate::ponte::test::{ponte_di_prova_con, Spegni};
    use disco_protocollo::azioni::{incarico_da_riga, riga_da_evento_azione, EventoAzione, Motivo, Ordine as OrdineDato};
    use disco_protocollo::{comando_da_riga, riga_da_evento, Comando, Evento, Gruppo, Nuvola, Scaricato, VoceFile, VERSIONE};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize};

    const ORA: i64 = 1_800_000_000;
    const GIORNO: i64 = 24 * 3600;
    const GB: u64 = 1 << 30;
    const ACCESO: &str = r#"{"moduli":[{"id":"disco","attivo":true}],"discoConfigurato":true}"#;
    const DA_IMPOSTARE: &str = r#"{"moduli":[{"id":"disco","attivo":true}]}"#;

    struct Scena {
        arrivi: Receiver<(u64, Notizia)>,
        finti: Arc<Finti>,
        ora: Arc<AtomicI64>,
        /// Quante volte si è chiesto di Windows.
        sistemi: Arc<AtomicUsize>,
        /// Su 100 GB.
        liberi: Arc<AtomicU64>,
        /// La cartella dei dati non si può usare.
        senza_dati: Arc<AtomicBool>,
        /// Il prossimo lavoro va in panico.
        rotto: Arc<AtomicBool>,
        /// Finché è preso la cartella dei dati non risponde.
        lento: Arc<Mutex<()>>,
        turno: Turno,
        posto: PostoComune,
        p: Rc<Ponte>,
        pillola: crate::Pillola,
        _spegni: Spegni,
        _t: tempfile::TempDir,
        b: Banco,
    }

    impl Drop for Scena {
        fn drop(&mut self) {
            // Prima che le cartelle spariscano.
            self.p.disco_modulo(false);
            let _ = chiudi_posto(&self.posto, Duration::from_secs(5));
        }
    }

    fn prova_su(b: Banco, config: &str) -> Scena {
        let (spegni, p, pillola, t) = ponte_di_prova_con(Some(config));
        let (manda, arrivi) = mpsc::channel();
        let finti = Arc::new(Finti::default());
        let ora = Arc::new(AtomicI64::new(ORA));
        let sistemi = Arc::new(AtomicUsize::new(0));
        let liberi = Arc::new(AtomicU64::new(92));
        let (turno, posto) = (Turno::default(), PostoComune::default());
        let (base, dati) = (b.base.clone(), b.dati());
        let (o, s, l) = (ora.clone(), sistemi.clone(), liberi.clone());
        let (senza_dati, rotto): (Arc<AtomicBool>, Arc<AtomicBool>) = Default::default();
        let (senza, si_rompe) = (senza_dati.clone(), rotto.clone());
        let lento: Arc<Mutex<()>> = Arc::default();
        let aspetta = lento.clone();
        p.disco_usa(Mezzi {
            sistema: Arc::new(move || {
                s.fetch_add(1, Ordering::SeqCst);
                assert!(!si_rompe.load(Ordering::SeqCst), "rotto apposta");
                Box::new(Banco::su(base.clone()))
            }),
            dati: Box::new(move |_| {
                drop(blocca(&aspetta));
                if senza.load(Ordering::SeqCst) { Err(ErroreDati::NelCloud) } else { Ok(dati.clone()) }
            }),
            programmi: || Some(Vec::new()),
            spazio: Box::new(move |_| Some(Spazio { libero: l.load(Ordering::SeqCst) * GB, totale: 100 * GB })),
            avviatore: finti.clone(),
            turno: turno.clone(),
            posto: posto.clone(),
            adesso: Box::new(move || o.load(Ordering::SeqCst)),
            pc: Box::new(|| (Some(true), Some(8 * GB))),
            torna: Box::new(move |g, n| drop(manda.send((g, n)))),
        });
        Scena { arrivi, finti, ora, sistemi, liberi, senza_dati, rotto, lento, turno, posto, p, pillola, _spegni: spegni, _t: t, b }
    }

    /// Acceso, configurato e pronto.
    fn pronta() -> Scena {
        let b = Banco::nuovo();
        letta(&b, |_| {});
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        s
    }

    impl Scena {
        /// Porta al ponte ciò che arriva, fino alla notizia che si aspetta.
        #[track_caller]
        fn fino(&self, quale: impl Fn(&Notizia) -> bool) {
            loop {
                let (g, n) = self.arrivi.recv_timeout(LARGO).expect("nessuna notizia");
                let lei = quale(&n);
                self.p.disco_arrivato(g, n);
                if lei {
                    return;
                }
            }
        }

        /// Ciò che è già arrivato.
        fn fino_a_vuoto(&self) {
            while let Ok((g, n)) = self.arrivi.recv_timeout(Duration::from_millis(100)) {
                self.p.disco_arrivato(g, n);
            }
        }

        fn passa(&self) {
            self.p.disco_giro(Some(Duration::from_secs(3600)), Some(false));
        }

        fn passano(&self, secondi: i64) {
            self.ora.fetch_add(secondi, Ordering::SeqCst);
        }

        /// Un giro che comincia da solo.
        #[track_caller]
        fn comincia(&self) -> Parte {
            let m = self.finti.nuovo();
            // Ciò che è cambiato senza dirlo si riguarda ogni minuto.
            self.passano(60);
            self.passa();
            m.dice(&riga_da_evento(&Evento::Pronto { versione: VERSIONE }));
            assert!(matches!(comando_da_riga(&m.riceve().expect("il motore è chiuso")), Ok(Comando::Avvia(_))));
            m
        }

        fn finisce(&self, m: &Parte, e: Esito) {
            m.dice(&riga_da_evento(&Evento::Esito(e)));
            m.esce();
            self.fino(|n| matches!(n, Notizia::Proposte { nuovo: true, .. }));
            self.fino(|n| matches!(n, Notizia::Spazio { .. }));
        }

        /// Un giro intero, un giorno dopo.
        fn giro(&self, e: Esito) {
            self.passano(GIORNO);
            let m = self.comincia();
            self.finisce(&m, e);
        }

        fn file(&self, nome: &str, impronta: &str) -> VoceFile {
            VoceFile { percorso: self.b.percorso(nome), byte: 5 << 20, modificato: ORA - 30 * GIORNO, nuvola: Nuvola::No, impronta: Some(impronta.into()) }
        }

        /// `n` doppioni, ognuno di due copie.
        fn doppioni(&self, n: usize) -> Esito {
            let coppia = |i| Gruppo { file: vec![self.file(&format!("prima/segreto{i}.bin"), &format!("a{i}")), self.file(&format!("seconda/segreto{i}.bin"), &format!("a{i}"))], byte_recuperabili: 0 };
            Esito { completo: true, doppioni: (0..n).map(coppia).collect(), ..Default::default() }
        }

        fn chiavi(&self) -> Vec<String> {
            self.p.disco.dentro.borrow().proposte.iter().map(|p| p.chiave.clone()).collect()
        }

        fn stato(&self) -> Stato {
            self.p.disco.dentro.borrow().stato.clone()
        }

        fn argomenti(&self) -> usize {
            self.finti.argomenti.lock().unwrap().len()
        }

        fn carta(&self) -> (String, String) {
            let r = self.p.moduli_vivi.borrow().iter().find(|m| m.identita().id == DISCO.id).unwrap().riassunto(Instant::now());
            (r.titolo, r.sec)
        }

        fn voce(&self, id: &str) -> Option<(String, String)> {
            self.p.attese.borrow().voce(id).map(|v| (v.titolo.clone(), v.dettaglio.clone()))
        }

        /// L'ordine che riceve un processo delle azioni, e tutti i suoi file rifiutati.
        #[track_caller]
        fn rifiuta_tutto(&self, a: &Parte) -> OrdineDato {
            a.dice(&riga_da_evento_azione(&EventoAzione::Pronto { versione: VERSIONE }));
            let ordine = incarico_da_riga(&a.riceve().expect("il processo è chiuso")).unwrap().ordine;
            let quanti = match &ordine {
                OrdineDato::Cestina { lotto, .. } | OrdineDato::Sposta { lotto, .. } => lotto.file.len(),
                OrdineDato::Rimetti { voci, .. } => voci.len(),
            };
            for indice in 0..quanti {
                let indice = indice as u32;
                a.dice(&riga_da_evento_azione(&EventoAzione::Rifiutato { indice, motivo: Motivo::InUso, ora_in: None, impronta: None, byte: None, perso: false }));
            }
            a.dice(&riga_da_evento_azione(&EventoAzione::Finito));
            a.esce();
            self.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Finita { .. })));
            self.fino(|n| matches!(n, Notizia::Spazio { .. }));
            ordine
        }
    }

    fn occupato(s: &Scena) -> bool {
        s.p.disco_occupato()
    }

    /// Chi aggiorna isola non lo trova acceso, e nemmeno chi cambia un altro modulo.
    #[test]
    fn disco_spento_di_serie() {
        for config in ["{}", r#"{"moduli":[{"id":"agenti"},{"id":"focus"},{"id":"musica"},{"id":"casa"},{"id":"pc"},{"id":"collegamenti"},{"id":"agenda"},{"id":"mail"}]}"#] {
            let s = prova_su(Banco::nuovo(), config);
            s.p.avvia_disco();
            s.p.cambia_modulo_attivo("focus", false);
            assert!(!s.p.casa.con_config(|c| attivo(&c.moduli, DISCO.id)), "{config}");
            assert!(!s.p.registro.borrow().moduli().iter().any(|m| m.id == DISCO.id && attivo(&s.p.casa.con_config(|c| c.moduli.clone()), m.id)));
            for _ in 0..3 {
                s.passano(GIORNO);
                s.passa();
            }
            s.p.disco_controlla_ora();
            assert_eq!((s.argomenti(), s.sistemi.load(Ordering::SeqCst)), (0, 0), "{config}");
            assert!(blocca(&s.posto).azioni.is_none() && s.arrivi.try_recv().is_err());
            assert!(std::fs::read_dir(s.b.dati()).unwrap().next().is_none(), "nessun file");
        }
    }

    /// Acceso senza averlo impostato: nemmeno una lettura, e la pagina lo dice.
    #[test]
    fn da_impostare_non_avvia_niente() {
        let s = prova_su(Banco::nuovo(), DA_IMPOSTARE);
        s.p.avvia_disco();
        s.passa();
        s.p.disco_controlla_ora();
        assert_eq!((s.argomenti(), s.sistemi.load(Ordering::SeqCst), s.stato()), (0, 0, Stato::DaImpostare));
        assert_eq!(s.carta(), ("—".into(), "Da impostare".into()));
        let pagina = pagina(&s.p.disco.dentro.borrow());
        assert_eq!((pagina.tipo, pagina.azione_id.as_str()), (TipoStatoPaginaUi::PrimoAvvio, carta::IMPOSTA));
    }

    /// Spento ma già impostato: si guarda una volta alle azioni rimaste a metà, e poi non resta niente.
    #[test]
    fn spento_guarda_una_volta_le_azioni_a_meta() {
        let b = Banco::nuovo();
        letta(&b, |_| {});
        let s = prova_su(b, r#"{"discoConfigurato":true}"#);
        s.p.avvia_disco();
        let entro = Instant::now() + LARGO;
        let finita = || blocca(&s.posto).azioni.as_ref().is_some_and(|a| a.chiudi(Duration::from_millis(20)));
        while !finita() {
            assert!(Instant::now() < entro, "le azioni restano aperte");
        }
        assert_eq!((s.argomenti(), s.stato()), (0, Stato::DaImpostare));
    }

    /// F6: il nono modulo va sulla seconda pagina della Griglia.
    #[test]
    fn nove_moduli_due_pagine() {
        let s = prova_su(Banco::nuovo(), DA_IMPOSTARE);
        s.p.avvia_disco();
        let p = crate::Pannello::new().unwrap();
        s.p.riempi(&p);
        s.p.moduli_nel_pannello(&p);
        let ids: Vec<String> = slint::Model::iter(&p.get_moduli()).map(|m| m.id.to_string()).collect();
        assert_eq!((ids.len(), ids.last().map(String::as_str)), (9, Some("disco")));
        let carte = |pagina| crate::moduli::panoramica::carte_della_pagina(pagina, ids.len());
        assert!(!carte(0).contains(&8) && carte(1).contains(&8), "{:?} {:?}", carte(0), carte(1));
    }

    #[test]
    fn spegnerlo_ferma_il_giro() {
        let s = pronta();
        let m = s.comincia();
        assert_eq!(s.carta().1, "Controllo in corso");
        s.p.cambia_modulo_attivo(DISCO.id, false);
        assert_eq!(m.riceve(), None, "lo stdin si chiude, e il motore esce");
        s.passano(GIORNO);
        s.passa();
        assert_eq!(s.argomenti(), 1);
    }

    #[test]
    fn esito_dopo_lo_spegnimento_si_butta() {
        let s = pronta();
        let g = s.p.disco.accensione.get();
        let (proposte, visita) = (Vec::new(), Visita { completo: true, ..Default::default() });
        s.p.cambia_modulo_attivo(DISCO.id, false);
        s.p.disco_arrivato(g, Notizia::GiroFinito { visita: Some(visita), storia: Storia::default(), rifiutata: None });
        s.p.disco_arrivato(g, Notizia::Proposte { proposte, nuovo: true });
        s.p.disco_arrivato(g, Notizia::Spazio { spazio: Some(Spazio { libero: 1, totale: 100 }), poco: true, avvisa: true });
        assert!(s.p.disco.dentro.borrow().visita.is_none());
        assert_eq!((s.voce(ID_DISCO_PROPOSTE), s.voce(ID_DISCO_SPAZIO)), (None, None));
    }

    /// Due sì alla stessa proposta danno un ordine solo; e per il Cestino ne serve un altro, della stessa cosa.
    #[test]
    fn si_una_volta_sola() {
        let s = pronta();
        s.giro(s.doppioni(1));
        let chiave = s.chiavi().remove(0);
        let si = |tieni| s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni });
        assert_eq!(s.p.disco_conferma(&chiave, Some(0)), Accolta::NonCePiu, "senza il primo sì");
        assert_eq!(s.p.disco_risposta("altra", RispostaDisco::Si { tieni: None }), Accolta::NonCePiu);
        assert_eq!(si(Some(7)), Accolta::NonSiPuo);
        assert_eq!(si(Some(0)), Accolta::DaConfermare);
        assert_eq!(s.p.disco_conferma(&chiave, Some(1)), Accolta::NonCePiu, "un'altra copia");
        assert!(!occupato(&s) && s.argomenti() == 1, "ancora nessun ordine");
        let a = s.finti.nuovo();
        assert_eq!(si(Some(1)), Accolta::DaConfermare);
        assert_eq!(s.p.disco_conferma(&chiave, Some(1)), Accolta::Si);
        assert_eq!((si(Some(1)), s.p.disco_conferma(&chiave, Some(1))), (Accolta::NonCePiu, Accolta::NonCePiu));
        assert!(occupato(&s));
        let OrdineDato::Cestina { genere: GenereLotto::Doppioni, lotto } = s.rifiuta_tutto(&a) else { panic!("un altro ordine") };
        assert_eq!(lotto.file.iter().map(|f| f.percorso.clone()).collect::<Vec<_>>(), [s.b.percorso("prima/segreto0.bin")]);
        assert_eq!(lotto.resta.map(|f| f.percorso), Some(s.b.percorso("seconda/segreto0.bin")));
        assert!(!occupato(&s) && s.chiavi().is_empty());
        assert_eq!(s.argomenti(), 2);
        assert_eq!(s.p.disco.dentro.borrow().esiti.iter().map(|e| e.nome.as_str()).collect::<Vec<_>>(), ["segreto0.bin"]);
    }

    /// Fra il giro e il sì le impostazioni sono cambiate: la copia sta in una cartella esclusa.
    #[test]
    fn cio_che_e_cambiato_non_si_tocca() {
        let s = pronta();
        s.giro(s.doppioni(1));
        let chiave = s.chiavi().remove(0);
        letta(&s.b, |c| c.escluse.push(s.b.cartella("prima")));
        s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None });
        assert_eq!(s.p.disco_conferma(&chiave, None), Accolta::Si);
        s.fino(|n| matches!(n, Notizia::Ordine(_, ComeVa::No(_))));
        assert_eq!((s.argomenti(), occupato(&s)), (1, false));
        assert_eq!(s.p.disco.dentro.borrow().nota, carta::CAMBIATA);
        assert_eq!(s.carta().1, "Ancora da controllare");
        // Stesse cartelle, ma ricalcolando manca proprio quella: non se ne prende un'altra al suo posto.
        let s = pronta();
        let mut e = s.doppioni(2);
        e.doppioni[1].file.iter_mut().for_each(|f| f.modificato -= 30 * GIORNO);
        s.giro(e);
        let nuova = |p: &Proposta| p.file[0].modificato == ORA - 30 * GIORNO;
        let chiave = s.p.disco.dentro.borrow().proposte.iter().find(|p| nuova(p)).unwrap().chiave.clone();
        s.ora.store(ORA - 30 * GIORNO + 3600, Ordering::SeqCst);
        s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None });
        assert_eq!(s.p.disco_conferma(&chiave, None), Accolta::Si);
        s.fino(|n| matches!(n, Notizia::Ordine(..) | Notizia::Azioni(..)));
        assert_eq!((s.argomenti(), occupato(&s), s.p.disco.dentro.borrow().nota), (1, false, carta::CAMBIATA));
        assert_eq!(s.chiavi().len(), 1);
    }

    /// Un'azione approvata chiude il giro, e finché non finisce non ne parte un altro.
    #[test]
    fn un_lavoro_alla_volta() {
        let s = pronta();
        s.giro(s.doppioni(1));
        let chiave = s.chiavi().remove(0);
        s.p.disco_controlla_ora();
        // Il giro chiesto adesso non ha un processo pronto: ne serve uno che resti in corso.
        s.fino(|n| matches!(n, Notizia::GiroNonParte(_)));
        s.passano(GIORNO);
        let m = s.comincia();
        let a = s.finti.nuovo();
        s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None });
        s.p.disco_conferma(&chiave, None);
        assert_eq!(m.riceve(), None, "il motore si chiude");
        m.esce();
        s.fino(|n| matches!(n, Notizia::GiroChiuso));
        let prima = s.argomenti();
        s.p.disco_controlla_ora();
        assert!(s.p.disco.dentro.borrow().giro.is_none(), "un'azione in corso");
        assert_eq!(s.carta().1, "Sistemo i file");
        let dopo = s.finti.nuovo();
        s.rifiuta_tutto(&a);
        assert!(s.p.disco.dentro.borrow().giro.is_some(), "finita, il giro chiesto riparte");
        dopo.dice(&riga_da_evento(&Evento::Pronto { versione: VERSIONE }));
        assert!(dopo.riceve().is_some());
        assert!(s.argomenti() > prima);
    }

    /// Il posto è di un altro: l'ordine aspetta, non si perde.
    #[test]
    fn posto_occupato_aspetta() {
        let s = pronta();
        s.giro(s.doppioni(1));
        let chiave = s.chiavi().remove(0);
        let altro = s.finti.nuovo();
        let c = letta(&s.b, |_| {});
        let g = Giro::avvia(&s.turno, &*s.finti, prepara(&c, &s.b.dati(), &s.b), Modi::default(), |_| {}).unwrap();
        s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None });
        s.p.disco_conferma(&chiave, None);
        s.fino(|n| matches!(n, Notizia::Ordine(_, ComeVa::Aspetta) | Notizia::Azioni(_, NovitaAzioni::NonPartita(_))));
        assert!(occupato(&s));
        assert_eq!(s.p.disco.dentro.borrow().nota, carta::ASPETTO);
        altro.esce();
        assert!(g.chiudi(LARGO));
        let a = s.finti.nuovo();
        s.passa();
        assert!(!s.p.disco.dentro.borrow().in_corso, "prima di un minuto no");
        s.passano(ASPETTA);
        s.passa();
        s.rifiuta_tutto(&a);
        assert!(!occupato(&s));
    }

    #[test]
    fn esclusa_mancante_ferma_e_nomina() {
        let b = Banco::nuovo();
        letta(&b, |c| c.escluse.push(b.cartella("Privata")));
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        let m = s.comincia();
        m.dice(&riga_da_evento(&Evento::Errore { codice: Codice::RadiceRifiutata, quale: Some(Quale::Esclusa(0)) }));
        m.esce();
        s.fino(|n| matches!(n, Notizia::GiroFinito { .. }));
        assert!(!format!("{:?}", s.stato()).contains("Privata"));
        assert_eq!(s.stato(), Stato::Rifiutata(Some((QualeCartella::Esclusa, "Privata".into()))));
        assert_eq!(s.carta(), ("Fermo".into(), "Serve una tua scelta".into()));
        assert!(pagina(&s.p.disco.dentro.borrow()).frase.contains("«Privata»"));
        s.passa();
        assert_eq!(s.argomenti(), 1, "non insiste");
        // Tornata, il giro dopo la trova.
        s.p.disco.dentro.borrow_mut().riguarda = 0;
        s.passano(GIORNO);
        let m = s.comincia();
        s.finisce(&m, Esito { completo: true, ..Default::default() });
        assert_eq!(s.stato(), Stato::Pronta);
    }

    /// Una configurazione sparita non è «mai impostato»: ci si ferma e lo si dice.
    #[test]
    fn configurazione_sparita_ferma() {
        let s = prova_su(Banco::nuovo(), ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Stato { .. }));
        assert!(matches!(s.stato(), Stato::Ferma(MotivoFermo::Manca, _)));
        s.passa();
        assert_eq!((s.argomenti(), s.carta().0), (0, "Fermo".into()));
        // Sparita con delle proposte in vista: spariscono anche loro, e un sì non trova più niente.
        let s = pronta();
        s.giro(s.doppioni(1));
        let chiave = s.chiavi().remove(0);
        std::fs::remove_file(s.b.dati().join("disco.json")).unwrap();
        s.p.disco_impostato();
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::Ferma(..), .. }));
        assert_eq!((s.chiavi().len(), s.voce(ID_DISCO_PROPOSTE)), (0, None));
        assert_eq!(s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None }), Accolta::NonCePiu);
    }

    /// Due giri con proposte: una voce sola in Coda, e fra uno e l'altro cala e basta.
    #[test]
    fn riepilogo_una_voce_per_giro() {
        let s = pronta();
        let toast = crate::sistema::notifiche::CHIAMATE_PROVA.with(Cell::get);
        s.giro(s.doppioni(3));
        assert_eq!(s.voce(ID_DISCO_PROPOSTE).unwrap().0, "3 proposte");
        assert_eq!(crate::sistema::notifiche::CHIAMATE_PROVA.with(Cell::get), toast, "solo in Coda");
        assert_eq!(s.carta(), ("3 proposte".into(), "92 GB liberi".into()));
        let chiavi = s.chiavi();
        assert_eq!(s.p.disco_risposta(&chiavi[0], RispostaDisco::No), Accolta::Si);
        s.fino(|n| matches!(n, Notizia::Proposte { nuovo: false, .. }));
        assert_eq!(s.voce(ID_DISCO_PROPOSTE).unwrap().0, "2 proposte");
        // Tolta, non torna fino al giro dopo.
        s.p.azione(ID_DISCO_PROPOSTE, crate::attenzione::PULSANTE_HO_CAPITO);
        assert_eq!(s.p.disco_risposta(&chiavi[1], RispostaDisco::PiuTardi), Accolta::Si);
        s.fino(|n| matches!(n, Notizia::Proposte { nuovo: false, .. }));
        assert_eq!(s.voce(ID_DISCO_PROPOSTE), None);
        s.giro(s.doppioni(3));
        let voci = s.p.attese.borrow().ordinate().iter().filter(|v| v.fonte == crate::attenzione::Fonte::Disco).count();
        assert_eq!((voci, s.voce(ID_DISCO_PROPOSTE).unwrap().0.as_str()), (1, "1 proposta"));
        s.giro(Esito { completo: true, ..Default::default() });
        assert_eq!(s.voce(ID_DISCO_PROPOSTE), None);
        assert_eq!(s.carta(), ("92 GB".into(), "Tutto in ordine".into()));
    }

    /// Una volta al giorno, anche se isola si riapre.
    #[test]
    fn spazio_una_volta_al_giorno() {
        let toast = || crate::sistema::notifiche::CHIAMATE_PROVA.with(Cell::get);
        let s = pronta();
        let prima = toast();
        let guarda = |s: &Scena| {
            s.passano(OGNI_SPAZIO);
            let m = s.finti.nuovo();
            s.passa();
            drop(m);
            s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        };
        s.liberi.store(9, Ordering::SeqCst);
        guarda(&s);
        assert_eq!(s.voce(ID_DISCO_SPAZIO), Some(("Spazio quasi finito".into(), "Restano 9 GB liberi.".into())));
        assert_eq!(s.carta(), ("9 GB liberi".into(), "Spazio quasi finito".into()));
        assert_eq!(toast(), prima + 1);
        guarda(&s);
        assert_eq!(toast(), prima + 1, "già detto");
        s.liberi.store(50, Ordering::SeqCst);
        guarda(&s);
        assert_eq!(s.voce(ID_DISCO_SPAZIO), None);
        s.liberi.store(9, Ordering::SeqCst);
        // Spento e riacceso, come riaprendo isola: lo ricorda il disco.
        s.p.cambia_modulo_attivo(DISCO.id, false);
        s.p.cambia_modulo_attivo(DISCO.id, true);
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        assert_eq!((toast(), s.voce(ID_DISCO_SPAZIO)), (prima + 1, None));
        s.passano(GIORNO);
        guarda(&s);
        assert_eq!(toast(), prima + 2);
    }

    /// Né nomi né percorsi nelle voci, nella carta e nella ricerca; e nessun pulsante che approvi.
    #[test]
    fn notifica_senza_nomi() {
        let s = pronta();
        s.liberi.store(5, Ordering::SeqCst);
        let e = Esito { scaricati: vec![Scaricato { file: s.file("prima/segreto.pdf", "b1"), sito: Some("segreto.example".into()), installer: None }], ..s.doppioni(2) };
        s.giro(e);
        assert!(!s.chiavi().is_empty());
        let mut testi = vec![s.carta().0, s.carta().1];
        for v in s.p.attese.borrow().ordinate().iter().filter(|v| v.fonte == crate::attenzione::Fonte::Disco) {
            testi.extend([v.id.clone(), v.titolo.clone(), v.dettaglio.clone()]);
            assert!(v.pulsanti.iter().all(|p| [PULSANTE_APRI, crate::attenzione::PULSANTE_HO_CAPITO].contains(&p.id.as_str())));
        }
        assert_eq!(testi.len(), 2 + 2 * 3, "tutte e due le voci");
        testi.extend(s.p.risposte_disco().into_iter().map(|r| r.testo));
        for t in testi {
            assert!(!t.contains("segreto") && !t.contains('\\') && !t.contains(".bin"), "{t}");
        }
        let _ = &s.pillola;
        s.p.azione(ID_DISCO_PROPOSTE, PULSANTE_APRI);
        assert_eq!((s.argomenti(), occupato(&s)), (1, false));
    }

    /// Spostare non elimina niente: basta un sì. L'ordine va nella cartella vista.
    #[test]
    fn spostare_basta_un_si() {
        let b = Banco::nuovo();
        b.cartella("Archivio");
        letta(&b, |c| {
            c.destinazioni = vec![Destinazione { id: "a".into(), nome: "Archivio".into(), percorso: b.percorso("Archivio"), volume: b.volume.borrow().clone(), extra: Default::default() }];
            for k in &mut c.categorie {
                (k.destinazione, k.sotto) = (Some("a".into()), String::new());
            }
        });
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        let f = s.file("prima/segreto.pdf", "b1");
        s.giro(Esito { completo: true, scaricati: vec![Scaricato { file: f, sito: None, installer: None }], ..Default::default() });
        let chiave = s.chiavi().pop().expect("la proposta");
        let a = s.finti.nuovo();
        assert_eq!(s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None }), Accolta::Si);
        let OrdineDato::Sposta { dove, .. } = s.rifiuta_tutto(&a) else { panic!("un altro ordine") };
        assert!(dove.starts_with(&s.b.percorso("Archivio")));
    }

    #[test]
    fn mai_una_copia_nel_cloud_ne_zero_copie() {
        let p = |nel_cloud: Vec<usize>, tieni| Proposta {
            chiave: "x".into(),
            genere: Genere::Doppioni,
            file: ["a", "b", "c"].map(|n| Prova { percorso: n.into(), byte: 1, modificato: 1, impronta: Some("aa".into()) }).to_vec(),
            tieni,
            nel_cloud,
            dove: None,
            byte: 1,
        };
        let nomi = |p: &Proposta, t| da_togliere(p, t).map(|(f, r)| (f.into_iter().map(|f| f.percorso).collect::<String>(), r.map(|r| r.percorso)));
        assert_eq!(nomi(&p(vec![], Some(0)), None), Some(("bc".into(), Some("a".into()))));
        assert_eq!(nomi(&p(vec![2], Some(0)), Some(1)), Some(("a".into(), Some("b".into()))));
        for (nel_cloud, tieni, scelta) in [(vec![2], Some(0), Some(2)), (vec![], Some(0), Some(3)), (vec![], None, None), (vec![1, 2], Some(0), None)] {
            assert_eq!(nomi(&p(nel_cloud, tieni), scelta), None);
        }
    }

    /// Rimettere va nella stessa coda, una volta sola; se non si può non parte niente.
    #[test]
    fn rimettere_solo_cio_che_si_puo() {
        let s = pronta();
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        assert_eq!(s.p.disco.dentro.borrow().coda.len(), 1);
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(PercheNo::NonSiRimette))));
        assert_eq!((s.argomenti(), occupato(&s)), (0, false));
        assert_eq!(s.p.disco.dentro.borrow().nota, carta::non_partita(PercheNo::NonSiRimette));
    }

    /// L'ora dell'ultimo input può tornare indietro: il PC non è fermo da più del vero.
    #[test]
    fn inattivita_che_salta_riparte_da_zero() {
        let (mut i, da) = (Inattivita::default(), Instant::now());
        let s = Duration::from_secs;
        assert_eq!(i.vera(Some(s(100)), da), Some(s(100)));
        assert_eq!(i.vera(Some(s(105)), da + s(5)), Some(s(105)));
        assert_eq!(i.vera(Some(s(900)), da + s(10)), Some(s(0)));
        assert_eq!(i.vera(Some(s(905)), da + s(15)), Some(s(5)));
        assert_eq!(i.vera(Some(s(1)), da + s(20)), Some(s(1)), "un tasto premuto");
        assert_eq!(i.vera(None, da + s(25)), None);
    }

    /// Riacceso subito, mentre chi guardava a modulo spento non ha finito: mai due insieme.
    #[test]
    fn mai_due_azioni_insieme() {
        let s = pronta();
        let prima = blocca(&s.posto).azioni.clone().unwrap();
        let m = s.p.disco.mezzi.borrow().clone().unwrap();
        assert!(matches!(metti_azioni(&m, &s.b.dati(), |_| {}), Err(NonMesse::CeNeSono)));
        sguardo(&m, 0);
        assert!(Arc::ptr_eq(&prima, blocca(&s.posto).azioni.as_ref().unwrap()) && !prima.uscita());
        s.p.cambia_modulo_attivo(DISCO.id, false);
        s.p.cambia_modulo_attivo(DISCO.id, true);
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        assert!(prima.uscita() && !Arc::ptr_eq(&prima, blocca(&s.posto).azioni.as_ref().unwrap()));
    }

    const SPENTO: &str = r#"{"discoConfigurato":true}"#;
    /// SHA-256 di «prova».
    const IMPRONTA: &str = "6258a5e0eb772911d4f92be5b5db0e14511edbe01d1d0ddd1d5a2cb9db9a56ba";

    /// Un'azione rimasta a metà, scritta nel registro da una versione che non segna gli avvisi.
    fn a_meta(b: &Banco, da: &str, a: &str) {
        let riga = serde_json::json!({
            "id": 5, "quando": ORA, "genere": "sposta", "da": da, "a": a, "byte": 5, "impronta": IMPRONTA, "stato": "toccata", "toccata": true, "ordine": 5, "voce": 0
        });
        std::fs::write(b.dati().join("disco-registro.jsonl"), format!("{riga}\n")).unwrap();
    }

    fn lascia_detto(b: &Banco, motivo: Motivo, ora_in: Option<String>) {
        let evento = EventoAzione::Rifiutato { indice: 0, motivo, ora_in, impronta: None, byte: None, perso: false };
        let riga = disco_protocollo::azioni::riga_da_ricevuta(&disco_protocollo::azioni::Ricevuta { ordine: 5, evento });
        std::fs::write(b.dati().join(disco_protocollo::azioni::RICEVUTA), format!("{riga}\n")).unwrap();
    }

    /// isola si apre col modulo spento. Falso = si richiude prima che ciò che si è trovato arrivi.
    fn apre(b: &Banco, arriva: bool) -> bool {
        let s = prova_su(Banco::su(b.base.clone()), SPENTO);
        s.p.avvia_disco();
        let entro = Instant::now() + LARGO;
        loop {
            let finito = blocca(&s.posto).azioni.as_ref().is_some_and(|a| a.uscita());
            while let Ok((g, n)) = s.arrivi.try_recv() {
                if arriva {
                    s.p.disco_arrivato(g, n);
                }
            }
            if finito {
                break;
            }
            assert!(Instant::now() < entro, "lo sguardo non finisce");
            std::thread::sleep(Duration::from_millis(2));
        }
        let voce = s.voce(ID_DISCO_RITROVATO);
        assert!(!format!("{voce:?}").contains("segreto"));
        voce.is_some()
    }

    /// Una volta sola, anche riaprendo; e di nuovo se si viene a sapere altro.
    #[test]
    fn ritrovato_si_dice_una_volta() {
        let b = Banco::nuovo();
        a_meta(&b, &b.percorso("segreto.bin"), &b.percorso("la/segreto.bin"));
        assert_eq!([apre(&b, true), apre(&b, true), apre(&b, true)], [true, false, false]);
        lascia_detto(&b, Motivo::Cambiato, Some(b.percorso("altrove/segreto.bin")));
        assert_eq!([apre(&b, true), apre(&b, true)], [true, false]);
    }

    /// isola si chiude prima che la voce arrivi in Coda: torna.
    #[test]
    fn ritrovato_non_si_perde() {
        for (motivo, ora_in) in [(Motivo::EliminatoPerSempre, None), (Motivo::Cambiato, Some("altrove/segreto.bin"))] {
            let b = Banco::nuovo();
            a_meta(&b, &b.percorso("segreto.bin"), "");
            lascia_detto(&b, motivo, ora_in.map(|p| b.percorso(p)));
            assert_eq!([apre(&b, false), apre(&b, true), apre(&b, true)], [false, true, false], "{motivo:?}");
        }
    }

    /// Il registro non si scrive: si avvisa lo stesso, e finché non si può segnare si ripete.
    #[test]
    fn ritrovato_col_registro_che_non_si_scrive() {
        let b = Banco::nuovo();
        a_meta(&b, &b.percorso("segreto.bin"), "");
        lascia_detto(&b, Motivo::EliminatoPerSempre, None);
        let registro = b.dati().join("disco-registro.jsonl");
        let sola_lettura = |si| {
            let mut permessi = std::fs::metadata(&registro).unwrap().permissions();
            permessi.set_readonly(si);
            std::fs::set_permissions(&registro, permessi).unwrap();
        };
        sola_lettura(true);
        let detti = [apre(&b, true), apre(&b, true)];
        sola_lettura(false);
        assert_eq!((detti, apre(&b, true), apre(&b, true)), ([true, true], true, false));
    }

    /// Un file già guardato si rilegge solo se qualcosa è cambiato, o se non lo si era potuto leggere.
    #[test]
    fn gia_guardato_non_si_rilegge() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = prova_su(Banco::nuovo(), SPENTO);
        s.b.cartella("la");
        let (da, a) = (s.b.percorso("segreto.bin"), s.b.percorso("la/segreto.bin"));
        for f in [&da, &a] {
            std::fs::write(f, "prova").unwrap();
        }
        a_meta(&s.b, &da, &a);
        let m = s.p.disco.mezzi.borrow().clone().unwrap();
        // Quante volte si va a leggere, e come resta.
        let guarda = || {
            let (manda, arrivi) = mpsc::channel();
            let Ok(azioni) = metti_azioni(&m, &s.b.dati(), move |n| drop(manda.send(n))) else { panic!() };
            azioni.elenco();
            let mut letti = 0;
            loop {
                match arrivi.recv_timeout(LARGO).unwrap() {
                    NovitaAzioni::Verifico(_) => letti += 1,
                    NovitaAzioni::Elenco(e) => {
                        assert!(azioni.chiudi(LARGO));
                        return (letti, e.unwrap()[0].stato);
                    }
                    _ => {}
                }
            }
        };
        let preso = std::fs::File::options().read(true).share_mode(0).open(&da).unwrap();
        assert_eq!([guarda(), guarda()], [(1, StatoAzione::NonSiSa); 2], "finché non si legge si riprova");
        drop(preso);
        assert_eq!([guarda(), guarda()], [(1, StatoAzione::NonSiSa), (0, StatoAzione::NonSiSa)]);
        std::fs::remove_file(&a).unwrap();
        assert_eq!(guarda(), (1, StatoAzione::Rifiutata(Motivo::NonRiuscito)));
    }

    /// Le voci degli esiti: nome e frase.
    fn esiti(s: &Scena) -> Vec<(String, String)> {
        s.p.disco.dentro.borrow().esiti.iter().map(|e| (e.nome.clone(), e.frase.clone())).collect()
    }

    fn sotto(s: &Scena) -> String {
        pagina(&s.p.disco.dentro.borrow()).sotto.to_string()
    }

    fn approva(s: &Scena, chiave: &str) {
        s.p.disco_risposta(chiave, RispostaDisco::Si { tieni: None });
        assert_eq!(s.p.disco_conferma(chiave, None), Accolta::Si);
    }

    /// Il primo non si fa, e il secondo comincia subito: del primo resta scritto quale file e perché.
    #[test]
    fn ordine_non_partito_resta_negli_esiti() {
        let s = pronta();
        let mut e = s.doppioni(2);
        e.doppioni[1].file.iter_mut().for_each(|f| f.modificato -= 30 * GIORNO);
        s.giro(e);
        let chiave = |giorni| s.p.disco.dentro.borrow().proposte.iter().find(|p| p.file[0].modificato == ORA - giorni * GIORNO).unwrap().chiave.clone();
        let (prima, seconda) = (chiave(30), chiave(60));
        s.ora.store(ORA - 30 * GIORNO + 3600, Ordering::SeqCst);
        let a = s.finti.nuovo();
        approva(&s, &prima);
        approva(&s, &seconda);
        s.fino(|n| matches!(n, Notizia::Ordine(_, ComeVa::No(_))));
        s.rifiuta_tutto(&a);
        let detti = esiti(&s);
        assert_eq!(detti[0], ("segreto0.bin".into(), carta::CAMBIATA.into()));
        assert_eq!((detti.len(), detti[1].0.as_str()), (2, "segreto1.bin"));
    }

    /// Un ordine solo a modulo fermo, in ogni modo in cui si ferma: resta negli esiti, e la pagina lo dice.
    #[test]
    fn ordine_a_modulo_fermo_si_legge() {
        // Le impostazioni spariscono fra il controllo e il sì.
        let s = pronta();
        s.giro(s.doppioni(1));
        std::fs::remove_file(s.b.dati().join("disco.json")).unwrap();
        approva(&s, &s.chiavi().remove(0));
        s.fino(|n| matches!(n, Notizia::Ordine(_, ComeVa::No(_))));
        assert!(matches!(s.stato(), Stato::Ferma(..)));
        assert_eq!(esiti(&s).iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["segreto0.bin"]);
        assert!(esiti(&s)[0].1.contains("non ho toccato niente") && sotto(&s).contains(&esiti(&s)[0].1), "{}", sotto(&s));
        // Una cartella rifiutata dal motore.
        let b = Banco::nuovo();
        letta(&b, |c| c.escluse.push(b.cartella("Privata")));
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        rifiuta_la_cartella(&s);
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(_))));
        assert!(matches!(s.stato(), Stato::Rifiutata(_)));
        let no = carta::non_partita(PercheNo::NonSiRimette);
        assert_eq!(esiti(&s), [("foto.bin".into(), no.into())]);
        assert!(sotto(&s).contains(no), "{}", sotto(&s));
    }

    fn rifiuta_la_cartella(s: &Scena) {
        let m = s.comincia();
        m.dice(&riga_da_evento(&Evento::Errore { codice: Codice::RadiceRifiutata, quale: Some(Quale::Esclusa(0)) }));
        m.esce();
        s.fino(|n| matches!(n, Notizia::GiroFinito { .. }));
    }

    /// Il tempo passa finché l'ordine non è più in corso.
    #[track_caller]
    fn finche_occupato(s: &Scena) {
        let entro = Instant::now() + Duration::from_secs(5);
        while occupato(s) {
            assert!(Instant::now() < entro, "in corso per sempre");
            while let Ok((g, n)) = s.arrivi.try_recv() {
                s.p.disco_arrivato(g, n);
            }
            s.passa();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Il thread dei lavori non c'è: un «Rimetti» non resta in corso, e si dice.
    #[test]
    fn senza_dati_l_ordine_non_resta_in_corso() {
        for subito in [true, false] {
            let b = Banco::nuovo();
            letta(&b, |_| {});
            let s = prova_su(b, ACCESO);
            s.senza_dati.store(true, Ordering::SeqCst);
            s.p.avvia_disco();
            if !subito {
                s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::SenzaDati(_), .. }));
            }
            s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
            finche_occupato(&s);
            s.fino_a_vuoto();
            assert_eq!(s.stato(), Stato::SenzaDati(ErroreDati::NelCloud));
            assert_eq!(esiti(&s).iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["foto.bin"]);
            assert!(sotto(&s).contains(&esiti(&s)[0].1), "{}", sotto(&s));
            // Riprovando non si perde.
            s.senza_dati.store(false, Ordering::SeqCst);
            s.p.disco_controlla_ora();
            s.fino(|n| matches!(n, Notizia::Spazio { .. }));
            assert_eq!((s.stato(), esiti(&s).len()), (Stato::Pronta, 1));
        }
    }

    #[test]
    fn panico_l_ordine_non_resta_in_corso() {
        let s = pronta();
        s.rotto.store(true, Ordering::SeqCst);
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        s.p.disco_rimetti(8, r"C:\inventata\altra.bin");
        finche_occupato(&s);
        let detti = esiti(&s);
        assert_eq!(detti.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["foto.bin", "altra.bin"]);
        assert!(!detti[0].1.contains("non ho toccato"), "del primo non si sa: {}", detti[0].1);
        assert!(detti[1].1.contains("non ho toccato"), "{}", detti[1].1);
        s.rotto.store(false, Ordering::SeqCst);
        s.p.disco_controlla_ora();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        assert_eq!(esiti(&s).len(), 2);
    }

    fn una(stato: StatoAzione, indietro: bool) -> crate::agente_disco::registro::Azione {
        let mut a: crate::agente_disco::registro::Azione = serde_json::from_value(serde_json::json!({
            "id": 5, "quando": 1, "genere": "installer", "da": r"C:\x\foto.bin", "a": "", "byte": 5, "impronta": "aa", "stato": "fatta",
            "oraIn": r"C:\$Recycle.Bin\$Rfoto.bin", "ordine": 5, "voce": 0
        }))
        .unwrap();
        (a.stato, a.indietro) = (stato, indietro);
        a
    }

    /// Il processo cade prima di toccare il file: del «Rimetti» si dice che non è riuscito.
    #[test]
    fn rimetti_mai_cominciato_si_dice() {
        let s = pronta();
        let cambiata = |stato, indietro| Notizia::Azioni(0, NovitaAzioni::Cambiata { azione: Box::new(una(stato, indietro)), evento: None });
        let g = s.p.disco.accensione.get();
        s.p.disco_arrivato(g, cambiata(StatoAzione::Fatta, false));
        assert_eq!(esiti(&s), [("foto.bin".into(), "Nel Cestino.".into())]);
        s.p.disco_arrivato(g, cambiata(StatoAzione::Cominciata, true));
        s.p.disco_arrivato(g, cambiata(StatoAzione::Fatta, false));
        assert!(esiti(&s).len() == 1 && esiti(&s)[0].1.starts_with("Non l'ho rimesso a posto"), "{:?}", esiti(&s));
    }

    /// Finché il registro non si scrive non c'è nessun esito, anche se il processo ha detto «fatto».
    #[test]
    fn registro_non_scritto_mai_fatta() {
        let s = pronta();
        let evento = Some(EventoAzione::Fatto { indice: 0, ora_in: r"C:\$Recycle.Bin\$Rfoto.bin".into(), impronta: "aa".into() });
        let n = NovitaAzioni::RegistroNonSiScrive { azione: Box::new(una(StatoAzione::Toccata, false)), evento };
        s.p.disco_arrivato(s.p.disco.accensione.get(), Notizia::Azioni(0, n));
        assert_eq!((esiti(&s), s.p.disco.dentro.borrow().nota), (Vec::new(), carta::NON_SI_SCRIVE));
    }

    /// A modulo fermo le proposte di prima spariscono da ogni parte, e un sì non trova più niente.
    #[test]
    fn cartella_rifiutata_toglie_le_proposte() {
        let b = Banco::nuovo();
        letta(&b, |c| c.escluse.push(b.cartella("Privata")));
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        s.giro(s.doppioni(2));
        let chiavi = s.chiavi();
        s.passano(GIORNO);
        rifiuta_la_cartella(&s);
        assert_eq!((s.chiavi().len(), s.voce(ID_DISCO_PROPOSTE), s.p.risposte_disco().len()), (0, None, 0));
        assert_eq!(s.p.disco_risposta(&chiavi[0], RispostaDisco::Si { tieni: None }), Accolta::NonCePiu);
    }

    /// Se non si può ricordare di aver avvisato, solo la carta: la notifica tornerebbe a ogni apertura.
    #[test]
    fn spazio_senza_poterlo_ricordare() {
        let toast = || crate::sistema::notifiche::CHIAMATE_PROVA.with(Cell::get);
        let s = pronta();
        let file = s.b.dati().join("disco-giri.json");
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).unwrap();
        let prima = toast();
        s.liberi.store(9, Ordering::SeqCst);
        let guarda = || {
            s.passano(OGNI_SPAZIO);
            let m = s.finti.nuovo();
            s.passa();
            drop(m);
            s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        };
        guarda();
        assert_eq!((toast(), s.voce(ID_DISCO_SPAZIO), s.carta().1.as_str()), (prima, None, "Spazio quasi finito"));
        std::fs::remove_dir(&file).unwrap();
        guarda();
        assert_eq!(toast(), prima + 1, "appena si può");
    }

    /// All'uscita le azioni si chiudono, e non se ne avviano altre.
    #[test]
    fn chiuso_il_posto_non_riparte() {
        let s = pronta();
        assert!(chiudi_posto(&s.posto, LARGO));
        s.p.disco_modulo(true);
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::SenzaDati(_), .. }));
        assert!(chiudi_posto(&s.posto, LARGO));
    }

    /// «Installa» aspetta che l'azione finisca, e lo dice.
    #[test]
    fn installa_aspetta_disco() {
        use crate::attenzione::ID_AGGIORNAMENTO;
        let b = crate::ponte::con_aggiornamento::test::Banco::nuovo();
        b.pronta("3.1.0");
        b.p.disco.dentro.borrow_mut().coda.push_back((1, Ordine::Rimetti { id: 1, nome: "a".into() }));
        b.p.aggiornamento_segui();
        assert_eq!((b.ui().installa_inerte, b.ui().avviso.as_str()), (true, "Disco sta finendo di spostare un file."));
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().1, ["Note"]);
        b.p.disco.dentro.borrow_mut().coda.clear();
        b.p.aggiornamento_segui();
        assert_eq!((b.ui().installa_inerte, b.ui().avviso.as_str()), (false, ""));
        assert_eq!(b.voce(ID_AGGIORNAMENTO).unwrap().1, ["Installa", "Note"]);
    }

    /// Sospeso da lei, il giro riprende solo quando lo dice lei.
    #[test]
    fn sospeso_dalla_persona_non_riprende_da_solo() {
        let s = pronta();
        let m = s.comincia();
        s.p.disco_sospendi();
        assert_eq!(comando_da_riga(&m.riceve().unwrap()), Ok(Comando::Pausa));
        s.passano(3600);
        s.passa();
        assert_eq!(s.p.disco.dentro.borrow().giro.as_ref().map(|g| g.sospeso), Some(Some(Sospeso::DallaPersona)));
        s.p.disco_riprendi();
        assert_eq!(comando_da_riga(&m.riceve().unwrap()), Ok(Comando::Riprendi));
        s.p.disco_ferma();
        assert_eq!(comando_da_riga(&m.riceve().unwrap()), Ok(Comando::Ferma));
    }

    /// Le azioni nel posto comune sono uscite.
    #[track_caller]
    fn finche_uscite(s: &Scena) {
        let entro = Instant::now() + LARGO;
        while !blocca(&s.posto).azioni.as_ref().is_some_and(|a| a.uscita()) {
            assert!(Instant::now() < entro, "le azioni restano aperte");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Il thread dei lavori va in panico.
    #[track_caller]
    fn si_rompe(s: &Scena) {
        s.rotto.store(true, Ordering::SeqCst);
        s.p.disco_impostato();
        let entro = Instant::now() + LARGO;
        while !s.p.disco.dentro.borrow().officina.as_ref().is_some_and(Officina::finita) {
            assert!(Instant::now() < entro, "non si è rotto");
            std::thread::sleep(Duration::from_millis(2));
        }
        s.rotto.store(false, Ordering::SeqCst);
    }

    /// Riacceso, la cartella dei dati risponde lenta: le azioni chiuse sono quelle di prima, e l'ordine non è interrotto.
    #[test]
    fn ordine_mentre_si_rilegge_non_e_interrotto() {
        let s = pronta();
        let lento = s.lento.clone();
        let tieni = lento.lock().unwrap();
        s.p.cambia_modulo_attivo(DISCO.id, false);
        finche_uscite(&s);
        s.p.cambia_modulo_attivo(DISCO.id, true);
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        for _ in 0..4 {
            s.passa();
        }
        assert_eq!((s.stato(), occupato(&s), esiti(&s)), (Stato::Leggo, true, Vec::new()));
        drop(tieni);
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(_))));
        assert_eq!(esiti(&s), [("foto.bin".into(), carta::non_partita(PercheNo::NonSiRimette).into())]);
    }

    /// La risposta di un ordine già chiuso non chiude quello che lavora adesso, e non lo fa aspettare.
    #[test]
    fn risposta_tardiva_non_chiude_un_altro_ordine() {
        let s = pronta();
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        let primo = s.p.disco.dentro.borrow().coda[0].0;
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(_))));
        s.p.disco_rimetti(8, r"C:\inventata\altra.bin");
        let g = s.p.disco.accensione.get();
        for tardi in [
            Notizia::Ordine(primo, ComeVa::Aspetta),
            Notizia::Ordine(primo, ComeVa::No(carta::CAMBIATA)),
            Notizia::Azioni(primo, NovitaAzioni::Finita { intera: true }),
            Notizia::Azioni(primo, NovitaAzioni::NonPartita(PercheNo::Fermato)),
            Notizia::Azioni(primo, NovitaAzioni::NonPartita(PercheNo::NonParte(NonParte::Chiuso))),
        ] {
            let detto = format!("{tardi:?}");
            s.p.disco_arrivato(g, tardi);
            let d = s.p.disco.dentro.borrow();
            assert_eq!((d.in_corso, d.coda.len(), d.esiti.len(), d.nota), (true, 1, 1, ""), "{detto}");
        }
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(_))));
        assert_eq!(esiti(&s).iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["foto.bin", "altra.bin"]);
        assert!(!occupato(&s));
    }

    /// Il thread dei lavori muore mentre le azioni hanno un file in mano: «Controlla ora» aspetta, e l'esito vero si legge.
    #[test]
    fn riavvio_aspetta_il_file_in_mano() {
        let s = pronta();
        s.giro(s.doppioni(1));
        let a = s.finti.nuovo();
        approva(&s, &s.chiavi().remove(0));
        a.dice(&riga_da_evento_azione(&EventoAzione::Pronto { versione: VERSIONE }));
        assert!(a.riceve().is_some());
        si_rompe(&s);
        let prima = s.p.disco.accensione.get();
        s.p.disco_controlla_ora();
        s.passa();
        assert_eq!((s.p.disco.accensione.get(), occupato(&s), esiti(&s)), (prima, true, Vec::new()));
        let mai = EventoAzione::Rifiutato { indice: 0, motivo: Motivo::InUso, ora_in: None, impronta: None, byte: None, perso: false };
        a.dice(&riga_da_evento_azione(&mai));
        a.dice(&riga_da_evento_azione(&EventoAzione::Finito));
        a.esce();
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Finita { .. })));
        assert_eq!(esiti(&s), [("segreto0.bin".into(), carta::perche(Motivo::InUso).into())]);
        // Finito, riparte da solo: la richiesta non va rifatta.
        s.passa();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        assert_eq!((s.stato(), esiti(&s).len()), (Stato::Pronta, 1));
        assert!(s.p.disco.accensione.get() > prima);
    }

    /// Muore solo il thread delle azioni: «Controlla ora» ne avvia un altro, e mai due insieme.
    #[test]
    fn riavvia_le_azioni_morte() {
        let s = pronta();
        let morte = blocca(&s.posto).azioni.clone().unwrap();
        assert!(morte.chiudi(LARGO));
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        s.fino(|n| matches!(n, Notizia::Ordine(..)));
        assert!(esiti(&s)[0].1.contains("non ho toccato niente"));
        s.p.disco_controlla_ora();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        let nuove = blocca(&s.posto).azioni.clone().unwrap();
        assert!(!Arc::ptr_eq(&morte, &nuove) && !nuove.uscita());
        s.p.disco_rimetti(7, r"C:\inventata\foto.bin");
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(PercheNo::NonSiRimette))));
        // Vive, non si riavviano.
        let prima = s.p.disco.accensione.get();
        s.p.disco_controlla_ora();
        assert_eq!(s.p.disco.accensione.get(), prima);
    }
}
