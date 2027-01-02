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
//! [`Ponte::disco_risposta`] apre la conferma, e solo [`Ponte::disco_conferma`] ordina. Mentre un permesso di Claude aspetta
//! nessun sì vale. Prima dell'ordine il giro si chiude, la
//! configurazione si rilegge e la proposta si ricalcola: se non è più la stessa non si tocca niente.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use disco_protocollo::azioni::{GenereLotto, Lotto, Prova};
use disco_protocollo::{Codice, Contatori, Esito, Quale};

use self::impostazioni::{svolgi, Cambio, CartellaScelta, Domanda, Impostazioni, Risultato};
use super::Ponte;
use crate::agente_disco::azioni::{self, Azioni, NovitaAzioni, PercheNo};
use crate::agente_disco::config::{allinea_confermata, conferma, leggi_con, sostituisci, torna_indietro, ConfigDisco, Conferma, Elenco, Letta, Lettura, MotivoFermo, Quando, Visto};
use crate::agente_disco::processi::{prepara, Avviatore, Giro, Modi, NonParte, NovitaGiro, QuestoProgramma, Turno, PAZIENZA};
use crate::agente_disco::proposte::{mete, nome_a_schermo, proposte, quanto, Arrivo, Genere, Intorno, Programma, Proposta, Risposta, Risposte};
use crate::agente_disco::quando::{aspetta, mossa, Attesa, GiroInCorso, Mossa, Situazione, Sospeso, Storia};
use crate::agente_disco::registro::{Azione, StatoAzione};
use crate::agente_disco::{cartella_dati, processi, CartellaNota, ErroreDati, Sistema, SistemaVero};
use crate::attenzione::{
    voce_disco, Livello, ID_DISCO_PROPOSTE, ID_DISCO_RITROVATO, ID_DISCO_SPAZIO, PULSANTE_APRI, PULSANTE_IMPOSTAZIONI,
};
use crate::avvisi::TipoAvviso;
use crate::moduli::disco::{self as carta, Punto, QualeCartella, Vista};
use crate::moduli::modulo::{attivo, Modulo};
use crate::moduli::{pagina_disco as vista, Identita, Riassunto, DISCO};
use crate::orologio::adesso_unix;
use crate::sistema::risorse::{self, Spazio};
use crate::{DiscoPulsanteTipo, DiscoVistaUi};

mod impostazioni;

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
type ScegliCartella = dyn Fn(Box<dyn FnOnce(Option<PathBuf>) + Send>) + Send + Sync;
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
    /// Lo tiene il thread dei lavori finché vive: due insieme scriverebbero gli stessi file.
    pub uno_solo: Mutex<()>,
    /// In secondi Unix.
    pub adesso: Box<dyn Fn() -> i64 + Send + Sync>,
    /// Corrente e memoria libera, solo quando servono.
    pub pc: Box<GuardaPc>,
    /// Apre Esplora file sulla cartella che contiene questo file, su un thread suo. Falso se non si apre.
    pub esplora: fn(&str) -> bool,
    /// Fa scegliere una cartella, su un thread suo: vedi `sistema::scegli_file`.
    pub scegli: Box<ScegliCartella>,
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
            uno_solo: Mutex::default(),
            adesso: Box::new(adesso_unix),
            pc: Box::new(|| (risorse::a_corrente(), risorse::ram_libera())),
            esplora: crate::sistema::esplora::mostra,
            scegli: Box::new(crate::sistema::scegli_file::scegli_cartella),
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
    Ferma(MotivoFermo, Visto),
    /// Il motore non accetta una cartella, col percorso com'è scritto nelle impostazioni.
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

impl Visita {
    /// Ha letto tutto ciò che doveva: solo allora si può dire che è tutto in ordine. Le cartelle nel cloud e i file recenti si
    /// saltano apposta.
    fn tutto(&self) -> bool {
        let c = &self.contatori;
        self.completo && self.saltate.is_empty() && (c.negati, c.cambiati, c.nomi_illeggibili) == (0, 0, 0)
    }
}

impl fmt::Debug for Visita {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { completo, doppioni, contatori, saltate } = self;
        f.debug_tuple("Visita").field(completo).field(doppioni).field(contatori).field(&saltate.len()).finish()
    }
}

/// Ciò che dice il thread dei lavori.
/// `Debug` non mostra nomi: ci pensano i tipi che li tengono.
#[derive(Debug)]
pub enum Notizia {
    Stato { stato: Stato, storia: Storia, quando: Option<Quando> },
    /// La cartella dell'utente.
    Casa(Casa),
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
    /// `mete`: per ogni spostamento, le altre cartelle in cui si può.
    Proposte { proposte: Vec<Proposta>, mete: HashMap<String, Vec<Arrivo>>, nuovo: bool },
    /// Falso se l'ultima risposta non si è potuta scrivere: vale finché isola è aperta.
    Risposte(bool),
    /// Una cosa chiesta in pagina non è riuscita.
    Nota(&'static str),
    /// Col numero dell'ordine.
    Ordine(u64, ComeVa),
    /// Col numero dell'ultimo ordine accettato: conta solo per `Finita` e `NonPartita`.
    Azioni(u64, NovitaAzioni),
    /// A modulo spento: di qualche file la persona dovrebbe sapere. Si risponde quando la voce è in Coda, e solo allora lo si segna.
    Ritrovati(Sender<()>),
    /// Com'è andata una lettura o una modifica delle impostazioni, col numero della richiesta.
    Impostazioni(u64, Box<Risultato>),
    /// La cartella scelta per le Impostazioni, o per quella che non si trova; col numero della richiesta.
    ImpostazioniScelta(u64, CartellaScelta),
    CartellaIndicata(u64, CartellaScelta),
}

/// La cartella dell'utente, vuota se non si sa. `Debug` non la mostra: ha il nome della persona.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Casa(String);

impl fmt::Debug for Casa {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Casa")
    }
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
    /// Con la copia che resta, e la cartella se per questa volta la persona ne ha scelta un'altra.
    Proposta(Box<Proposta>, Option<usize>, Option<Arrivo>),
    /// Ogni azione col nome da mostrare.
    Rimetti(Vec<(u64, String)>),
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
    casa: Casa,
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
    /// Perché non si è potuta cambiare la cartella che non si trova.
    nota_cartella: String,
    /// Si sta cercando un file di un'azione rimasta a metà.
    verifico: bool,
    /// Le altre cartelle in cui si può spostare ogni proposta, e quella scelta per questa volta.
    mete: HashMap<String, Vec<Arrivo>>,
    altrove: HashMap<String, Arrivo>,
    /// Le copie scelte al posto di quelle di serie.
    copie: HashMap<String, usize>,
    /// L'ultima risposta non si è potuta scrivere.
    non_scritta: bool,
    /// Perché «Controlla ora» non comincia.
    attesa: Option<Attesa>,
    /// Il registro, quando arriva.
    registro: Option<Vec<Azione>>,
    /// L'ultima volta il registro non si è potuto leggere: ciò che si vede può essere vecchio.
    illeggibile: bool,
    /// Le azioni di cui si è già segnato che la persona le ha viste: una volta sola, anche se il registro non si scrive.
    viste: HashSet<u64>,
    inattivita: Inattivita,
    /// Inattività e schermo intero, come al giro prima.
    letture: (Option<Duration>, Option<bool>),
}

impl Default for Dentro {
    fn default() -> Self {
        Self {
            officina: None,
            casa: Casa::default(),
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
            nota_cartella: String::new(),
            verifico: false,
            mete: HashMap::new(),
            altrove: HashMap::new(),
            copie: HashMap::new(),
            non_scritta: false,
            attesa: None,
            registro: None,
            illeggibile: false,
            viste: HashSet::new(),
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

    /// Un ordine dato sta già rimettendo a posto quest'azione.
    fn si_rimette(&self, id: u64) -> bool {
        self.coda.iter().any(|(_, o)| matches!(o, Ordine::Rimetti(v) if v.iter().any(|(x, _)| *x == id)))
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
        let quali = match o {
            Ordine::Rimetti(voci) => voci.iter().map(|(id, nome)| (Some(*id), nome.clone())).collect(),
            Ordine::Proposta(p, tieni, _) => {
                let file = da_togliere(p, *tieni).map(|(f, _)| f).unwrap_or_default();
                vec![(None, carta::quali_file(&file.iter().map(|f| nome_a_schermo(&f.percorso)).collect::<Vec<_>>()))]
            }
        };
        for (id, nome) in quali {
            // Di un'azione vale solo l'ultima cosa che si sa.
            self.esiti.retain(|e| id.is_none() || e.id != id);
            self.aggiungi_esito(EsitoFile { id, nome, frase: frase.into() });
        }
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
            tutto: self.visita.as_ref().is_some_and(Visita::tutto),
            giro: self.giro.as_ref().map(|g| g.sospeso.is_some()),
            azione: !self.coda.is_empty(),
            attende: !self.coda.is_empty() && !self.in_corso,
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
    /// Ciò che la persona guarda: resta anche se i thread si riavviano.
    sguardo: RefCell<Sguardo>,
    /// Impostazioni › Disco.
    impostazioni: RefCell<Impostazioni>,
    /// La finestra di Windows per scegliere una cartella è aperta.
    finestra_aperta: Arc<AtomicBool>,
}

/// Dove sta guardando la persona, nella pagina.
#[derive(Default)]
struct Sguardo {
    fatto: bool,
    /// La riga scelta nei due elenchi, e il suo posto: se se ne va si guarda chi lo prende. Una proposta si ricorda con la
    /// chiave, un'azione col numero.
    riga: [(String, usize); 2],
    /// La proposta di cui si sceglie la cartella.
    cambia: String,
    /// Si sta per ricominciare con le impostazioni di serie.
    da_capo: bool,
    /// La cartella protetta che non si trova, e che cosa se ne sta per fare: si aspetta la conferma.
    cartella: Option<Ripiego>,
    /// Il numero dell'ultima volta che si è chiesto dov'è.
    indicata: u64,
    /// Si viene dalla voce «è da controllare»: la pagina si apre su «Fatto».
    da_controllare: bool,
    /// Che cosa c'è a schermo, e di chi è: una risposta vale solo se porta questo segno, e solo per questa chiave.
    mostrato: (String, String),
    /// La chiave dell'elenco di impostazioni che si è visto tutto.
    letta: String,
}

impl Sguardo {
    /// Ciò che si stava per confermare non vale più, e nemmeno una cartella ancora da scegliere.
    fn scorda(&mut self) {
        (self.da_capo, self.cartella) = (false, None);
        self.indicata += 1;
    }
}

/// Che cosa fare di una cartella protetta che non si trova: metterne un'altra al suo posto, o non proteggerla più.
#[derive(Clone, PartialEq, Eq)]
struct Ripiego {
    quale: QualeCartella,
    percorso: String,
    nuova: Option<String>,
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
    /// Riscrive le risposte che non si erano potute scrivere.
    Riscrivi,
    /// La scelta della persona sulle impostazioni che si vedevano.
    Imposta(Scelta, Visto),
    /// Impostazioni › Disco, o la cartella che non si trova.
    Impostazioni(Box<Domanda>),
    /// Chiede il registro.
    Elenco,
    /// Queste la persona le ha viste.
    Avvisate(Vec<Azione>),
    /// Le azioni finiscono il file in mano, e non passano agli altri.
    FermaAzioni,
    Spazio,
    Smetti,
}

/// Che cosa fare delle impostazioni cambiate da fuori.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scelta {
    Conferma,
    ComePrima,
    DaCapo,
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
        // Quello di prima, spento, può avere ancora un lavoro in mano: si legge solo ciò che ha finito di scrivere.
        let m = self.m.clone();
        let _solo = blocca(&m.uno_solo);
        if self.vivo() && self.comincia() {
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
        self.di(Notizia::Casa(Casa(s.nota(CartellaNota::Utente).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())));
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
                self.riscrivi();
                self.ridi(&*(self.m.sistema)(), false);
            }
            Lavoro::Riscrivi => self.riscrivi(),
            Lavoro::Imposta(scelta, visto) => self.imposta(scelta, &visto),
            Lavoro::Impostazioni(d) => {
                let r = svolgi(&self.m, &self.dati, &d);
                match r.scritto {
                    Some(true) => self.fai(Lavoro::Leggi),
                    // Le cartelle sono le stesse: il giro in corso continua, e il resto vale dal prossimo.
                    Some(false) => {
                        let s = (self.m.sistema)();
                        if self.leggi(&*s).is_some() {
                            self.ridi(&*s, false);
                            self.spazio();
                        }
                    }
                    None => {}
                }
                d.rispondi(r);
            }
            Lavoro::Elenco => self.alle_azioni(Azioni::elenco),
            Lavoro::Avvisate(viste) => self.alle_azioni(|a| a.avvisate(viste)),
            Lavoro::FermaAzioni => self.alle_azioni(Azioni::ferma),
            Lavoro::Spazio => self.spazio(),
            Lavoro::Smetti => {}
        }
    }

    fn al_giro(&self, che_cosa: fn(&Giro)) {
        if let Some(g) = &self.giro {
            che_cosa(g);
        }
    }

    /// Se non si salvano valgono finché isola è aperta, e lo si dice.
    fn riscrivi(&mut self) {
        let scritte = self.risposte.salva(&self.dati).is_ok();
        self.di(Notizia::Risposte(scritte));
    }

    fn alle_azioni(&self, che_cosa: impl FnOnce(&Azioni)) {
        if let Some(a) = &self.azioni {
            che_cosa(a);
        }
    }

    /// Vale solo se ciò che si vedeva è ancora così: se no non si scrive niente, e si mostra com'è adesso.
    fn imposta(&mut self, scelta: Scelta, visto: &Visto) {
        let s = (self.m.sistema)();
        let com_era = matches!(leggi_con(&self.dati, true, &*s), Lettura::Ferma(_, v) if v == *visto);
        let fatto = match scelta {
            _ if !com_era => Ok(false),
            Scelta::Conferma => conferma(&self.dati, visto, &*s).map(|c| matches!(c, Conferma::Fatta(_))),
            Scelta::ComePrima => torna_indietro(&self.dati, &*s).map(|_| true),
            Scelta::DaCapo => sostituisci(&self.dati, &ConfigDisco::di_serie(&*s), &*s).map(|()| true),
        };
        self.fai(Lavoro::Leggi);
        match fatto {
            Ok(true) => {}
            Ok(false) => self.di(Notizia::Nota(carta::IMPOSTAZIONI_CAMBIATE)),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => self.di(Notizia::Nota(carta::PRIMA_NON_C_E)),
            Err(_) => self.di(Notizia::Nota(carta::IMPOSTAZIONI_NON_SCRITTE)),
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

    /// Una cartella delle impostazioni, com'è scritta. Il posto è già quello nella configurazione.
    fn nome_di(&self, quale: Quale) -> Option<(QualeCartella, String)> {
        let (c, _) = self.config.as_ref()?;
        let (tipo, elenco, i) = match quale {
            Quale::Radice(i) => (QualeCartella::Guardata, &c.guarda, i),
            Quale::Esclusa(i) => (QualeCartella::Esclusa, &c.escluse, i),
            Quale::Cloud(i) => (QualeCartella::Cloud, &c.cloud, i),
            Quale::Scaricati(_) | Quale::Sistema => return None,
        };
        elenco.get(i as usize).map(|p| (tipo, p.clone()))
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

    fn calcola(&self, s: &dyn Sistema) -> (Vec<Proposta>, HashMap<String, Vec<Arrivo>>) {
        let (Some(e), Some((c, _))) = (&self.esito, &self.config) else { return Default::default() };
        let libero = self.dischi().into_iter().map(|(l, s)| (l, s.percento())).collect();
        // Se non si sa che cosa è installato non si propone nessun installer.
        let programmi = (self.m.programmi)().unwrap_or_default();
        let intorno = Intorno::di(c, s, libero);
        let tutte = proposte(e, c, &self.risposte, &programmi, (self.m.adesso)(), &intorno);
        let altrove = tutte.iter().filter(|p| p.genere == Genere::Sposta).map(|p| (p.chiave.clone(), mete(p, c, &intorno))).collect();
        (tutte, altrove)
    }

    fn ridi(&self, s: &dyn Sistema, nuovo: bool) {
        if self.esito.is_some() && self.config.is_some() {
            let (proposte, mete) = self.calcola(s);
            self.di(Notizia::Proposte { proposte, mete, nuovo });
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
            Ordine::Rimetti(voci) => {
                self.in_mano.clear();
                azioni.rimetti(voci.into_iter().map(|(id, _)| id).collect(), perimetro)
            }
            Ordine::Proposta(vista, tieni, altrove) => {
                // Ricalcolata adesso: se non esce proprio lei non è più ciò che la persona ha visto.
                let uguale = |p: &Proposta| (&p.chiave, p.genere, &p.file, &p.nel_cloud, &p.dove) == (&vista.chiave, vista.genere, &vista.file, &vista.nel_cloud, &vista.dove);
                let (adesso, mete) = self.calcola(&*s);
                // Anche la cartella scelta per questa volta dev'essere ancora fra quelle buone.
                let si_puo = |p: &Proposta| altrove.as_ref().is_none_or(|a| mete.get(&p.chiave).is_some_and(|m| m.contains(a)));
                let Some((p, (file, resta))) = adesso.into_iter().find(uguale).filter(si_puo).and_then(|p| da_togliere(&p, tieni).map(|f| (p, f))) else {
                    self.ridi(&*s, false);
                    return Err(ComeVa::No(carta::CAMBIATA));
                };
                self.in_mano = file.iter().map(|f| f.percorso.clone()).collect();
                let lotto = Lotto { file, resta, perimetro };
                match (p.genere, altrove.or(p.dove)) {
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
        self.disco.sguardo.borrow_mut().scorda();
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
        self.disco_imp_da_capo(acceso);
    }

    /// Le impostazioni di Disco sono cambiate, o sono state confermate: si rileggono.
    fn disco_impostato(&self) {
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
            let (fare, attesa) = (mossa(&s, ora), aspetta(&s));
            let detto = std::mem::replace(&mut d.attesa, attesa) != attesa;
            let (lavoro, sospeso) = match fare {
                Mossa::Niente { fino } => {
                    d.riguarda = ora.saturating_add(fino.as_secs() as i64);
                    drop(d);
                    if detto {
                        self.disco_mostra();
                    }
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
            d.nota_cartella.clear();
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

    pub fn disco_riprendi(&self) {
        self.disco_controlla_ora();
    }

    /// L'ordine in corso finisce il file in mano, e non passa agli altri. Quelli dopo si ritirano.
    fn disco_ferma_ordine(&self) {
        while self.disco.dentro.borrow().coda.len() > 1 {
            self.disco_ritira();
        }
        self.disco.dentro.borrow().chiedi(Lavoro::FermaAzioni);
        self.disco_accolta();
    }

    /// Ritira l'ultimo ordine non ancora cominciato: la sua proposta torna fra quelle da decidere.
    fn disco_ritira(&self) {
        {
            let mut d = self.disco.dentro.borrow_mut();
            if d.coda.len() <= usize::from(d.in_corso) {
                return;
            }
            let ritirato = d.coda.pop_back().map(|(_, o)| o);
            if d.coda.is_empty() {
                (d.ritenta, d.riguarda) = (0, 0);
                if d.nota == carta::ASPETTO {
                    d.nota = "";
                }
            }
            match ritirato {
                Some(Ordine::Proposta(p, ..)) => {
                    if !d.proposte.iter().any(|q| q.chiave == p.chiave) {
                        d.proposte.insert(0, *p);
                    }
                }
                // Fra le proposte non torna niente: si dice qui, e accanto ai suoi file.
                Some(o @ Ordine::Rimetti(_)) => {
                    d.non_fatto(&o, carta::RIMETTI_RITIRATO);
                    d.nota = carta::RIMETTI_RITIRATO;
                }
                None => {}
            }
        }
        self.disco_accolta();
    }

    /// Il giro finisce con ciò che ha trovato finora.
    pub fn disco_ferma(&self) {
        let mut d = self.disco.dentro.borrow_mut();
        d.chiesto = false;
        d.chiedi(Lavoro::Ferma);
    }

    /// La risposta della persona a una proposta che vede, data dalla pagina e solo da lì.
    pub fn disco_risposta(&self, chiave: &str, risposta: RispostaDisco) -> Accolta {
        let sospesa = self.bloccante_in_attesa();
        let ora = self.disco.mezzi.borrow().as_ref().map_or(0, |m| (m.adesso)());
        let esito = {
            let mut d = self.disco.dentro.borrow_mut();
            d.conferma = None;
            let trovata = d.proposte.iter().position(|p| p.chiave == chiave);
            match (trovata, risposta) {
                (Some(_), RispostaDisco::Si { .. }) if sospesa => Accolta::NonSiPuo,
                (None, _) => Accolta::NonCePiu,
                (Some(i), RispostaDisco::Si { tieni }) => {
                    let p = &d.proposte[i];
                    let tieni = tieni.or(p.tieni);
                    if da_togliere(p, tieni).is_none() {
                        Accolta::NonSiPuo
                    } else if p.genere == Genere::Sposta {
                        let p = d.proposte.remove(i);
                        let altrove = d.altrove.get(chiave).cloned();
                        d.accoda(Ordine::Proposta(Box::new(p), None, altrove));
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
    pub fn disco_conferma(&self, chiave: &str, tieni: Option<usize>) -> Accolta {
        let sospesa = self.bloccante_in_attesa();
        let esito = {
            let mut d = self.disco.dentro.borrow_mut();
            let chiesta = d.conferma.take();
            let trovata = d.proposte.iter().position(|p| p.chiave == chiave);
            match (chiesta, trovata) {
                _ if sospesa => Accolta::NonSiPuo,
                (Some((c, t)), Some(i)) if c == chiave && t == tieni.or(d.proposte[i].tieni) => {
                    let p = d.proposte.remove(i);
                    d.accoda(Ordine::Proposta(Box::new(p), t, None));
                    Accolta::Si
                }
                _ => Accolta::NonCePiu,
            }
        };
        self.disco_accolta();
        esito
    }

    /// La persona ci ripensa.
    pub fn disco_annulla(&self) {
        self.disco.dentro.borrow_mut().conferma = None;
        self.disco_mostra();
    }

    /// Rimette a posto queste azioni del registro, ognuna col suo `da`, con un ordine solo. Se una non si può non ne parte
    /// nessuna, e lo si dice.
    pub fn disco_rimetti(&self, quali: &[(u64, String)]) {
        if quali.is_empty() || self.bloccante_in_attesa() {
            return;
        }
        {
            let mut d = self.disco.dentro.borrow_mut();
            let ordine = Ordine::Rimetti(quali.iter().map(|(id, da)| (*id, nome_a_schermo(da))).collect());
            if quali.iter().any(|(id, _)| d.si_rimette(*id)) {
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
                    d.conferma = None;
                    // Un controllo chiesto resta chiesto se è solo la cartella dei dati a mancare.
                    d.chiesto &= matches!(d.stato, Stato::SenzaDati(_) | Stato::Leggo);
                }
                if d.registro.is_none() {
                    d.chiedi(Lavoro::Elenco);
                }
                drop(d);
                self.disco_voce_proposte(false);
                self.disco_imp_segui();
            }
            Notizia::Impostazioni(n, r) => return self.disco_imp_arrivato(n, *r),
            Notizia::ImpostazioniScelta(n, s) => return self.disco_imp_scelta(n, s),
            Notizia::CartellaIndicata(n, s) => self.disco_cartella_indicata(n, s),
            Notizia::Casa(casa) => self.disco.dentro.borrow_mut().casa = casa,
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
                let mut d = self.disco.dentro.borrow_mut();
                let Some(g) = &mut d.giro else { return };
                g.file = file;
                if self.pagina_aperta.get() == Some(DISCO.id) {
                    if let Some(p) = self.pannello.borrow().upgrade() {
                        vista::scrivi_avanzamento(&p, file, d.visita.as_ref().map(|v| v.contatori.file));
                    }
                }
                return;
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
            Notizia::Risposte(scritte) => self.disco.dentro.borrow_mut().non_scritta = !scritte,
            Notizia::Nota(nota) => self.disco.dentro.borrow_mut().nota = nota,
            Notizia::Proposte { proposte, mete, nuovo } => {
                {
                    let mut d = self.disco.dentro.borrow_mut();
                    // Quelle già approvate non si chiedono di nuovo.
                    let da_chiedere = proposte.into_iter().filter(|p| !d.coda.iter().any(|o| matches!(o, (_, Ordine::Proposta(q, ..)) if q.chiave == p.chiave)));
                    d.proposte = da_chiedere.collect();
                    // Una scelta fatta su una proposta che non c'è più non deve valere per un'altra.
                    let chiavi: HashSet<String> = d.proposte.iter().map(|p| p.chiave.clone()).collect();
                    d.copie.retain(|c, _| chiavi.contains(c));
                    d.altrove.retain(|c, _| chiavi.contains(c));
                    let restano = d.altrove.len();
                    d.altrove.retain(|c, a| mete.get(c).is_some_and(|m| m.contains(a)));
                    if d.altrove.len() < restano {
                        d.nota = carta::NON_PIU_LI;
                    }
                    d.mete = mete;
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
            NovitaAzioni::Elenco(tutte) => {
                d.illeggibile = tutte.is_none();
                d.registro = tutte.or(d.registro.take());
            }
            NovitaAzioni::DaAvvisare(_) => {}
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
                d.viste.clear();
                d.chiedi(Lavoro::Elenco);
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

    /// Di chi è ciò che si vedeva, se è ancora ciò che si vede. Un clic, un tasto o un'azione di Narrator partiti prima che la
    /// pagina cambiasse non valgono per ciò che ha preso il posto.
    fn disco_mostrato(&self, segno: &str) -> Option<String> {
        let s = self.disco.sguardo.borrow();
        let (a_schermo, chiave) = &s.mostrato;
        (self.pagina_aperta.get() == Some(DISCO.id) && !segno.is_empty() && a_schermo == segno).then(|| chiave.clone())
    }

    /// Un'azione della pagina. `riga`: il segno del dettaglio che si vedeva, il numero di una riga, o quello di una voce col
    /// segno (`c1@…`).
    pub(super) fn disco_azione_pagina(&self, azione: &str, riga: &str) {
        let chiave;
        let riga = if vista::risponde(azione) || azione == vista::VEDI {
            let Some(c) = self.disco_mostrato(riga) else { return self.scrivi_pagina_disco() };
            chiave = c;
            chiave.as_str()
        } else {
            riga
        };
        match azione {
            vista::FILTRO | vista::RIGA | vista::VOCE | vista::CAMBIA => self.disco_guarda(azione, riga),
            vista::ANNULLA => {
                self.disco.sguardo.borrow_mut().scorda();
                self.disco_annulla();
            }
            vista::SI => {
                let tieni = self.disco.dentro.borrow().copie.get(riga).copied();
                self.disco_risposta(riga, RispostaDisco::Si { tieni });
            }
            vista::NO => drop(self.disco_risposta(riga, RispostaDisco::No)),
            vista::TARDI => drop(self.disco_risposta(riga, RispostaDisco::PiuTardi)),
            vista::CONFERMA => {
                let tieni = self.disco.dentro.borrow().copie.get(riga).copied();
                self.disco_conferma(riga, tieni);
            }
            vista::PAUSA => self.disco_sospendi(),
            vista::RIPRENDI => self.disco_riprendi(),
            vista::FERMA => self.disco_ferma(),
            vista::FERMA_ORDINE => self.disco_ferma_ordine(),
            vista::RITIRA => self.disco_ritira(),
            vista::RIPROVA => drop(self.disco.dentro.borrow().chiedi(Lavoro::Riscrivi)),
            vista::VEDI => self.disco_vedi(riga),
            vista::RIMETTI => {
                let ora = self.disco_ora();
                let quali = {
                    let d = self.disco.dentro.borrow();
                    let gruppi = vista::gruppi(d.registro.as_deref().unwrap_or_default(), ora);
                    gruppi.iter().find(|g| g.id == riga).map(vista::da_rimettere).unwrap_or_default()
                };
                self.disco_rimetti(&quali);
            }
            vista::LETTO => {
                // Dietro un pannello chiuso non lo si è visto.
                let a_schermo = self.pannello.borrow().upgrade().is_some_and(|p| p.get_aperto());
                let chi = if riga.is_empty() { Some(String::new()) } else { self.disco_mostrato(riga).filter(|_| a_schermo) };
                if let Some(chi) = chi {
                    self.disco.sguardo.borrow_mut().letta = chi;
                    self.scrivi_pagina_disco();
                }
            }
            vista::CONFERMO => {
                // Solo ciò che si è visto tutto.
                let letta = !riga.is_empty() && self.disco.sguardo.borrow().letta == riga;
                if letta {
                    self.disco_imposta(Scelta::Conferma);
                }
            }
            vista::COME_PRIMA => self.disco_imposta(Scelta::ComePrima),
            vista::DA_CAPO => {
                self.disco.sguardo.borrow_mut().da_capo = true;
                self.scrivi_pagina_disco();
            }
            vista::DA_CAPO_SI => {
                let chiesto = std::mem::take(&mut self.disco.sguardo.borrow_mut().da_capo);
                if chiesto {
                    self.disco_imposta(Scelta::DaCapo);
                }
            }
            vista::DOVE_E => self.disco_indica(),
            vista::NON_PIU => {
                if let Some((quale, percorso)) = self.disco_non_si_trova() {
                    self.disco.dentro.borrow_mut().nota_cartella.clear();
                    let mut s = self.disco.sguardo.borrow_mut();
                    s.scorda();
                    s.cartella = Some(Ripiego { quale, percorso, nuova: None });
                }
                self.disco_mostra();
            }
            vista::RIPIEGO_SI => self.disco_ripiega(),
            _ => self.disco_azione(azione),
        }
    }

    /// La cartella protetta che si vede, e che non si trova.
    fn disco_non_si_trova(&self) -> Option<(QualeCartella, String)> {
        match &self.disco.dentro.borrow().stato {
            Stato::Rifiutata(Some((q @ (QualeCartella::Esclusa | QualeCartella::Cloud), p))) if !self.bloccante_in_attesa() => Some((*q, p.clone())),
            _ => None,
        }
    }

    /// «Indica dov'è ora»: la scelta della cartella, e poi una conferma.
    fn disco_indica(&self) {
        if self.disco_non_si_trova().is_none() {
            return;
        }
        if self.disco.finestra_aperta.load(Ordering::SeqCst) {
            // Quella aperta vale ancora per chi l'ha chiesta.
            self.disco.dentro.borrow_mut().nota_cartella = impostazioni::GIA_APERTA.into();
            return self.disco_mostra();
        }
        let numero = {
            let mut s = self.disco.sguardo.borrow_mut();
            s.scorda();
            s.indicata
        };
        self.disco.dentro.borrow_mut().nota_cartella.clear();
        self.disco_scegli_cartella(move |s| Notizia::CartellaIndicata(numero, s));
        self.disco_mostra();
    }

    /// Vale solo se la pagina parla ancora di quella cartella, e la persona non ha fatto altro.
    fn disco_cartella_indicata(&self, numero: u64, scelta: CartellaScelta) {
        let Some((quale, percorso)) = self.disco_non_si_trova().filter(|_| self.pagina_aperta.get() == Some(DISCO.id)) else { return };
        let mut s = self.disco.sguardo.borrow_mut();
        // «C'è già una finestra aperta» non è più vero.
        self.disco.dentro.borrow_mut().nota_cartella.clear();
        let Some(nuova) = scelta.0.filter(|_| s.indicata == numero) else { return };
        match nuova.to_str() {
            Some(n) => s.cartella = Some(Ripiego { quale, percorso, nuova: Some(n.to_owned()) }),
            None => self.disco.dentro.borrow_mut().nota_cartella = impostazioni::NON_SI_USA.into(),
        }
    }

    /// Il sì della conferma: solo per la cartella che si vede.
    fn disco_ripiega(&self) {
        let chiesto = {
            let mut s = self.disco.sguardo.borrow_mut();
            let c = s.cartella.take();
            s.scorda();
            c
        };
        let adesso = self.disco_non_si_trova();
        if let Some(r) = chiesto.filter(|r| adesso.is_some_and(|(q, p)| q == r.quale && p == r.percorso)) {
            let elenco = if r.quale == QualeCartella::Cloud { Elenco::Cloud } else { Elenco::Escluse };
            let cambio = match r.nuova {
                Some(nuova) => Cambio::Sostituisci(elenco, r.percorso, nuova),
                None => Cambio::Togli(elenco, r.percorso),
            };
            if !self.disco_cambia_cartella(cambio) {
                self.disco.dentro.borrow_mut().nota = carta::NON_LAVORO;
            }
        }
        self.disco_mostra();
    }

    fn disco_ora(&self) -> i64 {
        self.disco.mezzi.borrow().as_ref().map_or_else(adesso_unix, |m| (m.adesso)())
    }

    /// Ciò che cambia solo quello che si guarda. Una conferma aperta non vale più.
    fn disco_guarda(&self, azione: &str, riga: &str) {
        let di_chi = riga.split_once('@').and_then(|(voce, segno)| Some((voce.to_owned(), self.disco_mostrato(segno)?)));
        {
            let mut d = self.disco.dentro.borrow_mut();
            let mut s = self.disco.sguardo.borrow_mut();
            d.conferma = None;
            s.scorda();
            if [carta::NON_SI_APRE, carta::NON_PIU_LI].contains(&d.nota) {
                d.nota = "";
            }
            match azione {
                vista::FILTRO => {
                    s.fatto = riga == "fatto";
                    if s.fatto {
                        d.chiedi(Lavoro::Elenco);
                    }
                }
                vista::RIGA => {
                    let (fatto, posto) = (usize::from(s.fatto), riga.strip_prefix('p').and_then(|n| n.parse::<usize>().ok()));
                    match posto.and_then(|i| d.proposte.get(i).map(|p| (p.chiave.clone(), i))) {
                        Some(nuova) if !s.fatto => s.riga[0] = nuova,
                        _ if s.fatto => s.riga[fatto].0 = riga.to_owned(),
                        _ => {}
                    }
                    s.cambia.clear();
                }
                vista::CAMBIA => s.cambia = riga.to_owned(),
                vista::VOCE => {
                    let Some((voce, chiave)) = di_chi else { return };
                    let numero = |c| voce.strip_prefix(c).and_then(|n: &str| n.parse::<usize>().ok());
                    if let Some(i) = numero('c').filter(|i| d.proposte.iter().any(|p| p.chiave == chiave && *i < p.file.len() && !p.nel_cloud.contains(i))) {
                        d.copie.insert(chiave, i);
                    } else if let Some(i) = numero('m') {
                        match i.checked_sub(1).and_then(|i| d.mete.get(&chiave)?.get(i).cloned()) {
                            Some(a) => drop(d.altrove.insert(chiave, a)),
                            None => drop(d.altrove.remove(&chiave)),
                        }
                    }
                }
                _ => {}
            }
        }
        self.disco_mostra();
    }

    /// Le impostazioni cambiate da fuori: vale ciò che si vedeva.
    fn disco_imposta(&self, scelta: Scelta) {
        if self.bloccante_in_attesa() {
            return;
        }
        {
            let mut d = self.disco.dentro.borrow_mut();
            let Stato::Ferma(_, visto) = &d.stato else { return };
            let lavoro = Lavoro::Imposta(scelta, visto.clone());
            d.nota = if d.chiedi(lavoro) { "" } else { carta::NON_LAVORO };
        }
        self.disco_mostra();
    }

    /// Esplora file sulla cartella del primo file, mai il file. Sul suo thread: Windows può metterci secondi.
    fn disco_vedi(&self, riga: &str) {
        let Some(m) = self.disco_al_lavoro() else { return };
        let ora = (m.adesso)();
        let quale = {
            let mut d = self.disco.dentro.borrow_mut();
            d.nota = "";
            let proposta = d.proposte.iter().find(|p| p.chiave == riga).and_then(|p| p.file.first()).map(|f| f.percorso.clone());
            proposta.or_else(|| vista::gruppi(d.registro.as_deref().unwrap_or_default(), ora).iter().find(|g| g.id == riga).and_then(vista::da_vedere))
        };
        let Some(quale) = quale else { return };
        let accensione = self.disco.accensione.get();
        let partito = std::thread::Builder::new().name("disco-esplora".into()).spawn(move || {
            if !(m.esplora)(&quale) {
                (m.torna)(accensione, Notizia::Nota(carta::NON_SI_APRE));
            }
        });
        if partito.is_err() {
            self.disco.dentro.borrow_mut().nota = carta::NON_SI_APRE;
        }
        self.disco_mostra();
    }

    /// Le voci in attesa sono cambiate: con un permesso di Claude la pagina si sospende, e il secondo sì va richiesto.
    pub(super) fn disco_voci_cambiate(&self) {
        if self.pagina_aperta.get() != Some(DISCO.id) {
            return;
        }
        if self.bloccante_in_attesa() {
            // Chi scrive una voce può essere Disco stesso, ma mai mentre tiene ciò che si vede.
            self.disco.dentro.borrow_mut().conferma = None;
            self.disco.sguardo.borrow_mut().scorda();
        }
        self.scrivi_pagina_disco();
    }

    /// Un'azione della carta, o una che sta anche lì.
    pub(super) fn disco_azione(&self, azione: &str) {
        match azione {
            carta::IMPOSTA => {
                // Il motore non vuole una cartella da guardare: si va al suo elenco.
                let guardata = matches!(&self.disco.dentro.borrow().stato, Stato::Rifiutata(Some((QualeCartella::Guardata, _)) | None));
                self.disco_apri_impostazioni(guardata.then_some(Elenco::Guarda));
            }
            carta::CONTROLLA => self.disco_controlla_ora(),
            _ => eprintln!("azione di Disco sconosciuta"),
        }
    }

    /// Un pulsante di una voce: apre, o toglie. Non approva mai niente.
    pub(super) fn disco_azione_voce(&self, voce: &str, pulsante: &str) {
        if voce == ID_DISCO_RITROVATO {
            self.disco.sguardo.borrow_mut().da_controllare = true;
        }
        match pulsante {
            PULSANTE_IMPOSTAZIONI => self.disco_apri_impostazioni(None),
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

    /// La pagina si apre o si chiude. Si apre sulle proposte, o su «Fatto» se c'è un file da controllare.
    pub(super) fn disco_pagina_da_capo(&self) {
        {
            let mut d = self.disco.dentro.borrow_mut();
            let mut s = self.disco.sguardo.borrow_mut();
            d.conferma = None;
            s.scorda();
            s.cambia.clear();
            if self.pagina_aperta.get() == Some(DISCO.id) {
                let da_dire = d.registro.iter().flatten().any(|a| a.da_avvisare() && !d.viste.contains(&a.id));
                s.fatto = std::mem::take(&mut s.da_controllare) || da_dire;
                s.riga = Default::default();
                d.chiedi(Lavoro::Elenco);
            }
        }
        self.scrivi_pagina_disco();
    }

    fn scrivi_pagina_disco(&self) {
        if self.pagina_aperta.get() != Some(DISCO.id) {
            return;
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return };
        let ora = self.disco_ora();
        let (nuova, viste) = {
            let d = self.disco.dentro.borrow();
            let mut s = self.disco.sguardo.borrow_mut();
            let mut nuova = pagina(&d, &mut s, ora);
            if self.bloccante_in_attesa() {
                sospendi(&mut nuova);
            }
            s.mostrato = (nuova.dettaglio.segno.to_string(), nuova.dettaglio.chiave.to_string());
            // Ciò che è davvero a schermo. Le azioni lo segnano solo senza ordini in corso.
            let gruppi = vista::gruppi(d.registro.as_deref().unwrap_or_default(), ora);
            let mostrato = gruppi.into_iter().find(|g| s.fatto && nuova.dettaglio.chiave == g.id.as_str());
            let viste: Vec<Azione> = mostrato
                .filter(|_| d.coda.is_empty() && p.get_aperto())
                .map(|g| g.azioni.into_iter().filter(|a| a.da_avvisare() && !d.viste.contains(&a.id)).cloned().collect())
                .unwrap_or_default();
            (nuova, viste)
        };
        vista::scrivi(&p, &nuova);
        if !viste.is_empty() {
            let mut d = self.disco.dentro.borrow_mut();
            d.viste.extend(viste.iter().map(|a| a.id));
            d.chiedi(Lavoro::Avvisate(viste));
        }
    }
}

/// Un permesso di Claude passa davanti: si legge, ma nessun sì risponde, e si vede.
fn sospendi(p: &mut vista::Pagina) {
    p.pulsanti.iter_mut().filter(|b| vista::agisce(&b.id)).for_each(|b| b.spento = true);
    (p.avviso, p.riprova) = (carta::PERMESSO_PRIMA.into(), false);
    p.firma(true);
}

/// La proposta che si guarda: quella scelta, o chi ne ha preso il posto.
fn posto_scelto(d: &Dentro, s: &Sguardo) -> usize {
    let (chiave, posto) = &s.riga[0];
    d.proposte.iter().position(|p| p.chiave == *chiave).unwrap_or_else(|| (*posto).min(d.proposte.len().saturating_sub(1)))
}

/// Ciò che si vede. Ricorda dov'è finita la riga scelta.
fn pagina(d: &Dentro, s: &mut Sguardo, ora: i64) -> vista::Pagina {
    let v = d.vista();
    let con_filtri = !matches!(d.stato, Stato::DaImpostare | Stato::Leggo | Stato::SenzaDati(_));
    let fatto = s.fatto && con_filtri;
    let mut p = if fatto { pagina_fatto(d, s, ora) } else { pagina_proposte(d, s, ora) };
    (p.con_filtri, p.fatto) = (con_filtri, fatto);
    let gruppi = vista::gruppi(d.registro.as_deref().unwrap_or_default(), ora).len();
    let numero = |n: usize| if n > 0 { n.to_string() } else { String::new() };
    (p.n_proposte, p.n_fatti) = (numero(d.proposte.len()), numero(gruppi));
    p.sintesi = if fatto { carta::sintesi_fatto(&v, d.registro.as_ref().map(|_| gruppi)) } else { carta::sintesi(&v) };
    let note: Vec<&str> = [
        d.nota,
        &d.nota_cartella,
        if d.non_scritta { carta::RISPOSTA_NON_SCRITTA } else { "" },
        d.attesa.filter(|_| d.chiesto && d.nota.is_empty()).map_or("", carta::perche_aspetta),
        if fatto && d.illeggibile && d.registro.is_some() { "Non riesco a rileggere che cosa ho fatto: qui può mancare qualcosa." } else { "" },
        if d.verifico { "Sto cercando un file di un'azione rimasta a metà." } else { "" },
    ]
    .into_iter()
    .filter(|n| !n.is_empty())
    .collect();
    (p.avviso, p.riprova) = (note.join(" "), d.non_scritta);
    p.firma(false);
    p
}

fn pagina_proposte(d: &Dentro, s: &mut Sguardo, ora: i64) -> vista::Pagina {
    use DiscoPulsanteTipo::{Bianco, Neutro};
    let ultimo = d.storia.ultimo();
    let ultimo = if ultimo > 0 { format!("Ultimo controllo {}.", vista::quando(ultimo, ora)) } else { String::new() };
    let imposta = || vista::pulsante(carta::IMPOSTA, "Apri Impostazioni", Bianco);
    match &d.stato {
        Stato::DaImpostare => return vista::prima_accensione(),
        Stato::Leggo => return vista::centro("leggo", "Leggo le impostazioni", "", Vec::new()),
        Stato::SenzaDati(e) => {
            let (frase, sotto) = carta::dati_rifiutati(*e);
            return vista::centro("dati", &frase, &sotto, vec![imposta()]);
        }
        Stato::Ferma(_, visto) if s.da_capo => return vista::da_capo(&vista::impronta(visto)),
        Stato::Ferma(m, visto) => {
            let (frase, sotto) = carta::perche_fermo(m);
            let da_capo = || vista::pulsante(vista::DA_CAPO, "Ricomincia…", Neutro);
            let come_prima = || vista::pulsante(vista::COME_PRIMA, "Rimetti quelle di prima", Bianco);
            let confermo = || vista::pulsante(vista::CONFERMO, "Confermo", Neutro);
            let pulsanti = match m {
                MotivoFermo::Manca | MotivoFermo::Illeggibile => vec![come_prima(), da_capo()],
                MotivoFermo::VersioneNuova => Vec::new(),
                MotivoFermo::Ridotta(_) => vec![come_prima(), confermo()],
                MotivoFermo::NonConfermata(_) => vec![confermo(), da_capo()],
            };
            // Se cambia ciò a cui si direbbe di sì cambia anche la chiave: un clic già in volo non vale per il nuovo.
            let cambiate = carta::che_cosa_e_cambiato(m);
            let chiave = format!("fermo-{}", vista::impronta(&(&frase, &sotto, &cambiate, visto)));
            let p = vista::scelta(&chiave, &frase, &sotto, &cambiate, pulsanti);
            return if s.letta == chiave { p.letta() } else { p };
        }
        Stato::Rifiutata(quale) => {
            if let (Some((q, percorso)), Some(r)) = (quale, &s.cartella) {
                if (*q, percorso) == (r.quale, &r.percorso) {
                    return vista::ripiego(*q, percorso, r.nuova.as_deref());
                }
            }
            let (frase, sotto) = carta::cartella_rifiutata(quale.clone());
            let pulsanti = match quale {
                Some((QualeCartella::Esclusa, _)) => vec![vista::pulsante(vista::DOVE_E, "Indica dov'è ora", Bianco), vista::pulsante(vista::NON_PIU, "Non escluderla più", Neutro)],
                Some((QualeCartella::Cloud, _)) => vec![vista::pulsante(vista::DOVE_E, "Indica dov'è ora", Bianco), vista::pulsante(vista::NON_PIU, "Toglile il segno", Neutro)],
                _ => vec![imposta()],
            };
            // Lo stesso pulsante per un'altra cartella è un'altra risposta.
            return vista::centro(&format!("rifiutata-{}", vista::impronta(&(&frase, quale.as_ref().map(|(_, p)| p)))), &frase, &sotto, pulsanti);
        }
        Stato::Pronta => {}
    }
    let visto = d.visita.as_ref().map(|v| carta::visto(v.completo, v.doppioni, &v.contatori, &v.saltate)).unwrap_or_default();
    let posto = posto_scelto(d, s);
    if let Some(p) = d.proposte.get(posto) {
        s.riga[0] = (p.chiave.clone(), posto);
        let come = vista::Scelta {
            casa: &d.casa.0,
            tieni: d.copie.get(&p.chiave).copied(),
            mete: d.mete.get(&p.chiave).map_or(&[], Vec::as_slice),
            altrove: d.altrove.get(&p.chiave),
            cambia: s.cambia == p.chiave,
            conferma: d.conferma.as_ref().is_some_and(|(c, _)| *c == p.chiave),
        };
        let (dettaglio, voci, pulsanti) = vista::proposta(p, &come);
        return vista::Pagina {
            vista: DiscoVistaUi::Elenco,
            righe: vista::righe(&d.proposte.iter().enumerate().map(|(i, p)| vista::riga_proposta(i, p, d.altrove.get(&p.chiave))).collect::<Vec<_>>()),
            scelta: posto,
            piede: format!("{ultimo} {visto}").trim().into(),
            dettaglio,
            voci,
            pulsanti,
            ..Default::default()
        };
    }
    if !d.coda.is_empty() {
        return vista::centro("ordine", if d.in_corso { "Sistemo i file" } else { "I file aspettano" }, "Un file per volta. Com'è andata lo trovi in «Fatto».", Vec::new());
    }
    if let Some(g) = &d.giro {
        return vista::corso(g.file, d.visita.as_ref().map(|v| v.contatori.file), g.sospeso.is_some());
    }
    if d.storia.fermo() {
        return vista::centro("falliti", "Gli ultimi controlli non sono arrivati in fondo", "Non ne comincio altri da solo: premi «Controlla ora» per riprovare.", Vec::new());
    }
    match &d.visita {
        None => {
            let sotto = if ultimo.is_empty() { "Lo faccio da solo quando non usi il PC, oppure premi «Controlla ora».".into() } else { format!("{ultimo} Ciò che avevo trovato non lo tengo quando isola si chiude: premi «Controlla ora», o lo rifaccio da solo.") };
            vista::centro("mai", "Ancora da controllare", &sotto, Vec::new())
        }
        Some(v) => vista::centro("niente", if v.tutto() { "Nessuna proposta" } else { "Niente da proporre" }, format!("{ultimo} {visto}").trim(), Vec::new()),
    }
}

fn pagina_fatto(d: &Dentro, s: &mut Sguardo, ora: i64) -> vista::Pagina {
    let Some(registro) = &d.registro else {
        let (frase, sotto) = if d.illeggibile { ("Non riesco a leggere che cosa ho fatto", "Il registro non si legge. Ci riprovo quando riapri questa pagina.") } else { ("Leggo che cosa ho fatto", "") };
        return vista::centro("leggo-fatto", frase, sotto, Vec::new());
    };
    let gruppi = vista::gruppi(registro, ora);
    // Ciò che non è partito non sta nel registro: vale finché isola è aperta.
    let non_fatti: Vec<&EsitoFile> = d.esiti.iter().filter(|e| e.id.is_none()).rev().collect();
    let righe: Vec<_> =
        non_fatti.iter().enumerate().map(|(i, e)| vista::riga_non_fatto(i, &e.nome)).chain(gruppi.iter().map(|g| vista::riga_fatto(g, ora))).collect();
    let righe = vista::righe(&righe);
    if righe.is_empty() {
        return vista::centro("ancora-niente", "Ancora niente", "Qui trovi ciò che sposto o metto nel Cestino dopo il tuo sì.", Vec::new());
    }
    let (chi, prima) = &s.riga[1];
    // Un gruppo che si è diviso si ritrova da una qualunque delle sue azioni.
    let ritrovato = || {
        let id: u64 = chi.strip_prefix('a')?.parse().ok()?;
        gruppi.iter().position(|g| g.azioni.iter().any(|a| a.id == id)).map(|i| i + non_fatti.len())
    };
    // Alla prima occhiata, ciò che la persona deve andare a vedere.
    let da_vedere = || gruppi.iter().position(|g| chi.is_empty() && g.azioni.iter().any(|a| a.da_avvisare())).map(|i| i + non_fatti.len());
    let posto = righe.iter().position(|r| r.id == chi.as_str()).or_else(ritrovato).or_else(da_vedere).unwrap_or((*prima).min(righe.len() - 1));
    let (dettaglio, voci, pulsanti) = match posto.checked_sub(non_fatti.len()) {
        None => (vista::non_fatto(posto, &non_fatti[posto].nome, &non_fatti[posto].frase), Vec::new(), Vec::new()),
        Some(i) => {
            let g = &gruppi[i];
            let frase = |id| d.esiti.iter().find(|e| e.id == Some(id)).map(|e| e.frase.clone());
            vista::fatto(g, frase, !g.azioni.iter().any(|a| d.si_rimette(a.id)), ora, &d.casa.0)
        }
    };
    s.riga[1] = (righe[posto].id.to_string(), posto);
    vista::Pagina { vista: DiscoVistaUi::Elenco, righe, scelta: posto, dettaglio, voci, pulsanti, ..Default::default() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::agente_disco::config::{Destinazione, Girata, Riduzione};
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

    /// Ciò che si sarebbe aperto in Esplora file: di tutte le prove, che usano ognuna la sua cartella.
    static APERTI: Mutex<Vec<String>> = Mutex::new(Vec::new());

    mod impostazioni;
    mod insieme;
    mod misure;

    /// Le finestre per scegliere una cartella chieste e ancora senza risposta.
    type Domande = Arc<Mutex<Vec<Box<dyn FnOnce(Option<PathBuf>) + Send>>>>;

    struct Scena {
        domande: Domande,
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
        /// Lo stesso per chi guarda i dischi. Non insieme all'altro: lo aspetta anche il thread delle azioni, per chiudersi.
        dischi_lenti: Arc<Mutex<()>>,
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
        prova_con(b, config, |finti| finti.clone())
    }

    /// Coi processi di un altro avviatore: `finti` resta senza lavoro.
    fn prova_con(b: Banco, config: &str, avviatore: impl FnOnce(&Arc<Finti>) -> Arc<dyn Avviatore>) -> Scena {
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
        let dischi_lenti: Arc<Mutex<()>> = Arc::default();
        let (note, ferma) = (b.note.clone(), dischi_lenti.clone());
        let domande = Domande::default();
        let chieste = domande.clone();
        p.disco_usa(Mezzi {
            sistema: Arc::new(move || {
                s.fetch_add(1, Ordering::SeqCst);
                assert!(!si_rompe.load(Ordering::SeqCst), "rotto apposta");
                // Non fermo mai chi lo tiene: questo gira solo sui thread dei lavori.
                drop(blocca(&ferma));
                let mut su = Banco::su(base.clone());
                su.note.clone_from(&note);
                Box::new(su)
            }),
            dati: Box::new(move |_| {
                drop(blocca(&aspetta));
                if senza.load(Ordering::SeqCst) { Err(ErroreDati::NelCloud) } else { Ok(dati.clone()) }
            }),
            programmi: || Some(Vec::new()),
            spazio: Box::new(move |_| Some(Spazio { libero: l.load(Ordering::SeqCst) * GB, totale: 100 * GB })),
            avviatore: avviatore(&finti),
            turno: turno.clone(),
            posto: posto.clone(),
            uno_solo: Mutex::default(),
            adesso: Box::new(move || o.load(Ordering::SeqCst)),
            pc: Box::new(|| (Some(true), Some(8 * GB))),
            esplora: |p| {
                APERTI.lock().unwrap().push(p.to_owned());
                !p.contains("sparito")
            },
            scegli: Box::new(move |fatto| {
                // La finestra non si apre: la prova risponde quando vuole.
                blocca(&chieste).push(fatto);
            }),
            torna: Box::new(move |g, n| drop(manda.send((g, n)))),
        });
        Scena { domande, arrivi, finti, ora, sistemi, liberi, senza_dati, rotto, lento, dischi_lenti, turno, posto, p, pillola, _spegni: spegni, _t: t, b }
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

    /// La pagina come sarebbe adesso.
    fn vede(s: &Scena) -> vista::Pagina {
        pagina(&s.p.disco.dentro.borrow(), &mut s.p.disco.sguardo.borrow_mut(), s.ora.load(Ordering::SeqCst))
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
        let pagina = vede(&s);
        assert_eq!((pagina.vista, pagina.con_filtri, pagina.pulsanti.len()), (DiscoVistaUi::Centro, false, 1));
        assert_eq!((pagina.pulsanti[0].id.as_str(), pagina.dettaglio.titolo.as_str()), (carta::IMPOSTA, "Quali cartelle posso guardare?"));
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
        s.p.disco_arrivato(g, Notizia::Proposte { proposte, mete: HashMap::new(), nuovo: true });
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
        // Le azioni prima di ogni ordine portano lo zero: quella dell'avvio può arrivare anche adesso.
        s.fino(|n| matches!(n, Notizia::Ordine(..) | Notizia::Azioni(1.., _)));
        // Con l'orologio indietro un controllo è di nuovo dovuto, e può partire: ciò che non deve partire sono le azioni.
        let azioni = blocca(&s.finti.argomenti).iter().filter(|a| *a == "--azioni-disco").count();
        assert_eq!((azioni, occupato(&s), s.p.disco.dentro.borrow().nota), (0, false, carta::CAMBIATA));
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
        assert_eq!(s.stato(), Stato::Rifiutata(Some((QualeCartella::Esclusa, s.b.percorso("Privata")))));
        assert_eq!(s.carta(), ("Fermo".into(), "Serve una tua scelta".into()));
        assert!(vede(&s).dettaglio.titolo.contains("«Privata»"));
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

    /// Spento e riacceso mentre un lavoro è a metà: chi viene dopo non legge e non scrive finché quello di prima non ha finito.
    /// Insieme userebbero gli stessi file, e uno dei due perderebbe ciò che scrive.
    #[test]
    fn riacceso_aspetta_chi_lavorava() {
        let s = pronta();
        // Anche il thread delle azioni chiede di Windows, quando comincia: dopo l'elenco l'ha già fatto.
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Elenco(_))));
        let prima = s.sistemi.load(Ordering::SeqCst);
        let fermo = blocca(&s.dischi_lenti);
        s.p.disco_impostato();
        let chiesto = Instant::now();
        while s.sistemi.load(Ordering::SeqCst) == prima {
            assert!(chiesto.elapsed() < LARGO, "il lavoro non è cominciato");
            std::thread::yield_now();
        }
        s.p.cambia_modulo_attivo(DISCO.id, false);
        s.p.cambia_modulo_attivo(DISCO.id, true);
        s.fino_a_vuoto();
        assert_eq!((s.sistemi.load(Ordering::SeqCst), s.stato()), (prima + 1, Stato::Leggo), "lavorano in due");
        drop(fermo);
        while s.stato() != Stato::Pronta {
            s.fino(|n| matches!(n, Notizia::Stato { .. }));
        }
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
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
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

    /// Ciò che si legge sotto: la frase al centro e l'avviso.
    fn sotto(s: &Scena) -> String {
        let p = vede(s);
        format!("{} {}", p.dettaglio.testo, p.avviso)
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
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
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
            s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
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
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
        s.p.disco_rimetti(&[(8, r"C:\inventata\altra.bin".into())]);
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
        b.p.disco.dentro.borrow_mut().coda.push_back((1, Ordine::Rimetti(vec![(1, "a".into())])));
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
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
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
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
        let primo = s.p.disco.dentro.borrow().coda[0].0;
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(_))));
        s.p.disco_rimetti(&[(8, r"C:\inventata\altra.bin".into())]);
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
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
        s.fino(|n| matches!(n, Notizia::Ordine(..)));
        assert!(esiti(&s)[0].1.contains("non ho toccato niente"));
        s.p.disco_controlla_ora();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        let nuove = blocca(&s.posto).azioni.clone().unwrap();
        assert!(!Arc::ptr_eq(&morte, &nuove) && !nuove.uscita());
        s.p.disco_rimetti(&[(7, r"C:\inventata\foto.bin".into())]);
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(PercheNo::NonSiRimette))));
        // Vive, non si riavviano.
        let prima = s.p.disco.accensione.get();
        s.p.disco_controlla_ora();
        assert_eq!(s.p.disco.accensione.get(), prima);
    }

    // ─── La pagina (Task 8) ───

    const CASA: &str = r"C:\Utenti\prova";
    const PDF: &str = "Contratto di fornitura e manutenzione degli impianti con allegati tecnici, planimetrie, tavole di progetto, elenco dei materiali, tempi di consegna, garanzie, penali e condizioni generali di vendita (3).pdf";

    fn vera(dentro: &str, mb: u64, giorni: i64) -> Prova {
        Prova { percorso: format!(r"{CASA}\{dentro}"), byte: mb << 20, modificato: ORA - giorni * GIORNO, impronta: Some("aa".into()) }
    }

    fn proposta(chiave: &str, genere: Genere, file: Vec<Prova>) -> Proposta {
        let copie = genere == Genere::Doppioni;
        let byte = file.iter().skip(usize::from(copie)).map(|f| f.byte).sum();
        Proposta { chiave: chiave.into(), genere, file, tieni: copie.then_some(0), nel_cloud: vec![], dove: None, byte }
    }

    fn arrivo(id: &str, dentro: &str) -> Arrivo {
        Arrivo { destinazione: id.into(), cartella: format!(r"{CASA}\{dentro}") }
    }

    fn fatture() -> Proposta {
        let file = (0..5).map(|i| vera(&format!(r"Download\fattura-{i}.pdf"), 1, 10 + i)).collect();
        Proposta { dove: Some(arrivo("doc", r"Documenti\Fatture")), ..proposta("sposta", Genere::Sposta, file) }
    }

    fn installer() -> Proposta {
        proposta("installer", Genere::Installer, (0..6).map(|i| vera(&format!(r"Download\Programma-{i}-setup.exe"), 307, 40 + i)).collect())
    }

    fn manuale() -> Proposta {
        proposta("copie", Genere::Doppioni, vec![vera(r"Documenti\Manuali\manuale.pdf", 48, 300), vera(r"Download\manuale.pdf", 48, 20), vera(r"Desktop\manuale.pdf", 48, 9)])
    }

    fn relazione() -> Proposta {
        proposta("versioni", Genere::Versioni, vec![vera(r"Documenti\relazione.docx", 4, 3), vera(r"Documenti\relazione (1).docx", 4, 5), vera(r"Documenti\relazione finale.docx", 4, 9)])
    }

    pub(crate) fn azione(id: u64, ordine: u64, genere: &str, nome: &str, stato: StatoAzione) -> Azione {
        let mut a: Azione = serde_json::from_value(serde_json::json!({
            "id": id, "quando": ORA - 3600, "genere": genere, "da": format!(r"{CASA}\Download\{nome}"), "a": "", "byte": 300 << 20, "impronta": "aa", "stato": "fatta",
            "oraIn": format!(r"C:\$Recycle.Bin\S-1-5-21\$R{nome}"), "ordine": ordine, "voce": id
        }))
        .unwrap();
        a.stato = stato;
        if matches!(stato, StatoAzione::Rimessa | StatoAzione::Rifiutata(Motivo::InUso)) {
            a.ora_in = None;
        }
        a
    }

    fn pronto() -> Dentro {
        let mut storia = Storia::default();
        storia.segna(&NovitaGiro::Esito(Esito::default()), ORA - 7200);
        Dentro {
            casa: Casa(CASA.into()),
            stato: Stato::Pronta,
            storia,
            spazio: Some(Spazio { libero: 92 * GB, totale: 500 * GB }),
            visita: Some(Visita { completo: true, doppioni: 0, contatori: Contatori { file: 12_480, ..Default::default() }, saltate: vec![] }),
            registro: Some(vec![]),
            ..Default::default()
        }
    }

    fn quattro() -> Dentro {
        let visita = pronto().visita.map(|v| Visita { doppioni: 1, ..v });
        Dentro { proposte: vec![fatture(), installer(), manuale(), relazione()], visita, ..pronto() }
    }

    fn guarda(chiave: &str) -> Sguardo {
        Sguardo { riga: [(chiave.into(), 0), Default::default()], ..Default::default() }
    }

    /// Tutti gli stati della pagina, con dati inventati: li provano e li fotografano le prove dell'interfaccia.
    fn casi() -> Vec<(&'static str, Dentro, Sguardo)> {
        let visto = match leggi_con(&Banco::nuovo().dati(), true, &Banco::nuovo()) {
            Lettura::Ferma(_, v) => v,
            _ => panic!("doveva mancare"),
        };
        let ferma = |m| Dentro { stato: Stato::Ferma(m, visto.clone()), ..pronto() };
        let rifiutata = |q, n: &str| Dentro { stato: Stato::Rifiutata(Some((q, n.into()))), ..pronto() };
        let girata = |portava: Option<&str>| Girata { percorso: format!(r"{CASA}\Documenti\Privato"), portava: portava.map(Into::into), porta: r"D:\Archivio\Condiviso".into() };
        let config = ConfigDisco { guarda: vec![format!(r"{CASA}\Download"), format!(r"{CASA}\Documenti")], escluse: vec![format!(r"{CASA}\Documenti\Privato")], ..ConfigDisco::di_serie(&Banco::nuovo()) };
        let tante = vec![
            Riduzione::EsclusaTolta(format!(r"{CASA}\Documenti\Privato")),
            Riduzione::CloudAltrove(girata(None)),
            Riduzione::GuardataAggiunta(r"D:\Lavori".into()),
            Riduzione::DestinazioneNuova { nome: "Archivio".into(), percorso: r"D:\Archivio".into() },
            Riduzione::MenoCopie { erano: 3, sono: 2 },
        ];
        let giro = |sospeso| Some(GiroVisto { sospeso, file: 8_312 });
        let con_copia = |i| HashMap::from([("copie".to_owned(), i)]);
        let mete = || HashMap::from([("sposta".to_owned(), vec![arrivo("arc", "Archivio"), arrivo("con", r"Documenti\Contabilità")])]);
        let tutte = |stato| (1..=6).map(|i| azione(i, 1, "installer", &format!("Programma-{i}-setup.exe"), stato)).collect::<Vec<_>>();
        let storia = || {
            let mut r = tutte(StatoAzione::Fatta);
            for (i, a) in (20..25).zip(["a", "b", "c", "d", "e"]) {
                let mut x = azione(i, 2, "sposta", &format!("fattura-{a}.pdf"), StatoAzione::Fatta);
                x.a = format!(r"{CASA}\Documenti\Fatture\fattura-{a}.pdf");
                (x.ora_in, x.quando) = (Some(x.a.clone()), ORA - 2 * GIORNO);
                r.push(x);
            }
            let mut c = azione(30, 3, "doppioni", "manuale.pdf", StatoAzione::Rimessa);
            c.quando = ORA - 5 * GIORNO;
            r.push(c);
            r
        };
        let mut misto = tutte(StatoAzione::Fatta);
        (misto[1].stato, misto[1].ora_in) = (StatoAzione::Rifiutata(Motivo::InUso), None);
        misto[2].stato = StatoAzione::Rimessa;
        misto[2].ora_in = None;
        let mut persa = tutte(StatoAzione::Fatta);
        (persa[1].stato, persa[1].ora_in) = (StatoAzione::Rifiutata(Motivo::EliminatoPerSempre), None);
        (persa[2].stato, persa[2].ora_in) = (StatoAzione::Rifiutata(Motivo::EliminatoPerSempre), Some(format!(r"{CASA}\Download\recuperato.exe")));
        let fatto = || Sguardo { fatto: true, ..Default::default() };
        let lunga = |p: Proposta| {
            let file = p.file.iter().enumerate().map(|(i, f)| Prova { percorso: format!(r"{CASA}\{}\{i}{PDF}", ["Download", "Documenti", "Desktop"][i % 3]), ..f.clone() }).collect();
            Dentro { proposte: vec![Proposta { file, ..p }], ..quattro() }
        };
        let mut nuvola = manuale();
        nuvola.nel_cloud = vec![2];
        let mut tutte_nuvole = manuale();
        (tutte_nuvole.nel_cloud, tutte_nuvole.tieni) = (vec![0, 1, 2], None);
        let uguali = |genere| proposta("uguali", genere, [r"Foto\2024\Mare", r"Backup\Foto\2024\Mare", r"Desktop"].iter().map(|c| vera(&format!(r"{c}\tramonto.jpg"), 12, 40)).collect());
        let sparsi = [r"Download\Programma-1-setup.exe", r"Desktop\Programma-2-setup.exe", r"Download\Vecchi\Programma-3-setup.exe"];
        let sparsi = proposta("sparsi", Genere::Installer, sparsi.iter().map(|p| vera(p, 307, 40)).collect());
        let mut falliti = Storia::default();
        (0..9).for_each(|_| falliti.segna(&NovitaGiro::Interrotto, ORA));
        let zero = Sguardo::default;
        let privato = format!(r"{CASA}\Documenti\Privato");
        let ripiega = |quale, percorso: &str, nuova: Option<&str>| Sguardo { cartella: Some(Ripiego { quale, percorso: percorso.into(), nuova: nuova.map(Into::into) }), ..Default::default() };
        vec![
            ("prima-accensione", Dentro::default(), zero()),
            ("senza-dati", Dentro { stato: Stato::SenzaDati(ErroreDati::NelCloud), ..pronto() }, zero()),
            ("fermo-manca", ferma(MotivoFermo::Manca), zero()),
            ("fermo-illeggibile", ferma(MotivoFermo::Illeggibile), zero()),
            ("fermo-versione-nuova", ferma(MotivoFermo::VersioneNuova), zero()),
            ("fermo-esclusa-altrove", ferma(MotivoFermo::Ridotta(vec![Riduzione::EsclusaAltrove(girata(Some(r"C:\Utenti\prova\Privato vero")))])), zero()),
            ("fermo-cloud-altrove", ferma(MotivoFermo::Ridotta(vec![Riduzione::CloudAltrove(girata(None))])), zero()),
            ("fermo-tante", ferma(MotivoFermo::Ridotta(tante)), zero()),
            ("fermo-non-confermata", ferma(MotivoFermo::NonConfermata(Box::new(config))), zero()),
            ("fermo-ricomincia", ferma(MotivoFermo::Manca), Sguardo { da_capo: true, ..Default::default() }),
            ("esclusa-mancante", rifiutata(QualeCartella::Esclusa, "Privato"), zero()),
            ("cloud-mancante", rifiutata(QualeCartella::Cloud, "Condivisa"), zero()),
            ("guardata-rifiutata", rifiutata(QualeCartella::Guardata, "Lavori"), zero()),
            ("esclusa-non-piu", rifiutata(QualeCartella::Esclusa, &privato), ripiega(QualeCartella::Esclusa, &privato, None)),
            ("esclusa-altrove", rifiutata(QualeCartella::Esclusa, &privato), ripiega(QualeCartella::Esclusa, &privato, Some(r"D:\Archivio\Privato"))),
            ("cloud-non-piu", rifiutata(QualeCartella::Cloud, r"D:\Condivisa"), ripiega(QualeCartella::Cloud, r"D:\Condivisa", None)),
            ("cloud-altrove", rifiutata(QualeCartella::Cloud, r"D:\Condivisa"), ripiega(QualeCartella::Cloud, r"D:\Condivisa", Some(r"D:\Lavoro\Condivisa"))),
            ("esclusa-altrove-rifiutata", Dentro { nota_cartella: "Per ora solo cartelle su questo PC. Questa è in rete.".into(), ..rifiutata(QualeCartella::Esclusa, &privato) }, zero()),
            ("esclusa-scelta-aperta", Dentro { nota_cartella: super::impostazioni::GIA_APERTA.into(), ..rifiutata(QualeCartella::Esclusa, &privato) }, zero()),
            ("sposta", Dentro { mete: mete(), ..quattro() }, zero()),
            ("sposta-cambia", Dentro { mete: mete(), ..quattro() }, Sguardo { cambia: "sposta".into(), ..guarda("sposta") }),
            ("sposta-altrove", Dentro { mete: mete(), altrove: HashMap::from([("sposta".into(), arrivo("arc", "Archivio"))]), ..quattro() }, zero()),
            ("installer", quattro(), guarda("installer")),
            ("installer-conferma", Dentro { conferma: Some(("installer".into(), None)), ..quattro() }, guarda("installer")),
            ("doppioni", quattro(), guarda("copie")),
            ("doppioni-altra-copia", Dentro { copie: con_copia(2), ..quattro() }, guarda("copie")),
            ("doppioni-conferma", Dentro { conferma: Some(("copie".into(), Some(0))), ..quattro() }, guarda("copie")),
            ("doppioni-nel-cloud", Dentro { proposte: vec![fatture(), nuvola], ..quattro() }, guarda("copie")),
            ("doppioni-tutti-nel-cloud", Dentro { proposte: vec![tutte_nuvole], ..quattro() }, zero()),
            ("doppioni-cartelle-simili", Dentro { proposte: vec![uguali(Genere::Doppioni)], ..quattro() }, zero()),
            ("doppioni-cartelle-simili-conferma", Dentro { proposte: vec![uguali(Genere::Doppioni)], conferma: Some(("uguali".into(), Some(0))), ..quattro() }, zero()),
            ("installer-piu-cartelle", Dentro { proposte: vec![sparsi], ..quattro() }, zero()),
            ("versioni-piu-cartelle", Dentro { proposte: vec![uguali(Genere::Versioni)], ..quattro() }, zero()),
            ("righe-uguali", Dentro { proposte: vec![uguali(Genere::Doppioni), Proposta { chiave: "altre".into(), file: uguali(Genere::Doppioni).file.into_iter().rev().collect(), ..uguali(Genere::Doppioni) }], ..quattro() }, zero()),
            ("cartella-non-va-piu", Dentro { nota: carta::NON_PIU_LI, non_scritta: true, ..quattro() }, zero()),
            ("versioni", quattro(), guarda("versioni")),
            ("nome-lungo-sposta", lunga(Proposta { file: fatture().file[..1].to_vec(), ..fatture() }), zero()),
            ("nome-lungo-doppioni", lunga(manuale()), zero()),
            ("nome-lungo-versioni", lunga(relazione()), zero()),
            ("mai", Dentro { visita: None, storia: Storia::default(), ..pronto() }, zero()),
            ("mai-dopo-riavvio", Dentro { visita: None, ..pronto() }, zero()),
            ("niente", pronto(), zero()),
            ("niente-non-letto-tutto", Dentro { visita: Some(Visita { completo: true, doppioni: 0, contatori: Contatori { file: 900, cambiati: 14, ..Default::default() }, saltate: vec![] }), ..pronto() }, zero()),
            ("falliti", Dentro { storia: falliti, visita: None, ..pronto() }, zero()),
            ("in-corso", Dentro { giro: giro(None), ..pronto() }, zero()),
            ("in-corso-primo", Dentro { giro: giro(None), visita: None, ..pronto() }, zero()),
            ("in-corso-sospeso", Dentro { giro: giro(Some(Sospeso::DallaPersona)), ..pronto() }, zero()),
            ("in-corso-con-proposte", Dentro { giro: giro(None), ..quattro() }, zero()),
            ("ordine-in-attesa", Dentro { coda: VecDeque::from([(1, Ordine::Proposta(Box::new(installer()), None, None))]), nota: carta::ASPETTO, ..pronto() }, zero()),
            ("ordine-in-corso", Dentro { coda: VecDeque::from([(1, Ordine::Proposta(Box::new(installer()), None, None))]), in_corso: true, ..pronto() }, zero()),
            ("aspetta-memoria", Dentro { chiesto: true, attesa: Some(Attesa::Memoria { si_sa: true }), ..pronto() }, zero()),
            ("risposta-non-scritta", Dentro { non_scritta: true, ..quattro() }, zero()),
            ("fatto", Dentro { registro: Some(storia()), ..quattro() }, fatto()),
            ("fatto-spostati", Dentro { registro: Some(storia()), ..quattro() }, Sguardo { riga: [Default::default(), ("a20".into(), 1)], ..fatto() }),
            ("fatto-si-rimette", Dentro { registro: Some(storia()), coda: VecDeque::from([(1, Ordine::Rimetti((20..25).map(|i| (i, String::new())).collect()))]), in_corso: true, ..quattro() }, Sguardo { riga: [Default::default(), ("a20".into(), 1)], ..fatto() }),
            ("fatto-in-parte", Dentro { registro: Some(misto), ..pronto() }, fatto()),
            ("fatto-da-controllare", Dentro { registro: Some(persa), ..pronto() }, fatto()),
            ("fatto-non-partito", Dentro { esiti: vec![EsitoFile { id: None, nome: "Programma-1-setup.exe".into(), frase: carta::CAMBIATA.into() }], registro: Some(storia()), ..pronto() }, fatto()),
            ("fatto-niente", pronto(), fatto()),
            ("fatto-illeggibile", Dentro { registro: None, illeggibile: true, ..pronto() }, fatto()),
            ("permesso", quattro(), zero()),
        ]
    }

    pub(crate) fn stati() -> Vec<(&'static str, vista::Pagina)> {
        let mut tutti: Vec<_> = casi().into_iter().map(|(n, d, mut s)| (n, pagina(&d, &mut s, ORA))).collect();
        sospendi(&mut tutti.last_mut().unwrap().1);
        tutti
    }

    /// Il pannello vero sulla pagina Disco, che segue il ponte.
    fn sulla_pagina(s: &Scena) -> crate::Pannello {
        use slint::ComponentHandle;
        crate::test_ui::piattaforma_di_prova();
        let p = crate::Pannello::new().unwrap();
        crate::pannello::collega_fuoco(&p);
        p.set_aperto(true);
        p.show().unwrap();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        s.p.riempi(&p);
        s.p.pannello_aperto(&p);
        let (ponte, debole) = (s.p.clone(), p.as_weak());
        p.on_vista_cambiata(move || ponte.vista_cambiata(&debole.upgrade().unwrap()));
        p.set_vista("disco".into());
        tempo(20);
        tempo(1000);
        p
    }

    fn tempo(ms: u64) {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    }

    /// Dove sta un pulsante; `None` se non c'è.
    fn posto_di(p: &crate::Pannello, nome: &str) -> Option<(f32, f32)> {
        use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
        // Il pulsante può dire dopo il suo nome di che proposta è.
        let (inizio, nome) = (format!("{nome}: "), nome.to_owned());
        let suo = move |e: &ElementHandle| e.accessible_role() == Some(AccessibleRole::Button) && e.accessible_label().is_some_and(|l| l == nome.as_str() || l.starts_with(&inizio));
        let e = ElementQuery::from_root(p).match_descendants().match_predicate(suo).find_all().into_iter().next()?;
        let (pos, lato) = (e.absolute_position(), e.size());
        Some((pos.x + lato.width / 2.0, pos.y + lato.height / 2.0))
    }

    /// Un clic; `mosso`: il puntatore ci arriva, se no è già lì.
    fn clic(p: &crate::Pannello, (x, y): (f32, f32), mosso: bool) {
        use slint::platform::{PointerEventButton, WindowEvent};
        use slint::ComponentHandle;
        let position = slint::LogicalPosition::new(x, y);
        if mosso {
            for x in [x - 1.0, x] {
                p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
            }
        }
        p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
    }

    /// Il segno di ciò che si vede.
    fn segno(p: &crate::Pannello) -> String {
        p.get_disco_dettaglio().segno.into()
    }

    fn quante_proposte(s: &Scena) -> (usize, usize) {
        let d = s.p.disco.dentro.borrow();
        (d.proposte.len(), d.coda.len())
    }

    /// Due spostamenti pronti: ognuno basta un sì, e il secondo prende il posto del primo.
    fn due_spostamenti() -> Scena {
        let s = pronta();
        let due = |c: &str| Proposta { chiave: c.into(), ..fatture() };
        {
            let mut d = s.p.disco.dentro.borrow_mut();
            d.proposte = vec![due("una"), due("due"), due("tre")];
        }
        s
    }

    /// Una risposta sola: la proposta che prende il posto non riceve il secondo clic, né subito né dopo che lo sfondo l'ha
    /// ridisegnata; con la mano che si muove risponde.
    #[test]
    fn doppio_clic_su_si() {
        for nome in ["Sì, sposta", "No", "Più tardi"] {
            for ridisegna in [false, true] {
                let s = due_spostamenti();
                let p = sulla_pagina(&s);
                let dove = posto_di(&p, nome).expect(nome);
                clic(&p, dove, true);
                assert_eq!(quante_proposte(&s).0, 2, "{nome}: la prima risposta vale");
                if ridisegna {
                    tempo(300);
                    s.p.disco_mostra();
                }
                clic(&p, dove, false);
                assert_eq!(quante_proposte(&s).0, 2, "{nome}: il secondo clic non è per la seconda ({ridisegna})");
                tempo(300);
                clic(&p, dove, true);
                assert_eq!(quante_proposte(&s).0, 1, "{nome}: con la mano che si muove sì");
            }
        }
        // Per il Cestino: il doppio clic apre la conferma e non la dà.
        let s = pronta();
        s.giro(s.doppioni(2));
        let p = sulla_pagina(&s);
        let dove = posto_di(&p, "Sì, tieni questa").expect("il sì");
        clic(&p, dove, true);
        clic(&p, dove, false);
        clic(&p, dove, true);
        assert_eq!(quante_proposte(&s), (2, 0), "niente è partito");
        assert!(p.get_disco_dettaglio().conferma);
        clic(&p, posto_di(&p, "Metti nel Cestino").expect("il secondo sì"), true);
        assert_eq!(quante_proposte(&s), (1, 1));
        // La proposta dopo non ha già la conferma aperta.
        assert!(!p.get_disco_dettaglio().conferma);
    }

    /// Un tasto tenuto premuto non risponde due volte, e non passa alla proposta dopo.
    #[test]
    fn invio_ripetuto() {
        use crate::test_ui::{etichetta_col_fuoco, tasto};
        use slint::platform::{Key, WindowEvent};
        use slint::ComponentHandle;
        for t in [Key::Return, Key::Space] {
            let s = due_spostamenti();
            let p = sulla_pagina(&s);
            for _ in 0..12 {
                if etichetta_col_fuoco(&p).starts_with("Sì, sposta") {
                    break;
                }
                tasto(&p, Key::Tab);
            }
            assert!(etichetta_col_fuoco(&p).starts_with("Sì, sposta"));
            p.window().dispatch_event(WindowEvent::KeyPressed { text: t.into() });
            for _ in 0..30 {
                p.window().dispatch_event(WindowEvent::KeyPressRepeated { text: t.into() });
                slint::platform::update_timers_and_animations();
            }
            p.window().dispatch_event(WindowEvent::KeyReleased { text: t.into() });
            assert_eq!(quante_proposte(&s).0, 2, "una risposta sola");
            assert!(!etichetta_col_fuoco(&p).starts_with("Sì, sposta"), "il fuoco non resta su un sì");
            tasto(&p, t);
            assert_eq!(quante_proposte(&s).0, 2, "premere ancora non basta");
        }
    }

    /// Esc chiude la conferma e nient'altro; un altro Esc fa ciò che fa in ogni pagina.
    #[test]
    fn esc_chiude_solo_la_conferma() {
        use crate::test_ui::tasto;
        use slint::platform::Key;
        let s = pronta();
        s.giro(s.doppioni(2));
        let p = sulla_pagina(&s);
        clic(&p, posto_di(&p, "Sì, tieni questa").expect("il sì"), true);
        assert!(p.get_disco_dettaglio().conferma);
        tasto(&p, Key::Escape);
        assert_eq!((p.get_disco_dettaglio().conferma, p.get_vista().as_str(), p.get_aperto()), (false, "disco", true));
        assert_eq!((quante_proposte(&s), s.p.disco.dentro.borrow().conferma.is_none()), ((2, 0), true));
    }

    /// Cambiando la copia, importo ed elenco si rifanno prima del sì, e una conferma aperta si chiude.
    #[test]
    fn cambiare_copia_rifa_i_conti() {
        let s = pronta();
        let chiave = {
            let mut d = s.p.disco.dentro.borrow_mut();
            let mut m = manuale();
            (m.file[2].byte, m.nel_cloud) = (10 << 20, vec![1]);
            d.proposte = vec![m];
            "copie"
        };
        let p = sulla_pagina(&s);
        let testo = || p.get_disco_dettaglio().testo.to_string();
        assert!(testo().contains("10 MB"), "{}", testo());
        s.p.disco_azione_pagina(vista::SI, &segno(&p));
        assert!(p.get_disco_dettaglio().conferma);
        s.p.disco_azione_pagina(vista::VOCE, &format!("c2@{}", segno(&p)));
        assert!(!p.get_disco_dettaglio().conferma && s.p.disco.dentro.borrow().conferma.is_none());
        assert!(testo().ends_with("48 MB."), "{}", testo());
        assert_eq!(s.p.disco_conferma(chiave, None), Accolta::NonCePiu, "il sì di prima non vale più");
        // Quella nel cloud, o una che non c'è, non si sceglie.
        for no in ["c1", "c9", "m1", "x"] {
            s.p.disco_azione_pagina(vista::VOCE, &format!("{no}@{}", segno(&p)));
            assert_eq!(s.p.disco.dentro.borrow().copie.get(chiave), Some(&2), "{no}");
        }
        s.p.disco_azione_pagina(vista::SI, &segno(&p));
        let voci: Vec<String> = slint::Model::iter(&p.get_disco_voci()).map(|v| v.narratore.to_string()).collect();
        assert!(voci.len() == 1 && voci[0].contains("Manuali"), "{voci:?}");
        assert!(p.get_disco_dettaglio().nota.contains("Desktop"), "che cosa resta");
        s.p.disco_azione_pagina(vista::CONFERMA, &segno(&p));
        let d = s.p.disco.dentro.borrow();
        assert!(matches!(d.coda.front(), Some((_, Ordine::Proposta(_, Some(2), None)))), "{}", d.coda.len());
    }

    /// Un permesso di Claude: nessun sì risponde, da nessuna strada, e il secondo sì va richiesto da capo.
    #[test]
    fn permesso_sopra() {
        use crate::test_ui::tasto;
        use slint::platform::Key;
        let s = pronta();
        s.giro(s.doppioni(2));
        let chiave = s.chiavi().remove(0);
        let p = sulla_pagina(&s);
        clic(&p, posto_di(&p, "Sì, tieni questa").expect("il sì"), true);
        let secondo = posto_di(&p, "Metti nel Cestino").expect("il secondo sì");
        let decisione = s.p.permesso_di_prova(1, "s1", 1);
        assert!(!p.get_disco_dettaglio().conferma);
        assert_eq!(p.get_disco_avviso(), carta::PERMESSO_PRIMA);
        clic(&p, secondo, true);
        clic(&p, posto_di(&p, "Sì, tieni questa").expect("si legge ancora"), true);
        for _ in 0..12 {
            tasto(&p, Key::Tab);
            if crate::test_ui::etichetta_col_fuoco(&p).starts_with("Sì") {
                tasto(&p, Key::Return);
            }
        }
        assert_eq!(s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None }), Accolta::NonSiPuo);
        s.p.disco.dentro.borrow_mut().conferma = Some((chiave.clone(), Some(0)));
        assert_eq!(s.p.disco_conferma(&chiave, None), Accolta::NonSiPuo);
        assert_eq!(quante_proposte(&s), (2, 0));
        assert!(decisione.try_recv().is_err(), "e il permesso aspetta ancora");
        // Risolto altrove, la pagina torna: il sì si dà da capo.
        s.p.permesso_finito_di_prova(1);
        assert!(p.get_disco_avviso().is_empty() && !p.get_disco_dettaglio().conferma);
        assert_eq!(s.p.disco_risposta(&chiave, RispostaDisco::Si { tieni: None }), Accolta::DaConfermare);
    }

    /// Com'è andata un «Rimetti» che non riesce: perché, e il file è ancora dove si era detto.
    #[test]
    fn rimetti_a_posto_non_riuscito() {
        let s = pronta();
        let mostra = |a: &Azione| s.p.disco_arrivato(s.p.disco.accensione.get(), Notizia::Azioni(0, NovitaAzioni::Elenco(Some(vec![a.clone()]))));
        let a = azione(7, 4, "installer", "foto.exe", StatoAzione::Fatta);
        let p = sulla_pagina(&s);
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Elenco(_))));
        mostra(&a);
        s.p.disco_azione_pagina(vista::FILTRO, "fatto");
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Elenco(_))));
        mostra(&a);
        let testi = || slint::Model::iter(&p.get_disco_voci()).map(|v| v.testo.to_string()).collect::<String>();
        assert!(testi().contains("Nel Cestino"), "{}", testi());
        clic(&p, posto_di(&p, "Rimetti a posto").expect("il pulsante"), true);
        let spento = || slint::Model::row_data(&p.get_disco_pulsanti(), 0).is_some_and(|b| b.id == vista::RIMETTI && b.spento);
        assert!(spento(), "lo si sta facendo: resta al suo posto, spento");
        // Il registro vero non la conosce: l'ordine non parte.
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::NonPartita(PercheNo::NonSiRimette))));
        mostra(&a);
        assert!(testi().contains(carta::non_partita(PercheNo::NonSiRimette)), "{}", testi());
        assert!(p.get_disco_avviso().contains(carta::non_partita(PercheNo::NonSiRimette)));
        assert!(posto_di(&p, "Rimetti a posto").is_some() && !spento(), "si può riprovare");
        // E quando il processo dice di no, il suo perché.
        let g = s.p.disco.accensione.get();
        for (stato, indietro) in [(StatoAzione::Cominciata, true), (StatoAzione::Fatta, false)] {
            let azione = Box::new(Azione { stato, indietro, ..a.clone() });
            s.p.disco_arrivato(g, Notizia::Azioni(0, NovitaAzioni::Cambiata { azione, evento: None }));
        }
        assert!(testi().contains("Non l'ho rimesso a posto"), "{}", testi());
        assert_eq!(p.get_disco_dettaglio().titolo, "1 installer nel Cestino", "è ancora lì");
    }

    /// Una risposta che non si riesce a scrivere si dice, e si riprova.
    #[test]
    fn risposta_non_scritta_si_dice_e_si_riprova() {
        let s = pronta();
        s.giro(s.doppioni(2));
        let p = sulla_pagina(&s);
        // Una cartella al posto del file: non si scrive.
        let file = s.b.dati().join("disco-risposte.json");
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).unwrap();
        s.p.disco_azione_pagina(vista::NO, &segno(&p));
        s.fino(|n| matches!(n, Notizia::Risposte(false)));
        assert!(p.get_disco_avviso().contains(carta::RISPOSTA_NON_SCRITTA) && p.get_disco_avviso_riprova());
        std::fs::remove_dir(&file).unwrap();
        clic(&p, posto_di(&p, "Riprova").expect("Riprova"), true);
        s.fino(|n| matches!(n, Notizia::Risposte(true)));
        assert_eq!((p.get_disco_avviso().as_str(), p.get_disco_avviso_riprova()), ("", false));
        assert!(file.is_file());
    }

    /// «Vedi i file» chiede di mostrare un file solo, e se non si può lo dice senza il suo nome.
    #[test]
    fn vedi_i_file_senza_aprirli() {
        let s = pronta();
        s.p.disco.dentro.borrow_mut().proposte = vec![installer(), Proposta { file: vec![vera(r"Download\sparito.exe", 1, 9)], ..Proposta { chiave: "via".into(), ..installer() } }];
        let p = sulla_pagina(&s);
        for (riga, chiave) in [("p0", "installer"), ("p1", "via"), ("p1", "nessuna"), ("p1", r"C:\Windows\notepad.exe")] {
            s.p.disco_azione_pagina(vista::RIGA, riga);
            let vede = segno(&p);
            let (di_chi, comandi) = vede.split_once('~').unwrap();
            assert_eq!(di_chi, if riga == "p0" { "installer" } else { "via" });
            s.p.disco_azione_pagina(vista::VEDI, &format!("{chiave}~{comandi}"));
        }
        s.fino(|n| matches!(n, Notizia::Nota(_)));
        assert_eq!(s.p.disco.dentro.borrow().nota, carta::NON_SI_APRE);
        // Ognuno si apre sul suo thread: il primo può arrivare dopo.
        let entro = Instant::now() + LARGO;
        while !APERTI.lock().unwrap().contains(&format!(r"{CASA}\Download\Programma-0-setup.exe")) && Instant::now() < entro {
            std::thread::sleep(Duration::from_millis(10));
        }
        let aperti = APERTI.lock().unwrap().clone();
        assert!(aperti.contains(&format!(r"{CASA}\Download\Programma-0-setup.exe")), "{aperti:?}");
        assert!(!aperti.iter().any(|a| a.contains("notepad")), "solo ciò che la pagina mostra");
    }

    /// Le impostazioni cambiate da fuori: vale solo ciò che si vedeva.
    #[test]
    fn confermo_solo_cio_che_ho_visto() {
        let b = Banco::nuovo();
        letta(&b, |c| c.escluse.push(b.cartella("Privata")));
        let file = b.dati().join("disco.json");
        let buono = std::fs::read_to_string(&file).unwrap();
        let senza = |copie: u8| {
            let mut c: serde_json::Value = serde_json::from_str(&buono).unwrap();
            (c["escluse"], c["copie"]) = (serde_json::json!([]), copie.into());
            std::fs::write(&file, c.to_string()).unwrap();
        };
        senza(2);
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::Ferma(..), .. }));
        let p = sulla_pagina(&s);
        assert!(p.get_disco_dettaglio().titolo.contains("«Privata» non è più fra quelle escluse"), "{}", p.get_disco_dettaglio().titolo);
        // Con un permesso di Claude davanti non vale.
        let _decisione = s.p.permesso_di_prova(1, "s1", 1);
        s.p.disco_azione_pagina(vista::CONFERMO, &segno(&p));
        s.p.permesso_finito_di_prova(1);
        s.fino_a_vuoto();
        assert!(matches!(s.stato(), Stato::Ferma(..)));
        let prima = p.get_disco_dettaglio().chiave;
        // Cambia ancora, mentre la si guarda.
        senza(1);
        s.p.disco_azione_pagina(vista::CONFERMO, &segno(&p));
        s.fino(|n| matches!(n, Notizia::Nota(_)));
        assert!(matches!(s.stato(), Stato::Ferma(..)) && p.get_disco_avviso() == carta::IMPOSTAZIONI_CAMBIATE);
        assert_ne!(p.get_disco_dettaglio().chiave, prima, "un clic già in volo non vale per ciò che si vede ora");
        // Adesso l'ha visto. Prima «Torna com'era», poi di nuovo e «Confermo».
        s.p.disco_azione_pagina(vista::COME_PRIMA, &segno(&p));
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::Pronta, .. }));
        assert!(std::fs::read_to_string(&file).unwrap().contains("Privata"));
        senza(2);
        s.p.disco_impostato();
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::Ferma(..), .. }));
        tempo(20);
        s.p.disco_azione_pagina(vista::CONFERMO, &segno(&p));
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::Pronta, .. }));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("Privata"));
    }

    /// «Ricomincia» vuole due sì, e tiene una copia di ciò che c'era.
    #[test]
    fn ricominciare_vuole_due_si() {
        let b = Banco::nuovo();
        letta(&b, |c| c.escluse.push(b.cartella("Privata")));
        let file = b.dati().join("disco.json");
        std::fs::write(&file, "{rotto").unwrap();
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::Ferma(..), .. }));
        let p = sulla_pagina(&s);
        s.p.disco_azione_pagina(vista::DA_CAPO_SI, &segno(&p));
        s.fino_a_vuoto();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{rotto", "senza la domanda non vale");
        s.p.disco_azione_pagina(vista::DA_CAPO, &segno(&p));
        assert!(p.get_disco_dettaglio().conferma);
        s.p.disco_azione_pagina(vista::ANNULLA, "");
        s.p.disco_azione_pagina(vista::DA_CAPO_SI, &segno(&p));
        s.fino_a_vuoto();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{rotto");
        s.p.disco_azione_pagina(vista::DA_CAPO, &segno(&p));
        s.p.disco_azione_pagina(vista::DA_CAPO_SI, &segno(&p));
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::Pronta, .. }));
        let copie = std::fs::read_dir(s.b.dati()).unwrap().filter(|f| std::fs::read_to_string(f.as_ref().unwrap().path()).is_ok_and(|t| t.contains("Privata") || t == "{rotto")).count();
        assert_eq!(copie, 2, "ciò che c'era e l'ultima confermata");
    }

    /// m11: un ordine che aspetta si ritira, e la proposta torna; uno cominciato no.
    #[test]
    fn ordine_in_attesa_si_ritira() {
        let s = pronta();
        s.giro(s.doppioni(1));
        let chiave = s.chiavi().remove(0);
        let altro = s.finti.nuovo();
        let c = letta(&s.b, |_| {});
        let g = Giro::avvia(&s.turno, &*s.finti, prepara(&c, &s.b.dati(), &s.b), Modi::default(), |_| {}).unwrap();
        approva(&s, &chiave);
        s.fino(|n| matches!(n, Notizia::Ordine(_, ComeVa::Aspetta) | Notizia::Azioni(_, NovitaAzioni::NonPartita(_))));
        let p = sulla_pagina(&s);
        assert_eq!((p.get_disco_sintesi().azione_testo.as_str(), quante_proposte(&s)), ("Annulla", (0, 1)));
        clic(&p, posto_di(&p, "Annulla l'ordine che aspetta").expect("Annulla"), true);
        assert_eq!((s.chiavi(), occupato(&s)), (vec![chiave], false));
        assert_eq!(p.get_disco_sintesi().azione_testo, "Controlla ora");
        altro.esce();
        assert!(g.chiudi(LARGO));
        let prima = s.argomenti();
        s.passano(ASPETTA);
        s.passa();
        s.fino_a_vuoto();
        assert_eq!((s.argomenti(), quante_proposte(&s)), (prima, (1, 0)), "non parte più");
        // In corso non si ritira.
        s.p.disco.dentro.borrow_mut().coda.push_back((99, Ordine::Rimetti(vec![(1, "a".into())])));
        s.p.disco.dentro.borrow_mut().in_corso = true;
        s.p.disco_azione_pagina(vista::RITIRA, "");
        assert!(occupato(&s));
        s.p.disco.dentro.borrow_mut().coda.clear();
        s.p.disco.dentro.borrow_mut().in_corso = false;
    }

    /// Un «Rimetti» in coda ritirato, da solo o fermando quello in corso, si dice: in fondo alla pagina e accanto ai suoi file.
    #[test]
    fn rimetti_ritirato_si_dice() {
        for ferma in [false, true] {
            let s = pronta();
            let p = sulla_pagina(&s);
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                d.registro = Some(vec![azione(20, 2, "installer", "Programma-1-setup.exe", StatoAzione::Fatta)]);
                if ferma {
                    d.coda.push_back((8, Ordine::Rimetti(vec![(7, "altro.bin".into())])));
                    d.in_corso = true;
                } else {
                    d.ritenta = ORA + ASPETTA;
                }
                d.coda.push_back((9, Ordine::Rimetti(vec![(20, "Programma-1-setup.exe".into())])));
            }
            s.p.disco.sguardo.borrow_mut().fatto = true;
            s.p.disco_azione_pagina(if ferma { vista::FERMA_ORDINE } else { vista::RITIRA }, "");
            assert_eq!(s.p.disco.dentro.borrow().coda.len(), usize::from(ferma));
            assert_eq!(p.get_disco_avviso(), carta::RIMETTI_RITIRATO);
            let voci: Vec<String> = slint::Model::iter(&p.get_disco_voci()).map(|v| v.testo.to_string()).collect();
            assert!(voci.iter().any(|v| v.contains(carta::RIMETTI_RITIRATO)), "{voci:?}");
            // Si può richiedere, e nel registro non resta niente: è una cosa detta, non fatta.
            assert!(vede(&s).pulsanti.iter().any(|b| b.id == vista::RIMETTI && !b.spento));
            let d = s.p.disco.dentro.borrow();
            assert!(d.registro.iter().flatten().all(|a| a.stato == StatoAzione::Fatta && !a.da_avvisare()));
            drop(d);
            s.p.disco.dentro.borrow_mut().coda.clear();
            s.p.disco.dentro.borrow_mut().in_corso = false;
        }
    }

    /// m10: la richiesta resta anche se la cartella dei dati per un momento non c'è, e l'attesa si dice.
    #[test]
    fn controlla_ora_che_aspetta_dice_perche() {
        let s = pronta();
        let p = sulla_pagina(&s);
        // Senza memoria libera.
        s.p.disco.dentro.borrow_mut().chiesto = true;
        s.p.disco.dentro.borrow_mut().attesa = Some(Attesa::Memoria { si_sa: true });
        s.p.disco_mostra();
        assert!(p.get_disco_avviso().starts_with("Aspetto che si liberi memoria"));
        let stato = |stato| s.p.disco_arrivato(s.p.disco.accensione.get(), Notizia::Stato { stato, storia: Storia::default(), quando: None });
        stato(Stato::SenzaDati(ErroreDati::NelCloud));
        assert!(s.p.disco.dentro.borrow().chiesto, "la richiesta non si perde");
        stato(Stato::Pronta);
        assert!(s.p.disco.dentro.borrow().chiesto);
    }

    /// La cartella scelta per questa volta viaggia con l'ordine, e vale solo se è ancora fra quelle buone.
    #[test]
    fn cambia_per_questa_volta() {
        let b = Banco::nuovo();
        let mete: Vec<_> = ["Archivio", "Altro"].iter().map(|n| (b.cartella(n), *n)).collect();
        letta(&b, |c| {
            c.destinazioni = mete.iter().map(|(p, n)| Destinazione { id: (*n).into(), nome: (*n).into(), percorso: p.clone(), volume: b.volume.borrow().clone(), extra: Default::default() }).collect();
            for k in &mut c.categorie {
                (k.destinazione, k.sotto) = (Some("Archivio".into()), String::new());
            }
        });
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        let f = s.file("prima/segreto.pdf", "b1");
        s.giro(Esito { completo: true, scaricati: vec![Scaricato { file: f, sito: None, installer: None }], ..Default::default() });
        assert_eq!(s.chiavi().len(), 1);
        let p = sulla_pagina(&s);
        clic(&p, posto_di(&p, "Cambia la cartella d'arrivo").expect("Cambia"), true);
        assert_eq!(slint::Model::iter(&p.get_disco_voci()).filter(|v| v.tipo == crate::DiscoVoceTipo::Scelta).count(), 2);
        s.p.disco_azione_pagina(vista::VOCE, &format!("m1@{}", segno(&p)));
        assert!(p.get_disco_dettaglio().titolo.ends_with("in Altro"), "{}", p.get_disco_dettaglio().titolo);
        let a = s.finti.nuovo();
        s.p.disco_azione_pagina(vista::SI, &segno(&p));
        let OrdineDato::Sposta { dove, .. } = s.rifiuta_tutto(&a) else { panic!("un altro ordine") };
        assert!(dove.starts_with(&s.b.percorso("Altro")), "la cartella scelta");
    }

    /// Dalla voce «è da controllare» la pagina si apre su «Fatto», e ciò che si è visto non torna spegnendo Disco.
    #[test]
    fn da_controllare_si_apre_su_fatto() {
        let b = Banco::nuovo();
        letta(&b, |_| {});
        a_meta(&b, &b.percorso("segreto.bin"), "");
        lascia_detto(&b, Motivo::EliminatoPerSempre, None);
        let s = prova_su(Banco::su(b.base.clone()), ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Elenco(Some(e))) if !e.is_empty()));
        let p = sulla_pagina(&s);
        assert!(p.get_disco_fatto());
        assert_eq!(p.get_disco_dettaglio().titolo, "1 file da controllare");
        s.fino_a_vuoto();
        drop(p);
        drop(s);
        assert!(!apre(&b, true), "l'ha già visto");
        // Se la pagina non è a schermo resta da dire.
        let b = Banco::nuovo();
        letta(&b, |_| {});
        a_meta(&b, &b.percorso("segreto.bin"), "");
        lascia_detto(&b, Motivo::EliminatoPerSempre, None);
        let s = prova_su(Banco::su(b.base.clone()), ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Elenco(Some(e))) if !e.is_empty()));
        s.fino_a_vuoto();
        drop(s);
        assert!(apre(&b, true));
    }

    /// Il gruppo si divide dopo un «Rimetti», e chi lo guardava ritrova l'azione.
    #[test]
    fn la_riga_scelta_segue_la_sua_azione() {
        let mut r: Vec<Azione> = (1..=3).map(|i| azione(i, 1, "installer", &format!("p{i}.exe"), StatoAzione::Fatta)).collect();
        let d = |r: &[Azione]| Dentro { registro: Some(r.to_vec()), ..pronto() };
        let mut s = Sguardo { fatto: true, ..Default::default() };
        assert_eq!(pagina(&d(&r), &mut s, ORA).dettaglio.titolo, "3 installer nel Cestino");
        (r[0].ordine, r[0].stato, r[0].ora_in) = (2, StatoAzione::Rimessa, None);
        let p = pagina(&d(&r), &mut s, ORA);
        assert_eq!((p.righe.len(), p.dettaglio.titolo.as_str()), (2, "1 file rimesso a posto"));
        // Sulle proposte: quella che se ne va lascia il posto a chi sale.
        let mut s = guarda("installer");
        assert_eq!(pagina(&quattro(), &mut s, ORA).scelta, 1);
        let mut meno = quattro();
        meno.proposte.remove(1);
        assert_eq!((pagina(&meno, &mut s, ORA).scelta, s.riga[0].0.as_str()), (1, "copie"));
        meno.proposte.truncate(1);
        assert_eq!(pagina(&meno, &mut s, ORA).scelta, 0);
    }

    /// R43 e m5: che cosa si dice quando non c'è niente.
    #[test]
    fn niente_da_proporre_non_e_ancora_da_controllare() {
        let titolo = |nome: &str| stati().into_iter().find(|(n, _)| *n == nome).unwrap().1.dettaglio;
        assert_eq!(titolo("mai").titolo, "Ancora da controllare");
        assert_eq!(titolo("mai-dopo-riavvio").titolo, "Ancora da controllare");
        assert!(titolo("mai-dopo-riavvio").testo.starts_with("Ultimo controllo "));
        assert_eq!(titolo("niente").titolo, "Nessuna proposta");
        assert_eq!(titolo("niente-non-letto-tutto").titolo, "Niente da proporre");
        assert!(titolo("niente-non-letto-tutto").testo.contains("14 file non si sono potuti leggere"));
    }

    /// Il giro di correzione 1: un sì vale solo per ciò che si è visto.
    mod cio_che_si_e_visto {
        use super::*;
        use crate::test_ui::{etichetta_col_fuoco, tasto};
        use crate::Pannello;
        use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        use slint::ComponentHandle;

        /// Il pulsante che si chiama così, o che dopo il suo nome dice di che proposta è.
        fn trova(p: &Pannello, nome: &str) -> Option<ElementHandle> {
            let nome = nome.to_owned();
            let suo = move |e: &ElementHandle| e.accessible_role() == Some(AccessibleRole::Button) && e.accessible_label().is_some_and(|l| l == nome.as_str() || l.starts_with(&format!("{nome}: ")));
            ElementQuery::from_root(p).match_descendants().match_predicate(suo).find_all().into_iter().next()
        }

        /// L'azione predefinita: è ciò che chiede Narrator.
        fn narratore(p: &Pannello, nome: &str) {
            trova(p, nome).unwrap_or_else(|| panic!("manca «{nome}»")).invoke_accessible_default_action();
        }

        fn acceso(p: &Pannello, nome: &str) -> bool {
            trova(p, nome).unwrap_or_else(|| panic!("manca «{nome}»")).accessible_enabled() == Some(true)
        }

        fn fuoco_su(p: &Pannello, inizio: &str) {
            for _ in 0..14 {
                if etichetta_col_fuoco(p).starts_with(inizio) {
                    return;
                }
                tasto(p, Key::Tab);
            }
            panic!("Tab non arriva a «{inizio}»");
        }

        fn si_legge(p: &Pannello, pezzo: &str) -> bool {
            let pezzo = pezzo.to_owned();
            !ElementQuery::from_root(p).match_descendants().match_predicate(move |e| e.accessible_label().is_some_and(|l| l.contains(&pezzo))).find_all().is_empty()
        }

        fn arriva(s: &Scena, n: Notizia) {
            s.p.disco_arrivato(s.p.disco.accensione.get(), n);
        }

        fn arriva_stato(s: &Scena, stato: Stato) {
            s.p.disco.dentro.borrow_mut().stato = stato;
            s.p.disco_mostra();
        }

        fn visto() -> Visto {
            let Lettura::Ferma(_, v) = leggi_con(&Banco::nuovo().dati(), true, &Banco::nuovo()) else { panic!("doveva mancare") };
            v
        }

        fn non_confermata(guarda: usize) -> Stato {
            let c = ConfigDisco { guarda: (0..guarda).map(|i| format!(r"{CASA}\Cartella {i}")).collect(), ..ConfigDisco::di_serie(&Banco::nuovo()) };
            Stato::Ferma(MotivoFermo::NonConfermata(Box::new(c)), visto())
        }

        fn una_cambiata() -> Stato {
            Stato::Ferma(MotivoFermo::Ridotta(vec![Riduzione::MenoCopie { erano: 3, sono: 2 }]), visto())
        }

        /// C1: due azioni di fila, con lo stesso pulsante o cercandolo di nuovo, danno una risposta sola; e il fuoco va a dire
        /// quale proposta ha preso il posto.
        #[test]
        fn due_azioni_di_narratore_una_risposta() {
            for nome in ["Sì, sposta", "No", "Più tardi"] {
                for (stesso, aspetta) in [(true, false), (true, true), (false, false), (false, true)] {
                    let s = due_spostamenti();
                    let p = sulla_pagina(&s);
                    let quello = trova(&p, nome).unwrap();
                    let agisci = || if stesso { quello.invoke_accessible_default_action() } else { narratore(&p, nome) };
                    for _ in 0..2 {
                        if quante_proposte(&s).0 == 3 {
                            agisci();
                            tempo(20);
                        }
                    }
                    assert_eq!(quante_proposte(&s).0, 2, "{nome}: la prima risposta vale");
                    // Se non aspetta, la seconda arriva prima che la pagina si ridisegni.
                    if aspetta {
                        tempo(500);
                    }
                    agisci();
                    let (restano, ordini) = quante_proposte(&s);
                    assert!(restano == 2 && ordini <= 1, "{nome}, stesso {stesso}, dopo {aspetta}: restano {restano}, ordini {ordini}");
                }
            }
            // Dopo la risposta il fuoco è sulla riga nuova, e il pulsante dice la proposta.
            let s = due_spostamenti();
            let p = sulla_pagina(&s);
            assert!(trova(&p, "Sì, sposta").unwrap().accessible_label().unwrap().contains("Fatture"), "dice quale proposta");
            fuoco_su(&p, "Sì, sposta");
            narratore(&p, "Sì, sposta");
            tempo(20);
            assert_eq!(quante_proposte(&s), (2, 1));
            assert!(etichetta_col_fuoco(&p).starts_with("5 file"), "{}", etichetta_col_fuoco(&p));
        }

        /// C1: la proposta cambia da sola fra l'annuncio e la risposta.
        #[test]
        fn proposta_cambiata_dopo_l_annuncio() {
            let s = due_spostamenti();
            let p = sulla_pagina(&s);
            fuoco_su(&p, "Sì, sposta");
            s.p.disco.dentro.borrow_mut().proposte.remove(0);
            s.p.disco_mostra();
            // Il tasto era per quella di prima, e così l'azione di Narrator: portano il fuoco, e basta.
            tasto(&p, Key::Return);
            assert_eq!(quante_proposte(&s), (2, 0), "niente è partito");
            narratore(&p, "Sì, sposta");
            tempo(20);
            assert_eq!(quante_proposte(&s), (2, 0), "niente è partito");
        }

        /// Un gruppo spostato, e il suo «Rimetti» in corso.
        fn si_sta_rimettendo() -> Scena {
            let s = pronta();
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                let mut a = azione(20, 2, "sposta", "fattura.pdf", StatoAzione::Fatta);
                a.a = format!(r"{CASA}\Documenti\Fatture\fattura.pdf");
                a.ora_in = Some(a.a.clone());
                d.coda = VecDeque::from([(1, Ordine::Rimetti(vec![(20, a.da.clone())]))]);
                (d.registro, d.in_corso) = (Some(vec![a]), true);
            }
            s.p.disco.sguardo.borrow_mut().fatto = true;
            s
        }

        /// Il «Rimetti» finisce senza riuscire: il registro è quello di prima.
        fn finito(s: &Scena) {
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                d.coda.clear();
                d.in_corso = false;
            }
            s.p.disco_mostra();
        }

        /// N1: finito un «Rimetti», ciò che si stava premendo non ne dà un altro.
        #[test]
        fn vedi_i_file_non_diventa_rimetti() {
            for su in ["Vedi i file", "Rimetti a posto"] {
                for strada in ["mouse", "tastiera", "Narrator"] {
                    let s = si_sta_rimettendo();
                    let p = sulla_pagina(&s);
                    s.p.disco.sguardo.borrow_mut().fatto = true;
                    s.p.disco_mostra();
                    tempo(20);
                    let quello = trova(&p, su).unwrap();
                    let (pos, lato) = (quello.absolute_position(), quello.size());
                    let position = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
                    match strada {
                        "mouse" => {
                            p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(position.x - 2.0, position.y) });
                            p.window().dispatch_event(WindowEvent::PointerMoved { position });
                            p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
                        }
                        _ => fuoco_su(&p, su),
                    }
                    finito(&s);
                    match strada {
                        "mouse" => p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left }),
                        "tastiera" => tasto(&p, Key::Return),
                        _ => quello.invoke_accessible_default_action(),
                    }
                    assert_eq!(s.p.disco.dentro.borrow().coda.len(), 0, "{strada} su «{su}»: è partito un altro Rimetti");
                    tempo(500);
                    assert!(acceso(&p, "Rimetti a posto"), "ora si può");
                }
            }
            // Intanto resta al suo posto, spento. Finito, chi lo vuole davvero lo preme.
            let s = si_sta_rimettendo();
            let p = sulla_pagina(&s);
            s.p.disco.sguardo.borrow_mut().fatto = true;
            s.p.disco_mostra();
            assert!(!acceso(&p, "Rimetti a posto"));
            finito(&s);
            tempo(20);
            fuoco_su(&p, "Rimetti a posto");
            tasto(&p, Key::Return);
            assert_eq!(s.p.disco.dentro.borrow().coda.len(), 1);
        }

        /// La regola: sotto lo stesso segno ogni posto ha lo stesso comando, acceso o spento allo stesso modo. Fa eccezione solo
        /// ciò che cambia perché la persona ha letto fino in fondo: «Confermo» si accende e «Scorri» se ne va, e il posto resta vuoto.
        #[test]
        fn lo_stesso_segno_gli_stessi_comandi() {
            // Tutti gli stati, con e senza un «Rimetti» in corso, un permesso davanti, l'elenco letto.
            let mut viste: Vec<(String, vista::Pagina, bool)> = Vec::new();
            for rimette in [false, true] {
                for (nome, mut d, mut s) in casi() {
                    if rimette {
                        let quali: Vec<_> = d.registro.iter().flatten().map(|a| (a.id, a.da.clone())).collect();
                        d.coda.push_back((9, Ordine::Rimetti(quali)));
                    }
                    let p = pagina(&d, &mut s, ORA);
                    let mut sospesa = p.clone();
                    sospendi(&mut sospesa);
                    viste.extend([(format!("{nome}, rimette {rimette}"), p.clone(), false), (format!("{nome}, rimette {rimette}, sospesa"), sospesa.clone(), true)]);
                    if p.dettaglio.da_leggere {
                        let letta = p.letta();
                        let mut letta_sospesa = letta.clone();
                        sospendi(&mut letta_sospesa);
                        assert_eq!(letta_sospesa.dettaglio.segno, sospesa.dettaglio.segno, "{nome}: leggere non cambia il segno nemmeno da sospesa");
                        viste.extend([(format!("{nome}, rimette {rimette}, letta"), letta, false), (format!("{nome}, rimette {rimette}, letta e sospesa"), letta_sospesa, true)]);
                    }
                }
            }
            let comandi = |p: &vista::Pagina, sospesa: bool| -> Vec<(usize, String, String, bool)> {
                let spento = |b: &crate::DiscoPulsanteUi| b.spento && (sospesa || b.id != vista::CONFERMO || p.dettaglio.perche.is_empty());
                p.pulsanti.iter().enumerate().filter(|(_, b)| !b.id.is_empty() && b.id != vista::SCORRI).map(|(i, b)| (i, b.id.to_string(), b.testo.to_string(), spento(b))).collect()
            };
            let mut sbagliati = Vec::new();
            for (i, (a, pa, sa)) in viste.iter().enumerate() {
                assert!(!pa.dettaglio.segno.is_empty(), "{a}");
                // Fuori dai pulsanti del dettaglio non c'è niente che tocchi file o impostazioni: il segno non serve.
                assert!(!vista::risponde(&pa.sintesi.azione_id) && pa.sintesi.azione_id != vista::VEDI, "{a}: {}", pa.sintesi.azione_id);
                if let Some(p) = pa.pulsanti.iter().position(|b| b.id == vista::SCORRI) {
                    assert_eq!(p, pa.pulsanti.len() - 1, "{a}: «Scorri» è l'ultimo, nessuno ne prende il posto");
                }
                for (b, pb, sb) in &viste[i + 1..] {
                    if pa.dettaglio.segno == pb.dettaglio.segno && comandi(pa, *sa) != comandi(pb, *sb) {
                        sbagliati.push(format!("{a} / {b}: {:?} {:?}", comandi(pa, *sa), comandi(pb, *sb)));
                    }
                }
            }
            assert!(sbagliati.is_empty(), "{sbagliati:#?}");
        }

        /// N5: con un permesso di Claude davanti l'elenco si legge, e resta letto.
        #[test]
        fn letto_anche_con_un_permesso_davanti() {
            let s = pronta();
            let p = sulla_pagina(&s);
            let _decisione = s.p.permesso_di_prova(1, "s1", 1);
            arriva_stato(&s, una_cambiata());
            tempo(20);
            let prima = segno(&p);
            for _ in 0..4 {
                tempo(500);
                assert_eq!(segno(&p), prima, "leggere non cambia il segno");
                assert_eq!(s.p.disco.sguardo.borrow().letta, p.get_disco_dettaglio().chiave.as_str(), "resta letto");
                assert!(!acceso(&p, "Confermo"), "prima si risponde a Claude");
            }
            // Risposto a Claude i pulsanti tornano: l'elenco si rilegge da solo, e non cambia più.
            s.p.permesso_finito_di_prova(1);
            for _ in 0..4 {
                tempo(500);
            }
            let dopo = segno(&p);
            assert!(dopo != prima && acceso(&p, "Confermo"));
            tempo(1000);
            assert_eq!(segno(&p), dopo);
        }

        /// «Toglila dall'elenco» parla di una cartella: per un'altra è un altro segno, anche se il pulsante è lo stesso.
        #[test]
        fn un_altra_cartella_un_altro_segno() {
            let di = |quale, nome: &str| {
                let stato = Stato::Rifiutata(Some((quale, nome.into())));
                pagina(&Dentro { stato, ..pronto() }, &mut Sguardo::default(), ORA).dettaglio.segno
            };
            for quale in [QualeCartella::Esclusa, QualeCartella::Cloud] {
                assert_eq!(di(quale, "Privato"), di(quale, "Privato"));
                assert_ne!(di(quale, "Privato"), di(quale, "Lavori"));
            }
        }

        /// Un comando della testata premuto e rilasciato su quello che ne ha preso il posto non fa niente.
        #[test]
        fn testata_premuta_prima_del_cambio() {
            let s = due_spostamenti();
            let p = sulla_pagina(&s);
            let (x, y) = posto_di(&p, "Controlla ora").unwrap();
            let position = slint::LogicalPosition::new(x, y);
            p.window().dispatch_event(WindowEvent::PointerMoved { position });
            p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            s.p.disco.dentro.borrow_mut().giro = Some(GiroVisto { sospeso: None, file: 1 });
            s.p.disco_mostra();
            assert_eq!(p.get_disco_sintesi().azione_testo, "Pausa");
            p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
            assert!(s.p.disco.dentro.borrow().giro.as_ref().unwrap().sospeso.is_none(), "il clic era per «Controlla ora»");
            tempo(20);
            clic(&p, posto_di(&p, "Sospendi il controllo").unwrap(), true);
            assert!(s.p.disco.dentro.borrow().giro.as_ref().unwrap().sospeso.is_some(), "premuta davvero risponde");
        }

        /// Un comando che non tocca niente, e cambia sotto il fuoco, lo tiene: «Pausa» e «Riprendi».
        #[test]
        fn pausa_e_riprendi_tengono_il_fuoco() {
            let s = pronta();
            s.p.disco.dentro.borrow_mut().giro = Some(GiroVisto { sospeso: None, file: 1 });
            let p = sulla_pagina(&s);
            fuoco_su(&p, "Pausa");
            tasto(&p, Key::Return);
            tempo(20);
            assert_eq!(etichetta_col_fuoco(&p), "Riprendi");
        }

        /// N2: la riga dice dove vanno davvero.
        #[test]
        fn la_riga_segue_la_cartella_scelta() {
            let due = vec![fatture(), Proposta { chiave: "altra".into(), dove: Some(arrivo("con", r"Documenti\Contabilità")), ..fatture() }];
            let altrove = HashMap::from([("sposta".to_owned(), arrivo("arc", "Archivio"))]);
            let mete = HashMap::from([("sposta".to_owned(), vec![arrivo("arc", "Archivio")])]);
            for proposte in [due, vec![fatture()]] {
                let p = pagina(&Dentro { proposte, altrove: altrove.clone(), mete: mete.clone(), ..quattro() }, &mut guarda("sposta"), ORA);
                assert!(p.dettaglio.titolo.ends_with("in Archivio"), "{}", p.dettaglio.titolo);
                let r = &p.righe[0];
                assert!(r.nome.contains("Archivio") && !r.nome.contains("Fatture"), "{}", r.nome);
                assert!(r.narratore.contains("Archivio") && !r.narratore.contains("Fatture"), "{}", r.narratore);
            }
        }

        /// N3: tante righe uguali in «Fatto» costano in proporzione.
        #[test]
        fn tante_righe_uguali() {
            let troppo = crate::agente_disco::proposte::tests::di_troppo(40, 10, 2.5, |n| {
                let r: Vec<_> = (1..=n as u64).map(|i| azione(i, i, "installer", "uguale.exe", StatoAzione::Fatta)).collect();
                let righe: Vec<_> = vista::gruppi(&r, ORA).iter().map(|g| vista::riga_fatto(g, ORA)).collect();
                let da = std::time::Instant::now();
                let nomi: HashSet<_> = vista::righe(&righe).into_iter().map(|r| r.nome.to_string()).collect();
                assert_eq!(nomi.len(), n, "tutte diverse");
                da.elapsed()
            });
            assert!(troppo < 2.5, "dieci volte le righe, {troppo:.1} volte il tempo dovuto");
        }

        /// N4: letto l'elenco con «Scorri», il fuoco va dove un altro Invio non fa danni, e non torna in cima alla pagina.
        #[test]
        fn dopo_l_ultimo_scorri() {
            let tante = Stato::Ferma(MotivoFermo::Ridotta((0..12).map(|i| Riduzione::GuardataAggiunta(format!(r"D:\Lavori {i}"))).collect()), visto());
            for (stato, atteso) in [(non_confermata(8), "Ricomincia…"), (tante, "Proposte")] {
                let s = pronta();
                let p = sulla_pagina(&s);
                arriva_stato(&s, stato);
                tempo(20);
                tempo(500);
                fuoco_su(&p, "Scorri");
                for _ in 0..30 {
                    if trova(&p, "Scorri").is_some() {
                        tasto(&p, Key::Return);
                        tempo(200);
                    }
                }
                assert!(acceso(&p, "Confermo"), "visto tutto");
                assert!(etichetta_col_fuoco(&p).starts_with(atteso), "{atteso}: {}", etichetta_col_fuoco(&p));
                tasto(&p, Key::Return);
                s.fino_a_vuoto();
                assert!(matches!(s.stato(), Stato::Ferma(..)), "un Invio di troppo non scrive le impostazioni");
            }
        }

        /// C1 in Rust: vale la chiave che si vedeva, non una qualunque che c'è.
        #[test]
        fn la_risposta_porta_la_chiave_vista() {
            let s = due_spostamenti();
            let p = sulla_pagina(&s);
            let vede = segno(&p);
            assert!(vede.starts_with("una~"), "{vede}");
            for azione in [vista::SI, vista::NO, vista::TARDI, vista::CONFERMA] {
                for chiave in ["tre", "nessuna", ""] {
                    s.p.disco_azione_pagina(azione, &vede.replace("una", chiave));
                    assert_eq!(quante_proposte(&s), (3, 0), "{azione} per «{chiave}» mentre si vede «una»");
                }
            }
            s.p.disco_azione_pagina(vista::SI, "una");
            assert_eq!(quante_proposte(&s), (3, 0), "senza i comandi che si vedevano non vale");
            s.p.disco_azione_pagina(vista::SI, &vede);
            s.p.disco_azione_pagina(vista::SI, &vede);
            assert_eq!(quante_proposte(&s), (2, 1));
        }

        /// I4: la conferma aperta da Narrator porta il fuoco vero su «Annulla».
        #[test]
        fn conferma_da_narratore_fuoco_su_annulla() {
            let s = pronta();
            s.giro(s.doppioni(2));
            let p = sulla_pagina(&s);
            for _ in 0..2 {
                if !p.get_disco_dettaglio().conferma {
                    narratore(&p, "Sì, tieni questa");
                    tempo(20);
                }
            }
            assert!(p.get_disco_dettaglio().conferma);
            assert_eq!(etichetta_col_fuoco(&p), "Annulla");
            assert_eq!(quante_proposte(&s), (2, 0));
        }

        /// I2: il fuoco non arriva da solo su «Confermo», nemmeno quando l'elenco ci sta tutto.
        #[test]
        fn fuoco_mai_da_solo_su_confermo() {
            for stato in [non_confermata(1), non_confermata(12), una_cambiata()] {
                let s = due_spostamenti();
                let p = sulla_pagina(&s);
                fuoco_su(&p, "Sì, sposta");
                arriva_stato(&s, stato.clone());
                tempo(20);
                tempo(500);
                assert!(!etichetta_col_fuoco(&p).starts_with("Confermo"), "{stato:?}: {}", etichetta_col_fuoco(&p));
                // E cambiando ancora sotto gli occhi.
                fuoco_su(&p, "Confermo");
                arriva_stato(&s, non_confermata(3));
                tempo(20);
                tempo(500);
                assert!(!etichetta_col_fuoco(&p).starts_with("Confermo"), "{stato:?}: {}", etichetta_col_fuoco(&p));
            }
        }

        /// R45: «Confermo» si accende solo quando l'elenco si è visto tutto, da qualunque strada, e finché è spento si dice perché.
        #[test]
        fn confermo_solo_dopo_aver_visto_tutto() {
            let ferma = |s: &Scena| {
                s.fino_a_vuoto();
                matches!(s.stato(), Stato::Ferma(MotivoFermo::NonConfermata(_), _))
            };
            for strada in ["rotella", "tastiera", "Narrator"] {
                let s = pronta();
                let p = sulla_pagina(&s);
                arriva_stato(&s, non_confermata(3));
                tempo(20);
                tempo(500);
                assert!(!acceso(&p, "Confermo"), "l'elenco non ci sta");
                assert!(si_legge(&p, "visto tutto l'elenco"), "dice perché è spento");
                narratore(&p, "Confermo");
                clic(&p, posto_di(&p, "Confermo").unwrap(), true);
                fuoco_su(&p, "Confermo");
                tasto(&p, Key::Return);
                s.p.disco_azione_pagina(vista::CONFERMO, &segno(&p));
                assert!(ferma(&s), "{strada}: spento non risponde");
                match strada {
                    "rotella" => {
                        let position = slint::LogicalPosition::new(300.0, 200.0);
                        for _ in 0..30 {
                            p.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -30.0 });
                            tempo(20);
                        }
                    }
                    "tastiera" => (0..30).for_each(|_| {
                        tasto(&p, Key::DownArrow);
                        tempo(20);
                    }),
                    _ => (0..30).for_each(|_| {
                        if trova(&p, "Scorri").is_some() {
                            narratore(&p, "Scorri");
                            tempo(20);
                        }
                    }),
                }
                tempo(500);
                assert!(acceso(&p, "Confermo"), "{strada}: visto tutto");
                assert!(!si_legge(&p, "visto tutto l'elenco"));
                // L'elenco cambia: si ricomincia.
                let prima = segno(&p);
                arriva_stato(&s, non_confermata(4));
                tempo(20);
                tempo(500);
                assert!(!acceso(&p, "Confermo"), "{strada}: è un altro elenco");
                s.p.disco_azione_pagina(vista::CONFERMO, &prima);
                assert!(ferma(&s), "{strada}: la conferma di prima non vale per questo");
            }
            // Con altrettanti righi ma più lunghi non basta la misura di prima.
            let s = pronta();
            let p = sulla_pagina(&s);
            arriva_stato(&s, non_confermata(1));
            tempo(200);
            arriva_stato(&s, non_confermata(20));
            tempo(200);
            tempo(200);
            assert!(!acceso(&p, "Confermo"));
            // Se ci sta tutto è acceso subito, e risponde.
            let s = pronta();
            let p = sulla_pagina(&s);
            arriva_stato(&s, una_cambiata());
            tempo(20);
            tempo(500);
            assert!(acceso(&p, "Confermo"));
            s.p.disco_azione_pagina(vista::CONFERMO, "");
            assert!({ s.fino_a_vuoto(); matches!(s.stato(), Stato::Ferma(..)) }, "senza la chiave della schermata non vale");
            for _ in 0..2 {
                if matches!(s.stato(), Stato::Ferma(..)) {
                    narratore(&p, "Confermo");
                    tempo(20);
                    s.fino_a_vuoto();
                }
            }
            if matches!(s.stato(), Stato::Ferma(..)) {
                // Il thread dei lavori può metterci più di quanto si è aspettato: risponde solo a chi chiede.
                s.fino(|n| matches!(n, Notizia::Stato { .. }));
            }
            assert!(!matches!(s.stato(), Stato::Ferma(..)), "la richiesta è arrivata al thread dei lavori");
        }

        fn tutti_diversi(che: &str, voci: &[crate::DiscoVoceUi]) {
            let testi: HashSet<_> = voci.iter().map(|v| v.testo.split(": ").next().unwrap().to_owned()).collect();
            let detti: HashSet<_> = voci.iter().map(|v| v.narratore.split(": ").next().unwrap().to_owned()).collect();
            let elenco: Vec<_> = voci.iter().map(|v| format!("{} / {}", v.testo, v.narratore)).collect();
            assert_eq!((testi.len(), detti.len()), (voci.len(), voci.len()), "{che}: {elenco:#?}");
        }

        /// I1 e m5: due file diversi non si leggono mai uguali, a video e per il Narrator.
        #[test]
        fn file_diversi_mai_uguali() {
            let lungo = |c: &str| format!(r"Download\{}{c}{}.pdf", "Verbale di consegna ".repeat(5), " e allegati tecnici di fornitura".repeat(3));
            let casi: [(&str, Vec<String>); 4] = [
                ("stesse ultime cartelle", vec![r"Foto\2024\Mare\a.jpg".into(), r"Backup\Foto\2024\Mare\a.jpg".into(), r"Altro\Foto\2024\Mare\a.jpg".into()]),
                ("parte tagliata", vec![lungo("uno"), lungo("due"), lungo("tre")]),
                ("caratteri tolti", vec![r"Download\a.pdf".into(), "Download\\a\u{200B}.pdf".into(), "Download\\\u{202E}a.pdf".into()]),
                ("spazi", vec![r"Download\a b.pdf".into(), r"Download\a  b.pdf".into(), r"Download\a   b.pdf".into()]),
            ];
            for (caso, percorsi) in casi {
                for genere in [Genere::Doppioni, Genere::Installer, Genere::Sposta, Genere::Versioni] {
                    let p = Proposta { dove: Some(arrivo("doc", "Documenti")), ..proposta("k", genere, percorsi.iter().map(|x| vera(x, 1, 9)).collect()) };
                    for conferma in [None, Some(("k".to_owned(), p.tieni))] {
                        if conferma.is_some() && matches!(genere, Genere::Sposta | Genere::Versioni) {
                            continue;
                        }
                        let e = conferma.is_some();
                        let vista = pagina(&Dentro { proposte: vec![p.clone()], conferma, ..pronto() }, &mut guarda("k"), ORA);
                        tutti_diversi(&format!("{caso}, {genere:?}, conferma {e}"), &vista.voci);
                        if e && genere == Genere::Doppioni {
                            // Quella che resta non si legge come una di quelle che vanno.
                            let resta = vista.dettaglio.nota.to_string();
                            for v in &vista.voci {
                                let va = v.testo.to_string();
                                assert!(!resta.contains(&va), "{caso}: «{resta}» e «{va}»");
                                let (nome, dove) = va.split_once(" — ").unwrap_or((&va, "\u{0}"));
                                assert!(!(resta.contains(&format!("«{nome}»")) && resta.contains(&format!(" in {dove}."))), "{caso}: «{resta}» e «{va}»");
                            }
                        }
                    }
                }
                let fatte: Vec<Azione> = percorsi.iter().zip(1..).map(|(x, i)| Azione { da: format!(r"{CASA}\{x}"), ..azione(i, 1, "installer", "x", StatoAzione::Fatta) }).collect();
                let vista = pagina(&Dentro { registro: Some(fatte), ..pronto() }, &mut Sguardo { fatto: true, ..Default::default() }, ORA);
                tutti_diversi(&format!("{caso}, Fatto"), &vista.voci);
                // E due proposte per due file diversi.
                let due = |i: usize| Proposta { chiave: format!("k{i}"), ..proposta("", Genere::Doppioni, vec![vera(&percorsi[i], 1, 9), vera(&format!(r"Desktop\{i}\x.pdf"), 1, 9)]) };
                let vista = pagina(&Dentro { proposte: vec![due(0), due(1)], ..pronto() }, &mut Sguardo::default(), ORA);
                assert!(vista.righe[0].nome != vista.righe[1].nome && vista.righe[0].narratore != vista.righe[1].narratore, "{caso}: {:?}", vista.righe);
            }
        }

        /// m5 e m11: cartelle diverse si dicono, e «Vedi i file» dice quale apre.
        #[test]
        fn piu_cartelle_si_dicono() {
            let p = proposta("k", Genere::Installer, vec![vera(r"Download\a.exe", 1, 9), vera(r"Desktop\b.exe", 1, 9)]);
            let v = pagina(&Dentro { proposte: vec![p], ..pronto() }, &mut guarda("k"), ORA);
            assert_eq!(v.dettaglio.da, "2 cartelle diverse");
            assert!(v.dettaglio.nota.contains("«Vedi i file» apre solo la prima: Download."), "{}", v.dettaglio.nota);
            assert!(v.voci[1].testo.contains("Desktop"), "{}", v.voci[1].testo);
        }

        /// I3 e m4: «Fatto» parla solo di ciò che è nel Cestino e si può rimettere, e pesa solo quello.
        #[test]
        fn fatto_conta_solo_cio_che_e_andato() {
            let di = |nome: &str| stati().into_iter().find(|(n, _)| *n == nome).unwrap().1.dettaglio;
            let parte = di("fatto-in-parte");
            assert_eq!(parte.nota, "Finché non svuoti il Cestino puoi rimetterne a posto 4.");
            assert!(parte.testo.contains("1,2 GB") && !parte.testo.contains("1,8 GB"), "{}", parte.testo);
            let persa = di("fatto-da-controllare");
            assert!(persa.nota.starts_with("1 file è eliminato per sempre."), "{}", persa.nota);
            assert!(persa.nota.ends_with("Finché non svuoti il Cestino puoi rimetterne a posto 4."), "{}", persa.nota);
            assert!(persa.testo.contains("1,2 GB"), "{}", persa.testo);
            assert_eq!(di("fatto").nota, "Finché non svuoti il Cestino puoi rimetterli a posto.");
            // Senza impronta non si può rimettere: non lo si promette.
            let a = Azione { impronta: String::new(), ..azione(1, 1, "installer", "a.exe", StatoAzione::Fatta) };
            let v = pagina(&Dentro { registro: Some(vec![a]), ..pronto() }, &mut Sguardo { fatto: true, ..Default::default() }, ORA);
            assert!(!v.dettaglio.nota.contains("rimetter"), "{}", v.dettaglio.nota);
            // m3: la promessa vale quanto l'elenco.
            assert!(di("installer-conferma").testo.contains("30 giorni"), "{}", di("installer-conferma").testo);
        }

        /// m1: la cartella scelta non va più bene. Lo si dice, e un clic già premuto non vale per l'altra.
        #[test]
        fn cartella_scelta_sparita_si_dice() {
            let s = pronta();
            let arc = arrivo("arc", "Archivio");
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                d.proposte = vec![fatture()];
                d.mete = HashMap::from([("sposta".into(), vec![arc.clone()])]);
                d.altrove = HashMap::from([("sposta".into(), arc)]);
            }
            let p = sulla_pagina(&s);
            assert!(p.get_disco_dettaglio().titolo.ends_with("in Archivio"));
            let (x, y) = posto_di(&p, "Sì, sposta").unwrap();
            let position = slint::LogicalPosition::new(x, y);
            for x in [x - 1.0, x] {
                p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
            }
            p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            arriva(&s, Notizia::Proposte { proposte: vec![fatture()], mete: HashMap::new(), nuovo: false });
            p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
            assert_eq!(quante_proposte(&s), (1, 0), "il clic era per l'altra cartella");
            assert!(p.get_disco_dettaglio().titolo.ends_with("in Fatture"));
            assert!(p.get_disco_avviso().contains("cartella che avevi scelto"), "{}", p.get_disco_avviso());
        }

        /// m1: una copia premuta su una proposta e rilasciata su quella che ha preso il posto non sceglie niente.
        #[test]
        fn copia_premuta_prima_del_cambio() {
            for cambia in [true, false] {
                let s = pronta();
                let di = |k: &str| proposta(k, Genere::Doppioni, ["Documenti", "Download", "Desktop"].iter().map(|c| vera(&format!(r"{c}\{k}.pdf"), 1, 9)).collect());
                s.p.disco.dentro.borrow_mut().proposte = vec![di("prima"), di("dopo")];
                let p = sulla_pagina(&s);
                tempo(20);
                let voce = ElementQuery::from_root(&p).match_descendants().match_predicate(|e| e.accessible_role() == Some(AccessibleRole::RadioButton)).find_all().remove(1);
                let (pos, lato) = (voce.absolute_position(), voce.size());
                let position = slint::LogicalPosition::new(pos.x + 40.0, pos.y + lato.height / 2.0);
                p.window().dispatch_event(WindowEvent::PointerMoved { position });
                p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
                if cambia {
                    s.p.disco.dentro.borrow_mut().proposte.remove(0);
                    s.p.disco_mostra();
                }
                p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
                assert_eq!(s.p.disco.dentro.borrow().copie.len(), usize::from(!cambia), "cambia {cambia}");
            }
        }

        /// m2: dopo «Cambia» da tastiera il fuoco è sulle cartelle.
        #[test]
        fn cambia_da_tastiera_va_alle_cartelle() {
            let s = pronta();
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                d.proposte = vec![fatture()];
                d.mete = HashMap::from([("sposta".into(), vec![arrivo("arc", "Archivio")])]);
            }
            let p = sulla_pagina(&s);
            fuoco_su(&p, "Cambia la cartella");
            tasto(&p, Key::Return);
            tempo(20);
            assert_eq!(etichetta_col_fuoco(&p), format!(r"{CASA}\Documenti\Fatture"));
            tasto(&p, Key::DownArrow);
            tasto(&p, Key::Space);
            tempo(20);
            assert!(p.get_disco_dettaglio().titolo.ends_with("in Archivio"));
            assert_eq!(etichetta_col_fuoco(&p), format!(r"{CASA}\Archivio"), "e ci resta");
        }

        /// m9: mentre controlla cambiano solo i numeri; il resto non si rifà.
        #[test]
        fn avanzamento_non_rifa_la_pagina() {
            let s = due_spostamenti();
            s.p.disco.dentro.borrow_mut().giro = Some(GiroVisto { sospeso: None, file: 1 });
            let p = sulla_pagina(&s);
            p.set_disco_piede("non toccato".into());
            arriva(&s, Notizia::Avanza(500));
            assert_eq!(p.get_disco_piede(), "non toccato");
            s.p.disco.dentro.borrow_mut().proposte.clear();
            s.p.disco_mostra();
            arriva(&s, Notizia::Avanza(1500));
            assert_eq!(p.get_disco_dettaglio().numero, "1.500");
        }

        /// m8: con un permesso davanti ciò che non risponde si vede spento.
        #[test]
        fn col_permesso_spento_cio_che_non_risponde() {
            let s = pronta();
            let p = sulla_pagina(&s);
            let _decisione = s.p.permesso_di_prova(1, "s1", 1);
            arriva_stato(&s, una_cambiata());
            tempo(20);
            tempo(500);
            assert!(!acceso(&p, "Confermo") && !acceso(&p, "Rimetti quelle di prima"));
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                (d.stato, d.registro) = (Stato::Pronta, Some(vec![azione(1, 1, "installer", "a.exe", StatoAzione::Fatta)]));
            }
            s.p.disco_azione_pagina(vista::FILTRO, "fatto");
            tempo(20);
            assert!(!acceso(&p, "Rimetti a posto"));
        }

        /// m10: Invio su ogni comando fa la sua cosa, dal pannello al ponte.
        #[test]
        fn invio_su_ogni_comando() {
            let s = pronta();
            s.giro(s.doppioni(2));
            let p = sulla_pagina(&s);
            fuoco_su(&p, "Fatto");
            tasto(&p, Key::Return);
            assert!(p.get_disco_fatto());
            fuoco_su(&p, "Proposte");
            tasto(&p, Key::Return);
            assert!(!p.get_disco_fatto());
            fuoco_su(&p, "Sì, tieni questa");
            tasto(&p, Key::Return);
            fuoco_su(&p, "Metti nel Cestino");
            tasto(&p, Key::Return);
            assert_eq!(quante_proposte(&s), (1, 1), "il secondo sì");
            s.p.disco.dentro.borrow_mut().non_scritta = true;
            s.p.disco_mostra();
            fuoco_su(&p, "Riprova");
            tasto(&p, Key::Return);
            s.fino(|n| matches!(n, Notizia::Risposte(true)));
            assert!(!p.get_disco_avviso_riprova());
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                d.coda.clear();
                (d.in_corso, d.chiesto) = (false, false);
            }
            s.p.disco_mostra();
            fuoco_su(&p, "Controlla ora");
            tasto(&p, Key::Return);
            let d = s.p.disco.dentro.borrow();
            assert!(d.chiesto || d.giro.is_some(), "la testata");
        }

        /// Dalla bozza: «Controlla ora» anche in «Fatto», i luoghi della persona corti, la copia nel cloud per prima.
        #[test]
        fn come_nella_bozza() {
            let di = |nome: &str| stati().into_iter().find(|(n, _)| *n == nome).unwrap().1;
            assert_eq!(di("fatto").sintesi.azione_testo, "Controlla ora");
            assert_eq!((di("sposta").dettaglio.da.as_str(), di("sposta").dettaglio.a.as_str()), ("Download", "Documenti › Fatture"));
            // Fuori da lì comincia dall'unità: non si confondono.
            let p = proposta("k", Genere::Doppioni, vec![Prova { percorso: r"D:\Download\a.pdf".into(), ..vera("x", 1, 1) }, vera(r"Download\a.pdf", 1, 1), Prova { percorso: r"C:\Utenti\altro\Download\a.pdf".into(), ..vera("x", 1, 1) }]);
            let v = pagina(&Dentro { proposte: vec![p], ..pronto() }, &mut guarda("k"), ORA);
            assert_eq!(v.voci.iter().map(|v| v.testo.as_str()).collect::<Vec<_>>(), ["D: › Download", "Download", "C: › … › altro › Download"]);
            let nube = di("doppioni-nel-cloud");
            assert_eq!(nube.voci[0].tipo, crate::DiscoVoceTipo::Nube);
            assert!(nube.voci[1].scelta);
        }

        /// m6 e m7: quattro proposte e l'ora dell'ultimo controllo si vedono senza scorrere, nessuna riga è tagliata a metà, e
        /// gli avvisi si leggono interi.
        #[test]
        fn quattro_righe_e_avvisi_interi() {
            let uno = |p: &Pannello, id: &str| {
                let e = ElementHandle::find_by_element_id(p, id).next().unwrap_or_else(|| panic!("{id}"));
                (e.absolute_position().y, e.absolute_position().y + e.size().height)
            };
            let s = pronta();
            {
                let (q, mut d) = (quattro(), s.p.disco.dentro.borrow_mut());
                (d.proposte, d.storia, d.visita) = (q.proposte, q.storia, q.visita);
            }
            let p = sulla_pagina(&s);
            let (lista, piede) = (uno(&p, "ImpiantoDisco::lista"), uno(&p, "ImpiantoDisco::piede-el"));
            let dettaglio = uno(&p, "ImpiantoDisco::dettaglio-el");
            let righe: Vec<_> = ElementHandle::find_by_element_type_name(&p, "RigaDisco").map(|e| (e.absolute_position().y, e.absolute_position().y + e.size().height)).collect();
            assert_eq!(righe.len(), 4);
            assert!(righe[3].1 <= lista.1 + 0.5 && piede.0 >= righe[3].1 && piede.1 <= dettaglio.1 + 1.0, "{righe:?} {piede:?} {dettaglio:?}");
            {
                let mut d = s.p.disco.dentro.borrow_mut();
                (d.non_scritta, d.nota) = (true, carta::CAMBIATA);
            }
            s.p.disco_mostra();
            tempo(20);
            let lista = uno(&p, "ImpiantoDisco::lista");
            let righe: Vec<_> = ElementHandle::find_by_element_type_name(&p, "RigaDisco").map(|e| (e.absolute_position().y, e.absolute_position().y + e.size().height)).filter(|r| r.0 < lista.1).collect();
            assert!(!righe.is_empty() && righe.iter().all(|r| r.1 <= lista.1 + 0.5), "una riga è tagliata: {righe:?} {lista:?}");
            let avviso = p.get_disco_avviso();
            let largo = crate::moduli::misura::larghezza(&avviso, crate::moduli::misura::Stile::Riga);
            let testo = ElementHandle::find_by_accessible_label(&p, &avviso).next().expect("l'avviso");
            let alte = (largo / testo.size().width).ceil();
            assert!(testo.size().height >= alte * 14.0, "{alte} righe in {}", testo.size().height);
        }
    }
}
