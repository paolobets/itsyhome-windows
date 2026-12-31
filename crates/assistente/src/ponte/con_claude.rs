//! Claude Code nel ponte (M3, Task 4 e 7A): il tubo protetto con l'aiutante `isola-hook`, le voci
//! delle sessioni, il colore degli occhi e la pillola media «attività dal vivo».
//!
//! Nessun timer a riposo: una sveglia singola alla prossima scadenza di una sessione, e il timer
//! da un secondo del testo di attività solo mentre serve (vedi `attivita_serve`).

mod api;
mod collegamento;
mod dettagli;

pub use collegamento::Contesto;
use super::{ponte, scrivi_se_cambia, Ponte, MARGINE_SVEGLIA};
use crate::attenzione::{Fonte, Livello, Pulsante, Voce, PULSANTE_IMPOSTAZIONI};
use crate::claude::{
    self, ID_AGGIORNA, ID_COLLEGAMENTO, ID_DECISIONE_TARDIVA, ID_TERMINALE_MANCANTE, PERMESSI_RISOLVIBILI, PULSANTE_CONSENTI, PULSANTE_NEGA, PULSANTE_RISPONDI,
    PULSANTE_TERMINALE,
};
use crate::moduli::pagina_agenti;
use crate::orologio::adesso_unix;
use crate::pillola;
use crate::{FinestraImpostazioni, LivelloUi, RigaModuloUi};
use casa_core::config::LimiteVisto;
use casa_core::diagnosi::{Contatore, Diagnosi};
use chrono::TimeZone;
use slint::Model;
use claude_hook::evento::{DatiEvento, EventoHook, TipoEvento};
use claude_hook::messaggio::testo_valido;
use claude_hook::sessioni::{Cambio, Stato};
use claude_hook::tubo::{NOME_AIUTANTE, SUFFISSO_PROVA};
use claude_hook::{DatiBarra, Limite};
use claude_hook::{
    avvia, nome_tubo, Arrivo, AttesaPermesso, AttesaRisposta, ConfigTubo, Contenuto, Decisione, ErroreAvvio, Gestore,
    RispostaUtente, ATTESA_MASSIMA, ATTESA_RISPOSTA, ATTESE_MASSIME,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// In prova (e solo con `ITSYHOME_ASSISTENTE_DIR`) il cliente ammesso dal tubo è questo percorso
/// invece di `isola-hook.exe` accanto all'assistente: serve alle prove con `sessioni_finte`.
pub const VARIABILE_AIUTANTE: &str = "ITSYHOME_AIUTANTE_ATTESO";

/// Quanti permessi possono aspettare insieme (quante connessioni serve il tubo). Uno in
/// più non ha voce né canale: Claude Code ripiega sul terminale.
const MASSIMO_PERMESSI: usize = 16;
/// Quanto il tubo aspetta una decisione: due secondi meno dell'aiutante (`ATTESA_MASSIMA`), così
/// quando il tubo risponde o rinuncia l'aiutante c'è ancora e un clic a ridosso del limite non
/// finisce nel vuoto.
const ATTESA_TUBO: Duration = Duration::from_secs(ATTESA_MASSIMA.as_secs() - 2);
/// Quanto il tubo aspetta una risposta dall'isola (H1): due secondi meno dell'aiutante
/// (`ATTESA_RISPOSTA`), con la stessa regola di `ATTESA_TUBO`: un Invio a ridosso del limite non
/// deve dare «Inviata» quando l'aiutante ha già smesso di leggere (revisione finale H1, m2).
const ATTESA_RISPOSTA_TUBO: Duration = Duration::from_secs(ATTESA_RISPOSTA.as_secs() - 2);
/// Dopo che la voce mostrata cambia, «Consenti» non risponde per questo tempo: chi stava per
/// cliccare (o ha cliccato due volte) su una richiesta non deve consentirne un'altra mai letta.
pub(super) const ARMAMENTO_CONSENTI: Duration = Duration::from_millis(600);

/// Il numero del prossimo permesso: unico e crescente per tutto il processo, anche se l'ascolto
/// riparte (un numero vecchio non può mai indicare un permesso nuovo).
static PROSSIMO_PERMESSO: AtomicU64 = AtomicU64::new(1);
/// Il numero della prossima attesa di risposta (H1): unico e crescente come quello dei permessi.
static PROSSIMA_ATTESA: AtomicU64 = AtomicU64::new(1);
/// Dopo l'Invio di una risposta, quanto si aspetta che Claude riparta (D17): senza eventi di lavoro
/// della sessione in questo tempo (le notifiche non contano, salvo le domande nuove: revisione
/// finale H1, I1) la casella
/// dice che Claude non ha ripreso e la sessione, se lavora ancora per il solo Invio, torna com'era.
const RIPRESA: Duration = Duration::from_secs(60);

/// Che cosa vedeva l'utente quando la voce mostrata è cambiata l'ultima volta: la voce della
/// pillola (il bloccante più vecchio) e la prima del pannello. Con un cambio, «Consenti» si
/// arma solo dopo `ARMAMENTO_CONSENTI` (confronto di istanti, nessun timer).
pub(super) struct Armamento {
    pillola: Option<String>,
    pannello: Option<String>,
    /// I permessi (voci con un pulsante delicato) col loro posto nell'elenco ordinato: la Coda li
    /// mostra tutti, e uno che cambia posto si arma di nuovo.
    permessi: Vec<(usize, String)>,
    dal: Cell<Instant>,
}

impl Armamento {
    pub(super) fn nuovo() -> Armamento {
        Armamento { pillola: None, pannello: None, permessi: Vec::new(), dal: Cell::new(Instant::now()) }
    }
}

/// Un permesso che aspetta: la sessione che l'ha chiesto e dove mandare la decisione (nessun canale
/// nel ramo B, dove la decisione si dà solo nel terminale). Solo chi ha chiesto riceve la risposta.
pub(super) struct Pendente {
    sessione: String,
    tx: Option<Sender<Decisione>>,
    /// Il numero d'ordine di arrivo della richiesta (`Arrivo::sequenza`): un evento di chiusura
    /// la chiude solo se è arrivato dopo.
    sequenza: u64,
}

/// Un'attesa di risposta aperta (H1, §2.5): uno `Stop` della sessione a cui l'utente può
/// rispondere dall'isola. Il canale porta al tubo il testo o l'annullo; `sequenza` è quella dello
/// `Stop` (D13: solo un evento arrivato dopo la annulla); `domanda` dice se Claude ha chiuso con una
/// domanda; `fino` quando l'attesa scade. Nessun contenuto: il `Debug` derivato basta (P17).
#[derive(Debug)]
pub(super) struct AttesaAperta {
    pub id: u64,
    tx: Sender<RispostaUtente>,
    pub sequenza: u64,
    pub domanda: bool,
    pub fino: chrono::DateTime<chrono::Local>,
}

/// Com'è andato l'Invio di una risposta (`Ponte::claude_invia_risposta`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EsitoRisposta {
    /// Il testo è andato all'aiutante, che sveglia Claude.
    Inviata,
    /// Vuoto dopo la pulizia: non parte nulla.
    Vuota,
    /// Oltre `MASSIMO_TESTO` caratteri dopo la pulizia: non parte nulla.
    TroppoLunga,
    /// L'attesa non c'è più (Claude è ripartito, scaduta, aiutante sparito, sessione o numero
    /// sbagliati): nessun byte parte.
    NonServePiu,
}

/// Ciò che la casella di una sessione mostra (P14): vive con l'attesa aperta e, dopo l'Invio,
/// fino al primo evento di lavoro della sessione (`sessioni::evento_di_lavoro`, I1) o, se non arriva, oltre il
/// controllo dei 60 s; così «Inviata. Claude riparte.»,
/// «Questa risposta non serve più…» e «Claude non ha ripreso…» hanno uno stato da cui nascere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatoCasella {
    /// L'attesa a cui la casella risponde; `None` = attesa già chiusa.
    pub id: Option<u64>,
    pub domanda: bool,
    /// Fino a quando l'attesa resta aperta, «15:42».
    pub fino: String,
    pub esito: Option<EsitoRisposta>,
    /// Dopo l'Invio Claude non è ripartito entro 60 s (D17).
    pub non_ripreso: bool,
}

/// La casella dopo l'Invio, con l'attesa già chiusa (P14): l'esito e, per una risposta inviata,
/// da quando e da quale stato la sessione è stata messa al lavoro (la ripresa da controllare).
/// Lo toglie solo un evento di lavoro della sessione (`sessioni::evento_di_lavoro`, I1), un nuovo `Stop` o la
/// sessione che sparisce. Nessun contenuto.
#[derive(Debug)]
pub(super) struct DopoInvio {
    domanda: bool,
    fino: chrono::DateTime<chrono::Local>,
    esito: EsitoRisposta,
    non_ripreso: bool,
    ripresa: Option<(Instant, Stato)>,
}

/// Le righe dell'impianto Elenco + dettaglio sono di Agenti (G2.5, C10 di D10): `elenco-modulo`
/// «agenti» e il nome dell'elenco «Sessioni», prima delle righe. Solo a vista Agenti aperta.
fn scrivi_elenco_di_agenti(p: &crate::Pannello) {
    scrivi_se_cambia(p.get_elenco_modulo(), "agenti".into(), |v| p.set_elenco_modulo(v));
    scrivi_se_cambia(p.get_nome_elenco(), "Sessioni".into(), |v| p.set_nome_elenco(v));
    scrivi_se_cambia(p.get_agenti_modo(), "sessioni".into(), |v| p.set_agenti_modo(v));
}

/// L'unico cliente che il tubo accetta: `isola-hook.exe` nella cartella di `exe`; in prova, se
/// data, la variabile `ITSYHOME_AIUTANTE_ATTESO` (passata: i test non leggono l'ambiente).
fn cliente_atteso(exe: &Path, in_prova: bool, variabile: Option<OsString>) -> PathBuf {
    match variabile.filter(|v| in_prova && !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => exe.with_file_name(NOME_AIUTANTE),
    }
}

/// La configurazione vera del tubo: il nome dell'utente (in prova con `-prova`) e l'aiutante
/// accanto a questo programma. `None` se il nome non si può calcolare (SID dell'utente illeggibile).
pub fn config_tubo() -> Option<ConfigTubo> {
    let in_prova = std::env::var_os(crate::avvio::VAR_CARTELLA).is_some_and(|v| !v.is_empty());
    let exe = std::env::current_exe().ok()?;
    Some(config_tubo_da(&nome_tubo().ok()?, &exe, in_prova, std::env::var_os(VARIABILE_AIUTANTE)))
}

/// `config_tubo` con nome, eseguibile, «in prova» e variabile passati.
fn config_tubo_da(nome: &str, exe: &Path, in_prova: bool, variabile: Option<OsString>) -> ConfigTubo {
    ConfigTubo {
        nome: if in_prova { format!("{nome}{SUFFISSO_PROVA}") } else { nome.to_owned() },
        cliente_atteso: cliente_atteso(exe, in_prova, variabile),
        attesa_massima: ATTESA_TUBO,
    }
}

/// Chiamata da `main` dopo `ponte::collega`: se Claude Code è collegato, si apre il tubo.
pub fn avvia_se_collegato(p: &Ponte) {
    avvia_se_collegato_con(p, config_tubo());
}

/// `avvia_se_collegato` con la configurazione passata (i test usano un nome di tubo unico).
fn avvia_se_collegato_con(p: &Ponte, config: Option<ConfigTubo>) {
    if !p.casa.con_config(|c| c.claude.collegato) {
        return;
    }
    match config {
        Some(c) => avvia_con(p, c),
        None if cfg!(windows) => voce_non_disponibile(p, ErroreAvvio::Altro("nome del tubo".into())),
        None => {}
    }
}

/// Per la versione nuova in prova (H4): se Claude è collegato e il tubo non c'è (all'avvio il nome era
/// di un altro, o il canale si è perso dopo) riprova ad aprirlo, poi dice se isola sta bene. Un tubo già
/// aperto non si tocca.
pub fn sta_bene_in_prova(p: &Ponte) -> bool {
    sta_bene_in_prova_con(p, config_tubo)
}

fn sta_bene_in_prova_con(p: &Ponte, config: impl FnOnce() -> Option<ConfigTubo>) -> bool {
    if p.claude_ascolto.borrow().is_none() {
        avvia_se_collegato_con(p, config());
    }
    p.sta_bene()
}

/// Apre il tubo con questa configurazione (le Impostazioni, al collegamento, lo chiamano). Un tubo
/// già aperto si chiude prima. Fuori da Windows non c'è tubo: non fa nulla.
pub fn avvia_con(p: &Ponte, config: ConfigTubo) {
    if !cfg!(windows) {
        return;
    }
    // Chiude il vecchio (tutte le istanze, prima di riprendere il nome) e i suoi permessi.
    let generazione = p.claude_ferma_tubo();
    let gestore = GestoreIsola::new(p.casa.diagnosi_condivisa(), generazione).con_rispondi(p.claude_rispondi.clone());
    match avvia(config, Arc::new(gestore)) {
        Ok(servitore) => {
            *p.claude_ascolto.borrow_mut() = Some(servitore);
            #[cfg(windows)]
            crate::sistema::primo_piano::ricorda_terminali(true);
            p.togli_voce(ID_COLLEGAMENTO);
        }
        Err(e) => voce_non_disponibile(p, e),
    }
}

/// La voce *attenzione* «Collegamento con Claude Code non disponibile».
fn voce_non_disponibile(p: &Ponte, e: ErroreAvvio) {
    let dettaglio = match e {
        ErroreAvvio::CanaleOccupato => "Il canale è occupato da un altro programma.",
        ErroreAvvio::Altro(_) => "Non è stato possibile aprire il canale.",
    };
    p.metti_voce(
        Voce {
            id: ID_COLLEGAMENTO.into(),
            livello: Livello::Attenzione,
            fonte: Fonte::Claude,
            titolo: "Collegamento con Claude Code non disponibile".into(),
            dettaglio: dettaglio.into(),
            pulsanti: vec![Pulsante::new(PULSANTE_IMPOSTAZIONI, "Impostazioni")],
            creata: Instant::now(),
            permesso: None,
            destinazione: "agenti",
            raggruppa_come: None,
        },
        true,
    );
}

/// A fine programma, prima di `ponte::spegni`: il tubo si chiude (i thread si raccolgono) e le
/// sveglie si fermano.
pub fn spegni() {
    if let Some(p) = ponte() {
        p.claude_ferma_tubo();
        p.sveglia_claude.stop();
        p.sveglia_ripresa.stop();
        p.timer_attivita.stop();
        // La finestra delle schede (se c'è) si chiude e il suo processo si raccoglie.
        p.dettagli_spegni();
    }
}

/// Un pulsante di una voce di Claude Code (il Task 12 ci aggiunge i suoi).
pub fn azione(p: &Ponte, voce: &str, pulsante: &str) {
    if pulsante == PULSANTE_TERMINALE {
        // «Apri il terminale» sulle voci «ti aspetta» e «ha finito»: la stessa strada del clic su
        // una riga della vista Claude (`apri-sessione`).
        if let Some(impronta) = claude::impronta_da_voce(voce) {
            p.claude_apri_terminale(impronta);
        }
    } else if pulsante == PULSANTE_RISPONDI {
        // «Rispondi» sulla voce «Claude ha finito» (H1, D19): la pagina Agenti sulla casella.
        if let Some(impronta) = claude::impronta_da_voce(voce) {
            p.claude_apri_risposta(impronta);
        }
    } else if voce == ID_TERMINALE_MANCANTE {
        // «Archivia» (e ogni altro pulsante): la voce ha detto quel che doveva.
        p.sveglia_terminale.stop();
        p.togli_voce(voce);
    } else if voce == ID_COLLEGAMENTO && pulsante == PULSANTE_IMPOSTAZIONI {
        p.chiedi_impostazioni();
    } else if voce == ID_DECISIONE_TARDIVA {
        p.togli_voce(voce);
    } else if voce == ID_AGGIORNA && pulsante == crate::attenzione::PULSANTE_HO_CAPITO {
        // Non si ripropone a ogni avvio (fino al prossimo collega/scollega).
        p.casa.aggiorna_config(|c| c.claude.aggiornamento_ignorato = true);
        p.togli_voce(voce);
    } else if voce == ID_AGGIORNA && pulsante == PULSANTE_IMPOSTAZIONI {
        // Si apre direttamente la sezione Agenti, dove il collegamento si aggiorna (con anteprima e conferma).
        crate::finestra_impostazioni::apri_al_punto(crate::finestra_impostazioni::PUNTO_CLAUDE, || p.chiedi_impostazioni());
    } else if claude::e_voce_di_avviso(voce) {
        // «Archivia» (e ogni altro pulsante): l'avviso è già segnato come dato e non torna.
        p.togli_voce(voce);
    } else if let Some(id) = claude::id_permesso_da_voce(voce) {
        let decisione = match pulsante {
            PULSANTE_CONSENTI => Decisione::Consenti,
            PULSANTE_NEGA => Decisione::Nega,
            _ => return,
        };
        p.claude_decidi(id, decisione, Instant::now());
    }
}

/// Un'attesa contata dal gestore per il tetto (D6): numero, sessione e canale (`None`: annullata
/// dal tetto, il suo thread nel tubo sta finendo).
type AttesaNelGestore = (u64, String, Option<Sender<RispostaUtente>>);

/// Come il gestore porta un lavoro al thread dell'interfaccia: di serie `invoke_from_event_loop`
/// col ponte di quel thread (`porta_al_ponte`); i test ne mettono uno che accoda, e fanno loro da
/// ciclo eventi. `false` = nessun ciclo eventi: il lavoro non partirà mai.
type Porta = Arc<dyn Fn(Box<dyn FnOnce(&Ponte) + Send>) -> bool + Send + Sync>;

fn porta_al_ponte() -> Porta {
    Arc::new(|lavoro| {
        slint::invoke_from_event_loop(move || {
            if let Some(p) = ponte() {
                lavoro(&p);
            }
        })
        .is_ok()
    })
}

/// Chi riceve ciò che il tubo ha accettato (già riconvalidato). Gira sui thread delle connessioni e
/// passa al thread dell'interfaccia solo l'evento ridotto.
struct GestoreIsola {
    /// Il registro condiviso (contatori atomici): i rifiuti si contano sul thread della connessione.
    diagnosi: Arc<Diagnosi>,
    /// Il numero del tubo a cui appartiene questo gestore (`Ponte::claude_generazione` al momento
    /// dell'apertura): un avviso arrivato quando il tubo è già un altro si ignora.
    generazione: u64,
    /// Si può rispondere dall'isola (D8, D9): lo scrive il ponte (`Ponte::claude_rispondi`), lo
    /// legge `attesa` sul thread della connessione, senza aspettare l'interfaccia.
    rispondi_possibile: Arc<AtomicBool>,
    /// Le attese di risposta aperte, dalla più vecchia: numero, sessione e canale (D6). Alla quinta
    /// la più vecchia ancora viva riceve `Annulla` e perde il canale (`None`: annullata, il suo
    /// thread nel tubo sta finendo); `attesa_finita` toglie il numero.
    attese: Mutex<Vec<AttesaNelGestore>>,
    /// Verso il thread dell'interfaccia (attese ed eventi con i dati).
    porta: Porta,
}

impl GestoreIsola {
    fn new(diagnosi: Arc<Diagnosi>, generazione: u64) -> GestoreIsola {
        GestoreIsola {
            diagnosi,
            generazione,
            rispondi_possibile: Arc::new(AtomicBool::new(false)),
            attese: Mutex::new(Vec::new()),
            porta: porta_al_ponte(),
        }
    }

    /// Il segnale «si può rispondere» del ponte (di serie spento: nessuna attesa).
    fn con_rispondi(mut self, rispondi_possibile: Arc<AtomicBool>) -> GestoreIsola {
        self.rispondi_possibile = rispondi_possibile;
        self
    }

    /// I test portano i lavori al loro ponte, senza ciclo eventi.
    #[cfg(test)]
    fn con_porta(mut self, porta: Porta) -> GestoreIsola {
        self.porta = porta;
        self
    }
}

impl Ponte {
    /// Ferma il tubo in funzione (se c'è), chiude i suoi permessi (nessuna decisione: spariscono le
    /// voci, nessun clic può più indicarli) e fa salire il numero del tubo. Restituisce il nuovo
    /// numero, per il tubo che si apre subito dopo.
    pub(super) fn claude_ferma_tubo(&self) -> u64 {
        let g = self.claude_generazione.get() + 1;
        self.claude_generazione.set(g);
        let servitore = self.claude_ascolto.borrow_mut().take();
        drop(servitore);
        #[cfg(windows)]
        crate::sistema::primo_piano::ricorda_terminali(false);
        self.claude_chiudi_tutti();
        // Le attese di risposta del tubo chiuso (Review Focus 5): nessuna resta.
        self.claude_chiudi_attese();
        g
    }

    /// Il tubo numero `generazione` ha detto di aver perso il canale. Vale solo se è ancora quello
    /// in funzione: un avviso in ritardo di un servitore già sostituito o chiuso non fa nulla.
    pub(super) fn claude_canale_perso(&self, generazione: u64) {
        if generazione != self.claude_generazione.get() {
            return;
        }
        self.claude_ferma_tubo();
        voce_non_disponibile(self, ErroreAvvio::CanaleOccupato);
    }
}

/// Porta un evento al thread dell'interfaccia. Se il ciclo eventi è finito non c'è più nessuno:
/// si ignora.
fn consegna(e: EventoHook, catena: Vec<(u32, String)>, sequenza: u64) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(p) = ponte() {
            evento_al_ponte(&p, e, DatiEvento::default(), catena, sequenza);
        }
    });
}

/// L'evento sul thread dell'interfaccia: lo stato della sessione, poi lo storico (P4: dopo
/// `claude_evento`, che non cambia), poi la catena dei processi.
fn evento_al_ponte(p: &Ponte, e: EventoHook, d: DatiEvento, catena: Vec<(u32, String)>, sequenza: u64) {
    let sessione = e.sessione.clone();
    let ora = Instant::now();
    #[cfg(any(windows, test))]
    let per_lo_storico = e.clone();
    p.claude_evento(e, sequenza, ora);
    #[cfg(any(windows, test))]
    p.storico_evento(&per_lo_storico, &d, ora);
    #[cfg(not(any(windows, test)))]
    drop(d);
    p.claude_imposta_catena(&sessione, catena);
}

/// Porta un permesso al thread dell'interfaccia.
fn consegna_permesso(
    id: u64,
    e: EventoHook,
    catena: Vec<(u32, String)>,
    tx: Option<Sender<Decisione>>,
    sequenza: u64,
) -> Result<(), slint::EventLoopError> {
    slint::invoke_from_event_loop(move || {
        if let Some(p) = ponte() {
            let sessione = e.sessione.clone();
            p.claude_permesso(id, e, tx, sequenza, Instant::now());
            p.claude_imposta_catena(&sessione, catena);
        }
    })
}

impl Gestore for GestoreIsola {
    fn evento(&self, a: Arrivo) {
        if let Contenuto::Evento(e) = a.contenuto {
            consegna(e, a.catena_mittente, a.sequenza);
        }
    }

    /// Un permesso: l'interfaccia ne fa una voce bloccante e questo thread aspetta la decisione
    /// sul canale. Ciò che non è una richiesta di permesso non apre nessuna attesa (Claude Code
    /// prosegue col suo flusso); col ramo B la voce c'è ma la risposta no.
    fn permesso(&self, a: Arrivo) -> Option<AttesaPermesso> {
        let Contenuto::Evento(e) = a.contenuto else { return None };
        let catena = a.catena_mittente;
        let sequenza = a.sequenza;
        if e.tipo != TipoEvento::PermissionRequest {
            consegna(e, catena, sequenza);
            return None;
        }
        self.diagnosi.conta(Contatore::claude_permessi);
        let id = PROSSIMO_PERMESSO.fetch_add(1, Ordering::Relaxed);
        if !PERMESSI_RISOLVIBILI {
            let _ = consegna_permesso(id, e, catena, None, sequenza);
            return None;
        }
        let (tx, rx) = channel();
        // Senza ciclo eventi nessuno può rispondere: il canale cade e Claude ripiega.
        consegna_permesso(id, e, catena, Some(tx), sequenza).ok()?;
        Some(AttesaPermesso { id, decisione: rx })
    }

    /// Nessuna risposta è arrivata (tempo scaduto, aiutante sparito, tubo chiuso): la voce non
    /// serve più.
    fn abbandonato(&self, id: u64) {
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(p) = ponte() {
                p.claude_permesso_finito(id);
            }
        });
    }

    /// Anche con nessun evento valido (un cliente che non è l'aiutante, un messaggio storto) i
    /// rifiuti arrivano al registro diagnostico, senza dati della richiesta.
    fn rifiutata(&self) {
        self.diagnosi.conta(Contatore::claude_rifiutate);
    }

    /// Il tubo non riesce più a creare istanze (nome preso da altri, risorse finite): il servitore
    /// ha smesso. Lo si chiude davvero, i permessi in attesa si chiudono e compare la voce
    /// «Collegamento con Claude Code non disponibile».
    fn canale_perso(&self) {
        let generazione = self.generazione;
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(p) = ponte() {
                p.claude_canale_perso(generazione);
            }
        });
    }

    /// La barra di stato (già riconvalidata dal tubo): al thread dell'interfaccia va solo
    /// `DatiBarra`.
    fn barra(&self, a: Arrivo) {
        let Contenuto::Barra(d) = a.contenuto else { return };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(p) = ponte() {
                p.claude_barra(d);
            }
        });
    }

    /// Uno `Stop` (H1, §2.5): con «si può rispondere» acceso (D8, D9) si apre un'attesa. Deciso
    /// qui, sul thread della connessione; l'apertura parte verso l'interfaccia **prima** dello
    /// `Stop` stesso (che il tubo consegna dopo). Il tetto di `ATTESE_MASSIME` lo tiene questo
    /// gestore (D6): alla quinta la più vecchia riceve `Annulla` subito, da qui.
    fn attesa(&self, a: &Arrivo, d: &DatiEvento) -> Option<AttesaRisposta> {
        let Contenuto::Evento(e) = &a.contenuto else { return None };
        if e.tipo != TipoEvento::Stop || !self.rispondi_possibile.load(Ordering::SeqCst) {
            return None;
        }
        let id = PROSSIMA_ATTESA.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = channel();
        let mut aperte = self.attese.lock().unwrap_or_else(|e| e.into_inner());
        let (sessione, sequenza, domanda, al_ponte) = (e.sessione.clone(), a.sequenza, d.domanda, tx.clone());
        // Senza ciclo eventi nessuno potrebbe rispondere: nessuna attesa, lo `Stop` è un evento.
        if !(self.porta)(Box::new(move |p| p.claude_apri_attesa(sessione, id, al_ponte, sequenza, domanda))) {
            return None;
        }
        // Una sola attesa per sessione: quella di prima riceve `Annulla` subito, da qui, e non conta
        // più (revisione finale H1, m1: così D6 resta vero anche prima che il ponte la annulli a sua
        // volta; un secondo `Annulla` non fa nulla, il tubo legge solo il primo messaggio).
        aperte.retain(|(_, s, tx)| {
            if *s != e.sessione {
                return true;
            }
            if let Some(tx) = tx {
                let _ = tx.send(RispostaUtente::Annulla);
            }
            false
        });
        // D6: alla quinta la più vecchia ancora viva riceve `Annulla`.
        while aperte.iter().filter(|(_, _, tx)| tx.is_some()).count() >= ATTESE_MASSIME {
            if let Some(vecchia) = aperte.iter_mut().find_map(|(_, _, tx)| tx.take()) {
                let _ = vecchia.send(RispostaUtente::Annulla);
            }
        }
        aperte.push((id, e.sessione.clone(), Some(tx)));
        Some(AttesaRisposta { id, risposta: rx, durata: ATTESA_RISPOSTA_TUBO })
    }

    /// L'attesa `id` è finita nel tubo: non conta più per il tetto e la casella si chiude.
    fn attesa_finita(&self, id: u64) {
        self.attese.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _, _)| *i != id);
        let _ = (self.porta)(Box::new(move |p| p.claude_attesa_finita(id)));
    }

    /// Un evento con i dati che l'aiutante ha mandato accanto: l'evento va come sempre
    /// (`claude_evento`); i dati (richiesta, file toccati, domanda) vanno allo storico (H1, Task 8).
    fn evento_con_dati(&self, a: Arrivo, d: DatiEvento) {
        let Contenuto::Evento(e) = a.contenuto else { return };
        let (catena, sequenza) = (a.catena_mittente, a.sequenza);
        let _ = (self.porta)(Box::new(move |p| evento_al_ponte(p, e, d, catena, sequenza)));
    }
}

/// Voci di contesto tenute al più (una per sessione, come le sessioni).
const MASSIMO_CONTESTI: usize = 16;

impl Ponte {
    /// I dati della barra di stato, sul thread dell'interfaccia. I limiti sono dell'account: le
    /// finestre presenti sostituiscono quelle note, una per una; una barra senza `rate_limits` (o
    /// senza una finestra) non cancella ciò che si sa. Il contesto è per sessione.
    pub(super) fn claude_barra(&self, d: DatiBarra) {
        self.claude_barra_a(d, adesso_unix());
    }

    /// Come `claude_barra`, a un'ora data (secondi dall'epoca): i test ne passano una.
    pub(super) fn claude_barra_a(&self, d: DatiBarra, ora: i64) {
        self.casa.diagnosi().conta(Contatore::claude_barre);
        // Il titolo della sessione (`session_name`) arriva solo da qui, non dagli hook: se cambia
        // voci, vista e nome della pillola lo seguono; assente non cancella quello di prima.
        let cambi = self.claude_sessioni.borrow_mut().imposta_titolo(&d.sessione, d.titolo.as_deref());
        if !cambi.is_empty() {
            self.claude_cambiate(&cambi, Instant::now());
        }
        {
            let mut l = self.claude_limiti.borrow_mut();
            let (cinque, sette) = l.get_or_insert((None, None));
            if d.cinque_ore.is_some() {
                *cinque = d.cinque_ore;
            }
            if d.sette_giorni.is_some() {
                *sette = d.sette_giorni;
            }
        }
        {
            let mut contesto = self.claude_contesto.borrow_mut();
            match d.contesto {
                None => {
                    contesto.remove(&d.sessione);
                }
                Some(c) => {
                    if !contesto.contains_key(&d.sessione) && contesto.len() >= MASSIMO_CONTESTI {
                        // Pieno: si lasciano solo le sessioni che gli eventi conoscono ancora.
                        let note: Vec<String> =
                            self.claude_sessioni.borrow().elenco().iter().map(|s| s.id.clone()).collect();
                        contesto.retain(|id, _| note.contains(id));
                    }
                    if contesto.contains_key(&d.sessione) || contesto.len() < MASSIMO_CONTESTI {
                        contesto.insert(d.sessione, c);
                    }
                }
            }
        }
        self.claude_ricorda_limiti(ora);
        // Limiti e contesto cambiati: avvisi e vista Claude (se aperta).
        self.claude_limiti_a(ora);
    }

    /// RC-56: i limiti appena arrivati nel file di stato (`ConfigClaude`), per mostrarli dopo un
    /// riavvio. Solo se il valore cambia e al più una volta al minuto: lo decide
    /// `claude::limite_da_salvare` nel momento in cui il dato arriva, senza timer.
    fn claude_ricorda_limiti(&self, ora: i64) {
        let (cinque, sette) = self.limiti_a(ora);
        let (salvato_c, salvato_s) = self.casa.con_config(|c| (c.claude.ultimo_cinque_ore.clone(), c.claude.ultimo_sette_giorni.clone()));
        let ultima = [&salvato_c, &salvato_s].into_iter().flatten().map(|v| v.visto_alle).max();
        let nuovo_c = cinque.and_then(|l| claude::limite_da_salvare(&l, salvato_c, ultima, ora));
        let nuovo_s = sette.and_then(|l| claude::limite_da_salvare(&l, salvato_s, ultima, ora));
        if nuovo_c.is_none() && nuovo_s.is_none() {
            return;
        }
        self.casa.aggiorna_config(|c| {
            c.claude.ultimo_cinque_ore = nuovo_c.or(c.claude.ultimo_cinque_ore.take());
            c.claude.ultimo_sette_giorni = nuovo_s.or(c.claude.ultimo_sette_giorni.take());
        });
    }

    /// I limiti dell'abbonamento sono cambiati (una barra, la soglia, la sveglia dell'azzeramento).
    pub(super) fn claude_limiti_cambiati(&self) {
        self.claude_limiti_a(adesso_unix());
    }

    /// Come `claude_limiti_cambiati`, a un'ora data (i test ne passano una). Una sveglia singola
    /// all'azzeramento del primo limite (anche a vista chiusa: toglie la voce d'avviso della
    /// finestra che si azzera); gli avvisi a soglia, una volta per finestra; poi la vista.
    pub(super) fn claude_limiti_a(&self, ora: i64) {
        let (cinque, sette) = self.limiti_a(ora);
        self.arma_sveglia_limiti(self.prossimo_azzeramento(ora), ora);
        let soglia = self.casa.con_config(|c| c.claude.soglia_limite).clamp(50, 100);
        for (finestra, limite) in [(claude::Finestra::CinqueOre, cinque), (claude::Finestra::SetteGiorni, sette)] {
            let Some(l) = limite else {
                // La finestra si è azzerata (o non c'è più il dato): l'avviso non ha più senso.
                self.togli_voce(finestra.id_voce());
                continue;
            };
            let avvisato = self.casa.con_config(|c| c.claude.limiti_avvisati.get(finestra.chiave()).copied());
            if let Some(v) = claude::avviso_limite(finestra, &l, soglia, avvisato, ora) {
                self.casa.aggiorna_config(|c| {
                    c.claude.limiti_avvisati.insert(finestra.chiave().to_owned(), l.azzera_alle);
                });
                self.metti_voce(v, true);
            }
        }
        // La pagina Agenti: i limiti e il loro caldo (la soglia, che può essere cambiata).
        self.aggiorna_vista_claude_a(ora);
        // La carta Agenti mostra il limite più alto.
        self.moduli_aggiorna("agenti");
    }

    /// Il primo azzeramento fra i limiti mostrati: quelli arrivati e, finché non ne arriva uno
    /// nuovo, quelli ricordati dal file di stato (RC-56). Per la sveglia singola dei limiti.
    fn prossimo_azzeramento(&self, ora: i64) -> Option<i64> {
        let (cinque, sette) = self.limiti_a(ora);
        let (ricordato_c, ricordato_s) = self.limiti_ricordati(ora);
        [cinque.map(|l| l.azzera_alle), sette.map(|l| l.azzera_alle), ricordato_c.map(|v| v.azzera_alle), ricordato_s.map(|v| v.azzera_alle)]
            .into_iter()
            .flatten()
            .min()
    }

    /// I limiti del file di stato che la vista mostra al posto di quelli che non sono (ancora)
    /// arrivati in questa esecuzione: una finestra per volta, solo se in corso (RC-56).
    fn limiti_ricordati(&self, ora: i64) -> (Option<LimiteVisto>, Option<LimiteVisto>) {
        let (arrivato_c, arrivato_s) = self.claude_limiti.borrow().map_or((false, false), |(c, s)| (c.is_some(), s.is_some()));
        let (salvato_c, salvato_s) = self.casa.con_config(|c| (c.claude.ultimo_cinque_ore.clone(), c.claude.ultimo_sette_giorni.clone()));
        let ancora_buono = |v: &LimiteVisto| v.azzera_alle > ora && v.percentuale.is_finite();
        (salvato_c.filter(|v| !arrivato_c && ancora_buono(v)), salvato_s.filter(|v| !arrivato_s && ancora_buono(v)))
    }

    /// Impostazioni › Agenti › Avvisi: i campi partono dalla configurazione (il limite all'80 % di
    /// serie, la soglia di spesa vuota = nessuna) e salvano al volo ciò che è valido.
    pub(crate) fn collega_soglie(&self, f: &FinestraImpostazioni) {
        let (limite, spesa) = self.casa.con_config(|c| (c.claude.soglia_limite.clamp(50, 100), c.claude.soglia_spesa));
        f.set_soglia_limite(limite.to_string().into());
        f.set_soglia_spesa(spesa.map(crate::lati::testo_massimo).unwrap_or_default().into());
        f.on_soglia_limite_scritta(|testo| ponte().map(|p| p.cambia_soglia_limite(&testo)).unwrap_or_default().into());
        f.on_soglia_spesa_scritta(|testo| ponte().map(|p| p.cambia_soglia_spesa(&testo)).unwrap_or_default().into());
    }

    /// «Avvisa al … % del limite»: valida e salva; restituisce l'errore da mostrare (vuoto =
    /// salvato). Un valore rifiutato non si salva.
    pub(crate) fn cambia_soglia_limite(&self, testo: &str) -> String {
        match claude::leggi_soglia_limite(testo) {
            Err(e) => e.to_owned(),
            Ok(v) => {
                if self.casa.con_config(|c| c.claude.soglia_limite) != v {
                    self.casa.aggiorna_config(|c| c.claude.soglia_limite = v);
                    // Abbassata sotto un limite già alto: l'avviso scatta subito.
                    self.claude_limiti_cambiati();
                }
                String::new()
            }
        }
    }

    /// «Soglia di spesa mensile ($)»: vuota = nessuna. Valida e salva; restituisce l'errore.
    pub(crate) fn cambia_soglia_spesa(&self, testo: &str) -> String {
        match claude::leggi_soglia_spesa(testo) {
            Err(e) => e.to_owned(),
            Ok(v) => {
                if self.casa.con_config(|c| c.claude.soglia_spesa) != v {
                    self.casa.aggiorna_config(|c| c.claude.soglia_spesa = v);
                    // Sui dati che ci sono (se freschi) e sul fondo scala dell'arco e del campo «Massimo».
                    self.claude_avviso_spesa(chrono::Utc::now());
                }
                String::new()
            }
        }
    }

    /// Un riepilogo nuovo: avviso di spesa a soglia e di spesa insolita. Solo con dati completi e
    /// aggiornati.
    pub(super) fn claude_riepilogo_cambiato(&self, adesso: chrono::DateTime<chrono::Utc>) {
        self.claude_avviso_spesa(adesso);
        self.claude_avviso_insolita(adesso);
    }

    /// Il riepilogo dell'ultima lettura se è riuscito, ha la spesa del mese e i suoi dati sono di
    /// questo mese (UTC): mai un avviso da dati assenti, falliti o fermi al mese scorso.
    /// Si presta in lettura (nessuna copia del `Riepilogo`): chi lo tiene non deve chiamare nulla
    /// che riscriva `api_ultimo`.
    fn riepilogo_fresco(&self, adesso: chrono::DateTime<chrono::Utc>) -> Option<std::cell::Ref<'_, api_claude::Riepilogo>> {
        let mese = adesso.format("%Y-%m").to_string();
        std::cell::Ref::filter_map(self.api_ultimo.borrow(), |u| match u {
            Some((_, Ok(r))) if r.errore.is_none() && r.aggiornato_a.is_some_and(|a| a.format("%Y-%m").to_string() == mese) => Some(r),
            _ => None,
        })
        .ok()
    }

    /// L'avviso di spesa a soglia (80 % e 100 %), una volta per gradino e per mese UTC.
    fn claude_avviso_spesa(&self, adesso: chrono::DateTime<chrono::Utc>) {
        let Some(soglia) = self.casa.con_config(|c| c.claude.soglia_spesa) else { return };
        let Some(spesa) = self.riepilogo_fresco(adesso).and_then(|r| r.spesa_mese) else { return };
        let mese = adesso.format("%Y-%m").to_string();
        let gia = self.casa.con_config(|c| c.claude.spesa_avvisata.get(&mese).copied());
        if let Some((gradino, voce)) = claude::avviso_spesa(&spesa, soglia, &mese, gia) {
            self.casa.aggiorna_config(|c| {
                // Restano solo i gradini del mese corrente: il file non cresce.
                c.claude.spesa_avvisata.retain(|m, _| *m == mese);
                c.claude.spesa_avvisata.insert(mese.clone(), gradino);
            });
            self.metti_voce(voce, true);
        }
    }

    /// L'avviso di spesa insolita: ieri è costato più di 3 volte la media dei 7 giorni prima
    /// (`api_claude::spesa_insolita`, solo con dati completi), una volta al giorno. Il giorno si salva senza un
    /// gesto, come la data delle cuffie scariche (`Ponte::bt_applica`): qui però la chiave da amministratore
    /// l'ha messa l'utente.
    fn claude_avviso_insolita(&self, adesso: chrono::DateTime<chrono::Utc>) {
        let oggi = adesso.date_naive();
        let ieri = oggi - chrono::Days::new(1);
        // Il prestito finisce qui: sotto non si tocca più `api_ultimo`.
        let importo = {
            let Some(r) = self.riepilogo_fresco(adesso) else { return };
            if !api_claude::spesa_insolita(&r, oggi) {
                return;
            }
            let Some(importo) = r.giorni.iter().find(|(d, _)| *d == ieri).map(|(_, i)| *i) else { return };
            importo
        };
        let giorno = ieri.format("%Y-%m-%d").to_string();
        if self.casa.con_config(|c| c.claude.insolita_avvisata.as_deref() == Some(giorno.as_str())) {
            return;
        }
        self.casa.aggiorna_config(|c| c.claude.insolita_avvisata = Some(giorno));
        self.metti_voce(claude::voce_insolita(&importo, ieri), true);
    }

    /// I limiti dell'abbonamento (5 ore, 7 giorni) a un'ora data (secondi dall'epoca): un limite
    /// già azzerato (`azzera_alle <= ora`) vale come assente. Senza abbonamento niente anelli.
    pub fn limiti_a(&self, ora: i64) -> (Option<Limite>, Option<Limite>) {
        let (c, s) = self.claude_limiti.borrow().unwrap_or((None, None));
        let buono = |l: &Limite| l.azzera_alle > ora && l.percentuale.is_finite();
        (c.filter(buono), s.filter(buono))
    }

    /// Come `limiti_a`, all'ora di adesso (per i test: il codice legge l'ora una volta sola e la
    /// passa a `limiti_a` e a `limiti_ricordati`).
    #[cfg(test)]
    pub fn limiti(&self) -> (Option<Limite>, Option<Limite>) {
        self.limiti_a(adesso_unix())
    }

    /// Un evento di Claude Code, sul thread dell'interfaccia.
    /// `sequenza`: l'ordine di arrivo della connessione (`Arrivo::sequenza`).
    pub(super) fn claude_evento(&self, e: EventoHook, sequenza: u64, ora: Instant) {
        self.casa.diagnosi().conta(Contatore::claude_eventi);
        // Claude Code è andato avanti (o la sessione è finita): chi aspettava una risposta non
        // serve più. Non la `Notification`: Claude ne manda una `permission_prompt` mentre il
        // permesso è ancora aperto.
        if matches!(
            e.tipo,
            TipoEvento::PreToolUse
                | TipoEvento::UserPromptSubmit
                | TipoEvento::Stop
                | TipoEvento::StopFailure
                | TipoEvento::SessionEnd
        ) {
            self.claude_chiudi_permessi(&e.sessione, sequenza);
        }
        // H1 (D13): lo stesso per l'attesa di una risposta dall'isola, ma non per lo `Stop` (un
        // `Stop` nuovo apre la sua attesa, che sostituisce quella di prima).
        if matches!(
            e.tipo,
            TipoEvento::PreToolUse | TipoEvento::UserPromptSubmit | TipoEvento::StopFailure | TipoEvento::SessionEnd
        ) {
            self.claude_annulla_attesa(&e.sessione, sequenza);
        }
        // Il primo evento di lavoro della sessione dopo un Invio (prompt, strumento, permesso, `Stop`,
        // errore, fine, o una domanda nuova: `agent_needs_input`, `elicitation_dialog`): Claude è
        // ripartito, la casella ha detto ciò che doveva (P14). Le altre `Notification` no.
        // Scostamento voluto dalla lettera di spec §2.4 e P14 («al primo evento»), deciso dal
        // controllore dopo la revisione finale H1 (I1): l'`idle_prompt` arriva circa 60 s dopo la
        // fine del turno proprio quando il risveglio è fallito, e prova il contrario della ripresa;
        // toglierlo qui farebbe sparire l'avviso D17 «Claude non ha ripreso: guarda nel terminale.».
        // Il controllo dei 60 s (`claude_controlla_ripresa`) non lo toglie: lo segna «non ha
        // ripreso», e lo stato resta finché arriva un evento di lavoro, un nuovo `Stop` o la
        // sessione sparisce. Stessa regola di `Sessione::ultimo_lavoro`.
        if claude_hook::sessioni::evento_di_lavoro(&e) {
            self.claude_dopo_invio.borrow_mut().remove(&e.sessione);
        }
        let cambi = {
            let mut s = self.claude_sessioni.borrow_mut();
            s.ricevi(&e, ora)
        };
        // Una sessione scalzata dal limite delle 16 (non quella dell'evento, la cui fine segue D13
        // con la sequenza) non lascia la sua attesa orfana (revisione finale H1, m5).
        for c in &cambi {
            if let Cambio::Tolta(id) = c {
                if *id != e.sessione {
                    self.claude_togli_attesa(id);
                }
            }
        }
        self.claude_cambiate(&cambi, ora);
    }

    /// La catena dei processi (aiutante -> `claude.exe` -> terminale...) che il tubo ha preso al
    /// primo evento di una sessione, tenuta per portare davanti il suo terminale. Vale solo per
    /// una sessione già nota e solo se non è vuota (di norma arriva col primo evento e basta);
    /// una per sessione, quindi 16 al più; tolta con la sessione.
    pub(super) fn claude_imposta_catena(&self, sessione: &str, catena: Vec<(u32, String)>) {
        if catena.is_empty() || !self.claude_sessioni.borrow().elenco().iter().any(|s| s.id == sessione) {
            return;
        }
        let mut catene = self.claude_catene.borrow_mut();
        if !catene.contains_key(sessione) && catene.len() >= MASSIMO_CONTESTI {
            // Pieno: si lasciano solo le sessioni che gli eventi conoscono ancora.
            let note: Vec<String> = self.claude_sessioni.borrow().elenco().iter().map(|s| s.id.clone()).collect();
            catene.retain(|id, _| note.contains(id));
        }
        if catene.contains_key(sessione) || catene.len() < MASSIMO_CONTESTI {
            catene.insert(sessione.to_owned(), catena);
        }
        drop(catene);
        // La riga della sessione (già scritta dall'evento) ora sa di avere la catena.
        self.aggiorna_vista_claude();
    }

    /// Porta davanti il terminale della sessione con quell'impronta (il pulsante «Apri il
    /// terminale» di una voce, o il clic o l'Invio su una riga della vista Claude). Va chiamata
    /// solo subito dopo un gesto dell'utente: Windows concede il primo piano solo allora.
    /// Un'impronta che non è più di nessuna sessione non fa nulla.
    pub(crate) fn claude_apri_terminale(&self, impronta: &str) {
        let Some(id) = self
            .claude_sessioni
            .borrow()
            .elenco()
            .iter()
            .find(|s| claude::id_sessione(&s.id) == impronta)
            .map(|s| s.id.clone())
        else {
            return;
        };
        #[cfg(all(not(windows), not(test)))]
        {
            // Altrove non c'è un terminale da portare davanti: si apre la vista Claude.
            let _ = id;
            self.apri_la_vista_claude();
        }
        #[cfg(any(windows, test))]
        self.porta_davanti_sessione(&id);
    }

    /// Il clic vero: la catena salvata, poi il ripiego sull'ultimo terminale; se non c'è nulla, o
    /// Windows non lo porta davanti, lo dice una voce. La riga non dice mai quale terminale è.
    #[cfg(any(windows, test))]
    fn porta_davanti_sessione(&self, id: &str) {
        let salvata = self.claude_catene.borrow().get(id).cloned().unwrap_or_default();
        let esito = porta_davanti_il_terminale(&salvata);
        let voce = match esito {
            Esito::Niente => Some(claude::voce_terminale_mancante(Instant::now())),
            Esito::Rifiutato => Some(claude::voce_terminale_rifiutato(Instant::now())),
            Esito::Sessione | Esito::Ripiego => None,
        };
        if let Some(voce) = voce {
            self.metti_voce(voce, false);
            self.sveglia_terminale.start(slint::TimerMode::SingleShot, Duration::from_secs(10), || {
                if let Some(p) = ponte() {
                    p.togli_voce(ID_TERMINALE_MANCANTE);
                }
            });
        }
    }

    /// Fuori da Windows: il pannello sulla vista Claude. Già aperto: ci si porta; chiuso: si apre e
    /// `pannello_aperto` lo mette sulla vista Claude (un pannello nuovo parte dalla panoramica).
    #[cfg(any(not(windows), test))]
    pub(super) fn apri_la_vista_claude(&self) {
        let aperto = self.pannello.borrow().upgrade();
        match aperto {
            Some(p) => {
                p.set_vista("agenti".into());
                self.vista_claude(true);
            }
            None => {
                self.vista_richiesta.set(Some("agenti"));
                crate::sistema::servizi::apri();
            }
        }
    }

    /// Un permesso chiesto da Claude Code, sul thread dell'interfaccia: una voce bloccante e il
    /// canale della risposta. Oltre i 16 in attesa il canale cade: il tubo risponde `Nessuna` e
    /// decide il terminale (stesso esito di nessuna attesa). La voce non c'è: resta quella normale
    /// «Claude ti aspetta».
    pub(super) fn claude_permesso(
        &self,
        id: u64,
        e: EventoHook,
        tx: Option<Sender<Decisione>>,
        sequenza: u64,
        ora: Instant,
    ) {
        if self.claude_permessi.borrow().len() >= MASSIMO_PERMESSI || self.claude_permessi.borrow().contains_key(&id) {
            drop(tx);
            self.claude_evento(e, sequenza, ora);
            return;
        }
        self.claude_permessi.borrow_mut().insert(id, Pendente { sessione: e.sessione.clone(), tx, sequenza });
        let titolo = self
            .claude_sessioni
            .borrow()
            .elenco()
            .into_iter()
            .find(|s| s.id == e.sessione)
            .map(|s| s.titolo.clone())
            .unwrap_or_default();
        let voce = claude::voce_permesso(id, &e, &titolo, ora, adesso_unix());
        // Prima il permesso in elenco, poi l'evento: la voce «ti aspetta» della sessione cede il
        // posto a quella del permesso.
        self.claude_evento(e, sequenza, ora);
        self.metti_voce(voce, true);
    }

    /// Il gesto dell'utente su una voce di permesso: la decisione va **solo** a chi ha chiesto e la
    /// voce sparisce. Un clic tardivo (voce già tolta) non fa nulla.
    /// «Consenti» entro `ARMAMENTO_CONSENTI` da un cambio della voce mostrata si ignora (la voce e
    /// il canale restano); «Nega» no.
    pub(super) fn claude_decidi(&self, id: u64, decisione: Decisione, ora: Instant) {
        if decisione == Decisione::Consenti && ora < self.claude_armamento.borrow().dal.get() {
            return;
        }
        let Some(p) = self.claude_permessi.borrow_mut().remove(&id) else { return };
        // Il tubo può aver già rinunciato (tempo scaduto, client chiuso): senza chi
        // riceve, la decisione non c'è stata e il terminale aspetta ancora.
        if p.tx.as_ref().is_some_and(|tx| tx.send(decisione).is_err()) {
            self.claude_permesso_chiuso(id, &p.sessione);
            // Il clic è arrivato dopo che Claude Code aveva smesso di aspettare: non ha avuto
            // effetto, e l'utente lo deve sapere (decide il terminale).
            self.metti_voce(claude::voce_decisione_tardiva(Instant::now()), false);
            return;
        }
        // Risposto dall'assistente: Claude Code esegue (o rinuncia) subito, e senza un nuovo
        // evento la sessione resterebbe «ti aspetta». Va al lavoro, con lo strumento che aveva.
        self.togli_voce(&claude::id_voce_permesso(id));
        let ora = Instant::now();
        let cambi = self.claude_sessioni.borrow_mut().segna_al_lavoro(&p.sessione, ora);
        self.claude_cambiate(&cambi, ora);
        self.voci_sessione(&p.sessione, ora);
    }

    /// Un'azione della pillola: vale solo se la voce è ancora quella che la pillola mostra (e che
    /// aveva i pulsanti sotto gli occhi dell'utente); altrimenti è un clic su una voce cambiata.
    pub(super) fn azione_pillola(&self, voce_resa: &str, pulsante: &str) {
        let mostrata = self.mostrato.borrow().as_ref().and_then(|v| v.voce_allargata().map(str::to_owned));
        if mostrata.as_deref() == Some(voce_resa) {
            // Ridisegno F4, Task 5: la stessa guardia dei pulsanti della voce nel pannello. Nei
            // 600 ms dopo che la voce mostrata è cambiata (o è comparsa, o la pillola è tornata)
            // si ignora anche «Nega»: un clic arrivato mentre la pillola cambia contenuto non
            // decide su un pulsante appena nato sotto il puntatore. La pillola li mostra inerti.
            self.azione_voce(voce_resa, pulsante, Instant::now());
        }
    }

    /// Dopo ogni cambio delle voci: se la voce della pillola o la prima del pannello è cambiata, o
    /// se un permesso (voce con un pulsante delicato) è comparso o ha cambiato posto nella Coda
    /// (che mostra tutti i permessi: una riga che sale sotto il puntatore porta un altro
    /// «Consenti»), «Consenti» si arma fra `ARMAMENTO_CONSENTI`.
    pub(super) fn claude_riarma(&self, ora: Instant) {
        let (pillola, pannello, permessi) = {
            let a = self.attese.borrow();
            let v = a.ordinate();
            (
                v.iter().filter(|x| x.livello == Livello::Bloccante).min_by_key(|x| x.creata).map(|x| x.id.clone()),
                v.first().map(|x| x.id.clone()),
                v.iter()
                    .enumerate()
                    .filter(|(_, x)| x.pulsanti.iter().any(|p| p.delicato))
                    .map(|(i, x)| (i, x.id.clone()))
                    .collect::<Vec<_>>(),
            )
        };
        let riarma = {
            let mut arm = self.claude_armamento.borrow_mut();
            // Un permesso nuovo o spostato (una sua coppia posto-id che prima non c'era); toglierne
            // uno senza spostare gli altri non riarma.
            let spostati = permessi.iter().any(|p| !arm.permessi.contains(p));
            let riarma = (pillola.is_some() && arm.pillola != pillola) || (pannello.is_some() && arm.pannello != pannello) || spostati;
            arm.pillola = pillola;
            arm.pannello = pannello;
            arm.permessi = permessi;
            riarma
        };
        if riarma {
            self.sposta_armamento(ora);
        }
    }

    /// L'unica strada che sposta `dal`: la guardia ignora «Consenti» (e, in `azione_voce`, anche
    /// «Nega») fino a `ora + ARMAMENTO_CONSENTI`. A pannello aperto conta un armamento
    /// (`Pannello.armamenti`, ridisegno F2 Task 4; pre-flight C5: +1 ogni volta che `dal` si sposta a
    /// pannello aperto), e il pannello mostra i pulsanti inerti per gli stessi 600 ms. Il pannello
    /// non decide la guardia: la segue. Lo stesso la pillola (ridisegno F4, Task 5:
    /// `Pillola.armamenti`, +1 a ogni spostamento), i cui clic passano da `azione_pillola`.
    /// `Pannello.armamenti` cresce anche senza spostare `dal` quando si ferma il giro di benvenuto (H4,
    /// `benvenuto_ferma`), e in `claude_pannello_compare`: i pulsanti restano inerti più della guardia, mai meno.
    fn sposta_armamento(&self, ora: Instant) {
        self.claude_armamento.borrow().dal.set(ora + ARMAMENTO_CONSENTI);
        if let Some(p) = self.pannello.borrow().upgrade() {
            p.set_armamenti(p.get_armamenti().wrapping_add(1));
        }
        if let Some(p) = self.pillola.upgrade() {
            p.set_armamenti(p.get_armamenti().wrapping_add(1));
        }
    }

    /// Un pulsante della voce che ti aspetta, nella Panoramica (ridisegno F1, Task 8): nei 600 ms
    /// dopo che la voce mostrata è cambiata (o è comparsa) si ignora, anche «Nega» — un doppio clic
    /// su «Nega» non risponde anche alla voce che prende il suo posto, sotto lo stesso punto. Poi è
    /// un'`azione` come le altre («Consenti» resta controllato dal suo armamento).
    pub fn azione_voce(&self, voce: &str, pulsante: &str, ora: Instant) {
        // Aperta dal velo della ricerca (la catena velo → HIRIS → Panoramica): inerte 600 ms.
        if self.dal_velo_inerte(ora) || ora < self.claude_armamento.borrow().dal.get() {
            return;
        }
        self.azione(voce, pulsante);
    }

    /// Il pannello appena aperto (`pannello_aperto`): la superficie compare e, se `dal` era già nel
    /// futuro ma la superficie non lo ha spostato (spostato a pannello chiuso, senza permessi: il
    /// primo bloccante cambiato), il pannello conta comunque un armamento, perché la guardia ignora
    /// ancora i pulsanti della voce e vanno mostrati inerti (revisione del Task 4, m1). L'aspetto
    /// può durare fino a 600 ms oltre la guardia: dalla parte sicura.
    pub(super) fn claude_pannello_compare(&self, p: &crate::Pannello, ora: Instant) {
        let prima = p.get_armamenti();
        self.claude_superficie_compare(ora);
        if p.get_armamenti() == prima && self.claude_armamento.borrow().dal.get() > ora {
            p.set_armamenti(prima.wrapping_add(1));
        }
    }

    /// Una superficie che mostra i permessi compare (pannello aperto, pillola che torna): con un
    /// permesso in attesa «Consenti» si arma fra `ARMAMENTO_CONSENTI`.
    pub(super) fn claude_superficie_compare(&self, ora: Instant) {
        if !self.claude_permessi.borrow().is_empty() {
            self.sposta_armamento(ora);
        }
    }

    /// Il pannello ha cambiato vista (`vista-cambiata`): ciò che vive solo a vista aperta segue.
    pub fn vista_cambiata(&self, p: &crate::Pannello) {
        let vista = p.get_vista();
        // Wi-Fi e Bluetooth (M2, Task 8) si seguono solo a vista PC aperta.
        self.vista_pc(vista == "pc");
        // La vista Claude (M3, Task 9) scrive e conta il tempo solo a vista aperta.
        self.vista_claude(vista == "agenti");
        // La Coda (ridisegno F1, Task 7): entrandoci «Consenti» si riarma.
        self.vista_coda(vista == "coda");
        // Le pagine sugli impianti di F3 (Comandi, Misure) si scrivono solo aperte.
        self.vista_pagina(vista.as_str());
        // La pagina dell'ospite è aperta: la quarta tessera torna a chi l'ha ceduta (F6).
        self.prestito_visto(p, vista.as_str());
        // La scheda della vista nuova si allarga col nome (la capsula scivola).
        self.scrivi_schede(p);
        // La misura delle carte si ricalcola solo nella Panoramica (D5).
        self.segui_misura(Some(p));
    }

    /// La Coda si apre (vero) o si chiude (altra vista, pannello chiuso). È una superficie che
    /// mostra i permessi: entrandoci, con un permesso in attesa, «Consenti» si arma fra
    /// `ARMAMENTO_CONSENTI` (il fuoco o il mouse vi arrivano su una riga appena comparsa).
    pub fn vista_coda(&self, si: bool) {
        if self.vista_coda.replace(si) == si {
            return;
        }
        if si {
            self.claude_superficie_compare(Instant::now());
            // Righe e filtri si scrivono solo a Coda aperta (ridisegno F5, Task 5).
            self.coda_scrivi();
        } else {
            self.coda_chiusa();
        }
    }

    /// Un nuovo ascolto parte: chi aspettava sul vecchio non c'è più. `Nessuna` a tutti, voci tolte.
    pub(super) fn claude_chiudi_tutti(&self) {
        let tutti: Vec<(u64, Pendente)> = self.claude_permessi.borrow_mut().drain().collect();
        let sessioni: Vec<String> = tutti.iter().map(|(_, p)| p.sessione.clone()).collect();
        for (id, p) in tutti {
            if let Some(tx) = &p.tx {
                let _ = tx.send(Decisione::Nessuna);
            }
            self.togli_voce(&claude::id_voce_permesso(id));
        }
        let ora = Instant::now();
        for s in sessioni {
            self.voci_sessione(&s, ora);
        }
    }

    /// Il tubo ha lasciato il permesso `id` senza risposta: via la voce.
    pub(super) fn claude_permesso_finito(&self, id: u64) {
        let Some(p) = self.claude_permessi.borrow_mut().remove(&id) else { return };
        self.claude_permesso_chiuso(id, &p.sessione);
    }

    /// Una sessione è andata avanti: i suoi permessi in attesa si chiudono senza decisione (Claude
    /// Code risponde da sé) e le voci spariscono. Le altre sessioni non si toccano.
    /// Solo quelli arrivati **prima** dell'evento che chiude (`sequenza` più bassa): una
    /// `PreToolUse` e la sua stessa `PermissionRequest` arrivano a pochi istanti e su connessioni
    /// diverse, e la richiesta può passare per prima dall'interfaccia.
    fn claude_chiudi_permessi(&self, sessione: &str, sequenza: u64) {
        let chiusi: Vec<(u64, Pendente)> = {
            let mut m = self.claude_permessi.borrow_mut();
            let ids: Vec<u64> = m.iter().filter(|(_, p)| p.sessione == sessione && p.sequenza < sequenza).map(|(id, _)| *id).collect();
            ids.into_iter().filter_map(|id| m.remove(&id).map(|p| (id, p))).collect()
        };
        for (id, p) in chiusi {
            if let Some(tx) = &p.tx {
                let _ = tx.send(Decisione::Nessuna);
            }
            self.togli_voce(&claude::id_voce_permesso(id));
        }
    }

    /// Tolto il permesso dall'elenco: via la sua voce e la sessione riprende la voce normale
    /// (quella «ti aspetta» era nascosta dal permesso).
    fn claude_permesso_chiuso(&self, id: u64, sessione: &str) {
        self.togli_voce(&claude::id_voce_permesso(id));
        self.voci_sessione(sessione, Instant::now());
        self.aggiorna_claude_pillola();
    }

    /// Le voci, la sveglia e la pillola dopo un cambio delle sessioni.
    fn claude_cambiate(&self, cambi: &[Cambio], ora: Instant) {
        for c in cambi {
            match c {
                Cambio::Tolta(id) => self.togli_voci_sessione(id),
                Cambio::Cambiata(id) => self.voci_sessione(id, ora),
            }
        }
        self.arma_sveglia_claude(ora);
        self.aggiorna_claude_pillola();
        self.moduli_aggiorna("agenti");
    }

    fn togli_voci_sessione(&self, id: &str) {
        self.claude_contesto.borrow_mut().remove(id);
        self.claude_catene.borrow_mut().remove(id);
        // Ciò che la casella diceva dopo un Invio non serve più a una sessione che non c'è.
        self.claude_dopo_invio.borrow_mut().remove(id);
        for voce in claude::id_voci(id) {
            self.togli_voce(&voce);
        }
    }

    /// La voce di una sessione secondo il suo stato di adesso: quella giusta c'è (nuova o
    /// cambiata), le altre due no. Una voce uguale a quella che c'è già non si rimette. Con
    /// un'attesa di risposta aperta «Claude ha finito» porta «Rispondi» (H1, D19).
    fn voci_sessione(&self, id: &str, ora: Instant) {
        let risposta = self.claude_attese.borrow().contains_key(id);
        let voce = {
            let s = self.claude_sessioni.borrow();
            s.elenco().into_iter().find(|x| x.id == id).and_then(|x| claude::voce_sessione_con(x, ora, risposta))
        };
        // Con un permesso in attesa parla solo quello (bloccante): «Claude ti aspetta» no.
        let [aspetta, _, _] = claude::id_voci(id);
        let col_permesso = self.claude_permessi.borrow().values().any(|p| p.sessione == id);
        let voce = voce.filter(|v| !(col_permesso && v.id == aspetta));
        let tenuta = voce.as_ref().map(|v| v.id.clone());
        for altra in claude::id_voci(id) {
            if tenuta.as_deref() != Some(altra.as_str()) {
                self.togli_voce(&altra);
            }
        }
        let Some(v) = voce else { return };
        let uguale = self.attese.borrow().voce(&v.id).is_some_and(|x| {
            x.livello == v.livello && x.titolo == v.titolo && x.dettaglio == v.dettaglio && x.pulsanti == v.pulsanti
        });
        if !uguale {
            self.metti_voce(v, true);
        }
    }

    /// Una sveglia singola alla prossima scadenza di una sessione (nessuna se non ce ne sono).
    fn arma_sveglia_claude(&self, ora: Instant) {
        match self.claude_sessioni.borrow().prossima_scadenza(ora) {
            Some(tra) => self.sveglia_claude.start(slint::TimerMode::SingleShot, tra + MARGINE_SVEGLIA, || {
                if let Some(p) = ponte() {
                    p.claude_scadute(Instant::now());
                }
            }),
            None => self.sveglia_claude.stop(),
        }
    }

    /// Sessioni silenziose da troppo: spariscono, con le loro voci.
    fn claude_scadute(&self, ora: Instant) {
        let tolte = self.claude_sessioni.borrow_mut().scadute(ora);
        for id in &tolte {
            // Anche la sua attesa, se c'è (m5: nessuna attesa orfana).
            self.claude_togli_attesa(id);
            self.togli_voci_sessione(id);
        }
        self.arma_sveglia_claude(ora);
        self.aggiorna_claude_pillola();
        self.moduli_aggiorna("agenti");
    }

    /// Il pannello si è chiuso: l'elenco è stato guardato, i «fatto» sono visti e le loro voci
    /// spariscono (sfumano). Aperto, il pannello li ha lasciati dov'erano.
    pub(super) fn claude_pannello_chiuso(&self) {
        let ora = Instant::now();
        let ids: Vec<String> = {
            let mut s = self.claude_sessioni.borrow_mut();
            s.segna_viste();
            s.elenco().into_iter().map(|x| x.id.clone()).collect()
        };
        for id in &ids {
            self.voci_sessione(id, ora);
        }
        self.aggiorna_claude_pillola();
        // «Ha finito» visto: la carta torna alle sessioni ferme (a pannello chiuso: all'apertura).
        self.moduli_aggiorna("agenti");
    }

    /// Il timer da un secondo serve solo se almeno una sessione lavora **e** qualcosa mostra la
    /// durata: la pillola (si vede e mostra l'attività di Agenti: non da allargata, né da
    /// addormentata, né col fatto, né sotto un'altra attività) oppure la vista Claude aperta (a pannello aperto la pillola è nascosta, e la vista
    /// deve scorrere lo stesso); oppure la pillola visibile mostra il conto alla rovescia del Focus
    /// che scorre (G2.3, `pillola::al_secondo`). Una condizione sola, qui.
    pub(super) fn attivita_serve(&self) -> bool {
        let claude = self.claude_sessioni.borrow().lavorano() > 0
            && (self.vista_claude.get() || (self.pillola_mostrata.get() && self.mostra_attivita()));
        // C2: anche il conto alla rovescia del Focus che scorre, mostrato e visibile.
        claude || self.mostrato.borrow().as_ref().is_some_and(|v| pillola::al_secondo(v, self.pillola_mostrata.get()))
    }

    /// La vista Claude si apre o si chiude (il pannello cambia vista o si chiude). Aperta scrive i
    /// suoi dati e, se serve, accende il timer da un secondo; chiusa non lavora più.
    pub fn vista_claude(&self, si: bool) {
        if self.vista_claude.replace(si) == si {
            return;
        }
        // Chiusa o appena aperta l'ordine delle righe non c'è: all'apertura si decide di nuovo
        // (per urgenza) e il fuoco riparte dalla prima riga (RC-53).
        self.claude_ordine.borrow_mut().clear();
        // L'esito di «Riprova» (revisione finale T11a) vale per la vista in cui è nato: chiusa o
        // riaperta, un «Ancora da aggiornare · 09:23» vecchio non deve tornare.
        self.riprova_claude.set(crate::moduli::pagina_casa::Riprova::Nessuna);
        // Una casella sospesa da un permesso (D16) vale per la vista in cui è nata.
        self.claude_sospesa.borrow_mut().take();
        // Anche la vista Storico (H1, Task 8): la pagina riapre sulle sessioni.
        #[cfg(any(windows, test))]
        self.storico_chiudi_senza_scrivere();
        if si {
            self.elenco_righe.set_vec(Vec::new());
            if let Some(p) = self.pannello.borrow().upgrade() {
                // Le righe (vuote, poi le sessioni) sono di Agenti (G2.5, C10 di D10: il modello è
                // condiviso col Focus).
                scrivi_elenco_di_agenti(&p);
                // La prima riga scelta, il fuoco sull'elenco.
                p.set_elenco_fuoco(0);
                p.set_elenco_lato(0);
            }
            // Un limite ricordato dal file di stato scade con la sveglia singola dei limiti.
            self.arma_sveglia_limiti(self.prossimo_azzeramento(adesso_unix()), adesso_unix());
        }
        // La sveglia dei limiti non dipende dalla vista: serve anche a togliere gli avvisi.
        self.aggiorna_claude_pillola();
    }

    /// Una sveglia singola (mai ripetuta) all'azzeramento del primo limite mostrato: ripassa dalla
    /// vista, che toglie l'anello scaduto. Si riarma solo se l'istante cambia; senza limiti si ferma.
    fn arma_sveglia_limiti(&self, prossimo: Option<i64>, adesso: i64) {
        if self.limiti_armati.get() == prossimo {
            return;
        }
        self.limiti_armati.set(prossimo);
        match prossimo {
            None => self.sveglia_limiti.stop(),
            Some(quando) => {
                // Un secondo dopo, perché `azzera_alle <= ora` valga di sicuro.
                let tra = Duration::from_secs((quando - adesso).max(0) as u64 + 1);
                self.sveglia_limiti.start(slint::TimerMode::SingleShot, tra, || {
                    if let Some(p) = ponte() {
                        p.limiti_armati.set(None);
                        p.claude_limiti_cambiati();
                    }
                });
            }
        }
    }

    /// I dati della pagina Agenti (ridisegno F2, Task 6), scritti solo se la pagina è aperta e solo
    /// ciò che è cambiato: le righe (una per sessione, in ordine fermo: RC-52 e RC-53, col permesso
    /// in attesa se ne ha uno), la sintesi della testata (i limiti dell'abbonamento: un limite
    /// assente o azzerato non c'è; uno non ancora arrivato dopo il riavvio è quello ricordato,
    /// tenue: RC-56; la spesa del mese e «Dettagli» con la chiave) e lo stato della pagina.
    pub(super) fn aggiorna_vista_claude(&self) {
        self.aggiorna_vista_claude_a(adesso_unix());
    }

    /// Il cambio di minuto già esistente (`aggiorna_ora`): l'età «da N min» di «Claude Code da
    /// aggiornare» si rinfresca come quella della Casa; la pagina si riscrive solo se il testo
    /// cambia, e solo se è aperta con la voce. Nessun timer nuovo.
    pub(crate) fn aggiorna_eta_claude(&self) {
        if self.vista_claude.get() && self.attese.borrow().contiene(crate::claude::ID_AGGIORNA) {
            self.aggiorna_vista_claude();
        }
    }

    /// Dalla ricerca (ridisegno F5, Task 3): la pagina Agenti con la riga della sessione `impronta`
    /// (`claude::id_sessione`) scelta, **senza** entrare nel suo permesso, se ne ha uno: lì valgono le
    /// regole di sempre (il «Consenti» che compare riarma la guardia). A pagina aperta si scrive
    /// subito; a pagina chiusa la richiesta aspetta la prima scrittura, una volta sola.
    pub fn chiedi_sessione(&self, impronta: &str) {
        *self.sessione_richiesta.borrow_mut() = Some(impronta.to_owned());
        self.aggiorna_vista_claude();
    }

    /// Le sessioni per la ricerca: una voce per sessione dell'elenco (mai i permessi: sono voci a
    /// parte, da decidere nella pagina), solo da collegato, come le righe della pagina Agenti. La
    /// destinazione è l'impronta della sessione, l'id della sua riga.
    pub(super) fn voci_ricerca_agenti(&self) -> Vec<crate::ricerca::Voce> {
        use crate::ricerca::{Destinazione, Genere, Voce};
        if !self.casa.con_config(|c| c.claude.collegato) {
            return Vec::new();
        }
        self.claude_sessioni
            .borrow()
            .elenco()
            .into_iter()
            .map(|s| {
                let impronta = claude::id_sessione(&s.id);
                Voce {
                    id: format!("sessione:{impronta}"),
                    genere: Genere::Oggetto,
                    modulo: "agenti",
                    titolo: claude::nome_visto(&s.titolo, &s.cartella),
                    sotto: "Agenti".into(),
                    valore: if s.stato == claude_hook::sessioni::Stato::Lavora { "al lavoro".into() } else { String::new() },
                    lavora: s.stato == claude_hook::sessioni::Stato::Lavora,
                    parole: Vec::new(),
                    destinazione: Destinazione::Sessione(impronta),
                }
            })
            .collect()
    }

    /// Le risposte pronte di Agenti per la ricerca: il limite più alto e la spesa del mese (quella
    /// di un mese passato non c'è: `riepilogo_fresco`).
    pub(super) fn risposte_ricerca_agenti(&self) -> Vec<crate::ricerca::Risposta> {
        let (cinque, sette) = self.limiti_a(adesso_unix());
        let spesa = self.riepilogo_fresco(chrono::Utc::now()).and_then(|r| r.spesa_mese);
        crate::moduli::agenti::risposte((cinque.as_ref(), sette.as_ref()), spesa.as_ref())
    }

    /// Il permesso in attesa più vecchio di ogni sessione (per impronta): il suo numero.
    fn permessi_per_sessione(&self) -> HashMap<String, u64> {
        let mut per_sessione: HashMap<String, u64> = HashMap::new();
        for (id, p) in self.claude_permessi.borrow().iter() {
            let primo = per_sessione.entry(claude::id_sessione(&p.sessione)).or_insert(*id);
            *primo = (*primo).min(*id);
        }
        per_sessione
    }

    /// Il permesso che porta ogni riga della pagina Agenti, per impronta della sessione: la sua
    /// voce, il suo posto fra le attese (come nel modello delle attese, che segue `ordinate`) e i
    /// suoi dati. Una riga c'è solo da collegato e per una sessione dell'elenco; il permesso è il
    /// più vecchio della sessione (`permessi_per_sessione`) e la sua voce è fra le attese. Unica
    /// regola, per la pagina (`aggiorna_vista_claude_a`), per la pillola (`permesso_ha_riga`) e per
    /// la carta di Agenti (`riassunto_agenti`, via `permessi_dal_piu_vecchio`).
    pub(super) fn permessi_della_pagina(&self) -> HashMap<String, (String, i32, crate::attenzione::DatiPermesso)> {
        if !self.casa.con_config(|c| c.claude.collegato) {
            return HashMap::new();
        }
        let presenti: Vec<String> = self.claude_sessioni.borrow().elenco().iter().map(|s| claude::id_sessione(&s.id)).collect();
        let attese = self.attese.borrow();
        let ordinate = attese.ordinate();
        self.permessi_per_sessione()
            .into_iter()
            .filter(|(impronta, _)| presenti.contains(impronta))
            .filter_map(|(impronta, numero)| {
                let voce = claude::id_voce_permesso(numero);
                let posto = ordinate.iter().position(|v| v.id == voce)?;
                let dati = ordinate[posto].permesso.clone().unwrap_or_default();
                Some((impronta, (voce, posto as i32, dati)))
            })
            .collect()
    }

    /// I permessi della pagina (`permessi_della_pagina`: una voce per sessione con riga) dal più
    /// vecchio, in modo deterministico anche se la mappa non ha ordine: per l'ora della richiesta
    /// (`DatiPermesso.alle`), poi per il numero della voce. È l'elenco che la carta di Agenti
    /// riceve (`agenti::riassunto`): («impronta della sessione», dati).
    pub(super) fn permessi_dal_piu_vecchio(
        permessi: &HashMap<String, (String, i32, crate::attenzione::DatiPermesso)>,
    ) -> Vec<(&str, &crate::attenzione::DatiPermesso)> {
        let mut v: Vec<(&str, &str, &crate::attenzione::DatiPermesso)> =
            permessi.iter().map(|(impronta, (voce, _, d))| (impronta.as_str(), voce.as_str(), d)).collect();
        v.sort_by_key(|(impronta, voce, d)| (d.alle, claude::id_permesso_da_voce(voce).unwrap_or(u64::MAX), *impronta));
        v.into_iter().map(|(impronta, _, d)| (impronta, d)).collect()
    }

    /// La pagina Agenti ha la riga che porta questo permesso (id della voce), secondo
    /// `permessi_della_pagina`. Altrimenti dalla pillola si va sulla Coda (ripiego, pre-flight C9).
    pub(super) fn permesso_ha_riga(&self, voce: &str) -> bool {
        self.permessi_della_pagina().values().any(|(v, _, _)| v == voce)
    }

    /// Come `aggiorna_vista_claude`, a un'ora data (secondi dall'epoca): i limiti scaduti a quell'ora
    /// non si mostrano.
    pub(super) fn aggiorna_vista_claude_a(&self, ora: i64) {
        if !self.vista_claude.get() {
            return;
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return };
        // Vista Storico aperta (H1, Task 8): le sessioni non si scrivono, salvo un permesso nuovo o
        // una riga chiesta dalla pillola o dalla ricerca, che la chiudono (§1.6).
        #[cfg(any(windows, test))]
        if self.storico_aperto() && !self.storico_cede() {
            return;
        }
        let collegato = self.casa.con_config(|c| c.claude.collegato);
        // Scollegato non ci sono sessioni da mostrare: lo stato della pagina parla da sé.
        let (righe, ordine) = if collegato {
            claude::righe_sessioni(
                &self.claude_sessioni.borrow(),
                &self.claude_contesto.borrow(),
                Instant::now(),
                &self.claude_ordine.borrow(),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        *self.claude_ordine.borrow_mut() = ordine;
        // Il permesso in attesa di ogni riga (la stessa regola che usa la pillola).
        let permessi = self.permessi_della_pagina();
        // La riga scelta non si perde (RC-53): resta sulla sua sessione, e se la sua riga è
        // sparita passa a quella che ne prende il posto (la più vicina), mai oltre l'ultima.
        let fuoco = p.get_elenco_fuoco().max(0);
        let col_fuoco = self.elenco_righe.row_data(fuoco as usize).map(|r| r.id);
        let voci: Vec<RigaModuloUi> = righe
            .iter()
            .map(|r| {
                let permesso = permessi.get(&r.id).map(|(voce, posto, dati)| (voce.as_str(), *posto, dati));
                pagina_agenti::riga(r, permesso)
            })
            .collect();
        // D16: la casella della riga scelta si vede e arriva il permesso di un'altra sessione (una
        // voce che le righe di prima non avevano): la strada di `chiedi_permesso`, la riga del
        // permesso col fuoco su «Nega»; la casella resta sospesa finché ci sono permessi.
        if self.permesso_richiesto.borrow().is_none() && self.sessione_richiesta.borrow().is_none() {
            if let Some(nuovo) = self.permesso_che_sospende(&p, col_fuoco.as_deref(), &voci) {
                *self.claude_sospesa.borrow_mut() = col_fuoco.as_ref().map(|id| id.to_string());
                *self.permesso_richiesto.borrow_mut() = Some(nuovo);
            }
        }
        // Dalla pillola (ridisegno F2, Task 8): la prima scrittura dopo l'apertura sceglie la riga
        // che porta il permesso chiesto, ovunque stia, e poi entra nel permesso del dettaglio. La
        // richiesta vale una volta sola: la prende (`take`) questa scrittura, l'unica a consumarla;
        // senza la sua riga (sparita nel frattempo) resta la prima e non si entra.
        let chiesta = self
            .permesso_richiesto
            .borrow_mut()
            .take()
            .and_then(|voce| voci.iter().position(|v| v.voce.as_str() == voce).map(|i| (i, voce)));
        // Dalla ricerca (ridisegno F5, Task 3): la riga della sessione scelta, una volta sola come il
        // permesso; sparita nel frattempo, resta il fuoco di prima. Dalla pillola o da «Rispondi»
        // (`claude_casella_chiesta`) anche il fuoco nella sua casella.
        let casella_chiesta = self.claude_casella_chiesta.replace(false);
        let dalla_ricerca = self
            .sessione_richiesta
            .borrow_mut()
            .take()
            .and_then(|impronta| voci.iter().position(|v| v.id.as_str() == impronta));
        // D16: risolto l'ultimo permesso, di nuovo la riga della casella sospesa.
        let ritorno = if self.claude_permessi.borrow().is_empty() {
            self.claude_sospesa.borrow_mut().take().and_then(|impronta| voci.iter().position(|v| v.id.as_str() == impronta))
        } else {
            None
        };
        let in_casella = (casella_chiesta && dalla_ricerca.is_some()) || ritorno.is_some();
        let nuovo_fuoco = chiesta.as_ref().map(|(i, _)| *i).or(dalla_ricerca).or(ritorno).unwrap_or_else(|| {
            col_fuoco
                .and_then(|id| voci.iter().position(|v| v.id == id))
                .unwrap_or_else(|| (fuoco as usize).min(voci.len().saturating_sub(1)))
        });
        // Il timer della lettura esiste solo con la chiave da amministratore.
        let con_chiave = self.sveglia_api.running();
        let (spesa, nota) = {
            let ultimo = self.api_ultimo.borrow();
            claude::testo_spesa(ultimo.as_ref().and_then(|(_, esito)| esito.as_ref().ok()), con_chiave)
        };
        let soglia = self.casa.con_config(|c| c.claude.soglia_limite).clamp(50, 100);
        // Il titolo della sintesi è `r1.fatto` della carta di Agenti: un solo testo per i due posti,
        // calcolato dagli stessi permessi della pagina.
        let r1 = self.riassunto_agenti(&Self::permessi_dal_piu_vecchio(&permessi), ora).r1;
        let sintesi = pagina_agenti::sintesi(collegato, &r1, &voci, self.limiti_della_pagina(ora), soglia, (&spesa, &nota), con_chiave);
        // «Storico» accanto alla prima azione, solo su Windows (H1, Task 8).
        let sintesi = pagina_agenti::con_storico(sintesi, cfg!(windows), false);
        // Senza la voce non c'è più nulla da riprovare: un «Ancora da aggiornare · 09:23» vecchio non
        // deve tornare se la voce ricompare.
        if !self.attese.borrow().contiene(crate::claude::ID_AGGIORNA) {
            self.riprova_claude.set(crate::moduli::pagina_casa::Riprova::Nessuna);
        }
        let da_aggiornare = self.attese.borrow().voce(crate::claude::ID_AGGIORNA).map(|v| pagina_agenti::DaAggiornare {
            da: Some(v.creata.elapsed()),
            riprova: self.riprova_claude.get(),
            esito_alle: self.riprova_claude_alle.borrow().clone(),
        });
        let stato = pagina_agenti::stato_con_aggiornamento(collegato, voci.len(), da_aggiornare.as_ref());
        scrivi_elenco_di_agenti(&p);
        let n = super::aggiorna_modello(&self.elenco_righe, voci);
        self.casa.diagnosi().conta_n(Contatore::ui_righe, n);
        scrivi_se_cambia(p.get_elenco_fuoco(), nuovo_fuoco as i32, |v| p.set_elenco_fuoco(v));
        scrivi_se_cambia(p.get_elenco_sintesi(), sintesi, |v| p.set_elenco_sintesi(v));
        scrivi_se_cambia(p.get_elenco_stato(), stato, |v| p.set_elenco_stato(v));
        // Righe e fuoco scritti: il fuoco nel permesso del dettaglio, su «Nega». Il pannello conta
        // il riarmo dell'arrivo (il permesso che compare nel dettaglio, e il pannello che si apre).
        self.claude_scrivi_casella(&p);
        if let Some((_, voce)) = chiesta {
            p.invoke_entra_nel_permesso(voce.into());
        } else if in_casella {
            // Il fuoco lo dà Rust, non un gesto nella casella: come per «Consenti», un riarmo di
            // 600 ms (`inerte`) in cui l'Invio della casella non parte. Un Invio di troppo dopo
            // «Nega»/«Consenti» (o dopo il clic sulla pillola) non manda la bozza.
            self.sposta_armamento(Instant::now());
            p.invoke_entra_nella_casella();
        }
    }

    /// D16: il permesso nuovo (la voce) di un'altra sessione che sospende la casella mostrata
    /// sulla riga scelta (`col_fuoco`, prima di questa scrittura), se c'è. Nuovo = una voce che
    /// nessuna delle righe di prima portava.
    fn permesso_che_sospende(&self, p: &crate::Pannello, col_fuoco: Option<&str>, voci: &[RigaModuloUi]) -> Option<String> {
        let scelta = col_fuoco?;
        let mostrata = p.get_vista() == "agenti" && {
            let r = p.get_agenti_risposta();
            r.presente && r.impronta == scelta && !r.id.is_empty()
        };
        let senza_permesso = |r: &RigaModuloUi| r.id == scelta && r.voce.is_empty();
        if !mostrata || !self.elenco_righe.iter().any(|r| senza_permesso(&r)) || !voci.iter().any(senza_permesso) {
            return None;
        }
        let prima: Vec<String> = self.elenco_righe.iter().filter(|r| !r.voce.is_empty()).map(|r| r.voce.to_string()).collect();
        voci.iter().find(|v| v.id != scelta && !v.voce.is_empty() && !prima.iter().any(|x| x == v.voce.as_str())).map(|v| v.voce.to_string())
    }

    /// I due limiti come li vuole la sintesi: quelli arrivati, o per la finestra che non è ancora
    /// arrivata quello ricordato dal file di stato (tenue, «dalle…»); assente (o azzerato) =
    /// nessun elemento.
    fn limiti_della_pagina(&self, ora: i64) -> [Option<(claude::TestoLimite, bool)>; 2] {
        let adesso = chrono::Local.timestamp_opt(ora, 0).single().unwrap_or_else(chrono::Local::now);
        let (cinque, sette) = self.limiti_a(ora);
        let (ricordato_c, ricordato_s) = self.limiti_ricordati(ora);
        let uno = |arrivato: Option<Limite>, ricordato: Option<LimiteVisto>| match (arrivato, ricordato) {
            (Some(l), _) => Some((claude::testo_limite(&l, adesso), false)),
            (None, Some(v)) => Some((claude::testo_limite_ricordato(&v, adesso), true)),
            (None, None) => None,
        };
        [uno(cinque, ricordato_c), uno(sette, ricordato_s)]
    }

    /// La pillola dorme (per le prove: da addormentata l'arbitro non riceve attività né fatti,
    /// `Ponte::scegli_pillola`).
    #[cfg(test)]
    fn pillola_dorme(&self) -> bool {
        self.mostrato.borrow().as_ref().is_some_and(|v| v.umore == crate::umore::Umore::Dorme)
    }

    /// Le sessioni sono cambiate: l'arbitro sceglie di nuovo che cosa mostra la pillola (ridisegno
    /// F4, Task 6: un solo punto, `aggiorna_umore`, che poi passa da `segui_attivita`).
    pub(super) fn aggiorna_claude_pillola(&self) {
        self.aggiorna_umore();
    }

    /// Dopo ogni scelta dell'arbitro e a ogni giro di `timer_attivita`: il timer da un secondo
    /// (acceso solo se serve: `attivita_serve`; altrimenti da 2 s per l'avanzamento della Musica,
    /// G1.5), la vista Claude aperta, il colore degli occhi, il
    /// cronometro e il nome per Narrator. Ogni proprietà si riscrive solo se cambia. La pillola
    /// nascosta non si tocca (riprende da sé quando ricompare: `ridisegna_pillola` passa di qui).
    pub(super) fn segui_attivita(&self, ora: Instant) {
        // Il passo: un secondo per il cronometro; altrimenti quello dell'avanzamento della Musica
        // (G1.5, solo se scorre e la pillola si vede); se nessuno serve, fermo. Un passo diverso da
        // quello in corso riparte (dal cronometro di Claude alla Musica e ritorno).
        let passo = self.attivita_serve().then_some(Duration::from_secs(1));
        #[cfg(any(windows, test))]
        let passo = passo.or_else(|| self.passo_avanzamento());
        match passo {
            Some(p) if !self.timer_attivita.running() || self.timer_attivita.interval() != p => {
                self.timer_attivita.start(slint::TimerMode::Repeated, p, || {
                    if let Some(p) = ponte() {
                        p.segui_attivita(Instant::now());
                    }
                });
            }
            Some(_) => {}
            None if self.timer_attivita.running() => self.timer_attivita.stop(),
            None => {}
        }
        // La vista Claude (se aperta) segue le sessioni: a pannello aperto la pillola è nascosta e
        // più sotto si esce, ma la vista deve scorrere comunque.
        self.aggiorna_vista_claude();
        let Some(ui) = self.pillola.upgrade().filter(|p| p.get_attiva()) else { return };
        let tinta = claude::tinta_occhi(&self.claude_sessioni.borrow()).map_or(LivelloUi::Nessuno, pillola::livello_ui);
        if ui.get_tinta_occhi() != tinta {
            ui.set_tinta_occhi(tinta);
        }
        // Dalla ritirata e da nascosta si riscrive quando la pillola torna.
        if !self.pillola_mostrata.get() {
            return;
        }
        if let Some(v) = self.mostrato.borrow().as_ref() {
            pillola::scrivi_tempo(&ui, v, ora);
        }
        #[cfg(any(windows, test))]
        self.scrivi_avanzamento_pillola(&ui, ora);
    }

    /// La pillola mostra un'attività **di Agenti** (scelta dall'arbitro): solo allora il cronometro
    /// di Claude va ridisegnato al secondo. Con un'altra attività davanti (il Focus in pausa, la
    /// Musica) Claude è solo nel «+N» e il secondo non serve (revisione finale G2, M1).
    fn mostra_attivita(&self) -> bool {
        self.mostrato.borrow().as_ref().is_some_and(|v| {
            matches!(v.mostra, crate::arbitro::Mostra::Attivita { .. }) && v.modulo == crate::moduli::AGENTI.id
        })
    }

    /// Le attività e i fatti di Agenti (e le attività dei moduli vivi) per l'arbitro. Ai fatti delle sessioni si aggiunge
    /// l'istante in cui sono stati guardati (`fatti_visti`: le sessioni sanno solo `vista`, e quelli
    /// che sfumano non li danno più), e si tolgono quelli sostituiti da un'attività più nuova dello
    /// stesso modulo, che altrimenti tornerebbero quando l'attività sparisce (revisione del Task 1).
    /// La fine di ogni fatto è quella vista la prima volta (`fatti_finiti`, revisione finale I1):
    /// un `idle_prompt` dopo lo `Stop` non la sposta più.
    pub(super) fn attivita_e_fatti(&self, ora: Instant) -> (Vec<crate::arbitro::Attivita>, Vec<crate::arbitro::Fatto>) {
        let (mut attivita, mut fatti) = {
            let s = self.claude_sessioni.borrow();
            (claude::attivita_di_agenti(&s, ora), claude::fatti_di_agenti(&s, ora))
        };
        // Le attività dei moduli vivi (G1.4: la Musica che suona o è in pausa da poco); l'arbitro
        // le ordina con l'ordine dell'utente.
        attivita.extend(self.moduli_vivi.borrow().iter().flat_map(|m| m.attivita(ora)));
        {
            let mut finiti = self.fatti_finiti.borrow_mut();
            finiti.retain(|id, _| fatti.iter().any(|f| &f.id == id));
            for f in fatti.iter_mut() {
                f.finito = *finiti.entry(f.id.clone()).or_insert(f.finito);
            }
        }
        // I fatti dei moduli vivi (D3: «Focus finito», id fisso «focus»), dopo `fatti_finiti`, che
        // ha per chiave il solo id: la loro fine la tiene il modulo. Prima dei visti, così il ponte
        // ne fa la sfumatura come per quelli di Agenti.
        fatti.extend(self.moduli_vivi.borrow().iter().flat_map(|m| m.fatti(ora)));
        // Il fatto finto della «Prova» (H2, Task 6, P19), finché dura: anche lui prima dei visti,
        // così sfuma come gli altri.
        fatti.extend(self.fatto_di_prova_alle(ora));
        let stesso = |a: &crate::arbitro::Fatto, b: &crate::arbitro::Fatto| a.id == b.id && a.finito == b.finito;
        {
            let mut visti = self.fatti_visti.borrow_mut();
            let sfuma = |f: &crate::arbitro::Fatto| f.visto_alle.is_some_and(|v| ora.saturating_duration_since(v) < crate::arbitro::SFUMA_FATTO);
            visti.retain(|v| fatti.iter().any(|f| stesso(f, v)) || sfuma(v));
            for v in visti.iter() {
                match fatti.iter_mut().find(|f| stesso(f, v)) {
                    Some(f) => f.visto_alle = v.visto_alle,
                    None => fatti.push(v.clone()),
                }
            }
        }
        let mut sostituiti = self.fatti_sostituiti.borrow_mut();
        for f in &fatti {
            if attivita.iter().any(|a| a.modulo == f.modulo && a.iniziata > f.finito) {
                sostituiti.insert((f.id.clone(), f.finito));
            }
        }
        sostituiti.retain(|(id, finito)| fatti.iter().any(|f| &f.id == id && f.finito == *finito));
        fatti.retain(|f| !sostituiti.contains(&(f.id.clone(), f.finito)));
        (attivita, fatti)
    }

    /// Il pannello si chiude e la pillola ricompare: i fatti di adesso sono stati guardati e da
    /// `ora` parte la loro sfumatura, che così si vede (revisione finale F4, I2: all'apertura la
    /// pillola sparisce). Un fatto già segnato tiene il suo istante; uno sostituito non sfuma.
    pub(super) fn segna_visti_i_fatti(&self, ora: Instant) {
        let (_, fatti) = self.attivita_e_fatti(ora);
        {
            let mut visti = self.fatti_visti.borrow_mut();
            for mut f in fatti.into_iter().filter(|f| f.visto_alle.is_none()) {
                f.visto_alle = Some(ora);
                visti.push(f);
            }
        }
        // D3: i moduli vivi lasciano i loro fatti (la sfumatura resta qui, nei visti).
        for m in self.moduli_vivi.borrow_mut().iter_mut() {
            m.fatti_visti();
        }
    }
}

/// Le attese di risposta nel ponte (H1, Task 5, spec §2.4 e §2.5).
impl Ponte {
    /// Un'attesa aperta dal gestore per lo `Stop` della sessione: arriva prima dello `Stop` (D8).
    /// Una sola per sessione (H1-4): quella di prima riceve `Annulla`. Ciò che la casella diceva
    /// dopo un Invio precedente non vale più.
    pub(super) fn claude_apri_attesa(&self, sessione: String, id: u64, tx: Sender<RispostaUtente>, sequenza: u64, domanda: bool) {
        let fino = chrono::Local::now() + chrono::TimeDelta::seconds(ATTESA_RISPOSTA_TUBO.as_secs() as i64);
        self.claude_dopo_invio.borrow_mut().remove(&sessione);
        let prima = self.claude_attese.borrow_mut().insert(sessione.clone(), AttesaAperta { id, tx, sequenza, domanda, fino });
        if let Some(prima) = prima {
            let _ = prima.tx.send(RispostaUtente::Annulla);
        }
        self.claude_attese_cambiate(&sessione);
    }

    /// Il tubo ha chiuso l'attesa `id` (scaduta, aiutante sparito, annullata, risposta
    /// consegnata). Si toglie solo se è ancora quella della sessione: uno `Stop` nuovo può averla
    /// già sostituita.
    pub(super) fn claude_attesa_finita(&self, id: u64) {
        let sessione = {
            let mut attese = self.claude_attese.borrow_mut();
            let sessione = attese.iter().find(|(_, a)| a.id == id).map(|(s, _)| s.clone());
            if let Some(s) = &sessione {
                attese.remove(s);
            }
            sessione
        };
        if let Some(s) = sessione {
            self.claude_attese_cambiate(&s);
        }
    }

    /// Un evento della sessione arrivato dopo lo `Stop` dell'attesa (D13): Claude è andato avanti
    /// da sé (risposta nel terminale, strumento, errore, fine), l'attesa riceve `Annulla`.
    fn claude_annulla_attesa(&self, sessione: &str, sequenza: u64) {
        let tolta = {
            let mut attese = self.claude_attese.borrow_mut();
            match attese.get(sessione) {
                Some(a) if a.sequenza < sequenza => attese.remove(sessione),
                _ => None,
            }
        };
        if let Some(a) = tolta {
            let _ = a.tx.send(RispostaUtente::Annulla);
        }
    }

    /// La sessione `id` non c'è più (scalzata dal limite delle 16 o scaduta, senza `SessionEnd`):
    /// la sua attesa riceve `Annulla` e non tiene più un posto del tetto né l'aiutante vivo per
    /// 30 min (revisione finale H1, m5). Voci e pillola le aggiorna chi toglie la sessione.
    fn claude_togli_attesa(&self, id: &str) {
        let tolta = self.claude_attese.borrow_mut().remove(id);
        if let Some(a) = tolta {
            let _ = a.tx.send(RispostaUtente::Annulla);
        }
    }

    /// Il tubo si chiude (uscita da isola, scollega, riapertura): ogni attesa riceve `Annulla` e
    /// nessuna resta (Review Focus 5).
    fn claude_chiudi_attese(&self) {
        let tutte: Vec<(String, AttesaAperta)> = self.claude_attese.borrow_mut().drain().collect();
        for (sessione, a) in tutte {
            let _ = a.tx.send(RispostaUtente::Annulla);
            self.claude_attese_cambiate(&sessione);
        }
    }

    /// Le attese della sessione sono cambiate: la sua voce («Rispondi»), la pillola (il nome per
    /// Narrator, il clic) e la pagina Agenti (la casella).
    fn claude_attese_cambiate(&self, sessione: &str) {
        self.voci_sessione(sessione, Instant::now());
        self.aggiorna_claude_pillola();
        self.aggiorna_vista_claude();
    }

    /// L'Invio nella casella della sessione con questa impronta, per l'attesa `id` (H1-3, H1-4,
    /// H1-5). Solo qui nasce il testo che va a Claude. Attesa assente (o di un'altra sessione, o
    /// già chiusa) → nulla parte; vuoto o troppo lungo dopo la pulizia → nulla parte e l'attesa
    /// resta; altrimenti il testo pulito va al tubo, l'attesa si chiude, la sessione va al lavoro
    /// e parte la sveglia dei 60 s (D17).
    pub(crate) fn claude_invia_risposta(&self, impronta: &str, id: u64, testo: &str, ora: Instant) -> EsitoRisposta {
        let sessione = self
            .claude_attese
            .borrow()
            .iter()
            .find(|(s, a)| a.id == id && claude::id_sessione(s) == impronta)
            .map(|(s, _)| s.clone());
        let Some(sessione) = sessione else {
            self.claude_non_serve_piu(impronta);
            return EsitoRisposta::NonServePiu;
        };
        let Some(pulito) = testo_valido(testo) else {
            return if gestione_protocollo::testo_pulito_a_capo(testo).is_empty() {
                EsitoRisposta::Vuota
            } else {
                EsitoRisposta::TroppoLunga
            };
        };
        let Some(attesa) = self.claude_attese.borrow_mut().remove(&sessione) else { return EsitoRisposta::NonServePiu };
        #[cfg(any(windows, test))]
        let per_lo_storico = pulito.clone();
        // Il tubo può aver già smesso di aspettare (scaduta, aiutante sparito) senza che la sua
        // fine sia arrivata qui: senza chi riceve nessun byte parte.
        if attesa.tx.send(RispostaUtente::Testo(pulito)).is_err() {
            let dopo = DopoInvio { domanda: attesa.domanda, fino: attesa.fino, esito: EsitoRisposta::NonServePiu, non_ripreso: false, ripresa: None };
            self.claude_dopo_invio.borrow_mut().insert(sessione.clone(), dopo);
            self.claude_attese_cambiate(&sessione);
            return EsitoRisposta::NonServePiu;
        }
        // La risposta partita apre un lavoro nello storico (H1, Task 8), come un prompt.
        #[cfg(any(windows, test))]
        self.storico_risposta(&sessione, &per_lo_storico, ora);
        // Claude riparte: senza un nuovo evento la sessione resterebbe «ha finito».
        let prima = self.claude_sessioni.borrow().elenco().iter().find(|s| s.id == sessione).map(|s| s.stato);
        let cambi = self.claude_sessioni.borrow_mut().segna_al_lavoro(&sessione, ora);
        let ripresa = prima.filter(|_| !cambi.is_empty()).map(|p| (ora, p));
        let dopo = DopoInvio { domanda: attesa.domanda, fino: attesa.fino, esito: EsitoRisposta::Inviata, non_ripreso: false, ripresa };
        self.claude_dopo_invio.borrow_mut().insert(sessione.clone(), dopo);
        if !cambi.is_empty() {
            self.claude_cambiate(&cambi, ora);
        }
        self.claude_attese_cambiate(&sessione);
        self.arma_sveglia_ripresa(ora);
        EsitoRisposta::Inviata
    }

    /// Una risposta a un'attesa che non c'è più: la casella della sessione lo dice (P14), se la
    /// sessione è nota e non ha un'altra attesa aperta.
    pub(super) fn claude_non_serve_piu(&self, impronta: &str) {
        let sessione = self.claude_sessioni.borrow().elenco().iter().find(|s| claude::id_sessione(&s.id) == impronta).map(|s| s.id.clone());
        let Some(sessione) = sessione.filter(|s| !self.claude_attese.borrow().contains_key(s)) else { return };
        // Un secondo Invio dopo uno partito: la casella continua a dire che è partito (e la sveglia
        // dei 60 s resta).
        if self.claude_dopo_invio.borrow().get(&sessione).is_some_and(|d| d.esito == EsitoRisposta::Inviata) {
            return;
        }
        let (domanda, fino) = self.claude_dopo_invio.borrow().get(&sessione).map_or((false, chrono::Local::now()), |d| (d.domanda, d.fino));
        let dopo = DopoInvio { domanda, fino, esito: EsitoRisposta::NonServePiu, non_ripreso: false, ripresa: None };
        self.claude_dopo_invio.borrow_mut().insert(sessione.clone(), dopo);
        self.claude_attese_cambiate(&sessione);
    }

    /// La sveglia singola alla prossima ripresa da controllare (nessuna se non ce ne sono).
    fn arma_sveglia_ripresa(&self, ora: Instant) {
        let prossima = self
            .claude_dopo_invio
            .borrow()
            .values()
            .filter_map(|d| d.ripresa.map(|(dal, _)| RIPRESA.saturating_sub(ora.saturating_duration_since(dal))))
            .min();
        match prossima {
            Some(tra) => self.sveglia_ripresa.start(slint::TimerMode::SingleShot, tra + MARGINE_SVEGLIA, || {
                if let Some(p) = ponte() {
                    p.claude_controlla_ripresa(Instant::now());
                }
            }),
            None => self.sveglia_ripresa.stop(),
        }
    }

    /// La sveglia dei 60 s (D17): una sessione a cui si è risposto e che da allora non ha avuto
    /// eventi di lavoro (`DopoInvio` ancora lì: un evento di lavoro lo toglie in `claude_evento`)
    /// fa dire alla casella che Claude non ha ripreso. Se lavora ancora per il solo Invio torna
    /// com'era (`Sessioni::annulla_al_lavoro`, che ignora le notifiche che non sono domande); se
    /// un `idle_prompt` l'ha già messa ad aspettare resta così. Revisione finale H1, I1: le
    /// notifiche non contano come ripresa, salvo le domande nuove (`agent_needs_input`,
    /// `elicitation_dialog`), a differenza della lettera di spec §2.4 e P14 («nessun evento»).
    pub(super) fn claude_controlla_ripresa(&self, ora: Instant) {
        let scadute: Vec<(String, Instant, Stato)> = self
            .claude_dopo_invio
            .borrow()
            .iter()
            .filter_map(|(s, d)| d.ripresa.filter(|(dal, _)| ora.saturating_duration_since(*dal) >= RIPRESA).map(|(dal, p)| (s.clone(), dal, p)))
            .collect();
        for (sessione, dal, prima) in scadute {
            let cambi = self.claude_sessioni.borrow_mut().annulla_al_lavoro(&sessione, dal, prima);
            if let Some(d) = self.claude_dopo_invio.borrow_mut().get_mut(&sessione) {
                d.non_ripreso = true;
                d.ripresa = None;
            }
            if !cambi.is_empty() {
                self.claude_cambiate(&cambi, ora);
            }
            self.claude_attese_cambiate(&sessione);
        }
        self.arma_sveglia_ripresa(ora);
    }

    /// Ciò che la casella della sessione con questa impronta mostra (P14): l'attesa aperta, o ciò
    /// che resta dopo l'Invio; `None` = niente casella.
    pub(crate) fn claude_casella_di(&self, impronta: &str) -> Option<StatoCasella> {
        let ora = |fino: &chrono::DateTime<chrono::Local>| fino.format("%H:%M").to_string();
        if let Some(a) = self.claude_attese.borrow().iter().find(|(s, _)| claude::id_sessione(s) == impronta).map(|(_, a)| a) {
            return Some(StatoCasella { id: Some(a.id), domanda: a.domanda, fino: ora(&a.fino), esito: None, non_ripreso: false });
        }
        self.claude_dopo_invio.borrow().iter().find(|(s, _)| claude::id_sessione(s) == impronta).map(|(_, d)| StatoCasella {
            id: None,
            domanda: d.domanda,
            fino: ora(&d.fino),
            esito: Some(d.esito),
            non_ripreso: d.non_ripreso,
        })
    }

    /// La sessione con questa impronta aspetta una risposta dall'isola (voce, pillola, clic).
    pub(super) fn claude_aspetta_risposta(&self, impronta: &str) -> bool {
        self.claude_attese.borrow().keys().any(|s| claude::id_sessione(s) == impronta)
    }

    /// «Rispondi» sulla voce «Claude ha finito» (D19): il pannello sulla pagina Agenti con la riga
    /// della sessione scelta, come `DallaPillola::Risposta`. Già aperto (la Coda, la Panoramica)
    /// passa alla pagina; chiuso, si apre lì.
    pub(super) fn claude_apri_risposta(&self, impronta: &str) {
        let aperto = self.pannello.borrow().upgrade();
        match aperto {
            Some(p) => {
                p.invoke_vai_alla_vista("agenti".into());
                self.vista_cambiata(&p);
                self.claude_casella_chiesta.set(true);
                self.chiedi_sessione(impronta);
            }
            None => {
                self.chiedi_risposta(impronta);
                crate::sistema::servizi::apri();
            }
        }
    }

    /// Il prossimo pannello si apre sulla pagina Agenti con la riga di questa sessione scelta (una
    /// volta sola, come la sessione chiesta dalla ricerca): lì sta la sua casella.
    pub fn chiedi_risposta(&self, impronta: &str) {
        self.chiedi_vista("agenti");
        *self.sessione_richiesta.borrow_mut() = Some(impronta.to_owned());
        self.claude_casella_chiesta.set(true);
    }

    /// La riga scelta di Agenti è cambiata in Slint (↑/↓, clic): la casella segue la sua sessione.
    /// Scelta una riga senza permesso, la casella sospesa (D16) si dimentica: l'utente ha scelto
    /// altro, e il ritorno non deve far saltare il fuoco sotto le sue dita. Sulla riga di un
    /// permesso (quella scelta da Rust per la sospensione, o un altro permesso) resta.
    pub(super) fn claude_riga_scelta(&self) {
        if !self.vista_claude.get() {
            return;
        }
        // Nella vista Storico (H1, Task 8) le righe sono lavori: nessuna casella da riscrivere.
        #[cfg(any(windows, test))]
        if self.storico_aperto() {
            return;
        }
        if let Some(p) = self.pannello.borrow().upgrade() {
            let scelta = self.elenco_righe.row_data(p.get_elenco_fuoco().max(0) as usize);
            if scelta.is_some_and(|r| r.voce.is_empty()) {
                self.claude_sospesa.borrow_mut().take();
            }
            self.claude_scrivi_casella(&p);
        }
    }

    /// La casella della pagina Agenti (H1, Task 6; D15), solo a vista aperta: quella della sessione
    /// della riga scelta; se la riga scelta non ne ha una (un permesso che la sospende, un'altra
    /// sessione) resta quella di prima finché esiste, così il testo scritto non si perde. Il testo
    /// si svuota quando l'attesa della casella cambia o si chiude: una bozza non va mai a un'altra
    /// attesa.
    fn claude_scrivi_casella(&self, p: &crate::Pannello) {
        let per = |impronta: &str| {
            let nome = self.elenco_righe.iter().find(|r| r.id.as_str() == impronta).map(|r| r.nome.to_string())?;
            self.claude_casella_di(impronta).map(|c| pagina_agenti::risposta(&c, impronta, &nome))
        };
        let attuale = p.get_agenti_risposta();
        let scelta = self.elenco_righe.row_data(p.get_elenco_fuoco().max(0) as usize).map(|r| r.id.to_string());
        let nuova = scelta
            .and_then(|impronta| per(&impronta))
            .or_else(|| attuale.presente.then(|| per(&attuale.impronta)).flatten())
            .unwrap_or_default();
        if (nuova.impronta.as_str(), nuova.id.as_str()) != (attuale.impronta.as_str(), attuale.id.as_str()) && !p.get_risposta_testo().is_empty() {
            p.set_risposta_testo("".into());
        }
        scrivi_se_cambia(attuale, nuova, |v| p.set_agenti_risposta(v));
    }
}

/// Come è andato un «Apri il terminale».
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Esito {
    /// Davanti la finestra del terminale della sessione.
    Sessione,
    /// La catena non portava a nessuna finestra: davanti l'ultimo terminale usato.
    Ripiego,
    /// Nessuna finestra da portare davanti.
    Niente,
    /// La finestra c'è ma Windows non ha permesso di portarla davanti.
    Rifiutato,
}

/// Il passo finale di «Apri il terminale» (solo Windows): la catena salvata, l'elenco dei processi
/// di adesso e le finestre visibili danno la finestra del terminale; senza, quella dell'ultimo
/// terminale in primo piano (`primo_piano`).
#[cfg(all(windows, not(test)))]
fn porta_davanti_il_terminale(salvata: &[(u32, String)]) -> Esito {
    use crate::sistema::{primo_piano, terminale};
    let (hwnd, ripiego) =
        match terminale::finestra_della_sessione(salvata, &terminale::processi(), &terminale::finestre_visibili()) {
            Some(h) => (Some(h), false),
            None => (primo_piano::ultimo_terminale(), true),
        };
    match hwnd {
        Some(h) if terminale::porta_davanti(h) => {
            if ripiego {
                Esito::Ripiego
            } else {
                Esito::Sessione
            }
        }
        Some(_) => Esito::Rifiutato,
        None => Esito::Niente,
    }
}

// Nei test non si tocca nessuna finestra: si annota la catena con cui sarebbe partita e l'esito
// lo decide il test.
#[cfg(test)]
thread_local! {
    static PORTATI_DAVANTI: std::cell::RefCell<Vec<Vec<(u32, String)>>> = const { std::cell::RefCell::new(Vec::new()) };
    static ESITO_PROVA: Cell<Esito> = const { Cell::new(Esito::Sessione) };
}

#[cfg(test)]
fn porta_davanti_il_terminale(salvata: &[(u32, String)]) -> Esito {
    PORTATI_DAVANTI.with(|v| v.borrow_mut().push(salvata.to_vec()));
    ESITO_PROVA.with(Cell::get)
}

/// Le catene portate davanti finora in questo thread (e le dimentica): per i test degli altri
/// pezzi del ponte che arrivano al terminale (l'azione della carta Agenti).
#[cfg(test)]
pub(super) fn portati_davanti_prova() -> Vec<Vec<(u32, String)>> {
    PORTATI_DAVANTI.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

/// Per le prove dell'interfaccia (`test_ui`, H1 Task 6): attese, permessi e armamento come li
/// portano il gestore e il tempo, senza allargare le funzioni dei permessi.
#[cfg(test)]
impl Ponte {
    /// La sessione `sessione` al lavoro e poi ferma, con un'attesa aperta (numero `id`) prima del
    /// suo `Stop`, come la apre il gestore; il ricevitore è quello del tubo.
    pub(crate) fn attesa_di_prova(&self, sessione: &str, id: u64, sequenza: u64) -> std::sync::mpsc::Receiver<RispostaUtente> {
        let ev = |tipo| EventoHook {
            sessione: sessione.into(),
            tipo,
            cartella: "progetto-a".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        };
        self.claude_evento(ev(TipoEvento::UserPromptSubmit), sequenza, Instant::now());
        let (tx, rx) = channel();
        self.claude_apri_attesa(sessione.into(), id, tx, sequenza + 1, false);
        self.claude_evento(ev(TipoEvento::Stop), sequenza + 1, Instant::now());
        rx
    }

    /// Un permesso (numero `id`) di `sessione` per «ls -la», come lo consegna il gestore.
    pub(crate) fn permesso_di_prova(&self, id: u64, sessione: &str, sequenza: u64) -> std::sync::mpsc::Receiver<Decisione> {
        let e = EventoHook {
            sessione: sessione.into(),
            tipo: TipoEvento::PermissionRequest,
            cartella: "progetto-b".into(),
            strumento: Some("PowerShell".into()),
            notifica: None,
            errore: None,
            riassunto: Some("ls -la".into()),
        };
        let (tx, rx) = channel();
        self.claude_permesso(id, e, Some(tx), sequenza, Instant::now());
        rx
    }

    /// Il permesso `id` risolto altrove (nel terminale, o scaduto), come lo dice il tubo.
    pub(crate) fn permesso_finito_di_prova(&self, id: u64) {
        self.claude_permesso_finito(id);
    }

    /// «Rispondi» della Coda (o della voce) col pannello aperto o chiuso.
    pub(crate) fn apri_risposta_di_prova(&self, impronta: &str) {
        self.claude_apri_risposta(impronta);
    }

    /// Dopo `prima` la guardia di Rust si è spostata di `ARMAMENTO_CONSENTI`, e da qui resta chiusa finché non si chiama
    /// `arma_di_prova`: su un PC carico i 600 ms veri passerebbero fra una riga e l'altra della prova.
    pub(crate) fn riarmato_di_prova(&self, prima: Instant) {
        let arm = self.claude_armamento.borrow();
        assert!(arm.dal.get() >= prima + ARMAMENTO_CONSENTI, "«Consenti» si arma dopo 600 ms");
        arm.dal.set(Instant::now() + Duration::from_secs(3600));
    }

    /// «Consenti» armato: la guardia di Rust conta da adesso (il tempo finto di Slint non la muove).
    pub(crate) fn arma_di_prova(&self) {
        self.claude_armamento.borrow().dal.set(Instant::now());
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use casa_core::config::Extra;
    use crate::attenzione::Livello;
    use crate::ponte::test::ponte_di_prova;
    use claude_hook::evento::TipoEvento;
    use std::cell::Cell;
    use std::rc::Rc;

    fn ev(id: &str, tipo: TipoEvento) -> EventoHook {
        EventoHook {
            sessione: id.into(),
            tipo,
            cartella: "progetto-a".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        }
    }

    fn manda(p: &Ponte, e: EventoHook) {
        p.claude_evento(e, SEQUENZA.fetch_add(1, Ordering::Relaxed), Instant::now());
    }

    fn voci_claude(p: &Ponte) -> Vec<(String, Livello, String)> {
        p.attese
            .borrow()
            .ordinate()
            .into_iter()
            .filter(|v| v.id.starts_with(claude::PREFISSO_CLAUDE))
            .map(|v| (v.id.clone(), v.livello, v.titolo.clone()))
            .collect()
    }

    #[test]
    fn eventi_diventano_voci() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert!(voci_claude(&p).is_empty(), "chi lavora non ha voce");
        manda(&p, ev("a", TipoEvento::Stop));
        let voci = voci_claude(&p);
        assert_eq!(voci.len(), 1);
        assert_eq!(voci[0].1, Livello::Informazione);
        assert_eq!(voci[0].2, "Claude ha finito · progetto-a");
        assert!(voci[0].0.starts_with("claude.") && voci[0].0.ends_with(".fatto"), "{}", voci[0].0);
        manda(&p, ev("a", TipoEvento::SessionEnd));
        assert!(voci_claude(&p).is_empty(), "la sessione chiusa toglie la voce");
    }

    #[test]
    fn una_sola_voce_per_sessione_che_cambia_stato() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::PermissionRequest));
        assert_eq!(voci_claude(&p).iter().map(|v| (v.1, v.2.as_str())).collect::<Vec<_>>(), [(Livello::Attenzione, "Claude ti aspetta · progetto-a")]);
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert!(voci_claude(&p).is_empty(), "riprende a lavorare: via la voce");
        let errore = EventoHook { errore: Some("rate_limit".into()), ..ev("a", TipoEvento::StopFailure) };
        manda(&p, errore);
        let voci = voci_claude(&p);
        assert_eq!(voci.len(), 1);
        assert_eq!(voci[0].2, "Claude si è fermato · progetto-a");
        assert_eq!(p.attese.borrow().voce(&voci[0].0).unwrap().dettaglio, "Limite raggiunto");
    }

    fn catena_prova() -> Vec<(u32, String)> {
        vec![(7, "isola-hook.exe".into()), (5, "claude.exe".into()), (3, "WindowsTerminal.exe".into())]
    }

    fn portati_davanti() -> Vec<Vec<(u32, String)>> {
        PORTATI_DAVANTI.with(|v| std::mem::take(&mut *v.borrow_mut()))
    }

    /// Ripristina i valori di prova (i thread di test si riusano).
    fn esito_prova(e: Esito) {
        ESITO_PROVA.with(|c| c.set(e));
    }

    /// Una sessione con la catena arrivata col primo evento.
    fn con_catena(p: &Ponte, id: &str, tipo: TipoEvento) {
        manda(p, ev(id, tipo));
        p.claude_imposta_catena(id, catena_prova());
    }

    #[test]
    fn la_catena_si_tiene_per_sessione_con_tetto_e_si_toglie_con_la_sessione() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        // Sessione ignota: niente. Catena vuota: niente.
        p.claude_imposta_catena("a", catena_prova());
        assert!(p.claude_catene.borrow().is_empty());
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        p.claude_imposta_catena("a", Vec::new());
        assert!(p.claude_catene.borrow().is_empty());
        p.claude_imposta_catena("a", catena_prova());
        assert_eq!(p.claude_catene.borrow().get("a"), Some(&catena_prova()));
        manda(&p, ev("a", TipoEvento::SessionEnd));
        assert!(p.claude_catene.borrow().is_empty(), "sparisce con la sessione");
        // Al più 16 (come le sessioni).
        for i in 0..40 {
            con_catena(&p, &format!("s{i}"), TipoEvento::UserPromptSubmit);
        }
        assert!(p.claude_catene.borrow().len() <= 16);
        manda(&p, ev("s0", TipoEvento::SessionEnd));
        assert!(!p.claude_catene.borrow().contains_key("s0"));
    }

    #[test]
    fn il_pulsante_terminale_porta_davanti_la_catena_della_sessione() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        portati_davanti();
        con_catena(&p, "a", TipoEvento::Stop);
        manda(&p, ev("b", TipoEvento::PermissionRequest));
        let voci = voci_claude(&p);
        let fatto = voci.iter().find(|v| v.0.ends_with(".fatto")).expect("voce fatto").0.clone();
        let aspetta = voci.iter().find(|v| v.0.ends_with(".aspetta")).expect("voce aspetta").0.clone();
        for v in [&fatto, &aspetta] {
            let pulsanti = p.attese.borrow().voce(v).unwrap().pulsanti.clone();
            assert_eq!(pulsanti.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), [PULSANTE_TERMINALE]);
        }
        p.azione(&fatto, PULSANTE_TERMINALE);
        assert_eq!(portati_davanti(), vec![catena_prova()]);
        // La sessione senza catena (aiutante non visto): parte lo stesso, con la catena vuota (ripiego).
        p.azione(&aspetta, PULSANTE_TERMINALE);
        assert_eq!(portati_davanti(), vec![Vec::<(u32, String)>::new()]);
        // Altri pulsanti, voci che non sono sessioni e impronte ignote: nessuna finestra.
        p.azione(&fatto, "altro");
        p.azione(ID_COLLEGAMENTO, PULSANTE_TERMINALE);
        p.azione("claude.permesso.1", PULSANTE_TERMINALE);
        p.azione("claude.0123456789abcdef.fatto", PULSANTE_TERMINALE);
        assert!(portati_davanti().is_empty());
    }

    #[test]
    fn il_clic_sulla_riga_della_vista_porta_davanti_lo_stesso_terminale() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        portati_davanti();
        con_catena(&p, "a", TipoEvento::UserPromptSubmit);
        let impronta = claude::id_sessione("a");
        p.claude_apri_terminale(&impronta);
        assert_eq!(portati_davanti(), vec![catena_prova()]);
        // Una sessione sparita (impronta ormai di nessuno): niente.
        manda(&p, ev("a", TipoEvento::SessionEnd));
        p.claude_apri_terminale(&impronta);
        assert!(portati_davanti().is_empty());
    }

    /// La riga della pagina non ha nessuna nota sul terminale (Giro grafico, Task 7, A18): il
    /// pulsante dice «Apri l'ultimo terminale» con la catena raggiungibile e senza.
    #[test]
    fn la_riga_non_dichiara_il_ripiego() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        esito_prova(Esito::Sessione);
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        p.vista_claude(true);
        con_catena(&p, "a", TipoEvento::UserPromptSubmit);
        esito_prova(Esito::Ripiego);
        con_catena(&p, "b", TipoEvento::UserPromptSubmit);
        p.vista_claude(false);
        p.vista_claude(true);
        for id in ["a", "b"] {
            assert_eq!(riga_di(&pannello, id).azione_testo.as_str(), "Apri l'ultimo terminale");
        }
        // Un clic ripiegato o andato bene non cambia la riga e non fa nessuna voce.
        for esito in [Esito::Sessione, Esito::Ripiego] {
            esito_prova(esito);
            p.claude_apri_terminale(&claude::id_sessione("a"));
            assert_eq!(riga_di(&pannello, "a").azione_testo.as_str(), "Apri l'ultimo terminale");
            assert!(p.attese.borrow().voce(ID_TERMINALE_MANCANTE).is_none());
        }
        esito_prova(Esito::Sessione);
    }

    /// La riga della pagina Agenti della sessione `id`.
    fn riga_di(pannello: &crate::Pannello, id: &str) -> RigaModuloUi {
        let righe = pannello.get_elenco_righe();
        (0..righe.row_count()).map(|i| righe.row_data(i).unwrap()).find(|r| r.id.as_str() == claude::id_sessione(id)).unwrap()
    }

    #[test]
    fn un_rifiuto_di_windows_ha_la_sua_voce() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        esito_prova(Esito::Sessione);
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        p.vista_claude(true);
        con_catena(&p, "a", TipoEvento::UserPromptSubmit);
        esito_prova(Esito::Rifiutato);
        p.claude_apri_terminale(&claude::id_sessione("a"));
        esito_prova(Esito::Sessione);
        assert_eq!(riga_di(&pannello, "a").azione_testo.as_str(), "Apri l'ultimo terminale");
        let voce = p.attese.borrow().voce(ID_TERMINALE_MANCANTE).cloned().expect("la voce c'è");
        assert_eq!(voce.dettaglio, "Windows non ha permesso di portare davanti il terminale: cliccalo nella barra.");
        assert_ne!(voce.titolo, "Non trovo il terminale di questa sessione");
        assert!(p.sveglia_terminale.running());
    }

    #[test]
    fn fuori_da_windows_un_pannello_chiuso_si_apre_sulla_vista_claude() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.apri_la_vista_claude();
        assert_eq!(p.vista_richiesta.get(), Some("agenti"));
        let pannello = con_pannello(&p);
        assert_eq!(pannello.get_vista().as_str(), "agenti");
        assert_eq!(p.vista_richiesta.get(), None, "una volta sola");
    }

    /// Una voce di prova: `fonte`, `livello` e, se `permesso`, i pulsanti di un permesso (Nega e
    /// il delicato Consenti).
    fn voce_di_prova(id: &str, fonte: Fonte, livello: Livello, permesso: bool) -> Voce {
        Voce {
            id: id.into(),
            livello,
            fonte,
            titolo: "Titolo".into(),
            dettaglio: String::new(),
            pulsanti: if permesso { vec![Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")] } else { vec![] },
            creata: Instant::now(),
            permesso: None,
            destinazione: match fonte {
                Fonte::Claude => "agenti",
                Fonte::Casa => "casa",
                Fonte::Pc => "pc",
                Fonte::Google | Fonte::Agenda | Fonte::Mail | Fonte::Disco | Fonte::Isola | Fonte::Prova => "coda",
            },
            raggruppa_come: None,
        }
    }

    /// Ridisegno F1, Task 7: il clic sulla pillola porta alla destinazione. I casi: permesso
    /// allargato → pagina Agenti con la sua voce (ridisegno F2, Task 8, decisione di Paolo 5: il
    /// testo intero si legge nel dettaglio), anche senza risposta dalla pillola; un permesso senza
    /// riga di sessione (Claude scollegato, voce senza richiesta viva) → Coda col permesso aperto,
    /// alla sua posizione (ripiego, pre-flight C9); voce allargata di Claude che non è un permesso
    /// → Agenti; di Casa → Casa; del PC → PC; pillola col puntino → Coda; attività di Claude →
    /// Agenti; riposo → Panoramica. Sostituisce i test di `Espandi`.
    #[test]
    fn dalla_pillola_alla_destinazione() {
        use crate::ponte::DallaPillola;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let dove = |p: &Ponte| p.apertura_dalla_pillola(pillola.get_attivita_visibile());
        // Riposo: la Panoramica.
        assert_eq!(dove(&p), DallaPillola::Panoramica, "riposo");
        // Claude lavora e la pillola lo dice: Agenti.
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert!(pillola.get_attivita_visibile());
        assert_eq!(dove(&p), DallaPillola::Vista("agenti"), "attività di Claude");
        // Voci allargate (attenzione appena arrivata): la pagina del loro modulo.
        for (id, fonte, vista) in [("casa.x", Fonte::Casa, "casa"), ("pc.x", Fonte::Pc, "pc"), ("claude.x.fatto", Fonte::Claude, "agenti")] {
            p.metti_voce(voce_di_prova(id, fonte, Livello::Attenzione, false), false);
            assert!(!pillola.get_attivita_visibile(), "{id}: allargata, niente attività");
            assert_eq!(dove(&p), DallaPillola::Vista(vista), "{id}");
            p.togli_voce(id);
        }
        // Un permesso allargato di una sessione con la sua riga: la pagina Agenti, con la sua voce
        // (l'id, non il posto: la riga la sceglie la vista quando si apre).
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        p.metti_voce(voce_di_prova("casa.info", Fonte::Casa, Livello::Informazione, false), false);
        let _r = permesso(&p, 1, "a");
        assert_eq!(dove(&p), DallaPillola::Permesso(voce_di(1)), "permesso");
        // Senza risposta dalla pillola il permesso ha solo «Apri il terminale»: è ancora un permesso.
        p.metti_voce(voce_di_prova(&voce_di(1), Fonte::Claude, Livello::Bloccante, false), false);
        assert_eq!(dove(&p), DallaPillola::Permesso(voce_di(1)), "permesso senza risposta dalla pillola");
        // Ripiego: Claude scollegato, la pagina non ha righe → la Coda col permesso aperto, al suo
        // posto fra le attese (il bloccante prima dell'informazione).
        p.casa().aggiorna_config(|c| c.claude.collegato = false);
        assert_eq!(dove(&p), DallaPillola::PermessoInCoda(0), "senza riga: la Coda");
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        p.togli_voce(&voce_di(1));
        // Ripiego: una voce di permesso senza la richiesta viva (nessuna sessione la porta).
        p.metti_voce(voce_di_prova("claude.permesso.7", Fonte::Claude, Livello::Bloccante, true), false);
        assert_eq!(dove(&p), DallaPillola::PermessoInCoda(0), "voce senza sessione: la Coda");
        p.togli_voce("claude.permesso.7");
        p.togli_voce("casa.info");
        p.casa().aggiorna_config(|c| c.claude.collegato = false);
        manda(&p, ev("a", TipoEvento::SessionEnd));
        // Il puntino (una sola informazione: non allarga): la Coda.
        p.metti_voce(voce_di_prova("casa.info", Fonte::Casa, Livello::Informazione, false), false);
        assert_eq!(p.mostrato.borrow().as_ref().map(|v| v.aspetto.clone()), Some(crate::attenzione::AspettoPillola::Puntino));
        assert_eq!(dove(&p), DallaPillola::Vista("coda"), "puntino");
        p.togli_voce("casa.info");
        assert_eq!(dove(&p), DallaPillola::Panoramica, "di nuovo a riposo");
    }

    /// La vista chiesta dalla pillola vale per il pannello che si apre, una volta sola, su ogni
    /// sistema; se quel pannello non si apre non resta per il prossimo.
    #[test]
    fn la_vista_chiesta_vale_per_un_pannello_solo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.chiedi_vista("agenti");
        p.pannello_chiuso();
        assert_eq!(p.vista_richiesta.get(), None, "un pannello non aperto non la lascia in sospeso");
        assert_eq!(con_pannello(&p).get_vista().as_str(), "panoramica");
        p.chiedi_vista("agenti");
        let pannello = con_pannello(&p);
        assert_eq!(pannello.get_vista().as_str(), "agenti");
        assert_eq!(p.vista_richiesta.get(), None);
    }

    /// Ridisegno F2, Task 8 (decisione di Paolo 5): dal permesso della pillola il pannello si apre
    /// sulla pagina Agenti con la riga di quella sessione scelta, anche se non è la prima, e il
    /// fuoco entra nel permesso del dettaglio (`elenco-lato` 1). Due riarmi all'arrivo: il
    /// pannello che compare (c'era già prima del Task 8) e il permesso che compare nel dettaglio
    /// (il `changed` dell'id in Slint): senza la riga del permesso scelta la prima riga, che non
    /// chiede nulla, non riarma e se ne conta uno solo. La richiesta vale una volta sola: la
    /// consuma la prima scrittura della pagina (le scritture dopo non riportano il fuoco sul
    /// permesso), l'apertura dopo riparte dalla prima riga, sull'elenco; e un pannello che non si
    /// apre non la lascia in sospeso.
    #[test]
    fn dal_permesso_della_pillola_la_riga_scelta() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let _r1 = permesso(&p, 1, "a");
        // «b» aspetta senza un permesso (più recente: la prima riga).
        manda(&p, EventoHook { notifica: Some("agent_needs_input".into()), ..ev("b", TipoEvento::Notification) });
        // Come in `pannello.rs`: il modello, poi l'apertura.
        let apri = |p: &Ponte| {
            let pannello = crate::Pannello::new().unwrap();
            p.riempi(&pannello);
            let prima = pannello.get_armamenti();
            p.pannello_aperto(&pannello);
            (pannello, prima)
        };
        // Un pannello che non si apre: la richiesta non resta.
        p.chiedi_permesso(&voce_di(1));
        p.pannello_chiuso();
        assert_eq!(*p.permesso_richiesto.borrow(), None, "un pannello non aperto non la lascia in sospeso");
        p.chiedi_permesso(&voce_di(1));
        let (pannello, prima) = apri(&p);
        assert_eq!(pannello.get_vista().as_str(), "agenti");
        let righe = pannello.get_elenco_righe();
        // Chi aspetta, il più recente prima: «b» (senza permesso), poi «a» col permesso chiesto.
        let prima_riga = righe.row_data(0).unwrap();
        assert_eq!((prima_riga.id.as_str(), prima_riga.voce.as_str()), (claude::id_sessione("b").as_str(), ""));
        let fuoco = pannello.get_elenco_fuoco();
        assert_eq!(fuoco, 1, "la riga di «a», la seconda");
        assert_eq!(righe.row_data(fuoco as usize).unwrap().voce.as_str(), voce_di(1));
        assert_eq!(pannello.get_elenco_lato(), 1, "il fuoco nel permesso del dettaglio");
        // I `changed` di Slint girano qui.
        slint::platform::update_timers_and_animations();
        assert_eq!(pannello.get_elenco_lato(), 1, "il `changed` dell'arrivo non lo riporta sulla riga");
        // Tre riarmi: il pannello che compare, il permesso nel dettaglio e «Consenti» che compare
        // in fondo al comando corto («ls -la»). Senza la riga scelta solo il primo.
        assert_eq!(pannello.get_armamenti(), prima + 3, "il pannello, il permesso nel dettaglio, il fondo del testo");
        assert_eq!(*p.permesso_richiesto.borrow(), None, "consumata");
        // L'utente torna sulla prima riga; la scrittura dopo non lo riporta sul permesso.
        pannello.set_elenco_lato(0);
        pannello.set_elenco_fuoco(0);
        p.aggiorna_vista_claude_a(adesso_unix());
        assert_eq!((pannello.get_elenco_fuoco(), pannello.get_elenco_lato()), (0, 0), "la richiesta non vale due volte");
        // Riaperto sulla pagina senza permesso chiesto: dalla prima riga, sull'elenco.
        p.pannello_chiuso();
        p.chiedi_vista("agenti");
        let (pannello, _) = apri(&p);
        assert_eq!((pannello.get_elenco_fuoco(), pannello.get_elenco_lato()), (0, 0), "una volta sola");
    }

    #[test]
    fn senza_finestra_una_voce_lo_dice_e_sparisce() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        con_catena(&p, "a", TipoEvento::UserPromptSubmit);
        esito_prova(Esito::Niente);
        p.claude_apri_terminale(&claude::id_sessione("a"));
        esito_prova(Esito::Sessione);
        let voce = p.attese.borrow().voce(ID_TERMINALE_MANCANTE).cloned().expect("la voce c'è");
        assert_eq!(voce.livello, Livello::Informazione);
        assert_eq!(voce.titolo, "Non trovo il terminale di questa sessione");
        assert!(p.sveglia_terminale.running(), "sparisce da sola");
        p.azione(ID_TERMINALE_MANCANTE, crate::attenzione::PULSANTE_HO_CAPITO);
        assert!(p.attese.borrow().voce(ID_TERMINALE_MANCANTE).is_none());
        assert!(!p.sveglia_terminale.running());
        // Un clic andato bene non la mette.
        p.claude_apri_terminale(&claude::id_sessione("a"));
        assert!(p.attese.borrow().voce(ID_TERMINALE_MANCANTE).is_none());
    }

    #[test]
    fn azione_sulle_voci_claude() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let chiamate = Rc::new(Cell::new(0));
        let c = chiamate.clone();
        p.su_apri_impostazioni(move || c.set(c.get() + 1));
        p.azione(ID_COLLEGAMENTO, PULSANTE_IMPOSTAZIONI);
        assert_eq!(chiamate.get(), 1, "il pulsante apre le Impostazioni");
        p.azione(ID_COLLEGAMENTO, "altro");
        p.azione("claude.0123.fatto", PULSANTE_IMPOSTAZIONI);
        assert_eq!(chiamate.get(), 1, "altri pulsanti e altre voci: niente");
    }

    #[test]
    fn fatto_sparisce_alla_chiusura_del_pannello() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::Stop));
        assert_eq!(voci_claude(&p).len(), 1);
        let pannello = crate::Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        assert_eq!(voci_claude(&p).len(), 1, "col pannello aperto la voce resta: la si sta guardando");
        assert!(!p.claude_sessioni.borrow().elenco()[0].vista);
        p.pannello_chiuso();
        assert!(voci_claude(&p).is_empty(), "chiuso il pannello il «fatto» è visto e sparisce");
        assert!(p.claude_sessioni.borrow().elenco()[0].vista);
    }

    /// Una configurazione con un nome di tubo unico (mai quello vero) che accetta questo processo.
    #[cfg(windows)]
    pub(crate) fn config_di_prova() -> ConfigTubo {
        use std::sync::atomic::AtomicU64;
        static N: AtomicU64 = AtomicU64::new(0);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        ConfigTubo {
            nome: format!(r"\\.\pipe\isola-prova-assistente-{}-{}-{t}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)),
            cliente_atteso: std::env::current_exe().unwrap(),
            attesa_massima: ATTESA_MASSIMA,
        }
    }

    #[test]
    fn il_cliente_atteso_e_l_aiutante_accanto() {
        let exe = Path::new("/app/assistente.exe");
        let accanto = Path::new("/app/isola-hook.exe");
        assert_eq!(cliente_atteso(exe, false, None), accanto);
        // La variabile vale solo in prova.
        let v = Some(OsString::from("/prova/sessioni_finte.exe"));
        assert_eq!(cliente_atteso(exe, false, v.clone()), accanto);
        assert_eq!(cliente_atteso(exe, true, v), Path::new("/prova/sessioni_finte.exe"));
        assert_eq!(cliente_atteso(exe, true, Some(OsString::new())), accanto);
        // In prova il tubo ha un nome suo; fuori, quello dell'utente.
        let vero = config_tubo_da(r"\\.\pipe\isola-claude-S-1-5-21-1", exe, false, None);
        assert_eq!(vero.nome, r"\\.\pipe\isola-claude-S-1-5-21-1");
        let prova = config_tubo_da(r"\\.\pipe\isola-claude-S-1-5-21-1", exe, true, None);
        assert_eq!(prova.nome, r"\\.\pipe\isola-claude-S-1-5-21-1-prova");
        assert_eq!(prova.cliente_atteso, accanto);
        if cfg!(windows) {
            let c = config_tubo().expect("configurazione vera");
            assert!(c.nome.starts_with(r"\\.\pipe\isola-claude-S-1-"), "{}", c.nome);
            assert_eq!(c.attesa_massima, ATTESA_TUBO);
        }
    }

    #[cfg(windows)]
    #[test]
    fn scollegato_niente_tubo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        assert!(!p.casa.con_config(|c| c.claude.collegato));
        avvia_se_collegato_con(&p, Some(config_di_prova()));
        assert!(p.claude_ascolto.borrow().is_none());
        assert!(voci_claude(&p).is_empty());
        // Collegato: il tubo si apre, senza codice né porta.
        p.casa.aggiorna_config(|c| {
            c.claude.collegato = true;
        });
        avvia_se_collegato_con(&p, Some(config_di_prova()));
        assert!(p.claude_ascolto.borrow().is_some());
        assert!(!p.attese.borrow().contiene(ID_COLLEGAMENTO));
        spegni();
        // Senza configurazione (SID illeggibile): voce, nessun tubo.
        avvia_se_collegato_con(&p, None);
        assert!(p.claude_ascolto.borrow().is_none());
        let a = p.attese.borrow();
        let v = a.voce(ID_COLLEGAMENTO).unwrap();
        assert_eq!(v.dettaglio, "Non è stato possibile aprire il canale.");
        assert_eq!((v.destinazione, v.raggruppa_come.as_deref()), ("agenti", None));
    }

    #[cfg(windows)]
    #[test]
    fn avvia_e_si_ferma() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let c = config_di_prova();
        avvia_con(&p, c.clone());
        assert!(p.claude_ascolto.borrow().is_some());
        assert!(!p.attese.borrow().contiene(ID_COLLEGAMENTO));
        // Di nuovo con lo stesso nome: il vecchio tubo lascia il nome e il nuovo lo riprende.
        avvia_con(&p, c);
        assert!(p.claude_ascolto.borrow().is_some(), "riaperto");
        assert!(!p.attese.borrow().contiene(ID_COLLEGAMENTO));
        spegni();
        assert!(p.claude_ascolto.borrow().is_none());
    }

    /// H4: il nome del tubo è di un altro per un poco, all'avvio della versione nuova. Al primo controllo
    /// non sta bene; lasciato il nome, al controllo dopo il tubo è aperto, risponde, e lei si dice sana.
    /// Un tubo aperto non si riapre, e in un avvio normale non riprova nessuno.
    #[cfg(windows)]
    #[test]
    fn in_prova_il_tubo_si_riprova() {
        use crate::sistema::aggiorna::{controlla, test::sano_finto, Avvio};
        let passa = |s| i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(s));
        for (avvio, in_prova) in [(Avvio::DopoAggiornamento, true), (Avvio::Normale, false)] {
            let (_s, p, _pillola, _d) = ponte_di_prova();
            p.casa.aggiorna_config(|c| c.claude.collegato = true);
            let c = config_di_prova();
            let occupante = avvia(c.clone(), Arc::new(GestoreIsola::new(p.casa.diagnosi_condivisa(), 0))).unwrap();
            avvia_se_collegato_con(&p, Some(c.clone()));
            let (sano, accesi) = sano_finto(avvio);
            let (suo, sua) = (p.clone(), c.clone());
            controlla(Rc::new(sano), Duration::ZERO, move || sta_bene_in_prova_con(&suo, || Some(sua.clone())));
            passa(21);
            assert!(p.claude_ascolto.borrow().is_none() && accesi.borrow().is_empty(), "il nome è di un altro");
            assert!(p.attese.borrow().contiene(ID_COLLEGAMENTO));
            drop(occupante);
            passa(5);
            assert_eq!(p.claude_ascolto.borrow().is_some(), in_prova);
            assert_eq!(accesi.borrow().len(), usize::from(in_prova));
            assert_eq!(p.attese.borrow().contiene(ID_COLLEGAMENTO), !in_prova);
            if !in_prova {
                continue;
            }
            // Funziona: accetta un evento e risponde.
            let isola = claude_hook::tubo::Destinazione { nome: c.nome.clone(), server_atteso: c.cliente_atteso.clone() };
            let canale = claude_hook::tubo::collega(&isola, Duration::from_secs(2)).expect("il tubo c'è");
            let evento = claude_hook::messaggio::Richiesta::Evento(ev("s1", TipoEvento::UserPromptSubmit)).in_byte().unwrap();
            assert!(canale.manda(&evento, Duration::from_secs(2)));
            assert!(canale.ricevi(Duration::from_secs(5)).is_some(), "nessuna risposta");
            assert_eq!(p.claude_ascolto.borrow().as_ref().unwrap().rifiutate(), 0);
            // Già aperto: lo stesso tubo di prima, e la configurazione non si guarda nemmeno.
            let generazione = p.claude_generazione.get();
            assert!(sta_bene_in_prova_con(&p, || panic!("tubo già aperto")));
            assert_eq!(p.claude_generazione.get(), generazione);
        }
    }

    #[cfg(windows)]
    #[test]
    fn canale_occupato_da_avviso() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let c = config_di_prova();
        // Un altro «programma» (un altro servitore) ha già il nome.
        struct Nessuno;
        impl Gestore for Nessuno {
            fn evento(&self, _: Arrivo) {}
            fn permesso(&self, _: Arrivo) -> Option<AttesaPermesso> {
                None
            }
            fn abbandonato(&self, _: u64) {}
            fn barra(&self, _: Arrivo) {}
        }
        let _occupante = avvia(c.clone(), Arc::new(Nessuno)).unwrap();
        avvia_con(&p, c);
        assert!(p.claude_ascolto.borrow().is_none());
        let a = p.attese.borrow();
        let v = a.voce(ID_COLLEGAMENTO).expect("voce del collegamento");
        assert_eq!(v.livello, Livello::Attenzione);
        assert_eq!(v.titolo, "Collegamento con Claude Code non disponibile");
        assert_eq!(v.dettaglio, "Il canale è occupato da un altro programma.");
        assert_eq!(v.pulsanti, vec![Pulsante::new(PULSANTE_IMPOSTAZIONI, "Impostazioni")]);
    }

    /// Un «canale perso» in ritardo di un tubo già sostituito (o chiuso) non ferma quello nuovo.
    #[cfg(windows)]
    #[test]
    fn l_avviso_di_un_tubo_vecchio_non_ferma_quello_nuovo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        avvia_con(&p, config_di_prova());
        let vecchia = p.claude_generazione.get();
        avvia_con(&p, config_di_prova());
        let nuova = p.claude_generazione.get();
        assert!(nuova > vecchia);
        // L'avviso del vecchio arriva solo ora: ignorato, il nuovo resta aperto e nessuna voce.
        p.claude_canale_perso(vecchia);
        assert!(p.claude_ascolto.borrow().is_some(), "il tubo nuovo resta");
        assert!(!p.attese.borrow().contiene(ID_COLLEGAMENTO));
        // L'avviso del tubo in funzione vale: si ferma e compare la voce.
        p.claude_canale_perso(nuova);
        assert!(p.claude_ascolto.borrow().is_none());
        assert!(p.attese.borrow().contiene(ID_COLLEGAMENTO));
        // Un tubo riaperto dopo: l'avviso della «nuova» di prima non lo tocca.
        avvia_con(&p, config_di_prova());
        p.claude_canale_perso(nuova);
        assert!(p.claude_ascolto.borrow().is_some());
        // Chiuso a mano (spegni, scollega): un avviso in ritardo non riapre nulla né mette voci.
        let attuale = p.claude_generazione.get();
        spegni();
        p.togli_voce(ID_COLLEGAMENTO);
        p.claude_canale_perso(attuale);
        assert!(!p.attese.borrow().contiene(ID_COLLEGAMENTO), "tubo già chiuso: nessun avviso");
    }

    #[test]
    fn i_rifiuti_dell_ascoltatore_arrivano_alla_diagnosi() {
        let diagnosi = Arc::new(Diagnosi::new(true));
        let g = GestoreIsola::new(diagnosi.clone(), 1);
        g.rifiutata();
        g.rifiutata();
        assert_eq!(diagnosi.valore(Contatore::claude_rifiutate), 2);
        assert_eq!(diagnosi.valore(Contatore::claude_eventi), 0, "un rifiuto non è un evento");
    }

    #[test]
    fn senza_eventi_attivita_destra_e_vuota() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        // RC-36: la durata sta da sola a destra, senza il «·» davanti (ridisegno F4, Task 4: è il
        // cronometro, scritto solo con lo stato dell'attività).
        assert_eq!(pillola.get_stato(), crate::StatoPillolaUi::Attivita);
        assert_eq!(pillola.get_cronometro(), "0:00");
        // Ridisegno F4, Task 6: chi ha finito è un fatto (D3), senza il cronometro dell'attività;
        // guardato (le sessioni viste alla chiusura del pannello), il riposo.
        manda(&p, ev("a", TipoEvento::Stop));
        assert_eq!(pillola.get_stato(), crate::StatoPillolaUi::Fatto);
        assert_eq!(attivita(&pillola), ("progetto-a".into(), "ha finito".into(), String::new()));
        p.claude_pannello_chiuso();
        assert_eq!(attivita(&pillola), Default::default());
        assert_eq!(pillola.get_stato(), crate::StatoPillolaUi::Riposo);
    }

    #[test]
    fn sveglia_e_timer_solo_quando_servono() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        assert!(!p.sveglia_claude.running() && !p.timer_attivita.running(), "a riposo nessun timer");
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert!(p.sveglia_claude.running(), "una sessione scade fra 30 minuti");
        assert!(p.timer_attivita.running(), "lavora, la pillola si vede");
        // Ridisegno F4, Task 6: il nome è quello della sessione (la cartella, senza titolo).
        assert_eq!(attivita(&pillola), ("progetto-a".into(), "Pensa".into(), "0:00".into()));
        assert_eq!(pillola.get_nome_attivita(), "progetto-a, Pensa, meno di un minuto");
        // Pillola ritirata o nascosta: il timer si ferma.
        p.pillola_visibile(false);
        assert!(!p.timer_attivita.running());
        p.pillola_visibile(true);
        assert!(p.timer_attivita.running());
        // Smette di lavorare: il timer si ferma, l'attività lascia il posto al fatto (D3).
        manda(&p, ev("a", TipoEvento::Stop));
        assert!(!p.timer_attivita.running());
        assert_eq!(attivita(&pillola), ("progetto-a".into(), "ha finito".into(), String::new()));
        manda(&p, ev("a", TipoEvento::SessionEnd));
        assert!(!p.sveglia_claude.running(), "nessuna sessione: nessuna sveglia");
    }

    #[test]
    fn umore_dorme_ferma_il_timer_da_un_secondo() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert!(p.timer_attivita.running());
        assert_eq!(attivita(&pillola), ("progetto-a".into(), "Pensa".into(), "0:00".into()));
        // L'utente è inattivo da dieci minuti: la pillola dorme, niente timer né testo.
        p.inattivo(crate::umore::DORME_DOPO);
        assert!(p.pillola_dorme(), "umore dorme");
        assert!(!p.timer_attivita.running(), "dorme: il timer si ferma");
        assert_eq!(attivita(&pillola), Default::default());
        // Si risveglia: il timer riparte e il testo torna.
        p.inattivo(Duration::ZERO);
        assert!(!p.pillola_dorme());
        assert!(p.timer_attivita.running());
        assert_eq!(attivita(&pillola), ("progetto-a".into(), "Pensa".into(), "0:00".into()));
    }

    /// Ridisegno F4, Task 6: con un'attività di Claude e «Non disturbare» acceso la pillola torna a
    /// riposo (e il timer da un secondo si ferma); un permesso la apre lo stesso, bloccante.
    #[test]
    fn non_disturbare_ferma_l_attivita() {
        use crate::StatoPillolaUi;
        let (_s, p, pillola, _d) = ponte_di_prova();
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Attivita);
        assert!(p.timer_attivita.running());
        p.non_disturbare(true);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Riposo, "in Non disturbare l'attività non si mostra");
        assert_eq!(attivita(&pillola), Default::default());
        assert!(!p.timer_attivita.running(), "nessun cronometro da tenere al secondo");
        let _r = permesso(&p, 1, "a");
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Bloccante, "il permesso passa Non disturbare");
        assert_eq!(pillola.get_voce_id(), voce_di(1).as_str());
        // Spento: il permesso resta prima di tutto.
        p.non_disturbare(false);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Bloccante);
    }

    /// Ridisegno F4, Task 6: il clic sulla pillola apre il pannello sul modulo dell'elemento
    /// mostrato, per ognuno dei cinque `Mostra`: riposo → Panoramica; attività → Agenti; fatto →
    /// Agenti; attenzione → la pagina del suo modulo (Casa; spec §5.4, ruling del coordinatore);
    /// bloccante (permesso) → Agenti con la sua sessione (F2). Il fatto mostrato è guardato col
    /// pannello: la sfumatura parte quando il pannello si chiude e la pillola ricompare
    /// (revisione finale F4, I2).
    #[test]
    fn clic_sulla_pillola_apre_il_modulo_mostrato() {
        use crate::arbitro::Mostra;
        use crate::ponte::DallaPillola;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let mostra = |p: &Ponte| p.mostrato.borrow().as_ref().map(|v| v.mostra.clone());
        let dove = |p: &Ponte| p.apertura_dalla_pillola(pillola.get_attivita_visibile());
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }));
        assert_eq!(dove(&p), DallaPillola::Panoramica, "riposo");

        p.metti_voce(voce_di_prova("casa.info", Fonte::Casa, Livello::Informazione, false), false);
        p.metti_voce(voce_di_prova("casa.garage", Fonte::Casa, Livello::Attenzione, false), false);
        assert_eq!(mostra(&p), Some(Mostra::Attenzione { voce_id: "casa.garage".into() }));
        assert_eq!(dove(&p), DallaPillola::Vista("casa"), "attenzione: la pagina del suo modulo");
        p.togli_voce("casa.garage");
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: Some(Livello::Informazione) }));
        assert_eq!(dove(&p), DallaPillola::Vista("coda"), "riposo col puntino: la Coda (F1)");
        p.togli_voce("casa.info");

        let t = Instant::now();
        p.claude_evento(ev("a", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { .. })));
        assert_eq!(dove(&p), DallaPillola::Vista("agenti"), "attività");

        p.claude_evento(ev("a", TipoEvento::Stop), SEQUENZA.fetch_add(1, Ordering::Relaxed), t + Duration::from_secs(1));
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { visto_alle: None, .. })));
        assert!(!pillola.get_fatto_visto());
        assert_eq!(dove(&p), DallaPillola::Vista("agenti"), "fatto");
        // Il pannello si apre (dal clic) e la pillola sparisce: la sfumatura non parte ancora.
        let _pannello = con_pannello(&p);
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { visto_alle: None, .. })), "{:?}", mostra(&p));
        // Si chiude e la pillola ricompare: il fatto è visto da adesso, la luce sfuma.
        p.pannello_chiuso();
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { visto_alle: Some(_), .. })), "{:?}", mostra(&p));
        assert!(pillola.get_fatto_visto(), "visto: la luce passa al verde acqua e sfuma");

        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        manda(&p, ev("b", TipoEvento::UserPromptSubmit));
        let _r = permesso(&p, 1, "b");
        assert_eq!(mostra(&p), Some(Mostra::Bloccante { voce_id: voce_di(1), altri: 0 }));
        assert_eq!(dove(&p), DallaPillola::Permesso(voce_di(1)), "bloccante: Agenti con la sessione");
    }

    /// Ridisegno F4, Task 6: un fatto guardato sfuma per 2,8 s (la sveglia singola lo segue) e poi
    /// la pillola torna al riposo; un fatto nuovo riparte non visto (`fatto-visto` falso).
    #[test]
    fn fatto_visto_sfuma_e_torna_il_riposo() {
        use crate::arbitro::SFUMA_FATTO;
        use crate::StatoPillolaUi;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        p.claude_evento(ev("a", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        p.claude_evento(ev("a", TipoEvento::Stop), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        assert_eq!((pillola.get_stato(), pillola.get_fatto_visto()), (StatoPillolaUi::Fatto, false));
        p.segna_visti_i_fatti(t);
        p.aggiorna_umore_a(t);
        assert_eq!((pillola.get_stato(), pillola.get_fatto_visto()), (StatoPillolaUi::Fatto, true));
        assert!(p.sveglia.running(), "la sveglia della fine della sfumatura");
        p.aggiorna_umore_a(t + SFUMA_FATTO);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Riposo, "finita la sfumatura, il riposo");
        assert_eq!(attivita(&pillola), Default::default());
        // Un'altra sessione finisce: un fatto nuovo, non visto.
        let dopo = t + SFUMA_FATTO + Duration::from_secs(1);
        p.claude_evento(ev("b", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), dopo);
        p.claude_evento(ev("b", TipoEvento::Stop), SEQUENZA.fetch_add(1, Ordering::Relaxed), dopo);
        p.aggiorna_umore_a(dopo);
        assert_eq!((pillola.get_stato(), pillola.get_fatto_visto()), (StatoPillolaUi::Fatto, false));
    }

    /// Revisione finale F4, I2: col pannello aperto la pillola è nascosta, quindi la sfumatura di
    /// 2,8 s non parte all'apertura: guardato a lungo (più di 2,8 s), alla chiusura il fatto c'è
    /// ancora, visto, con la sveglia armata, e torna il riposo 2,8 s dopo la chiusura.
    #[test]
    fn fatto_sfuma_dalla_chiusura_del_pannello() {
        use crate::arbitro::{Mostra, SFUMA_FATTO};
        use crate::StatoPillolaUi;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let mostra = |p: &Ponte| p.mostrato.borrow().as_ref().map(|v| v.mostra.clone());
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        manda(&p, ev("a", TipoEvento::Stop));
        assert_eq!((pillola.get_stato(), pillola.get_fatto_visto()), (StatoPillolaUi::Fatto, false));
        let _pannello = con_pannello(&p);
        // Il pannello resta aperto più della sfumatura: il fatto non è ancora sfumato.
        p.aggiorna_umore_a(Instant::now() + SFUMA_FATTO + Duration::from_millis(200));
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { visto_alle: None, .. })), "{:?}", mostra(&p));
        p.pannello_chiuso();
        let Some(Mostra::Fatto { visto_alle: Some(chiuso), .. }) = mostra(&p) else {
            panic!("alla chiusura il fatto sfuma: {:?}", mostra(&p));
        };
        assert_eq!((pillola.get_stato(), pillola.get_fatto_visto()), (StatoPillolaUi::Fatto, true));
        assert!(p.sveglia.running(), "la sveglia della fine della sfumatura");
        p.aggiorna_umore_a(chiuso + SFUMA_FATTO - Duration::from_millis(1));
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Fatto, "sfuma ancora");
        p.aggiorna_umore_a(chiuso + SFUMA_FATTO);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Riposo, "finita la sfumatura, il riposo");
    }

    /// Ridisegno F4, Task 6 (revisione del Task 1): un fatto sostituito da un'attività più nuova
    /// dello stesso modulo non torna quando l'attività sparisce.
    #[test]
    fn fatto_sostituito_non_torna() {
        use crate::StatoPillolaUi;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        p.claude_evento(ev("a", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        p.claude_evento(ev("a", TipoEvento::Stop), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Fatto);
        let dopo = t + Duration::from_secs(5);
        p.claude_evento(ev("b", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), dopo);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Attivita, "l'attività nuova sostituisce il fatto (D3)");
        p.claude_evento(ev("b", TipoEvento::SessionEnd), SEQUENZA.fetch_add(1, Ordering::Relaxed), dopo);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Riposo, "il fatto sostituito non torna");
    }

    /// Revisione finale F4, I1: l'`idle_prompt` che Claude Code manda ~60 s dopo la fine sposta
    /// `Sessione::ultimo`; il fatto già sostituito da un'attività più nuova non deve tornare a
    /// rubare la pillola all'attività al primo evento dopo.
    #[test]
    fn fatto_sostituito_non_torna_dopo_idle_prompt() {
        use crate::StatoPillolaUi;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        let s = Duration::from_secs;
        let idle = EventoHook { notifica: Some("idle_prompt".into()), ..ev("a", TipoEvento::Notification) };
        p.claude_evento(ev("a", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        p.claude_evento(ev("a", TipoEvento::Stop), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        p.claude_evento(ev("b", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), t + s(10));
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Attivita, "l'attività nuova sostituisce il fatto (D3)");
        p.claude_evento(idle, SEQUENZA.fetch_add(1, Ordering::Relaxed), t + s(60));
        p.claude_evento(ev("b", TipoEvento::PreToolUse), SEQUENZA.fetch_add(1, Ordering::Relaxed), t + s(61));
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Attivita, "il fatto sostituito non torna dopo l'idle_prompt");
    }

    /// Revisione finale F4, I1: fra due fatti non visti la pillola mostra il più recente; l'`idle_prompt`
    /// del più vecchio non lo fa passare davanti.
    #[test]
    fn idle_prompt_non_cambia_l_ordine_dei_fatti() {
        use crate::arbitro::Mostra;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        let s = Duration::from_secs;
        let mostrato = |p: &Ponte| p.mostrato.borrow().as_ref().map(|v| v.mostra.clone());
        for (id, quando) in [("a", t), ("c", t + s(30))] {
            p.claude_evento(ev(id, TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), quando);
            p.claude_evento(ev(id, TipoEvento::Stop), SEQUENZA.fetch_add(1, Ordering::Relaxed), quando);
        }
        let c = Some(Mostra::Fatto { id: claude::id_sessione("c"), visto_alle: None });
        assert_eq!(mostrato(&p), c);
        let idle = EventoHook { notifica: Some("idle_prompt".into()), ..ev("a", TipoEvento::Notification) };
        p.claude_evento(idle, SEQUENZA.fetch_add(1, Ordering::Relaxed), t + s(60));
        p.aggiorna_umore();
        assert_eq!(mostrato(&p), c, "il fatto più recente resta davanti");
    }

    /// Revisione finale F4, I1 (e Minor T6 m4): un'attività nata e finita mentre la pillola dorme
    /// sostituisce lo stesso il fatto più vecchio; al risveglio quel fatto non torna.
    #[test]
    fn fatto_sostituito_anche_da_addormentata() {
        use crate::StatoPillolaUi;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        p.claude_evento(ev("a", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        p.claude_evento(ev("a", TipoEvento::Stop), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Fatto);
        p.inattivo(crate::umore::DORME_DOPO);
        assert!(p.pillola_dorme());
        let dopo = t + Duration::from_secs(5);
        p.claude_evento(ev("b", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), dopo);
        p.claude_evento(ev("b", TipoEvento::SessionEnd), SEQUENZA.fetch_add(1, Ordering::Relaxed), dopo);
        p.inattivo(Duration::ZERO);
        assert!(!p.pillola_dorme());
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Riposo, "il fatto sostituito da addormentata non torna");
    }

    /// Ridisegno F4, Task 6: il cronometro si scrive subito quando la pillola torna all'attività
    /// (dopo un'attenzione), non al giro dopo del timer; e il timer si ferma mentre la pillola è
    /// allargata.
    #[test]
    fn cronometro_subito_al_ritorno_all_attivita() {
        use crate::StatoPillolaUi;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        p.claude_evento(ev("a", TipoEvento::UserPromptSubmit), SEQUENZA.fetch_add(1, Ordering::Relaxed), t);
        p.metti_voce(voce_di_prova("casa.garage", Fonte::Casa, Livello::Attenzione, false), false);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Attenzione);
        assert!(!p.timer_attivita.running(), "allargata: niente cronometro al secondo");
        p.togli_voce("casa.garage");
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Attivita);
        assert!(!pillola.get_cronometro().is_empty(), "il cronometro c'è subito");
        assert!(p.timer_attivita.running());
    }

    /// Nome, resto e cronometro dell'attività sulla pillola (ridisegno F4, Task 4).
    fn attivita(p: &crate::Pillola) -> (String, String, String) {
        (p.get_testo_nome().into(), p.get_testo_resto().into(), p.get_cronometro().into())
    }

    #[test]
    fn occhi_colorati_dallo_stato_piu_urgente() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        assert_eq!(pillola.get_tinta_occhi(), LivelloUi::Nessuno);
        manda(&p, ev("a", TipoEvento::Stop));
        assert_eq!(pillola.get_tinta_occhi(), LivelloUi::Informazione);
        manda(&p, ev("b", TipoEvento::PermissionRequest));
        assert_eq!(pillola.get_tinta_occhi(), LivelloUi::Attenzione);
        manda(&p, ev("b", TipoEvento::SessionEnd));
        assert_eq!(pillola.get_tinta_occhi(), LivelloUi::Informazione);
        p.pannello_chiuso();
        assert_eq!(pillola.get_tinta_occhi(), LivelloUi::Nessuno, "il fatto visto non colora più");
    }

    // ─── Permessi (Task 5) ───────────────────────────────────────────────────

    use std::sync::mpsc::{Receiver, TryRecvError};

    fn chiede(sessione: &str, comando: &str) -> EventoHook {
        EventoHook {
            strumento: Some("PowerShell".into()),
            riassunto: Some(comando.into()),
            ..ev(sessione, TipoEvento::PermissionRequest)
        }
    }

    /// Un permesso della sessione `sessione`, come lo consegna il gestore: il ricevitore è quello
    /// che aspetta il tubo.
    fn permesso(p: &Ponte, id: u64, sessione: &str) -> Receiver<Decisione> {
        let (tx, rx) = channel();
        p.claude_permesso(id, chiede(sessione, "ls -la"), Some(tx), SEQUENZA.fetch_add(1, Ordering::Relaxed), Instant::now());
        rx
    }

    /// «Consenti» armato: è passato il tempo dall'ultimo cambio della voce mostrata.
    pub(crate) fn armato(p: &Ponte) {
        p.claude_armamento.borrow().dal.set(Instant::now());
    }

    /// Quando finisce l'armamento.
    pub(crate) fn armato_dal(p: &Ponte) -> Instant {
        p.claude_armamento.borrow().dal.get()
    }

    fn consenti(p: &Ponte, id: u64) {
        armato(p);
        p.azione(&voce_di(id), PULSANTE_CONSENTI);
    }

    /// Numeri d'ordine di arrivo per le prove: ogni permesso o evento di prova ne prende uno più alto.
    static SEQUENZA: AtomicU64 = AtomicU64::new(1);

    fn voce_di(id: u64) -> String {
        claude::id_voce_permesso(id)
    }

    fn ha_voce(p: &Ponte, id: &str) -> bool {
        p.attese.borrow().contiene(id)
    }

    fn ids_voci(p: &Ponte) -> Vec<String> {
        voci_claude(p).into_iter().map(|v| v.0).collect()
    }

    #[test]
    fn consenti_va_solo_a_chi_ha_chiesto() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx1 = permesso(&p, 1, "a");
        let rx2 = permesso(&p, 2, "b");
        assert!(ha_voce(&p, &voce_di(1)) && ha_voce(&p, &voce_di(2)));
        consenti(&p, 1);
        assert_eq!(rx1.try_recv(), Ok(Decisione::Consenti));
        assert_eq!(rx2.try_recv(), Err(TryRecvError::Empty), "l'altra sessione non riceve nulla");
        assert!(!ha_voce(&p, &voce_di(1)), "la voce decisa sparisce");
        assert!(ha_voce(&p, &voce_di(2)));
        // Nega sul secondo: solo il secondo.
        p.azione(&voce_di(2), PULSANTE_NEGA);
        assert_eq!(rx2.try_recv(), Ok(Decisione::Nega));
        assert_eq!(rx1.try_recv(), Err(TryRecvError::Disconnected), "il primo non riceve altro");
        assert!(p.claude_permessi.borrow().is_empty());
    }

    #[test]
    fn clic_tardivo_o_estraneo_non_fa_nulla() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx = permesso(&p, 1, "a");
        // Un pulsante che non decide, un id che non c'è, una voce che non è un permesso.
        p.azione(&voce_di(1), "altro");
        p.azione(&voce_di(99), PULSANTE_CONSENTI);
        p.azione("claude.permesso.x", PULSANTE_CONSENTI);
        p.azione("claude.0123.aspetta", PULSANTE_CONSENTI);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert!(ha_voce(&p, &voce_di(1)));
        // Decisa una volta, un secondo clic (voce già tolta, mittente caduto) è un no-op.
        p.azione(&voce_di(1), PULSANTE_NEGA);
        assert_eq!(rx.try_recv(), Ok(Decisione::Nega));
        drop(rx); // ora il ricevitore non c'è più: l'invio fallirebbe
        consenti(&p, 1);
        // Ricevitore caduto con la voce ancora lì (il tubo ha chiuso): l'invio che fallisce si ignora.
        let rx = permesso(&p, 2, "a");
        drop(rx);
        consenti(&p, 2);
        assert!(!ha_voce(&p, &voce_di(2)));
    }

    #[test]
    fn nessun_consenso_senza_gesto() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx = permesso(&p, 1, "a");
        p.claude_permesso_finito(1); // abbandonato(id)
        assert!(!ha_voce(&p, &voce_di(1)), "voce tolta");
        match rx.try_recv() {
            Ok(d) => panic!("nessun gesto, ma è arrivato {d:?}"),
            Err(e) => assert_eq!(e, TryRecvError::Disconnected),
        }
        // Un permesso aperto che vede tanti altri eventi non decide mai da solo.
        let rx = permesso(&p, 2, "a");
        manda(&p, ev("a", TipoEvento::Notification));
        manda(&p, EventoHook { notifica: Some("permission_prompt".into()), ..ev("a", TipoEvento::Notification) });
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn permesso_sparisce_se_la_sessione_va_avanti() {
        for chiude in [
            TipoEvento::Stop,
            TipoEvento::UserPromptSubmit,
            TipoEvento::PreToolUse,
            TipoEvento::StopFailure,
            TipoEvento::SessionEnd,
        ] {
            let (_s, p, _pillola, _d) = ponte_di_prova();
            let rx = permesso(&p, 1, "a");
            let altro = permesso(&p, 2, "b");
            // Un evento di un'altra sessione non tocca il permesso.
            manda(&p, ev("b", chiude));
            assert!(ha_voce(&p, &voce_di(1)), "{chiude:?} di un'altra sessione");
            assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
            assert_eq!(altro.try_recv(), Ok(Decisione::Nessuna), "{chiude:?} chiude il suo");
            assert!(!ha_voce(&p, &voce_di(2)));
            // Un evento della stessa sessione: Nessuna e voce tolta.
            manda(&p, ev("a", chiude));
            assert_eq!(rx.try_recv(), Ok(Decisione::Nessuna), "{chiude:?}");
            assert!(!ha_voce(&p, &voce_di(1)), "{chiude:?}");
            assert!(p.claude_permessi.borrow().is_empty());
        }
    }

    #[test]
    fn la_notifica_non_chiude_il_permesso() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx = permesso(&p, 1, "a");
        // Claude manda una `permission_prompt` ~6 s dopo, col permesso ancora aperto.
        manda(&p, EventoHook { notifica: Some("permission_prompt".into()), ..ev("a", TipoEvento::Notification) });
        assert!(ha_voce(&p, &voce_di(1)), "la voce resta");
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert!(p.claude_permessi.borrow().contains_key(&1));
    }

    #[test]
    fn con_un_permesso_la_sessione_non_dice_ti_aspetta() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _rx = permesso(&p, 1, "a");
        assert_eq!(ids_voci(&p), [voce_di(1)], "solo la voce del permesso");
        // Chiuso dalla decisione, la sessione lavora: nessuna voce (vedi `dopo_la_decisione_la_sessione_lavora`).
        p.azione(&voce_di(1), PULSANTE_NEGA);
        assert!(voci_claude(&p).is_empty());
        // Chiuso da un evento che porta a «fatto»: la voce del permesso va, resta il «fatto».
        let _rx = permesso(&p, 2, "a");
        assert_eq!(ids_voci(&p), [voce_di(2)]);
        manda(&p, ev("a", TipoEvento::Stop));
        assert_eq!(voci_claude(&p).iter().map(|v| v.2.as_str()).collect::<Vec<_>>(), ["Claude ha finito · progetto-a"]);
        // Abbandonato: torna «ti aspetta».
        let _rx = permesso(&p, 3, "b");
        p.claude_permesso_finito(3);
        assert!(voci_claude(&p).iter().any(|v| v.2 == "Claude ti aspetta · progetto-a" && v.0.ends_with(".aspetta")));
        assert!(!ha_voce(&p, &voce_di(3)));
    }

    #[test]
    fn permesso_di_sessione_chiusa() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        manda(&p, ev("a", TipoEvento::SessionEnd));
        assert!(p.claude_sessioni.borrow().elenco().is_empty());
        let rx = permesso(&p, 1, "a");
        let s = p.claude_sessioni.borrow();
        assert_eq!(s.elenco().len(), 1, "la sessione rinasce");
        assert_eq!(s.elenco()[0].stato, claude_hook::sessioni::Stato::TiAspetta);
        drop(s);
        assert!(ha_voce(&p, &voce_di(1)), "voce presente");
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        consenti(&p, 1);
        assert_eq!(rx.try_recv(), Ok(Decisione::Consenti));
    }

    #[test]
    fn al_massimo_sedici_permessi_in_attesa() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ricevitori: Vec<_> = (1..=16).map(|i| permesso(&p, i, &format!("s{i}"))).collect();
        assert_eq!(p.claude_permessi.borrow().len(), 16);
        // Il diciassettesimo: nessun canale (cade subito), nessuna voce di permesso, resta «ti aspetta».
        let rx = permesso(&p, 17, "s17");
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
        assert!(!ha_voce(&p, &voce_di(17)));
        assert_eq!(p.claude_permessi.borrow().len(), 16);
        assert!(voci_claude(&p).iter().any(|v| v.0.ends_with(".aspetta") && v.2 == "Claude ti aspetta · progetto-a"));
        // Liberato un posto, il successivo entra.
        p.azione(&voce_di(1), PULSANTE_NEGA);
        let _rx = permesso(&p, 18, "s18");
        assert!(ha_voce(&p, &voce_di(18)));
        assert!(ricevitori[1].try_recv().is_err());
    }

    #[test]
    fn dopo_la_decisione_la_sessione_lavora() {
        use claude_hook::sessioni::Stato;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        for (pulsante, atteso) in [(PULSANTE_CONSENTI, Decisione::Consenti), (PULSANTE_NEGA, Decisione::Nega)] {
            let rx = permesso(&p, 1, "a");
            armato(&p);
            p.azione(&voce_di(1), pulsante);
            assert_eq!(rx.try_recv(), Ok(atteso));
            let s = p.claude_sessioni.borrow();
            let x = s.elenco()[0];
            assert_eq!((x.stato, x.strumento.as_deref()), (Stato::Lavora, Some("PowerShell")));
            assert!(x.lavora_da.is_some());
            drop(s);
            assert!(voci_claude(&p).is_empty(), "niente «ti aspetta» dopo la risposta");
        }
        // Abbandonato o chiuso senza decisione: il terminale aspetta ancora, resta «ti aspetta».
        let _rx = permesso(&p, 2, "b");
        p.claude_permesso_finito(2);
        assert_eq!(p.claude_sessioni.borrow().elenco().iter().find(|x| x.id == "b").unwrap().stato, Stato::TiAspetta);
        assert!(voci_claude(&p).iter().any(|v| v.0.ends_with(".aspetta")));
    }

    #[test]
    fn consenti_subito_dopo_un_cambio_si_ignora() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        let rx = permesso(&p, 1, "a");
        let dal = p.claude_armamento.borrow().dal.get();
        assert!(dal > t, "la voce nuova arma il ritardo");
        // Dentro i 600 ms: ignorato, la voce e il canale restano; Nega invece passa sempre.
        p.claude_decidi(1, Decisione::Consenti, dal - Duration::from_millis(1));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert!(ha_voce(&p, &voce_di(1)));
        // Dopo: accettato.
        p.claude_decidi(1, Decisione::Consenti, dal);
        assert_eq!(rx.try_recv(), Ok(Decisione::Consenti));
        // Nega non aspetta nessun ritardo.
        let rx2 = permesso(&p, 2, "b");
        p.claude_decidi(2, Decisione::Nega, Instant::now());
        assert_eq!(rx2.try_recv(), Ok(Decisione::Nega));
        // La voce mostrata cambia (la prima risolta, appare la seconda): il ritardo riparte.
        let _a = permesso(&p, 3, "c");
        let _b = permesso(&p, 4, "d");
        armato(&p);
        let prima = p.claude_armamento.borrow().dal.get();
        p.claude_decidi(3, Decisione::Nega, Instant::now());
        assert!(p.claude_armamento.borrow().dal.get() > prima, "ora la pillola mostra l'altra: ritardo di nuovo");
        assert_eq!(p.claude_permessi.borrow().len(), 1);
    }

    #[test]
    fn clic_della_pillola_su_voce_cambiata_non_vale() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        let rx1 = permesso(&p, 1, "a");
        let rx2 = permesso(&p, 2, "b");
        armato(&p);
        // La pillola mostra la 1: un clic reso per la 2 (o per altro) non decide nulla.
        assert_eq!(pillola.get_voce_id(), voce_di(1));
        p.azione_pillola(&voce_di(2), PULSANTE_NEGA);
        p.azione_pillola("altro", PULSANTE_NEGA);
        assert_eq!((rx1.try_recv(), rx2.try_recv()), (Err(TryRecvError::Empty), Err(TryRecvError::Empty)));
        // Un clic reso per la voce mostrata vale; dopo, la pillola mostra la 2 e un clic vecchio
        // (reso per la 1) non la tocca.
        p.azione_pillola(&voce_di(1), PULSANTE_NEGA);
        assert_eq!(rx1.try_recv(), Ok(Decisione::Nega));
        assert_eq!(pillola.get_voce_id(), voce_di(2));
        armato(&p);
        p.azione_pillola(&voce_di(1), PULSANTE_CONSENTI);
        assert_eq!(rx2.try_recv(), Err(TryRecvError::Empty));
    }

    /// Ridisegno F4, Task 5 (Review Focus 4): la pillola segue la guardia dei 600 ms come il
    /// pannello. Il permesso che compare sposta la guardia e la pillola conta un armamento (lo
    /// mostra inerte); un clic dalla pillola dentro i 600 ms non decide, nemmeno «Nega»; dopo sì.
    #[test]
    fn pillola_ignora_i_clic_nei_600_ms() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        let prima = pillola.get_armamenti();
        let rx = permesso(&p, 1, "a");
        assert!(pillola.get_armamenti() > prima, "la comparsa conta un armamento sulla pillola");
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "guardia spostata");
        assert_eq!(pillola.get_voce_id(), voce_di(1));
        p.azione_pillola(&voce_di(1), PULSANTE_NEGA);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty), "dentro i 600 ms «Nega» dalla pillola non vale");
        assert!(ha_voce(&p, &voce_di(1)));
        armato(&p);
        p.azione_pillola(&voce_di(1), PULSANTE_NEGA);
        assert_eq!(rx.try_recv(), Ok(Decisione::Nega), "passati i 600 ms vale");
    }

    #[cfg(windows)]
    #[test]
    fn riavviando_il_tubo_i_permessi_vecchi_si_chiudono() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.casa.aggiorna_config(|c| c.claude.collegato = true);
        let rx = permesso(&p, 1, "a");
        assert!(ha_voce(&p, &voce_di(1)));
        avvia_con(&p, config_di_prova());
        assert_eq!(rx.try_recv(), Ok(Decisione::Nessuna), "il vecchio permesso è chiuso");
        assert!(!ha_voce(&p, &voce_di(1)) && p.claude_permessi.borrow().is_empty());
        // Un id già in elenco non si sovrascrive: il nuovo arrivo ripiega sul terminale.
        let _vivo = permesso(&p, 5, "b");
        let doppio = permesso(&p, 5, "c");
        assert_eq!(doppio.try_recv(), Err(TryRecvError::Disconnected));
        assert_eq!(p.claude_permessi.borrow().get(&5).map(|x| x.sessione.as_str()), Some("b"));
        // I numeri nuovi non tornano indietro.
        let a = PROSSIMO_PERMESSO.fetch_add(1, Ordering::Relaxed);
        let b = PROSSIMO_PERMESSO.fetch_add(1, Ordering::Relaxed);
        assert!(b > a);
        spegni();
    }

    /// Ridisegno F1, Task 7: aprire la Coda con un permesso in attesa è una superficie che compare:
    /// «Consenti» si arma di nuovo fra `ARMAMENTO_CONSENTI`. Restare nella Coda non riarma; uscirne
    /// e rientrare sì.
    #[test]
    fn coda_riarma_consenti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx = permesso(&p, 1, "a");
        armato(&p);
        let prima = Instant::now();
        p.vista_coda(true);
        let dal = p.claude_armamento.borrow().dal.get();
        assert!(dal >= prima + ARMAMENTO_CONSENTI && dal <= Instant::now() + ARMAMENTO_CONSENTI, "armamento spostato");
        p.claude_decidi(1, Decisione::Consenti, dal - Duration::from_millis(1));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty), "Consenti subito è ignorato");
        // Già nella Coda: un secondo avviso della stessa vista non sposta nulla.
        armato(&p);
        p.vista_coda(true);
        assert!(p.claude_armamento.borrow().dal.get() <= Instant::now(), "nessun riarmo restando nella Coda");
        p.vista_coda(false);
        p.vista_coda(true);
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "rientrando si riarma");
    }

    /// Un pannello vero col ponte di prova, agganciato come in `pannello.rs` (senza il
    /// campionatore del PC), con un permesso in attesa e «Consenti» armato.
    fn pannello_col_permesso(p: &Rc<Ponte>) -> (crate::Pannello, Receiver<Decisione>) {
        use slint::ComponentHandle;
        let pannello = crate::Pannello::new().unwrap();
        crate::pannello::collega_fuoco(&pannello);
        pannello.set_aperto(true);
        pannello.show().unwrap();
        p.riempi(&pannello);
        p.pannello_aperto(&pannello);
        let (ponte, debole) = (p.clone(), pannello.as_weak());
        pannello.on_vista_cambiata(move || {
            if let Some(x) = debole.upgrade() {
                ponte.vista_cambiata(&x);
            }
        });
        let rx = permesso(p, 1, "a");
        slint::platform::update_timers_and_animations();
        (pannello, rx)
    }

    /// Ridisegno F1, Task 8: la voce che ti aspetta compare nella Panoramica (anche tornandoci
    /// da un'altra vista): «Consenti» si riarma.
    #[test]
    fn la_voce_che_compare_nella_panoramica_riarma() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (pannello, _rx) = pannello_col_permesso(&p);
        assert!(pannello.get_voce_mostrata(), "la voce ti aspetta al posto dell'orologio");
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "comparsa: riarmato");
        pannello.set_vista("pc".into());
        slint::platform::update_timers_and_animations();
        armato(&p);
        pannello.set_vista("panoramica".into());
        slint::platform::update_timers_and_animations();
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "tornando nella Panoramica si riarma");
        p.pannello_chiuso();
    }

    /// Ridisegno F1, Task 8: un pulsante della voce che ti aspetta premuto nei 600 ms dopo un
    /// cambio della voce mostrata si ignora, anche «Nega» (il secondo clic di un doppio clic non
    /// nega la voce che ha preso il posto della prima); dopo, «Nega» nega.
    #[test]
    fn azione_voce_ignorata_appena_dopo_il_cambio() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx_a = permesso(&p, 1, "a");
        let id = voce_di(1);
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "la voce nuova arma");
        p.azione_voce(&id, PULSANTE_NEGA, Instant::now());
        assert_eq!(rx_a.try_recv(), Err(TryRecvError::Empty), "«Nega» subito dopo il cambio è ignorato");
        assert!(p.attese.borrow().contiene(&id));
        armato(&p);
        p.azione_voce(&id, PULSANTE_NEGA, Instant::now());
        assert_eq!(rx_a.try_recv(), Ok(Decisione::Nega), "passato il tempo «Nega» nega");
    }

    /// m1 della revisione finale di F5: la catena velo → HIRIS → «Torna alla Panoramica» → «Nega»:
    /// nei 600 ms dall'apertura dal velo «Nega» non risponde; dopo sì (la guardia M3 resta).
    #[test]
    fn azione_voce_ignorata_dopo_l_apertura_dal_velo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx_a = permesso(&p, 1, "a");
        let id = voce_di(1);
        armato(&p);
        let adesso = Instant::now();
        p.velo_dal.set(Some(adesso + Duration::from_millis(600)));
        p.azione_voce(&id, PULSANTE_NEGA, adesso);
        assert_eq!(rx_a.try_recv(), Err(TryRecvError::Empty), "dentro la guardia dal velo «Nega» è ignorato");
        p.azione_voce(&id, PULSANTE_NEGA, adesso + Duration::from_millis(700));
        assert_eq!(rx_a.try_recv(), Ok(Decisione::Nega), "passata la guardia «Nega» nega");
    }

    /// Fix 1 del Task 7 (M2 della revisione): entrare nella Coda dal pannello vero passa da
    /// `vista-cambiata` a `vista_coda` e riarma «Consenti». (Dal Task 8 la riga «In attesa» non
    /// c'è più: si entra cambiando vista.)
    #[test]
    fn entrare_nella_coda_dal_pannello_riarma() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (pannello, _rx) = pannello_col_permesso(&p);
        armato(&p);
        assert!(p.claude_armamento.borrow().dal.get() <= Instant::now(), "armato prima di entrare");
        pannello.set_vista("coda".into());
        slint::platform::update_timers_and_animations();
        assert_eq!(pannello.get_vista(), "coda");
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "entrando nella Coda «Consenti» si riarma");
        p.pannello_chiuso();
    }

    /// Fix 2 del Task 7 (N1): dentro la Coda già armata, aprire un permesso (dove «Consenti»
    /// compare) riarma: un «Consenti» premuto subito dopo l'apertura è ignorato e il canale resta.
    #[test]
    fn aprire_il_permesso_nella_coda_riarma() {
        use i_slint_backend_testing::ElementHandle;
        use slint::ComponentHandle;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = crate::Pannello::new().unwrap();
        pannello.set_aperto(true);
        pannello.show().unwrap();
        p.riempi(&pannello);
        p.pannello_aperto(&pannello);
        let rx = permesso(&p, 1, "a");
        pannello.set_vista("coda".into());
        slint::platform::update_timers_and_animations();
        // Le righe della Coda le scrive il ponte quando la vista cambia (qui nessuno lo collega).
        p.vista_cambiata(&pannello);
        // Nella Coda da più di 600 ms.
        armato(&p);
        let apri = ElementHandle::find_by_accessible_label(&pannello, "Apri").next().expect("«Apri» del permesso");
        apri.invoke_accessible_default_action();
        let _ = ElementHandle::find_by_element_id(&pannello, "VoceAperta::titolo").count();
        slint::platform::update_timers_and_animations();
        let _ = ElementHandle::find_by_element_id(&pannello, "VoceAperta::titolo").count();
        slint::platform::update_timers_and_animations();
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "«Consenti» comparso: riarmato");
        // Il clic su «Consenti» subito dopo non concede.
        let consenti = ElementHandle::find_by_accessible_label(&pannello, "Consenti").next().expect("«Consenti» (testo corto)");
        consenti.invoke_accessible_default_action();
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty), "consenso entro 600 ms ignorato");
        assert!(ha_voce(&p, &voce_di(1)), "il permesso resta");
        p.pannello_chiuso();
    }

    /// Ridisegno F5, Task 5 (revisione I1): dalla pillola il permesso che si apre nella Coda è
    /// quello scelto, anche con le intestazioni di livello davanti (con «Tutte» l'indice della voce
    /// e quello della riga non coincidono più). Col ponte vero: due permessi in cima, un'attenzione
    /// e un'informazione sotto; `apri-coda-su` per ciascuno, poi «Nega» sul permesso aperto: lo
    /// riceve solo chi era stato scelto.
    #[test]
    fn dalla_pillola_il_permesso_giusto_con_le_intestazioni() {
        use i_slint_backend_testing::ElementHandle;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (pannello, rx1) = pannello_col_permesso(&p);
        let rx2 = permesso(&p, 2, "b");
        p.metti_voce(voce_di_prova("casa.info", Fonte::Casa, Livello::Informazione, false), false);
        p.metti_voce(voce_di_prova("casa.att", Fonte::Casa, Livello::Attenzione, false), false);
        let posto = |id: u64| p.attese.borrow().ordinate().iter().position(|v| v.id == voce_di(id)).unwrap() as i32;
        let nega_aperto = |pannello: &crate::Pannello| {
            slint::platform::update_timers_and_animations();
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(700));
            slint::platform::update_timers_and_animations();
            armato(&p);
            let nega = ElementHandle::find_by_element_id(pannello, "Permesso::nega").next().expect("il permesso aperto");
            nega.invoke_accessible_default_action();
        };
        // Il più recente (2) sta in cima alle voci; con l'intestazione la sua riga è la 1.
        assert_eq!(posto(2), 0);
        pannello.invoke_apri_coda_su(posto(2));
        nega_aperto(&pannello);
        assert_eq!(rx2.try_recv(), Ok(Decisione::Nega), "aperto il 2: «Nega» va al 2");
        assert_eq!(rx1.try_recv(), Err(TryRecvError::Empty), "l'altro non riceve nulla");
        // Poi il primo: ora è il primo delle voci, ma sotto l'intestazione.
        pannello.invoke_apri_coda_su(posto(1));
        nega_aperto(&pannello);
        assert_eq!(rx1.try_recv(), Ok(Decisione::Nega), "aperto l'1: «Nega» va all'1");
        p.pannello_chiuso();
    }

    /// Fix 1 del Task 7 (I1): la Coda mostra tutti i «Consenti». Tolto il permesso di mezzo, quello
    /// più vecchio sale al suo posto (sotto il puntatore): si arma di nuovo, anche se la prima voce
    /// e il bloccante più vecchio non cambiano. Toglierne uno senza spostare gli altri no.
    #[test]
    fn tolgo_il_permesso_di_mezzo_riarma() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _r1 = permesso(&p, 1, "a");
        let _r2 = permesso(&p, 2, "b");
        let _r3 = permesso(&p, 3, "c");
        armato(&p);
        p.togli_voce(&voce_di(2));
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "il permesso salito si arma di nuovo");
        // Una voce che non è un permesso, sotto i permessi, va e viene: nessuno si sposta, nessun riarmo.
        p.metti_voce(voce_di_prova("casa.info", Fonte::Casa, Livello::Informazione, false), false);
        armato(&p);
        p.togli_voce("casa.info");
        assert!(p.claude_armamento.borrow().dal.get() <= Instant::now(), "nessun permesso si è spostato");
    }

    #[test]
    fn il_pannello_o_la_pillola_che_compaiono_armano_di_nuovo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx = permesso(&p, 1, "a");
        armato(&p);
        // Il pannello si apre con un permesso in attesa: Consenti subito è ignorato, dopo vale.
        let pannello = crate::Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        let dal = p.claude_armamento.borrow().dal.get();
        assert!(dal > Instant::now() - Duration::from_millis(1) && dal <= Instant::now() + ARMAMENTO_CONSENTI);
        p.claude_decidi(1, Decisione::Consenti, dal - Duration::from_millis(1));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        // Il pannello si chiude e la pillola ricompare: di nuovo il ritardo.
        armato(&p);
        p.pannello_chiuso();
        let dal = p.claude_armamento.borrow().dal.get();
        assert!(dal > Instant::now(), "il ritardo è ripartito");
        p.claude_decidi(1, Decisione::Consenti, dal - Duration::from_millis(1));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        p.claude_decidi(1, Decisione::Consenti, dal);
        assert_eq!(rx.try_recv(), Ok(Decisione::Consenti));
        // Senza permessi in attesa non si arma nulla.
        armato(&p);
        let prima = p.claude_armamento.borrow().dal.get();
        p.ridisegna_pillola();
        assert_eq!(p.claude_armamento.borrow().dal.get(), prima);
    }

    /// Ridisegno F2, Task 4 (pre-flight C5): `Pannello.armamenti` cresce di uno **ogni volta
    /// che** `dal` si sposta a pannello aperto, perché è lì che la guardia di `azione_voce` ignora anche
    /// «Nega» e il pannello deve dirlo. Con un permesso in attesa la superficie che compare e il
    /// permesso che cambia posto contano uno ciascuno; senza permessi la superficie che compare
    /// non conta, il primo bloccante che cambia sì; nulla che non sposti `dal`; nulla a pannello
    /// chiuso. Due spostamenti di fila (consenti-compare più `claude_riarma`, nota del Task 1)
    /// contano due: l'aspetto riparte dall'ultimo, come `dal`.
    #[test]
    fn armamenti_contano_ogni_riarmo() {
        // `Inerzia` (ui/componenti.slint) dura 600 ms: i due tempi vanno cambiati insieme.
        assert_eq!(ARMAMENTO_CONSENTI, Duration::from_millis(600));
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = crate::Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        let prima = pannello.get_armamenti();
        // Senza permessi: la superficie che compare non sposta `dal`, nessun conteggio.
        p.claude_superficie_compare(Instant::now());
        assert_eq!(pannello.get_armamenti(), prima, "senza permessi nessun cambio");
        // Il primo bloccante (non un permesso) cambia: `dal` si sposta, «Nega» è ignorato: +1.
        armato(&p);
        p.metti_voce(voce_di_prova("casa.blocco", Fonte::Casa, Livello::Bloccante, false), false);
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now());
        assert_eq!(pannello.get_armamenti(), prima + 1, "il bloccante nuovo arma");
        p.togli_voce("casa.blocco");
        // Tre permessi; poi la superficie che compare: +1.
        let _r1 = permesso(&p, 1, "a");
        let _r2 = permesso(&p, 2, "b");
        let _r3 = permesso(&p, 3, "c");
        armato(&p);
        let n = pannello.get_armamenti();
        p.claude_superficie_compare(Instant::now());
        assert_eq!(pannello.get_armamenti(), n + 1, "la superficie che compare arma");
        // Il permesso di mezzo tolto: quello sotto sale, `claude_riarma` sposta `dal`: +1.
        armato(&p);
        p.togli_voce(&voce_di(2));
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now());
        assert_eq!(pannello.get_armamenti(), n + 2, "il permesso spostato arma");
        // Una voce che non sposta nessun permesso né la prima: `dal` fermo, nessun conteggio.
        armato(&p);
        p.metti_voce(voce_di_prova("casa.info", Fonte::Casa, Livello::Informazione, false), false);
        p.togli_voce("casa.info");
        assert!(p.claude_armamento.borrow().dal.get() <= Instant::now());
        assert_eq!(pannello.get_armamenti(), n + 2, "dal fermo: nessun conteggio");
        // Due spostamenti di fila contano due.
        p.claude_superficie_compare(Instant::now());
        p.claude_superficie_compare(Instant::now());
        assert_eq!(pannello.get_armamenti(), n + 4);
        // A pannello chiuso `dal` si sposta ancora (la pillola), ma nessuno scrive sul pannello.
        p.pannello_chiuso();
        let chiuso = pannello.get_armamenti();
        p.claude_superficie_compare(Instant::now());
        p.togli_voce(&voce_di(1));
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now());
        assert_eq!(pannello.get_armamenti(), chiuso, "nessuna scrittura a pannello chiuso");
    }

    /// Revisione del Task 4, m1 (fatto nel Task 7): `dal` spostato a pannello chiuso (il primo
    /// bloccante, non un permesso, è cambiato) e il pannello che si apre prima della fine: senza
    /// permessi la superficie che compare non riarma, ma la guardia ignora ancora i pulsanti della
    /// voce, quindi il pannello conta un armamento e li mostra inerti. Con `dal` già passato no.
    #[test]
    fn pannello_che_si_apre_durante_la_guardia_conta_un_armamento() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.pannello_chiuso();
        armato(&p);
        p.metti_voce(voce_di_prova("casa.blocco", Fonte::Casa, Livello::Bloccante, false), false);
        assert!(p.claude_armamento.borrow().dal.get() > Instant::now(), "dal spostato a pannello chiuso");
        let pannello = crate::Pannello::new().unwrap();
        let prima = pannello.get_armamenti();
        p.pannello_aperto(&pannello);
        assert_eq!(pannello.get_armamenti(), prima + 1, "la guardia è ancora in corso: inerti");
        p.pannello_chiuso();
        // `dal` passato: nessun conteggio.
        armato(&p);
        let pannello = crate::Pannello::new().unwrap();
        let prima = pannello.get_armamenti();
        p.pannello_aperto(&pannello);
        assert_eq!(pannello.get_armamenti(), prima, "nessuna guardia in corso");
        // Con un permesso la superficie che compare conta già uno: non due.
        p.pannello_chiuso();
        let _r = permesso(&p, 1, "a");
        let pannello = crate::Pannello::new().unwrap();
        let prima = pannello.get_armamenti();
        p.pannello_aperto(&pannello);
        assert_eq!(pannello.get_armamenti(), prima + 1, "un solo armamento");
    }

    #[test]
    fn invio_non_riuscito_non_e_una_decisione() {
        use claude_hook::sessioni::Stato;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let rx = permesso(&p, 1, "a");
        drop(rx); // il tubo ha rinunciato
        consenti(&p, 1);
        assert!(!ha_voce(&p, &voce_di(1)), "la voce se ne va");
        assert_eq!(p.claude_sessioni.borrow().elenco()[0].stato, Stato::TiAspetta, "il terminale aspetta ancora");
        assert!(voci_claude(&p).iter().any(|v| v.0.ends_with(".aspetta")));
    }

    #[test]
    fn la_chiusura_vale_solo_per_i_permessi_arrivati_prima() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        // La PreToolUse è partita prima della richiesta (sequenza più bassa) ma l'interfaccia
        // la vede dopo: il permesso resta.
        let prima = SEQUENZA.fetch_add(2, Ordering::Relaxed);
        let (tx, rx) = channel();
        p.claude_permesso(1, chiede("a", "ls"), Some(tx), prima + 1, Instant::now());
        p.claude_evento(ev("a", TipoEvento::PreToolUse), prima, Instant::now());
        assert!(ha_voce(&p, &voce_di(1)), "una PreToolUse più vecchia non chiude");
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        // Una più nuova sì.
        p.claude_evento(ev("a", TipoEvento::PreToolUse), prima + 2, Instant::now());
        assert_eq!(rx.try_recv(), Ok(Decisione::Nessuna));
        assert!(!ha_voce(&p, &voce_di(1)));
    }

    #[test]
    fn la_pillola_chiama_per_il_piu_vecchio_e_dice_piu_n() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        let _a = permesso(&p, 1, "a");
        assert_eq!(pillola.get_altri(), "");
        let _b = permesso(&p, 2, "b");
        let _c = permesso(&p, 3, "c");
        assert_eq!(pillola.get_altri(), " +2");
        assert_eq!(pillola.get_messaggio(), "Claude chiede: Comando ls -la");
        p.azione(&voce_di(1), PULSANTE_NEGA);
        assert_eq!(pillola.get_altri(), " +1");
        p.azione(&voce_di(2), PULSANTE_NEGA);
        assert_eq!(pillola.get_altri(), "");
    }

    #[test]
    fn le_scadenze_tolgono_sessioni_e_voci() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::Stop));
        assert_eq!(voci_claude(&p).len(), 1);
        p.claude_scadute(Instant::now() + Duration::from_secs(31 * 60));
        assert!(voci_claude(&p).is_empty());
        assert!(p.claude_sessioni.borrow().elenco().is_empty());
    }

    fn barra(sessione: &str, cinque: Option<(f32, i64)>, sette: Option<(f32, i64)>) -> DatiBarra {
        let l = |x: Option<(f32, i64)>| x.map(|(percentuale, azzera_alle)| Limite { percentuale, azzera_alle });
        DatiBarra { sessione: sessione.into(), modello: Some("Opus 5.5".into()), contesto: Some(40.0), cinque_ore: l(cinque), sette_giorni: l(sette), titolo: None }
    }

    /// La barra di una sessione col suo titolo (`session_name`).
    fn barra_titolata(sessione: &str, titolo: Option<&str>) -> DatiBarra {
        DatiBarra { titolo: titolo.map(str::to_owned), ..barra(sessione, None, None) }
    }

    /// Due sessioni nella stessa cartella: il titolo dalla barra arriva alla vista Claude, alle
    /// voci «In attesa» e al nome della pillola; un titolo assente non cancella il precedente, e la
    /// barra non crea sessioni.
    #[test]
    fn il_titolo_della_barra_arriva_a_vista_voci_e_pillola() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let c_e_voce = |p: &Ponte, titolo: &str| voci_claude(p).iter().any(|(_, _, t)| t == titolo);
        // Una barra per una sessione sconosciuta non la crea.
        p.claude_barra(barra_titolata("x", Some("Fantasma")));
        assert!(p.claude_sessioni.borrow().elenco().is_empty());
        manda(&p, EventoHook { cartella: "bin".into(), ..ev("a", TipoEvento::UserPromptSubmit) });
        manda(&p, EventoHook { cartella: "bin".into(), ..ev("b", TipoEvento::PermissionRequest) });
        p.vista_claude(true);
        // Il nome della riga (il titolo della scheda, altrimenti la cartella) e il sotto (la
        // cartella, solo con un titolo).
        let titoli = |pannello: &crate::Pannello| -> Vec<(String, String)> {
            let righe = pannello.get_elenco_righe();
            (0..righe.row_count())
                .map(|i| righe.row_data(i).unwrap())
                .map(|r| (r.nome.to_string(), r.sotto.to_string()))
                .collect()
        };
        assert_eq!(titoli(&pannello), [("bin".into(), String::new()), ("bin".into(), String::new())]);
        assert!(c_e_voce(&p, "Claude ti aspetta · bin"));
        // I titoli arrivano con le barre; l'ordine fermo della vista non cambia.
        p.claude_barra(barra_titolata("b", Some("Aggiornare i test")));
        p.claude_barra(barra_titolata("a", Some("Sistemare il restyle")));
        assert_eq!(
            titoli(&pannello),
            [("Aggiornare i test".into(), "bin".into()), ("Sistemare il restyle".into(), "bin".into())]
        );
        assert!(c_e_voce(&p, "Claude ti aspetta · Aggiornare i test"));
        assert!(!c_e_voce(&p, "Claude ti aspetta · bin"), "la voce vecchia non resta");
        // Una barra senza titolo non lo cancella; una con un titolo nuovo lo cambia.
        p.claude_barra(barra_titolata("b", None));
        assert_eq!(titoli(&pannello)[0].0, "Aggiornare i test");
        p.claude_barra(barra_titolata("b", Some("Altro")));
        assert_eq!(titoli(&pannello)[0].0, "Altro");
        // Il nome dell'attività della pillola (e per Narrator, `pillola::nome_parlato`): «a» lavora
        // da sola, col suo titolo (ridisegno F4, Task 6: dall'attività che va all'arbitro).
        let attivita = claude::attivita_di_agenti(&p.claude_sessioni.borrow(), Instant::now());
        let nomi: Vec<&str> = attivita.iter().map(|a| a.nome.as_str()).collect();
        assert_eq!(nomi, ["Sistemare il restyle"]);
    }

    /// Il titolo è anche nel permesso che una sessione già titolata chiede.
    #[test]
    fn il_permesso_dice_il_titolo_della_sessione() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        manda(&p, EventoHook { cartella: "bin".into(), ..ev("a", TipoEvento::UserPromptSubmit) });
        p.claude_barra(barra_titolata("a", Some("Sistemare il restyle")));
        let e = EventoHook {
            cartella: "bin".into(),
            strumento: Some("Bash".into()),
            riassunto: Some("ls".into()),
            ..ev("a", TipoEvento::PermissionRequest)
        };
        p.claude_permesso(1, e, None, 2, Instant::now());
        let dettaglio = p.attese.borrow().voce(&claude::id_voce_permesso(1)).map(|v| v.dettaglio.clone());
        assert_eq!(dettaglio.as_deref(), Some("ls\nSessione: Sistemare il restyle"));
    }

    const FUTURO: i64 = 4_000_000_000;

    #[test]
    fn limiti_dall_ultimo_arrivo_con_limiti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        assert_eq!(p.limiti(), (None, None), "senza barre niente anelli");
        p.claude_barra(barra("a", Some((10.0, FUTURO)), Some((20.0, FUTURO))));
        p.claude_barra(barra("b", Some((30.0, FUTURO + 1)), Some((40.0, FUTURO + 2))));
        let (c, s) = p.limiti();
        assert_eq!((c.unwrap().percentuale, c.unwrap().azzera_alle), (30.0, FUTURO + 1));
        assert_eq!((s.unwrap().percentuale, s.unwrap().azzera_alle), (40.0, FUTURO + 2));
        // Una barra senza rate_limits non cancella ciò che si sa.
        p.claude_barra(barra("a", None, None));
        assert_eq!(p.limiti(), (c, s));
        // Una finestra alla volta: solo quella presente cambia.
        p.claude_barra(barra("a", None, Some((50.0, FUTURO + 3))));
        let (c2, s2) = p.limiti();
        assert_eq!(c2, c);
        assert_eq!(s2.unwrap().percentuale, 50.0);
    }

    #[test]
    fn mai_barre_con_limiti_niente_anelli_e_scaduti_assenti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.claude_barra(barra("a", None, None));
        assert_eq!(p.limiti(), (None, None));
        p.claude_barra(barra("a", Some((10.0, 1000)), Some((20.0, 2000))));
        assert_eq!(p.limiti_a(999).0.map(|l| l.percentuale), Some(10.0));
        assert_eq!(p.limiti_a(1000).0, None, "azzera_alle <= ora vale come assente");
        assert_eq!(p.limiti_a(1000).1.map(|l| l.percentuale), Some(20.0));
        assert_eq!(p.limiti_a(2000), (None, None));
        assert_eq!(p.limiti(), (None, None), "con l'ora vera sono già scaduti");
    }

    #[test]
    fn contesto_per_sessione_con_tetto_e_pulizia() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        p.claude_barra(barra("a", None, None));
        assert_eq!(p.claude_contesto.borrow().get("a"), Some(&40.0));
        // Sparisce con la sessione (SessionEnd) e con la scadenza.
        manda(&p, ev("a", TipoEvento::SessionEnd));
        assert!(p.claude_contesto.borrow().is_empty());
        manda(&p, ev("b", TipoEvento::UserPromptSubmit));
        p.claude_barra(barra("b", None, None));
        p.claude_scadute(Instant::now() + Duration::from_secs(31 * 60));
        assert!(p.claude_contesto.borrow().is_empty());
        // Al più 16 voci, anche con sessioni mai viste dagli eventi.
        for i in 0..40 {
            p.claude_barra(barra(&format!("x{i}"), None, None));
        }
        assert!(p.claude_contesto.borrow().len() <= 16);
    }

    // ─── Vista Claude (Task 9) ───────────────────────────────────────────────

    /// Un pannello aperto sul ponte, come lo apre `pannello.rs`: modelli e callback collegati.
    fn con_pannello(p: &Ponte) -> crate::Pannello {
        let pannello = crate::Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        p.riempi(&pannello);
        pannello
    }

    use slint::Model;

    /// Pre-flight C18: due `aggiorna_vista_claude_a` di fila senza cambi non riscrivono nessuna
    /// riga (contatore dentro `aggiorna_modello`) e nessuna proprietà della pagina (contatore
    /// dentro `scrivi_se_cambia`); un cambio vero sì.
    #[test]
    fn pagina_scritta_solo_se_cambia() {
        use crate::ponte::{PROPRIETA_SCRITTE, RIGHE_SCRITTE};
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        let ora = ora_adesso();
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        // Sessioni ferme (nessuna durata che scorre) e i due limiti.
        manda(&p, evc("a", TipoEvento::Stop));
        manda(&p, evc("b", TipoEvento::Stop));
        p.claude_barra_a(barra("a", Some((34.0, ora + 3600)), Some((61.0, ora + 90_000))), ora);
        p.vista_claude(true);
        p.aggiorna_vista_claude_a(ora);
        assert_eq!(pannello.get_elenco_righe().row_count(), 2);
        let azzera = || {
            RIGHE_SCRITTE.with(|c| c.set(0));
            PROPRIETA_SCRITTE.with(|c| c.set(0));
        };
        let scritte = || (RIGHE_SCRITTE.with(Cell::get), PROPRIETA_SCRITTE.with(Cell::get));
        azzera();
        p.aggiorna_vista_claude_a(ora);
        p.aggiorna_vista_claude_a(ora);
        assert_eq!(scritte(), (0, 0), "nulla di cambiato, nulla di scritto");
        // Un cambio vero: una sessione si rimette al lavoro (la riga cambia, la sintesi pure).
        manda(&p, evc("a", TipoEvento::UserPromptSubmit));
        let (righe, proprieta) = scritte();
        assert!(righe > 0 && proprieta > 0, "un cambio si scrive: {righe} righe, {proprieta} proprietà");
    }

    #[test]
    fn il_timer_della_vista_claude_serve_solo_con_chi_lavora() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        // La vista aperta senza nessuno al lavoro non accende nulla.
        p.vista_claude(true);
        assert!(!p.timer_attivita.running(), "vista aperta ma nessuno lavora");
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert!(p.timer_attivita.running());
        // A pannello aperto la pillola è nascosta: la vista deve comunque scorrere.
        p.pillola_visibile(false);
        assert!(p.timer_attivita.running(), "vista aperta: il timer gira anche con la pillola nascosta");
        assert!(p.attivita_serve());
        // Vista chiusa e pillola nascosta: niente.
        p.vista_claude(false);
        assert!(!p.timer_attivita.running() && !p.attivita_serve());
        p.vista_claude(true);
        assert!(p.timer_attivita.running());
        // Chi smette di lavorare ferma il timer anche a vista aperta.
        manda(&p, ev("a", TipoEvento::Stop));
        assert!(!p.timer_attivita.running());
        // E la pillola visibile resta una ragione sufficiente, come prima.
        p.vista_claude(false);
        p.pillola_visibile(true);
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert!(p.timer_attivita.running());
    }

    #[test]
    fn la_vista_claude_si_scrive_solo_aperta() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        // Vista chiusa: gli eventi non scrivono nulla nel pannello.
        manda(&p, ev("a", TipoEvento::UserPromptSubmit));
        assert_eq!(pannello.get_elenco_righe().row_count(), 0, "vista chiusa: nessun lavoro");
        // Il confronto pieno, come prima di F3 (revisione finale di F3): ogni campo è quello di
        // partenza. La destrutturazione senza `..` obbliga a nominarli tutti (un campo nuovo non
        // compila finché non si confronta). L'icona dell'azione resta fuori: un'`Image` vuota non è
        // uguale nemmeno alla sua copia (provato: `assert_eq!` con l'icona clonata fallisce).
        let sintesi = pannello.get_elenco_sintesi();
        let crate::SintesiUi { tono, titolo, sotto, l1, l2, spesa, spesa_nota, azione_id, azione_testo, azione_nome, azione_primaria, azione_icona: _, azione2_id, azione2_testo } = sintesi.clone();
        let vuota = crate::SintesiUi::default();
        assert_eq!(
            (tono, titolo, sotto, l1, l2, spesa, spesa_nota, azione_id, azione_testo, azione_nome, azione_primaria),
            (vuota.tono, vuota.titolo, vuota.sotto, vuota.l1, vuota.l2, vuota.spesa, vuota.spesa_nota, vuota.azione_id, vuota.azione_testo, vuota.azione_nome, vuota.azione_primaria),
            "né la sintesi: {sintesi:?}"
        );
        assert_eq!((azione2_id, azione2_testo), (vuota.azione2_id, vuota.azione2_testo), "né la seconda azione: {sintesi:?}");
        // Si apre: le righe ci sono, di colpo.
        p.vista_claude(true);
        let righe = pannello.get_elenco_righe();
        assert_eq!(righe.row_count(), 1);
        let r = righe.row_data(0).unwrap();
        assert_eq!((r.nome.as_str(), r.tono, r.valore.as_str()), ("progetto-a", crate::TonoModuloUi::Attivo, "0:00"));
        assert_eq!(r.id.as_str(), claude::id_sessione("a"));
        assert_eq!(pannello.get_elenco_sintesi().titolo.as_str(), "1 al lavoro");
        // Un'altra sessione che chiede qualcosa: a pannello aperto va in fondo (RC-53).
        manda(&p, ev("b", TipoEvento::PermissionRequest));
        let righe = pannello.get_elenco_righe();
        assert_eq!(righe.row_count(), 2);
        assert_eq!(righe.row_data(1).unwrap().cosa.as_str(), "Tocca a te");
        assert_eq!(righe.row_data(1).unwrap().tono, crate::TonoModuloUi::Guarda);
        // Cinque sessioni: cinque righe (la colonna scorre, RC-52).
        for id in ["c", "d", "e"] {
            manda(&p, ev(id, TipoEvento::UserPromptSubmit));
        }
        assert_eq!(pannello.get_elenco_righe().row_count(), 5);
        // Solo chi lavora ha una durata (le altre righe non ne hanno).
        let prima: Vec<String> = (0..5).map(|i| pannello.get_elenco_righe().row_data(i).unwrap().valore.to_string()).collect();
        assert_eq!(prima.iter().filter(|d| !d.is_empty()).count(), 4);
        // Chiusa di nuovo: gli eventi non scrivono più.
        p.vista_claude(false);
        manda(&p, ev("e", TipoEvento::SessionEnd));
        assert_eq!(pannello.get_elenco_righe().row_count(), 5);
        // Riaperta: la lista è quella vera.
        p.vista_claude(true);
        assert_eq!(pannello.get_elenco_righe().row_count(), 4);
        // Il pannello chiuso del tutto: la vista si chiude da sé.
        p.pannello_chiuso();
        assert!(!p.vista_claude.get());
    }

    /// Un evento con una cartella per sessione («progetto-a» per «a»): le righe si distinguono.
    fn evc(id: &str, tipo: TipoEvento) -> EventoHook {
        EventoHook { cartella: format!("progetto-{id}"), ..ev(id, tipo) }
    }

    /// I nomi delle righe della pagina (senza titolo: la cartella), dall'alto.
    fn cartelle_vista(pannello: &crate::Pannello) -> Vec<String> {
        let righe = pannello.get_elenco_righe();
        (0..righe.row_count()).map(|i| righe.row_data(i).unwrap().nome.to_string()).collect()
    }

    /// RC-53: l'ordine si decide all'apertura (per urgenza) e poi sta fermo: chi cambia stato non
    /// salta, chi arriva va in fondo; alla riapertura si riordina.
    #[test]
    fn l_ordine_e_fermo_a_pannello_aperto_e_si_rifa_alla_riapertura() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        manda(&p, evc("a", TipoEvento::UserPromptSubmit));
        manda(&p, evc("b", TipoEvento::Stop));
        p.vista_claude(true);
        assert_eq!(cartelle_vista(&pannello), ["progetto-b", "progetto-a"], "all'apertura: per urgenza");
        // «a» chiede un permesso: per urgenza passerebbe in cima, ma la riga resta dov'è.
        manda(&p, evc("a", TipoEvento::PermissionRequest));
        assert_eq!(cartelle_vista(&pannello), ["progetto-b", "progetto-a"]);
        assert_eq!(pannello.get_elenco_righe().row_data(1).unwrap().cosa.as_str(), "Tocca a te", "lo stato però si aggiorna");
        // Una sessione nuova, anche urgente, in fondo.
        manda(&p, evc("c", TipoEvento::PermissionRequest));
        assert_eq!(cartelle_vista(&pannello), ["progetto-b", "progetto-a", "progetto-c"]);
        // Chiusa e riaperta: si riordina (chi aspetta, il più recente prima; poi chi ha finito).
        p.vista_claude(false);
        p.vista_claude(true);
        assert_eq!(cartelle_vista(&pannello), ["progetto-c", "progetto-a", "progetto-b"]);
    }

    /// RC-53 e Review Focus 4: il fuoco da tastiera non si perde mai. Segue la sua sessione se ne
    /// sparisce un'altra, passa alla riga più vicina se sparisce lei, riparte dalla prima all'apertura.
    #[test]
    fn il_fuoco_delle_righe_segue_la_sessione_e_passa_alla_piu_vicina() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        for id in ["a", "b", "c", "d"] {
            manda(&p, evc(id, TipoEvento::UserPromptSubmit));
        }
        p.vista_claude(true);
        // Chi lavora: la più recente prima, quindi d, c, b, a. Il fuoco sulla terza («b»).
        assert_eq!(cartelle_vista(&pannello), ["progetto-d", "progetto-c", "progetto-b", "progetto-a"]);
        pannello.set_elenco_fuoco(2);
        let con_fuoco = || cartelle_vista(&pannello)[pannello.get_elenco_fuoco() as usize].clone();
        assert_eq!(con_fuoco(), "progetto-b");
        // Ne sparisce una sopra: il fuoco resta su «b» (che sale di un posto).
        manda(&p, ev("d", TipoEvento::SessionEnd));
        assert_eq!((pannello.get_elenco_fuoco(), con_fuoco().as_str()), (1, "progetto-b"));
        // Sparisce la riga col fuoco: passa a quella che ora occupa il posto, cioè la più vicina.
        manda(&p, ev("b", TipoEvento::SessionEnd));
        assert_eq!((pannello.get_elenco_fuoco(), con_fuoco().as_str()), (1, "progetto-a"));
        // Sparisce l'ultima, che aveva il fuoco: va all'ultima rimasta.
        manda(&p, ev("a", TipoEvento::SessionEnd));
        assert_eq!((pannello.get_elenco_fuoco(), con_fuoco().as_str()), (0, "progetto-c"));
        // Nessuna sessione: il fuoco resta valido (0), niente indici fuori dalle righe.
        manda(&p, ev("c", TipoEvento::SessionEnd));
        assert_eq!(pannello.get_elenco_fuoco(), 0);
        // Alla riapertura riparte dalla prima riga, col fuoco sull'elenco (non sul dettaglio).
        manda(&p, evc("e", TipoEvento::UserPromptSubmit));
        manda(&p, evc("f", TipoEvento::UserPromptSubmit));
        pannello.set_elenco_fuoco(1);
        pannello.set_elenco_lato(1);
        p.vista_claude(false);
        p.vista_claude(true);
        assert_eq!((pannello.get_elenco_fuoco(), pannello.get_elenco_lato()), (0, 0));
    }

    /// RC-52: tutte le sessioni arrivano alla vista, anche dieci: è lei che scorre.
    #[test]
    fn dieci_sessioni_sono_dieci_righe() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        for i in 0..10 {
            manda(&p, ev(&format!("s{i}"), TipoEvento::UserPromptSubmit));
        }
        p.vista_claude(true);
        assert_eq!(pannello.get_elenco_righe().row_count(), 10);
    }

    /// RC-55: il contesto sopra l'80 % arriva al dettaglio della riga come caldo.
    #[test]
    fn il_contesto_alto_e_caldo_nella_riga() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        manda(&p, ev("a", TipoEvento::Stop));
        p.vista_claude(true);
        p.claude_contesto.borrow_mut().insert("a".into(), 81.0);
        p.aggiorna_vista_claude();
        let r = pannello.get_elenco_righe().row_data(0).unwrap();
        assert_eq!((r.d3.valore.as_str(), r.d3.caldo), ("81 %", true));
        p.claude_contesto.borrow_mut().insert("a".into(), 80.0);
        p.aggiorna_vista_claude();
        let r = pannello.get_elenco_righe().row_data(0).unwrap();
        assert_eq!((r.d3.valore.as_str(), r.d3.caldo), ("80 %", false));
    }

    /// Il permesso in attesa arriva alla riga della sua sessione (voce e posto fra le attese), e il
    /// posto resta giusto quando una voce di un altro modulo gli passa davanti senza che le
    /// sessioni cambino (`attese_cambiate` riscrive le righe a pagina aperta).
    #[test]
    fn la_riga_col_permesso_segue_il_posto_della_voce() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        manda(&p, evc("a", TipoEvento::UserPromptSubmit));
        p.vista_claude(true);
        p.claude_permesso(4, EventoHook { strumento: Some("Bash".into()), riassunto: Some("ls".into()), ..evc("a", TipoEvento::PermissionRequest) }, None, 1_000_000, Instant::now());
        let r = riga_di(&pannello, "a");
        assert_eq!((r.voce.as_str(), r.attesa, r.tono), (claude::id_voce_permesso(4).as_str(), 0, crate::TonoModuloUi::Aspetta));
        assert_eq!(r.azione_id.as_str(), "", "nessuna azione: il dettaglio è il permesso (Task 7)");
        assert_eq!(pannello.get_elenco_sintesi().titolo.as_str(), "1 ti aspetta");
        // Una voce bloccante più recente di un altro modulo passa davanti: il posto segue.
        let mut casa = voce_di_prova("casa.x", Fonte::Casa, Livello::Bloccante, false);
        casa.creata = Instant::now() + Duration::from_secs(1);
        p.metti_voce(casa, false);
        let posto = crate::pannello::indice_voce(&pannello.get_attese(), &claude::id_voce_permesso(4));
        assert_eq!(posto, 1);
        assert_eq!(riga_di(&pannello, "a").attesa, posto);
    }

    fn visto(percentuale: f32, azzera_alle: i64, visto_alle: i64) -> casa_core::config::LimiteVisto {
        casa_core::config::LimiteVisto { percentuale, azzera_alle, visto_alle, extra: Extra::new() }
    }

    /// RC-56: dopo un riavvio i limiti mostrano l'ultimo valore salvato, attenuato e con «visto
    /// alle…», finché non arriva un dato nuovo; uno già azzerato non si mostra.
    #[test]
    fn dopo_il_riavvio_i_limiti_si_ricordano_attenuati() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        let ora = ora_adesso();
        let salvato = visto(87.0, ora + 3600, ora - 300);
        p.casa().aggiorna_config(|c| {
            c.claude.ultimo_cinque_ore = Some(salvato.clone());
            // Questo si è già azzerato: non si mostra.
            c.claude.ultimo_sette_giorni = Some(visto(50.0, ora - 10, ora - 4000));
        });
        p.vista_claude(true);
        let c = pannello.get_elenco_sintesi().l1;
        assert!(c.presente && c.vecchio, "il valore salvato, tenue");
        assert_eq!(c.testo.as_str(), "87 %");
        assert!((c.frazione - 0.87).abs() < 1e-5);
        let visto = claude::testo_visto(&salvato, chrono::Utc::now(), &chrono::Local);
        assert!(visto.starts_with("dal"), "{visto}");
        assert_eq!(c.narratore.as_str(), format!("Claude, limite 5 ore, 87 %, {visto}"));
        let s = pannello.get_elenco_sintesi().l2;
        assert!(!s.presente && !s.vecchio, "scaduto: non si mostra");
        // Gli avvisi non usano mai il valore ricordato: 87 % sopra la soglia dell'80 % non fa
        // nascere la voce delle 5 ore finché non arriva un dato fresco.
        assert_eq!(p.casa().con_config(|c| c.claude.soglia_limite), 80);
        p.claude_limiti_a(ora);
        assert!(p.attese.borrow().voce(claude::ID_LIMITE_5H).is_none(), "nessun avviso dal valore ricordato");
        // Una barra nuova per la sola finestra delle 5 ore la sostituisce: non è più attenuata.
        p.claude_barra(barra("a", Some((40.0, ora + 7200)), None));
        let c = pannello.get_elenco_sintesi().l1;
        assert!(c.presente && !c.vecchio);
        assert_eq!((c.testo.as_str(), c.narratore.contains(", si azzera")), ("40 %", true));
    }

    /// RC-56: il valore ricordato sparisce da solo quando si azzera, con la sveglia singola dei
    /// limiti (nessun timer nuovo).
    #[test]
    fn il_limite_ricordato_scade_con_la_sveglia_dei_limiti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        let ora = ora_adesso();
        p.casa().aggiorna_config(|c| c.claude.ultimo_cinque_ore = Some(visto(87.0, ora + 600, ora - 300)));
        p.vista_claude(true);
        assert!(p.sveglia_limiti.running());
        assert_eq!(p.limiti_armati.get(), Some(ora + 600));
        // All'ora dell'azzeramento la vista si riscrive senza il valore.
        p.aggiorna_vista_claude_a(ora + 601);
        assert!(!pannello.get_elenco_sintesi().l1.presente);
    }

    /// RC-56: si scrive nel file di stato solo se il valore cambia e al massimo una volta al
    /// minuto, nel momento in cui il dato arriva (nessun timer).
    #[test]
    fn i_limiti_si_salvano_solo_se_cambiano_e_una_volta_al_minuto() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        let (fine5, fine7) = (ora + 3600, ora + 90_000);
        let salvato = || (p.casa().config().claude.ultimo_cinque_ore, p.casa().config().claude.ultimo_sette_giorni);
        assert_eq!(salvato(), (None, None));
        p.claude_barra_a(barra("a", Some((50.0, fine5)), Some((20.0, fine7))), ora);
        assert_eq!(salvato(), (Some(visto(50.0, fine5, ora)), Some(visto(20.0, fine7, ora))));
        // Il valore cambia dopo 10 secondi: troppo presto, resta quello di prima.
        p.claude_barra_a(barra("a", Some((51.0, fine5)), None), ora + 10);
        assert_eq!(salvato().0, Some(visto(50.0, fine5, ora)));
        // Dopo un minuto, lo stesso valore nuovo si salva (col momento in cui lo si è visto).
        p.claude_barra_a(barra("a", Some((51.0, fine5)), None), ora + 70);
        assert_eq!(salvato().0, Some(visto(51.0, fine5, ora + 70)));
        // Un valore uguale non riscrive nulla (il momento resta quello di quando è cambiato).
        p.claude_barra_a(barra("a", Some((51.2, fine5 + 3)), Some((20.0, fine7))), ora + 500);
        assert_eq!(salvato(), (Some(visto(51.0, fine5, ora + 70)), Some(visto(20.0, fine7, ora))));
        // Un limite già azzerato non si salva.
        p.claude_barra_a(barra("a", Some((99.0, ora + 100)), None), ora + 1000);
        assert_eq!(salvato().0, Some(visto(51.0, fine5, ora + 70)));
    }

    /// Giro di correzione 2 (N2): «Claude Code da aggiornare da N min» segue il cambio di minuto già
    /// esistente (`aggiorna_ora`): la pagina si riscrive con l'età nuova, senza un timer nuovo; senza
    /// la voce lo «Ancora da aggiornare» di prima non resta.
    #[test]
    fn l_eta_di_da_aggiornare_segue_il_cambio_di_minuto() {
        use crate::attenzione::{Fonte, Livello, Voce};
        use crate::moduli::pagina_casa::Riprova;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let voce = |eta: u64| Voce {
            id: crate::claude::ID_AGGIORNA.into(),
            livello: Livello::Informazione,
            fonte: Fonte::Claude,
            titolo: crate::claude::TITOLO_AGGIORNA.into(),
            dettaglio: String::new(),
            pulsanti: vec![],
            creata: Instant::now().checked_sub(Duration::from_secs(eta)).expect("istante"),
            permesso: None,
            destinazione: "agenti",
            raggruppa_come: None,
        };
        p.attese.borrow_mut().metti(voce(20));
        p.vista_claude(true);
        p.aggiorna_vista_claude();
        assert_eq!(pannello.get_elenco_stato().frase.as_str(), "Claude Code da aggiornare", "sotto il minuto niente età");
        // Passa il tempo (la voce è più vecchia) e scatta il cambio di minuto: l'età si riscrive.
        p.attese.borrow_mut().togli(crate::claude::ID_AGGIORNA);
        p.attese.borrow_mut().metti(voce(130));
        crate::pannello::aggiorna_ora(&p, &pannello);
        assert_eq!(pannello.get_elenco_stato().frase.as_str(), "Claude Code da aggiornare da 2 min");
        // Senza la voce lo stato di «Riprova» si azzera.
        p.riprova_claude.set(Riprova::Fallita);
        p.attese.borrow_mut().togli(crate::claude::ID_AGGIORNA);
        p.aggiorna_vista_claude();
        assert_eq!(p.riprova_claude.get(), Riprova::Nessuna);
    }

    /// Revisione finale T11a: l'esito di «Riprova» non sopravvive a ciò che lo rendeva vero. Né alla
    /// vista che si chiude (e si riapre) né alla voce che sparisce a vista chiusa: un «Ancora da
    /// aggiornare · 09:23» vecchio non ricompare quando la voce torna.
    #[test]
    fn l_esito_di_riprova_non_sopravvive_alla_vista_ne_alla_voce() {
        use crate::moduli::pagina_casa::Riprova;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _pannello = con_pannello(&p);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let voce = || Voce {
            id: crate::claude::ID_AGGIORNA.into(),
            livello: Livello::Informazione,
            fonte: Fonte::Claude,
            titolo: crate::claude::TITOLO_AGGIORNA.into(),
            dettaglio: String::new(),
            pulsanti: vec![],
            creata: Instant::now(),
            permesso: None,
            destinazione: "agenti",
            raggruppa_come: None,
        };
        // La vista si chiude: l'esito se ne va.
        p.attese.borrow_mut().metti(voce());
        p.vista_claude(true);
        p.riprova_claude.set(Riprova::Fallita);
        p.vista_claude(false);
        assert_eq!(p.riprova_claude.get(), Riprova::Nessuna, "chiusa la vista l'esito non vale più");
        // La voce sparisce a vista chiusa: l'esito se ne va, e non torna con la voce.
        p.riprova_claude.set(Riprova::Fallita);
        p.togli_voce(crate::claude::ID_AGGIORNA);
        assert_eq!(p.riprova_claude.get(), Riprova::Nessuna, "senza la voce l'esito non vale più");
        p.attese.borrow_mut().metti(voce());
        p.vista_claude(true);
        p.aggiorna_vista_claude();
        assert_eq!(p.riprova_claude.get(), Riprova::Nessuna, "la voce che torna non riporta l'esito vecchio");
    }

    #[test]
    fn il_collegamento_si_dice_alla_vista() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.vista_claude(true);
        let scollegata = pannello.get_elenco_stato();
        assert_eq!((scollegata.frase.as_str(), scollegata.azione_id.as_str()), ("Collega Claude Code", crate::moduli::agenti::COLLEGA), "di serie non è collegato");
        assert_eq!(pannello.get_elenco_sintesi().titolo.as_str(), "Da collegare");
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        p.vista_claude(false);
        p.vista_claude(true);
        assert_eq!(pannello.get_elenco_stato().frase.as_str(), "Nessuna sessione aperta");
        assert_eq!(pannello.get_elenco_sintesi().titolo.as_str(), "A riposo");
    }

    /// RC-44 e la Ruling sul «caldo»: un limite è caldo dalla soglia d'avviso dell'utente (80 di
    /// serie), sul numero che si legge; la sintesi la segue se cambia.
    #[test]
    fn la_soglia_d_avviso_arriva_al_pannello() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.vista_claude(true);
        p.claude_barra(barra("a", Some((75.0, FUTURO)), None));
        let caldo = || pannello.get_elenco_sintesi().l1.caldo;
        assert!(!caldo(), "75 sotto la soglia di serie (80)");
        assert_eq!(p.cambia_soglia_limite("70"), "");
        assert!(caldo(), "dopo il cambio a 70: 75 è caldo");
        assert_eq!(p.cambia_soglia_limite("75"), "");
        assert!(caldo(), "alla soglia esatta, come la voce d'avviso (>=)");
        // Fuori dai 50..100 si ferma ai bordi, come l'avviso.
        p.casa().aggiorna_config(|c| c.claude.soglia_limite = 120);
        p.claude_limiti_cambiati();
        assert!(!caldo(), "120 vale 100");
    }

    #[test]
    fn anelli_dai_limiti_senza_zeri_inventati() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.vista_claude(true);
        let limiti = || {
            let s = pannello.get_elenco_sintesi();
            (s.l1, s.l2)
        };
        // PF9: nessuna barra, nessun limite.
        assert!(!limiti().0.presente && !limiti().1.presente);
        // Una barra con la sola finestra delle 5 ore: solo quel limite.
        p.claude_barra(barra("a", Some((36.6, FUTURO)), None));
        let (c, s) = limiti();
        assert!(c.presente && !s.presente);
        assert_eq!(c.testo.as_str(), "37 %");
        assert!((c.frazione - 0.366).abs() < 1e-5);
        // Le due finestre.
        p.claude_barra(barra("a", None, Some((61.0, FUTURO + 5))));
        assert!(limiti().0.presente);
        assert_eq!(limiti().1.testo.as_str(), "61 %");
        // Un limite già azzerato è assente, mai «0 %».
        p.claude_barra(barra("a", Some((10.0, 1000)), Some((20.0, 2000))));
        assert!(!limiti().0.presente && !limiti().1.presente);
    }

    #[test]
    fn sveglia_singola_all_azzeramento_anche_a_vista_chiusa() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _pannello = con_pannello(&p);
        let ora = chrono::Local::now().timestamp();
        p.vista_claude(true);
        assert!(!p.sveglia_limiti.running(), "senza limiti nessuna sveglia");
        // Due limiti: la sveglia è per il primo ad azzerarsi.
        p.claude_barra(barra("a", Some((10.0, ora + 600)), Some((20.0, ora + 90_000))));
        assert!(p.sveglia_limiti.running());
        assert_eq!(p.limiti_armati.get(), Some(ora + 600));
        // Cambia il primo: si riarma per il nuovo istante.
        p.claude_barra(barra("a", Some((10.0, ora + 300)), None));
        assert_eq!(p.limiti_armati.get(), Some(ora + 300));
        // Task 12: la sveglia serve anche a togliere la voce d'avviso di un limite, quindi non
        // dipende dalla vista: chiusa, resta armata (una sola, mai ripetuta).
        p.vista_claude(false);
        assert!(p.sveglia_limiti.running());
        assert_eq!(p.limiti_armati.get(), Some(ora + 300));
        p.vista_claude(true);
        assert!(p.sveglia_limiti.running());
        // Un limite che scade toglie l'anello e la sveglia.
        p.claude_barra(barra("a", Some((10.0, 1000)), Some((20.0, 2000))));
        assert!(!p.sveglia_limiti.running(), "senza limiti validi la sveglia si ferma");
    }

    #[test]
    fn percentuale_non_finita_e_assenza_non_zero() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.vista_claude(true);
        p.claude_barra(barra("a", Some((f32::NAN, FUTURO)), Some((f32::INFINITY, FUTURO))));
        assert!(!pannello.get_elenco_sintesi().l1.presente && !pannello.get_elenco_sintesi().l2.presente);
        assert_eq!(p.limiti(), (None, None));
    }

    #[test]
    fn spesa_nella_vista_con_e_senza_chiave() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let pannello = con_pannello(&p);
        p.vista_claude(true);
        let spesa = || {
            let s = pannello.get_elenco_sintesi();
            (s.spesa.to_string(), s.spesa_nota.to_string(), s.azione_id.to_string())
        };
        // Claude non collegato: nessun avviso nella testata.
        assert_eq!(spesa(), (String::new(), String::new(), String::new()));
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        p.vista_claude(false);
        p.vista_claude(true);
        assert_eq!(spesa(), (String::new(), String::new(), pagina_agenti::CHIAVE.into()), "collegato senza chiave: il collegamento breve, non la nota grigia");
        // Con la chiave ma senza lettura: nessun dato, e «Dettagli».
        p.api_salva_ui("sk-ant-admin01-di-prova-1a2b");
        p.vista_claude(false);
        p.vista_claude(true);
        assert_eq!(spesa(), (String::new(), "nessun dato".into(), pagina_agenti::DETTAGLI.into()));
        // Arriva una lettura a vista aperta: la vista si aggiorna da sé.
        let dati = chrono::Utc::now() - chrono::Duration::minutes(5);
        let r = api_claude::Riepilogo { spesa_mese: api_claude::importo_da("41280"), aggiornato_a: Some(dati), ..Default::default() };
        p.api_arrivato(p.api_generazione.get(), "14:05".into(), Ok(r));
        assert_eq!(spesa().0, "412,80 $");
        let locale = dati.with_timezone(&chrono::Local);
        // Di oggi dice solo l'ora (a meno di una mezzanotte nel mezzo: allora dice «ieri»).
        let nota = spesa().1;
        assert!(nota == format!("aggiornato alle {}", locale.format("%H:%M")) || nota.starts_with("aggiornato ieri alle "), "{nota}");
        // RC-32: dati di ieri dicono il giorno, mai un'ora che sembra di stamattina.
        let ieri = chrono::Utc::now() - chrono::Duration::hours(30);
        let r = api_claude::Riepilogo { spesa_mese: api_claude::importo_da("41280"), aggiornato_a: Some(ieri), ..Default::default() };
        p.api_arrivato(p.api_generazione.get(), "14:05".into(), Ok(r));
        assert_eq!(spesa().1, format!("aggiornato {}", claude::quando_alle(ieri, chrono::Utc::now(), &chrono::Local)));
        assert!(!spesa().1.starts_with("aggiornato alle "));
        // La chiave tolta: «Dettagli» sparisce e torna il collegamento breve, senza nota grigia.
        p.api_togli_ui();
        p.vista_claude(false);
        p.vista_claude(true);
        let (valore, nota, azione) = spesa();
        assert_eq!((valore.as_str(), nota.as_str(), azione.as_str()), ("", "", pagina_agenti::CHIAVE));
    }

    // ─── Avvisi (Task 12) ────────────────────────────────────────────────────

    fn ora_adesso() -> i64 {
        chrono::Local::now().timestamp()
    }

    fn ha_voce_claude(p: &Ponte, id: &str) -> bool {
        p.attese.borrow().voce(id).is_some()
    }

    #[test]
    fn limiti_avvisati_salvati_in_config() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        // Sotto la soglia (80): niente voce e niente salvato.
        p.claude_barra(barra("a", Some((50.0, ora + 600)), Some((30.0, ora + 90_000))));
        assert!(!ha_voce_claude(&p, "claude.limite.5h"));
        assert!(p.casa().config().claude.limiti_avvisati.is_empty());
        // Oltre: la voce di attenzione e la fine della finestra salvata, una finestra alla volta.
        p.claude_barra(barra("a", Some((82.0, ora + 600)), None));
        assert!(ha_voce_claude(&p, "claude.limite.5h"));
        assert!(!ha_voce_claude(&p, "claude.limite.7g"));
        let c = p.casa().config().claude;
        assert_eq!(c.limiti_avvisati.get("5h"), Some(&(ora + 600)));
        assert!(!c.limiti_avvisati.contains_key("7g"));
        let v = p.attese.borrow().voce("claude.limite.5h").cloned().unwrap();
        assert_eq!((v.livello, v.titolo.as_str()), (Livello::Attenzione, "Limite 5 ore all'82%"));
        p.claude_barra(barra("a", None, Some((90.0, ora + 90_000))));
        assert_eq!(p.casa().config().claude.limiti_avvisati.get("7g"), Some(&(ora + 90_000)));
    }

    #[test]
    fn un_avviso_di_limite_una_volta_sola_anche_dopo_un_riavvio() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        p.claude_barra(barra("a", Some((82.0, ora + 600)), None));
        assert!(ha_voce_claude(&p, "claude.limite.5h"));
        // «Archivia»: via, e con altre barre della stessa finestra non torna.
        p.azione("claude.limite.5h", crate::attenzione::PULSANTE_HO_CAPITO);
        assert!(!ha_voce_claude(&p, "claude.limite.5h"));
        p.claude_barra(barra("a", Some((95.0, ora + 600)), None));
        assert!(!ha_voce_claude(&p, "claude.limite.5h"), "una volta per finestra");
        // Una finestra nuova avvisa di nuovo.
        p.claude_barra(barra("a", Some((85.0, ora + 18_600)), None));
        assert!(ha_voce_claude(&p, "claude.limite.5h"));
        // Riavvio: ponte nuovo, stessa configurazione (la finestra era già avvisata).
        let (_s2, q, _pillola2, _d2) = ponte_di_prova();
        q.casa().aggiorna_config(|c| {
            c.claude.limiti_avvisati.insert("7g".into(), ora + 90_000);
        });
        q.claude_barra(barra("a", None, Some((99.0, ora + 90_000))));
        assert!(!ha_voce_claude(&q, "claude.limite.7g"), "già avvisata prima del riavvio");
    }

    #[test]
    fn la_soglia_dei_limiti_e_quella_della_configurazione() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        p.casa().aggiorna_config(|c| c.claude.soglia_limite = 60);
        p.claude_barra(barra("a", Some((62.0, ora + 600)), None));
        assert!(ha_voce_claude(&p, "claude.limite.5h"));
    }

    #[test]
    fn niente_avvisi_di_limiti_scaduti_o_assenti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.claude_barra(barra("a", Some((95.0, 1000)), Some((f32::NAN, FUTURO))));
        p.claude_barra(barra("a", None, None));
        assert!(!ha_voce_claude(&p, "claude.limite.5h") && !ha_voce_claude(&p, "claude.limite.7g"));
        assert!(p.casa().config().claude.limiti_avvisati.is_empty());
    }

    #[test]
    fn la_voce_del_limite_sparisce_quando_la_finestra_si_azzera() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        p.claude_barra(barra("a", Some((82.0, ora + 600)), Some((85.0, ora + 90_000))));
        assert!(ha_voce_claude(&p, "claude.limite.5h") && ha_voce_claude(&p, "claude.limite.7g"));
        // Passa l'azzeramento della finestra delle 5 ore: la sua voce va, quella dei 7 giorni resta.
        p.claude_limiti_a(ora + 601);
        assert!(!ha_voce_claude(&p, "claude.limite.5h"));
        assert!(ha_voce_claude(&p, "claude.limite.7g"));
        p.claude_limiti_a(ora + 90_001);
        assert!(!ha_voce_claude(&p, "claude.limite.7g"));
    }

    #[test]
    fn una_sola_sveglia_senza_timer_ripetuti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        assert!(!p.sveglia_limiti.running(), "a riposo nessuna sveglia");
        // L'avviso deve poter togliere la voce anche a vista chiusa: la sveglia c'è comunque.
        p.claude_barra(barra("a", Some((82.0, ora + 600)), Some((20.0, ora + 90_000))));
        assert!(p.sveglia_limiti.running());
        assert_eq!(p.limiti_armati.get(), Some(ora + 600));
        // Scaduti tutti: niente più sveglia.
        p.claude_barra(barra("a", Some((10.0, 1000)), Some((20.0, 2000))));
        assert!(!p.sveglia_limiti.running());
    }

    fn riepilogo_con_spesa(spesa: &str, fresco: bool) -> api_claude::Riepilogo {
        api_claude::Riepilogo {
            spesa_mese: api_claude::importo_da(spesa),
            aggiornato_a: fresco.then(chrono::Utc::now),
            ..Default::default()
        }
    }

    fn arriva(p: &Ponte, r: api_claude::Riepilogo) {
        p.api_arrivato(p.api_generazione.get(), "14:05".into(), Ok(r));
    }

    fn voce_spesa(p: &Ponte) -> Option<String> {
        p.attese.borrow().voce("claude.spesa").map(|v| v.titolo.clone())
    }

    fn mese_corrente() -> String {
        chrono::Utc::now().format("%Y-%m").to_string()
    }

    #[test]
    fn avvisi_di_spesa_ottanta_e_cento_una_volta_per_mese() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.api_salva_ui("sk-ant-admin01-di-prova-1a2b");
        // Nessuna soglia: mai.
        arriva(&p, riepilogo_con_spesa("30000", true));
        assert_eq!(voce_spesa(&p), None);
        p.casa().aggiorna_config(|c| c.claude.soglia_spesa = Some(250.0));
        // Un mese vecchio nel file si pota quando si salva un avviso nuovo, quello corrente resta.
        p.casa().aggiorna_config(|c| {
            c.claude.spesa_avvisata.insert("2020-01".into(), 100);
        });
        // Sotto l'80 %: niente.
        arriva(&p, riepilogo_con_spesa("19000", true));
        assert_eq!(voce_spesa(&p), None);
        // 80 %: la voce e il gradino salvato per il mese.
        arriva(&p, riepilogo_con_spesa("20000", true));
        assert_eq!(voce_spesa(&p).as_deref(), Some("Spesa API all'80% della soglia (250,00 $)"));
        assert_eq!(p.casa().config().claude.spesa_avvisata.get(&mese_corrente()), Some(&80));
        assert!(!p.casa().config().claude.spesa_avvisata.contains_key("2020-01"), "il mese vecchio si pota");
        // Voce chiusa e riletta: non torna.
        p.azione("claude.spesa", crate::attenzione::PULSANTE_HO_CAPITO);
        arriva(&p, riepilogo_con_spesa("21000", true));
        assert_eq!(voce_spesa(&p), None, "una volta per gradino");
        // 100 %: il secondo gradino.
        arriva(&p, riepilogo_con_spesa("25000", true));
        assert_eq!(voce_spesa(&p).as_deref(), Some("Spesa API al 100% della soglia (250,00 $)"));
        assert_eq!(p.casa().config().claude.spesa_avvisata.get(&mese_corrente()), Some(&100));
    }

    #[test]
    fn niente_avvisi_di_spesa_con_dati_assenti_o_vecchi() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.api_salva_ui("sk-ant-admin01-di-prova-1a2b");
        p.casa().aggiorna_config(|c| c.claude.soglia_spesa = Some(100.0));
        // Dati senza data di aggiornamento: non si sa quanto sono vecchi.
        arriva(&p, riepilogo_con_spesa("20000", false));
        assert_eq!(voce_spesa(&p), None);
        // Una lettura fallita e una senza spesa.
        p.api_arrivato(p.api_generazione.get(), "14:05".into(), Err("rete".into()));
        arriva(&p, riepilogo_con_spesa("", true));
        assert_eq!(voce_spesa(&p), None);
        // Dati fermi al mese scorso (aggiornati prima dell'inizio di questo mese): niente.
        let mut vecchi = riepilogo_con_spesa("20000", true);
        vecchi.aggiornato_a = Some(chrono::Utc::now() - chrono::Duration::days(40));
        arriva(&p, vecchi);
        assert_eq!(voce_spesa(&p), None);
        assert!(p.casa().config().claude.spesa_avvisata.is_empty());
    }

    #[test]
    fn la_soglia_di_spesa_cambiata_vale_sui_dati_che_ci_sono() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.api_salva_ui("sk-ant-admin01-di-prova-1a2b");
        arriva(&p, riepilogo_con_spesa("20000", true));
        assert_eq!(voce_spesa(&p), None);
        assert_eq!(p.cambia_soglia_spesa("250"), "");
        assert_eq!(voce_spesa(&p).as_deref(), Some("Spesa API all'80% della soglia (250,00 $)"));
    }

    fn riepilogo_insolito(oggi: chrono::NaiveDate) -> api_claude::Riepilogo {
        let euro = |s: &str| api_claude::importo_da(s).unwrap();
        let mut giorni = vec![(oggi - chrono::Days::new(1), euro("4000"))];
        giorni.extend((2..=8).map(|n| (oggi - chrono::Days::new(n), euro("1000"))));
        api_claude::Riepilogo {
            aggiornato_a: Some(chrono::Utc::now()),
            spesa_mese: Some(euro("10000")),
            spesa_ieri: Some(euro("4000")),
            giorni,
            ..Default::default()
        }
    }

    #[test]
    fn spesa_insolita_una_volta_al_giorno() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.api_salva_ui("sk-ant-admin01-di-prova-1a2b");
        let oggi = chrono::Utc::now().date_naive();
        arriva(&p, riepilogo_insolito(oggi));
        let v = p.attese.borrow().voce("claude.spesa.insolita").cloned().expect("la voce");
        assert_eq!((v.livello, v.titolo.as_str()), (Livello::Informazione, "Spesa API insolita ieri: 40,00 $"));
        let ieri = (oggi - chrono::Days::new(1)).format("%Y-%m-%d").to_string();
        assert_eq!(p.casa().config().claude.insolita_avvisata.as_deref(), Some(ieri.as_str()));
        // Chiusa e riletta lo stesso giorno: non torna.
        p.azione("claude.spesa.insolita", crate::attenzione::PULSANTE_HO_CAPITO);
        arriva(&p, riepilogo_insolito(oggi));
        assert!(!ha_voce_claude(&p, "claude.spesa.insolita"), "una volta al giorno");
        // Dati non completi (senza data di aggiornamento): niente, e niente avviso salvato.
        let (_s2, q, _pillola2, _d2) = ponte_di_prova();
        q.api_salva_ui("sk-ant-admin01-di-prova-1a2b");
        let mut r = riepilogo_insolito(oggi);
        r.aggiornato_a = None;
        arriva(&q, r);
        assert!(!ha_voce_claude(&q, "claude.spesa.insolita"));
        assert_eq!(q.casa().config().claude.insolita_avvisata, None);
    }

    #[test]
    fn resets_at_che_oscilla_non_riavvisa_ne_riscrive() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        p.claude_barra(barra("a", Some((82.0, ora + 600)), None));
        p.azione("claude.limite.5h", crate::attenzione::PULSANTE_HO_CAPITO);
        // La stessa finestra con la fine spostata di qualche secondo: né voce né scrittura.
        p.claude_barra(barra("a", Some((85.0, ora + 603)), None));
        assert!(!ha_voce_claude(&p, "claude.limite.5h"));
        assert_eq!(p.casa().config().claude.limiti_avvisati.get("5h"), Some(&(ora + 600)), "nessuna scrittura");
    }

    #[test]
    fn soglia_dei_limiti_del_file_fuori_scala_si_riporta_a_50_100() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = ora_adesso();
        p.casa().aggiorna_config(|c| c.claude.soglia_limite = 0);
        p.claude_barra(barra("a", Some((30.0, ora + 600)), None));
        assert!(!ha_voce_claude(&p, "claude.limite.5h"), "0 vale 50: il 30 % non avvisa");
        p.claude_barra(barra("a", Some((55.0, ora + 600)), None));
        assert!(ha_voce_claude(&p, "claude.limite.5h"));
    }

    #[test]
    fn collega_soglie_parte_dalla_configurazione_e_salva_dai_campi() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.casa().aggiorna_config(|c| {
            c.claude.soglia_limite = 70;
            c.claude.soglia_spesa = Some(99.5);
        });
        let f = crate::FinestraImpostazioni::new().unwrap();
        p.collega_soglie(&f);
        assert_eq!(f.get_soglia_limite().as_str(), "70");
        assert_eq!(f.get_soglia_spesa().as_str(), "99,5");
        // I callback veri: rifiutano senza salvare, accettano salvando.
        assert!(!f.invoke_soglia_limite_scritta("abc".into()).is_empty());
        assert_eq!(p.casa().config().claude.soglia_limite, 70);
        assert_eq!(f.invoke_soglia_limite_scritta("90".into()).as_str(), "");
        assert_eq!(p.casa().config().claude.soglia_limite, 90);
        assert!(!f.invoke_soglia_spesa_scritta("1.000".into()).is_empty());
        assert_eq!(p.casa().config().claude.soglia_spesa, Some(99.5));
        assert_eq!(f.invoke_soglia_spesa_scritta("".into()).as_str(), "");
        assert_eq!(p.casa().config().claude.soglia_spesa, None);
    }

    #[test]
    fn nei_test_nessuna_notifica_vera() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let prima = crate::sistema::notifiche::CHIAMATE_PROVA.with(std::cell::Cell::get);
        p.claude_barra(barra("a", Some((95.0, ora_adesso() + 600)), None));
        // La voce di attenzione ha chiesto il toast: è stato solo contato, non mostrato.
        assert!(crate::sistema::notifiche::CHIAMATE_PROVA.with(std::cell::Cell::get) > prima);
    }

    #[test]
    fn soglie_scritte_validate_e_salvate() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        // Il limite: intero da 50 a 100.
        assert_eq!(p.cambia_soglia_limite("90"), "");
        assert_eq!(p.casa().config().claude.soglia_limite, 90);
        for male in ["abc", "49", "101", "", "80,5", "-3"] {
            assert!(!p.cambia_soglia_limite(male).is_empty(), "{male:?} si rifiuta");
        }
        assert_eq!(p.casa().config().claude.soglia_limite, 90, "un valore rifiutato non si salva");
        assert_eq!(p.cambia_soglia_limite(" 50 "), "");
        assert_eq!(p.cambia_soglia_limite("100"), "");
        assert_eq!(p.casa().config().claude.soglia_limite, 100);
        // La spesa: vuota = nessuna, altrimenti positiva con virgola o punto.
        assert_eq!(p.cambia_soglia_spesa("250"), "");
        assert_eq!(p.casa().config().claude.soglia_spesa, Some(250.0));
        assert_eq!(p.cambia_soglia_spesa("99,5"), "");
        assert_eq!(p.casa().config().claude.soglia_spesa, Some(99.5));
        assert_eq!(p.cambia_soglia_spesa("12.25"), "");
        assert_eq!(p.casa().config().claude.soglia_spesa, Some(12.25));
        for male in ["abc", "0", "-5", "inf", "NaN", "1e400"] {
            assert!(!p.cambia_soglia_spesa(male).is_empty(), "{male:?} si rifiuta");
        }
        assert_eq!(p.casa().config().claude.soglia_spesa, Some(12.25));
        assert_eq!(p.cambia_soglia_spesa("  "), "");
        assert_eq!(p.casa().config().claude.soglia_spesa, None, "vuota: nessuna soglia");
    }

    // -----------------------------------------------------------------------------------------
    // H1, Task 5: le attese di risposta nel ponte, nella Coda e nella pillola.

    /// I lavori che il gestore manda al thread dell'interfaccia, in fila.
    type Coda = Arc<Mutex<Vec<Box<dyn FnOnce(&Ponte) + Send>>>>;

    /// Un gestore di prova col segnale «si può rispondere» dato: i lavori per l'interfaccia si
    /// accodano ed `esegui` li fa girare sul ponte, come il ciclo eventi.
    fn gestore_con(rispondi: Arc<AtomicBool>) -> (GestoreIsola, Coda) {
        let coda: Coda = Arc::default();
        let c = coda.clone();
        let g = GestoreIsola::new(Arc::new(Diagnosi::new(false)), 1).con_rispondi(rispondi).con_porta(Arc::new(move |lavoro| {
            c.lock().unwrap().push(lavoro);
            true
        }));
        (g, coda)
    }

    fn gestore_di_prova(rispondi: bool) -> (GestoreIsola, Coda) {
        gestore_con(Arc::new(AtomicBool::new(rispondi)))
    }

    fn esegui(p: &Ponte, coda: &Coda) {
        let lavori: Vec<_> = std::mem::take(&mut *coda.lock().unwrap());
        for lavoro in lavori {
            lavoro(p);
        }
    }

    fn arrivo(sessione: &str, tipo: TipoEvento, sequenza: u64) -> Arrivo {
        Arrivo { contenuto: Contenuto::Evento(ev(sessione, tipo)), sequenza, catena_mittente: Vec::new() }
    }

    /// Uno `Stop` come lo passa il tubo al gestore (`attesa`, poi l'evento coi dati) e il ciclo
    /// eventi che gira: l'attesa, se aperta.
    fn stop_con(p: &Ponte, g: &GestoreIsola, coda: &Coda, sessione: &str, sequenza: u64, dati: DatiEvento) -> Option<AttesaRisposta> {
        let a = arrivo(sessione, TipoEvento::Stop, sequenza);
        let attesa = g.attesa(&a, &dati);
        g.evento_con_dati(a, dati);
        esegui(p, coda);
        attesa
    }

    fn stop(p: &Ponte, g: &GestoreIsola, coda: &Coda, sessione: &str, sequenza: u64) -> Option<AttesaRisposta> {
        stop_con(p, g, coda, sessione, sequenza, DatiEvento::default())
    }

    fn impronta(sessione: &str) -> String {
        claude::id_sessione(sessione)
    }

    fn stato_di(p: &Ponte, sessione: &str) -> Option<Stato> {
        p.claude_sessioni.borrow().elenco().iter().find(|s| s.id == sessione).map(|s| s.stato)
    }

    fn al_lavoro(p: &Ponte, sessione: &str, sequenza: u64) {
        p.claude_evento(ev(sessione, TipoEvento::UserPromptSubmit), sequenza, Instant::now());
    }

    /// Un contesto di collegamento sopra una cartella temporanea (come quello dei test di
    /// `collegamento`): l'aiutante c'è, `settings.json` lo scrive il test.
    fn contesto_di_prova(d: &tempfile::TempDir) -> Contesto {
        let app = d.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("assistente.exe"), b"").unwrap();
        std::fs::write(app.join(NOME_AIUTANTE), b"").unwrap();
        let file = d.path().join("claude").join("settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        Contesto { file, exe: app.join("assistente.exe"), corto: |_| None, tubo: None }
    }

    /// H1, Task 8 (P4): gli eventi arrivano allo storico per la strada vera del gestore, coi loro
    /// dati: prompt, file e `Stop` scrivono un lavoro; senza cartella (ogni altro test) nulla.
    #[test]
    fn lo_storico_riceve_gli_eventi_dal_gestore() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let cartella = tempfile::tempdir().unwrap();
        p.con_storico(cartella.path().to_path_buf(), Box::new(crate::sistema::appunti::finti::AppuntiFinti::default()));
        let (g, coda) = gestore_di_prova(false);
        let prompt = DatiEvento { richiesta: Some("Rinomina la funzione".into()), ..DatiEvento::default() };
        g.evento_con_dati(arrivo("s1", TipoEvento::UserPromptSubmit, 1), prompt);
        g.evento_con_dati(arrivo("s1", TipoEvento::PreToolUse, 2), DatiEvento { file: Some("lib.rs".into()), ..DatiEvento::default() });
        esegui(&p, &coda);
        assert!(stop(&p, &g, &coda, "s1", 3).is_none(), "senza «rispondi» nessuna attesa");
        p.aspetta_scritture();
        let byte = std::fs::read(cartella.path().join("storico-claude.json")).expect("il lavoro scritto");
        let crate::storico::Letto::Pieno(s) = crate::storico::leggi(&byte) else { panic!("illeggibile") };
        assert_eq!(s.lavori.len(), 1);
        assert_eq!((s.lavori[0].richiesta.as_str(), s.lavori[0].file.as_slice()), ("Rinomina la funzione", ["lib.rs".to_owned()].as_slice()));
    }

    #[test]
    fn attesa_aperta_e_risposta_inviata() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        al_lavoro(&p, "s1", 1);
        let attesa = stop(&p, &g, &coda, "s1", 10).expect("attesa aperta");
        // m2 (revisione finale H1): il servitore smette 2 s prima dell'aiutante, come i permessi.
        assert_eq!(attesa.durata, Duration::from_secs(1798));
        assert!(attesa.durata < ATTESA_RISPOSTA);
        let fino = p.claude_attese.borrow().get("s1").map(|a| a.fino).unwrap();
        assert!(fino <= chrono::Local::now() + chrono::TimeDelta::seconds(1798), "«fino» segue la durata del tubo");
        assert_eq!(stato_di(&p, "s1"), Some(Stato::Fatto), "lo Stop è arrivato");
        let casella = p.claude_casella_di(&impronta("s1")).expect("la casella");
        assert_eq!((casella.id, casella.domanda, casella.esito, casella.non_ripreso), (Some(attesa.id), false, None, false));
        assert_eq!(casella.fino.len(), 5, "«15:42»: {}", casella.fino);
        assert_eq!(casella.fino.as_bytes()[2], b':');
        assert!(p.claude_aspetta_risposta(&impronta("s1")));
        assert_eq!(p.claude_invia_risposta(&impronta("s1"), attesa.id, "ciao", Instant::now()), EsitoRisposta::Inviata);
        assert_eq!(attesa.risposta.try_recv(), Ok(RispostaUtente::Testo("ciao".into())));
        assert_eq!(stato_di(&p, "s1"), Some(Stato::Lavora), "Claude riparte");
        assert!(!p.claude_aspetta_risposta(&impronta("s1")), "l'attesa non c'è più");
        assert_eq!(
            p.claude_casella_di(&impronta("s1")),
            Some(StatoCasella { id: None, domanda: false, fino: casella.fino.clone(), esito: Some(EsitoRisposta::Inviata), non_ripreso: false })
        );
        // Uno `Stop` che chiude con una domanda: la casella lo sa.
        let con_domanda = DatiEvento { domanda: true, ..DatiEvento::default() };
        let a2 = stop_con(&p, &g, &coda, "s2", 20, con_domanda).expect("attesa aperta");
        let c2 = p.claude_casella_di(&impronta("s2")).unwrap();
        assert_eq!((c2.id, c2.domanda), (Some(a2.id), true));
    }

    /// D9, P11: si risponde solo col collegamento aggiornato. Col `settings.json` illeggibile
    /// «da aggiornare» è falso (non lo si commenta), ma la voce `Stop` nuova non c'è: niente
    /// attese.
    #[test]
    fn flag_solo_col_collegamento_aggiornato() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let d = tempfile::tempdir().unwrap();
        let cx = contesto_di_prova(&d);
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        std::fs::write(&cx.file, "{ rotto").unwrap();
        assert!(!p.collegamento_da_aggiornare(&cx), "con `!da_aggiornare` sarebbe stato vero");
        assert!(!p.collegamento_aggiornato(&cx));
        assert!(!p.rispondi_possibile(&cx));
        p.controlla_all_avvio(&cx);
        assert!(!p.claude_rispondi.load(Ordering::SeqCst));
        // Collegato davvero (anteprima e conferma): si può rispondere, e il segnale lo dice.
        std::fs::write(&cx.file, "{}").unwrap();
        p.prepara_collegamento(&cx).unwrap();
        assert!(matches!(p.conferma_collegamento(&cx), Ok(collegamento::Esito::Scritto)));
        assert!(p.collegamento_aggiornato(&cx) && p.rispondi_possibile(&cx));
        assert!(p.claude_rispondi.load(Ordering::SeqCst), "scritto dopo il collegamento");
        // «Rispondi dall'isola» spento: no, anche col collegamento aggiornato.
        p.casa().aggiorna_config(|c| c.claude.rispondi = false);
        assert!(p.collegamento_aggiornato(&cx) && !p.rispondi_possibile(&cx));
        p.controlla_all_avvio(&cx);
        assert!(!p.claude_rispondi.load(Ordering::SeqCst));
        p.casa().aggiorna_config(|c| c.claude.rispondi = true);
        p.controlla_all_avvio(&cx);
        assert!(p.claude_rispondi.load(Ordering::SeqCst), "all'avvio (e a «Riprova») si ricalcola");
        // Scollegato: no.
        p.scollega(&cx).unwrap();
        assert!(!p.collegamento_aggiornato(&cx) && !p.claude_rispondi.load(Ordering::SeqCst));
    }

    /// H1-17: con l'interruttore spento nessuna attesa; lo `Stop` arriva lo stesso.
    #[test]
    fn nessuna_attesa_con_l_interruttore_spento() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let d = tempfile::tempdir().unwrap();
        let cx = contesto_di_prova(&d);
        std::fs::write(&cx.file, "{}").unwrap();
        p.prepara_collegamento(&cx).unwrap();
        assert!(matches!(p.conferma_collegamento(&cx), Ok(collegamento::Esito::Scritto)));
        p.casa().aggiorna_config(|c| c.claude.rispondi = false);
        p.controlla_all_avvio(&cx);
        let (g, coda) = gestore_con(p.claude_rispondi.clone());
        al_lavoro(&p, "s1", 1);
        assert!(stop(&p, &g, &coda, "s1", 10).is_none());
        assert_eq!(stato_di(&p, "s1"), Some(Stato::Fatto), "lo Stop arriva lo stesso");
        assert!(p.claude_casella_di(&impronta("s1")).is_none());
        assert!(!p.claude_aspetta_risposta(&impronta("s1")));
        // Riacceso: l'attesa si apre (il test può fallire).
        p.casa().aggiorna_config(|c| c.claude.rispondi = true);
        p.controlla_all_avvio(&cx);
        assert!(stop(&p, &g, &coda, "s1", 11).is_some());
    }

    /// H1-17: col collegamento da aggiornare (voce `Stop` vecchia, che non sveglia) nessuna
    /// attesa; lo `Stop` arriva lo stesso.
    #[test]
    fn nessuna_attesa_col_collegamento_da_aggiornare() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let d = tempfile::tempdir().unwrap();
        let cx = contesto_di_prova(&d);
        // Collegato, ma senza le voci di questo programma.
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        std::fs::write(&cx.file, "{}").unwrap();
        assert!(p.collegamento_da_aggiornare(&cx));
        p.controlla_all_avvio(&cx);
        let (g, coda) = gestore_con(p.claude_rispondi.clone());
        al_lavoro(&p, "s1", 1);
        assert!(stop(&p, &g, &coda, "s1", 10).is_none());
        assert_eq!(stato_di(&p, "s1"), Some(Stato::Fatto));
        assert!(p.claude_casella_di(&impronta("s1")).is_none());
        // Aggiornato (anteprima e conferma): lo stesso gestore apre l'attesa (il test può fallire).
        p.prepara_collegamento(&cx).unwrap();
        assert!(matches!(p.conferma_collegamento(&cx), Ok(collegamento::Esito::Scritto)));
        assert!(stop(&p, &g, &coda, "s1", 11).is_some());
    }

    /// D13: dopo lo `Stop` (sequenza 10) un evento della sessione arrivato dopo annulla l'attesa;
    /// uno arrivato prima (sequenza 9) no.
    #[test]
    fn annullata_da_terminale_e_da_eventi() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        for (i, tipo) in [TipoEvento::UserPromptSubmit, TipoEvento::PreToolUse, TipoEvento::StopFailure, TipoEvento::SessionEnd].into_iter().enumerate() {
            let s = format!("s{i}");
            al_lavoro(&p, &s, 1);
            let a = stop(&p, &g, &coda, &s, 10).expect("attesa aperta");
            p.claude_evento(ev(&s, tipo), 9, Instant::now());
            assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty), "{tipo:?} con sequenza 9");
            assert!(p.claude_aspetta_risposta(&impronta(&s)), "{tipo:?} con sequenza 9");
            p.claude_evento(ev(&s, tipo), 11, Instant::now());
            assert_eq!(a.risposta.try_recv(), Ok(RispostaUtente::Annulla), "{tipo:?}");
            assert!(!p.claude_aspetta_risposta(&impronta(&s)), "{tipo:?}");
        }
        // Le notifiche no (Claude ne manda mentre aspetta).
        let a = stop(&p, &g, &coda, "n", 20).unwrap();
        let notifica = EventoHook { notifica: Some("idle_prompt".into()), ..ev("n", TipoEvento::Notification) };
        p.claude_evento(notifica, 21, Instant::now());
        assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty));
        assert!(p.claude_aspetta_risposta(&impronta("n")));
    }

    /// H1-6, D6: il tetto delle attese sta nel gestore. Alla quinta la più vecchia riceve
    /// `Annulla` subito, sul thread della chiamata (il ciclo eventi non ha ancora girato).
    #[test]
    fn quinta_attesa_annulla_la_piu_vecchia() {
        let (g, coda) = gestore_di_prova(true);
        let nessuno = DatiEvento::default();
        let attese: Vec<AttesaRisposta> =
            (1..=5).map(|i| g.attesa(&arrivo(&format!("s{i}"), TipoEvento::Stop, i), &nessuno).expect("aperta")).collect();
        assert_eq!(attese[0].risposta.try_recv(), Ok(RispostaUtente::Annulla), "la più vecchia, subito");
        for a in &attese[1..] {
            assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty));
        }
        assert_eq!(coda.lock().unwrap().len(), 5, "il ciclo eventi non ha ancora girato");
        let numeri = |g: &GestoreIsola| g.attese.lock().unwrap().iter().map(|(id, _, tx)| (*id, tx.is_some())).collect::<Vec<_>>();
        let id = |i: usize| attese[i].id;
        assert_eq!(numeri(&g), [(id(0), false), (id(1), true), (id(2), true), (id(3), true), (id(4), true)]);
        // L'attesa annullata finisce nel tubo: il suo posto si libera.
        g.attesa_finita(id(0));
        assert_eq!(numeri(&g), [(id(1), true), (id(2), true), (id(3), true), (id(4), true)]);
        // Un'altra finisce (risposta data): la sesta si apre senza annullare nessuno.
        g.attesa_finita(id(2));
        let sesta = g.attesa(&arrivo("s6", TipoEvento::Stop, 6), &nessuno).expect("aperta");
        for a in [&attese[1], &attese[3], &attese[4], &sesta] {
            assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty));
        }
        // Una settima: di nuovo la più vecchia ancora viva.
        let _settima = g.attesa(&arrivo("s7", TipoEvento::Stop, 7), &nessuno).expect("aperta");
        assert_eq!(attese[1].risposta.try_recv(), Ok(RispostaUtente::Annulla));
        // Fuori dallo `Stop` nessuna attesa.
        assert!(g.attesa(&arrivo("s8", TipoEvento::PreToolUse, 8), &nessuno).is_none());
    }

    /// Revisione finale H1, m1: il gestore che dimentica l'attesa precedente della stessa sessione
    /// le manda `Annulla` subito, sul thread della chiamata (il ciclo eventi non ha ancora girato):
    /// così il tetto di D6 conta i thread vivi anche nel tratto prima del ponte.
    #[test]
    fn nuovo_stop_annullato_subito_dal_gestore() {
        let (g, coda) = gestore_di_prova(true);
        let nessuno = DatiEvento::default();
        let a1 = g.attesa(&arrivo("s1", TipoEvento::Stop, 10), &nessuno).expect("aperta");
        let a2 = g.attesa(&arrivo("s1", TipoEvento::Stop, 12), &nessuno).expect("aperta");
        assert_eq!(coda.lock().unwrap().len(), 2, "il ciclo eventi non ha ancora girato");
        assert_eq!(a1.risposta.try_recv(), Ok(RispostaUtente::Annulla), "la prima, subito");
        assert_eq!(a2.risposta.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(g.attese.lock().unwrap().iter().map(|(id, _, _)| *id).collect::<Vec<_>>(), [a2.id]);
    }

    /// Revisione finale H1, m5: una sessione con l'attesa aperta, scalzata oltre le 16 senza
    /// `SessionEnd`, non lascia l'attesa orfana: riceve `Annulla`, il posto si libera e «Rispondi»
    /// non resta per una riga che non c'è più.
    #[test]
    fn sessione_scalzata_annulla_la_sua_attesa() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        al_lavoro(&p, "s1", 1);
        let a = stop(&p, &g, &coda, "s1", 10).unwrap();
        assert!(p.claude_aspetta_risposta(&impronta("s1")));
        for i in 2..=17 {
            al_lavoro(&p, &format!("s{i}"), 10 + i);
        }
        assert!(stato_di(&p, "s1").is_none(), "s1 scalzata");
        assert_eq!(a.risposta.try_recv(), Ok(RispostaUtente::Annulla));
        assert!(p.claude_attese.borrow().is_empty());
        assert!(!p.claude_aspetta_risposta(&impronta("s1")));
        assert!(p.claude_casella_di(&impronta("s1")).is_none());
        // Lo stesso per una sessione che scade in silenzio con l'attesa aperta.
        let b = stop(&p, &g, &coda, "s20", 40).unwrap();
        p.claude_scadute(Instant::now() + Duration::from_secs(31 * 60));
        assert!(stato_di(&p, "s20").is_none(), "s20 scaduta");
        assert_eq!(b.risposta.try_recv(), Ok(RispostaUtente::Annulla));
        assert!(!p.claude_aspetta_risposta(&impronta("s20")));
    }

    /// H1-4: un secondo `Stop` della stessa sessione annulla il primo; resta una sola attesa, e
    /// la fine del primo nel tubo non chiude il secondo.
    #[test]
    fn nuovo_stop_annulla_il_precedente() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let a1 = stop(&p, &g, &coda, "s1", 10).unwrap();
        let a2 = stop(&p, &g, &coda, "s1", 12).unwrap();
        assert_eq!(a1.risposta.try_recv(), Ok(RispostaUtente::Annulla));
        assert_eq!(a2.risposta.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(p.claude_attese.borrow().len(), 1);
        assert_eq!(p.claude_casella_di(&impronta("s1")).unwrap().id, Some(a2.id));
        assert_eq!(g.attese.lock().unwrap().len(), 1, "nel gestore conta una volta");
        g.attesa_finita(a1.id);
        esegui(&p, &coda);
        assert_eq!(p.claude_casella_di(&impronta("s1")).unwrap().id, Some(a2.id), "la fine del primo non chiude il secondo");
        g.attesa_finita(a2.id);
        esegui(&p, &coda);
        assert!(p.claude_casella_di(&impronta("s1")).is_none());
    }

    /// H1-4: la risposta è legata a sessione e numero dell'attesa.
    #[test]
    fn risposta_a_sessione_o_id_sbagliati() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let a1 = stop(&p, &g, &coda, "s1", 10).unwrap();
        let a2 = stop(&p, &g, &coda, "s2", 11).unwrap();
        let ora = Instant::now();
        assert_eq!(p.claude_invia_risposta(&impronta("s2"), a1.id, "ciao", ora), EsitoRisposta::NonServePiu);
        assert_eq!(p.claude_invia_risposta(&impronta("s1"), a2.id, "ciao", ora), EsitoRisposta::NonServePiu);
        assert_eq!(p.claude_invia_risposta("0123456789abcdef", a1.id, "ciao", ora), EsitoRisposta::NonServePiu);
        assert_eq!(a1.risposta.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(a2.risposta.try_recv(), Err(TryRecvError::Empty));
        // Un numero già chiuso (il tubo ha finito l'attesa: il canale è caduto).
        g.attesa_finita(a1.id);
        esegui(&p, &coda);
        assert_eq!(p.claude_invia_risposta(&impronta("s1"), a1.id, "ciao", ora), EsitoRisposta::NonServePiu);
        assert_eq!(a1.risposta.try_recv(), Err(TryRecvError::Disconnected), "nulla è arrivato");
        // L'altra resta e risponde.
        assert_eq!(p.claude_casella_di(&impronta("s2")).unwrap().id, Some(a2.id));
        assert_eq!(p.claude_invia_risposta(&impronta("s2"), a2.id, "ciao", ora), EsitoRisposta::Inviata);
    }

    /// Review 2: risposto nel terminale, la risposta tardiva dall'isola non parte; lo stesso se il
    /// tubo ha già smesso di aspettare senza che il ponte lo sappia ancora.
    #[test]
    fn risposta_tardiva_non_parte() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let a = stop(&p, &g, &coda, "s1", 10).unwrap();
        p.claude_evento(ev("s1", TipoEvento::UserPromptSubmit), 11, Instant::now());
        assert_eq!(a.risposta.try_recv(), Ok(RispostaUtente::Annulla));
        assert_eq!(p.claude_invia_risposta(&impronta("s1"), a.id, "ciao", Instant::now()), EsitoRisposta::NonServePiu);
        assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty), "nessun testo parte");
        let c = p.claude_casella_di(&impronta("s1")).expect("la casella lo dice");
        assert_eq!((c.id, c.esito), (None, Some(EsitoRisposta::NonServePiu)));
        // Il primo evento della sessione la chiude.
        p.claude_evento(ev("s1", TipoEvento::PreToolUse), 12, Instant::now());
        assert!(p.claude_casella_di(&impronta("s1")).is_none());
        // Il tubo ha lasciato cadere il canale (scaduta, aiutante sparito), il ponte non lo sa ancora.
        let b = stop(&p, &g, &coda, "s2", 20).unwrap();
        let id_b = b.id;
        g.attesa_finita(id_b); // dal gestore, senza far girare la coda
        drop(b);
        assert_eq!(p.claude_invia_risposta(&impronta("s2"), id_b, "ciao", Instant::now()), EsitoRisposta::NonServePiu);
        assert_eq!(stato_di(&p, "s2"), Some(Stato::Fatto), "la sessione non va al lavoro");
    }

    /// H1-5: vuoto o troppo lungo dopo la pulizia non parte e l'attesa resta; i caratteri nascosti
    /// e di direzione si tolgono prima di partire.
    #[test]
    fn testo_vuoto_o_troppo_lungo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let a = stop(&p, &g, &coda, "s1", 10).unwrap();
        let imp = impronta("s1");
        let ora = Instant::now();
        assert_eq!(p.claude_invia_risposta(&imp, a.id, "  \u{200B} ", ora), EsitoRisposta::Vuota);
        assert_eq!(p.claude_invia_risposta(&imp, a.id, &"a".repeat(5001), ora), EsitoRisposta::TroppoLunga);
        assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty), "nulla parte");
        assert!(p.claude_aspetta_risposta(&imp), "l'attesa resta");
        assert_eq!(stato_di(&p, "s1"), Some(Stato::Fatto));
        assert_eq!(p.claude_invia_risposta(&imp, a.id, "a\r\nb\u{202E}", ora), EsitoRisposta::Inviata);
        assert_eq!(a.risposta.try_recv(), Ok(RispostaUtente::Testo("a\nb".into())));
    }

    /// D17: inviata, ma nessun evento entro 60 s: la sessione torna *fatto* e la casella lo sa;
    /// con un evento prima resta *lavora* e la casella sparisce. Nessuna sveglia a riposo.
    #[test]
    fn sessione_non_riparte_entro_60_s() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let a = stop(&p, &g, &coda, "s1", 10).unwrap();
        assert!(!p.sveglia_ripresa.running());
        let t = Instant::now();
        assert_eq!(p.claude_invia_risposta(&impronta("s1"), a.id, "ciao", t), EsitoRisposta::Inviata);
        assert!(p.sveglia_ripresa.running(), "la sveglia dei 60 s");
        // Un secondo Invio per la stessa attesa non parte e non cambia ciò che la casella dice.
        assert_eq!(p.claude_invia_risposta(&impronta("s1"), a.id, "ancora", t), EsitoRisposta::NonServePiu);
        assert_eq!(a.risposta.try_recv(), Ok(RispostaUtente::Testo("ciao".into())));
        assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty), "il secondo testo non parte");
        assert_eq!(p.claude_casella_di(&impronta("s1")).unwrap().esito, Some(EsitoRisposta::Inviata));
        p.claude_controlla_ripresa(t + Duration::from_secs(59));
        assert_eq!(stato_di(&p, "s1"), Some(Stato::Lavora), "ancora presto");
        assert!(!p.claude_casella_di(&impronta("s1")).unwrap().non_ripreso);
        p.claude_controlla_ripresa(t + Duration::from_secs(61));
        assert_eq!(stato_di(&p, "s1"), Some(Stato::Fatto), "di nuovo fatto");
        let c = p.claude_casella_di(&impronta("s1")).unwrap();
        assert_eq!((c.id, c.esito, c.non_ripreso), (None, Some(EsitoRisposta::Inviata), true));
        assert!(!p.sveglia_ripresa.running(), "nulla da controllare: nessuna sveglia");
        // Con un evento prima dei 60 s Claude è ripartito.
        let b = stop(&p, &g, &coda, "s2", 20).unwrap();
        let t2 = Instant::now();
        assert_eq!(p.claude_invia_risposta(&impronta("s2"), b.id, "ciao", t2), EsitoRisposta::Inviata);
        p.claude_evento(EventoHook { strumento: Some("Bash".into()), ..ev("s2", TipoEvento::PreToolUse) }, 21, t2 + Duration::from_secs(5));
        p.claude_controlla_ripresa(t2 + Duration::from_secs(61));
        assert_eq!(stato_di(&p, "s2"), Some(Stato::Lavora));
        assert!(p.claude_casella_di(&impronta("s2")).is_none(), "lo stato della casella sparisce");
        assert!(!p.sveglia_ripresa.running());
    }

    /// I1 (revisione finale H1): una notifica fra l'Invio e il controllo dei 60 s non prova che
    /// Claude sia ripartito. Né l'`idle_prompt` (Claude Code lo manda circa 60 s dopo la fine del
    /// turno, proprio quando il risveglio è fallito) né una notifica ignorata (`auth_success`)
    /// cancellano ciò che la casella dice o il controllo: allo scadere «Claude non ha ripreso».
    /// Dopo l'`idle_prompt` la sessione resta come la mette `ricevi` (ti aspetta); dopo quella
    /// ignorata torna com'era (fatto), invece di restare «lavora» per finta.
    #[test]
    fn notifica_dopo_l_invio_non_cancella_il_controllo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let casi = [("s1", "idle_prompt", Stato::TiAspetta), ("s2", "auth_success", Stato::Fatto)];
        let mut sequenza = 10;
        for (sessione, notifica, dopo) in casi {
            let a = stop(&p, &g, &coda, sessione, sequenza).unwrap();
            let t = Instant::now();
            assert_eq!(p.claude_invia_risposta(&impronta(sessione), a.id, "ciao", t), EsitoRisposta::Inviata);
            let n = EventoHook { notifica: Some(notifica.into()), ..ev(sessione, TipoEvento::Notification) };
            p.claude_evento(n, sequenza + 1, t + Duration::from_secs(30));
            let c = p.claude_casella_di(&impronta(sessione)).expect("la casella resta");
            assert_eq!((c.esito, c.non_ripreso), (Some(EsitoRisposta::Inviata), false), "{notifica}");
            assert!(p.sveglia_ripresa.running(), "{notifica}: il controllo resta armato");
            p.claude_controlla_ripresa(t + Duration::from_secs(59));
            assert!(!p.claude_casella_di(&impronta(sessione)).unwrap().non_ripreso, "{notifica}: ancora presto");
            p.claude_controlla_ripresa(t + Duration::from_secs(61));
            let c = p.claude_casella_di(&impronta(sessione)).expect("la casella lo dice");
            assert_eq!((c.id, c.esito, c.non_ripreso), (None, Some(EsitoRisposta::Inviata), true), "{notifica}");
            assert_eq!(stato_di(&p, sessione), Some(dopo), "{notifica}");
            assert!(!p.sveglia_ripresa.running(), "{notifica}");
            sequenza += 10;
        }
    }

    /// I1, precisazione del controllore: una domanda nuova dopo l'Invio (`elicitation_dialog`,
    /// `agent_needs_input`) dice che Claude HA ripreso: lo stato dopo l'Invio si chiude e allo
    /// scadere la casella non dice «non ha ripreso»; la sessione aspetta la risposta alla domanda.
    #[test]
    fn domanda_nuova_dopo_l_invio_conta_come_ripresa() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let mut sequenza = 10;
        for (sessione, notifica) in [("s1", "elicitation_dialog"), ("s2", "agent_needs_input")] {
            let a = stop(&p, &g, &coda, sessione, sequenza).unwrap();
            let t = Instant::now();
            assert_eq!(p.claude_invia_risposta(&impronta(sessione), a.id, "ciao", t), EsitoRisposta::Inviata);
            let n = EventoHook { notifica: Some(notifica.into()), ..ev(sessione, TipoEvento::Notification) };
            p.claude_evento(n, sequenza + 1, t + Duration::from_secs(30));
            p.claude_controlla_ripresa(t + Duration::from_secs(61));
            assert!(
                p.claude_casella_di(&impronta(sessione)).is_none_or(|c| !c.non_ripreso),
                "{notifica}: nessun «non ha ripreso»"
            );
            assert!(p.claude_casella_di(&impronta(sessione)).is_none(), "{notifica}: lo stato dopo l'Invio si chiude");
            assert_eq!(stato_di(&p, sessione), Some(Stato::TiAspetta), "{notifica}");
            sequenza += 10;
        }
        assert!(!p.sveglia_ripresa.running());
    }

    /// Il codice di produzione di `crates/assistente/src` (P19): ogni file fino al primo `mod test`,
    /// senza gli elementi marcati `#[cfg(test)]` sopra di lui e senza `test_ui.rs`, che esiste solo
    /// nei test.
    fn sorgente_di_produzione() -> Vec<(String, String)> {
        fn raccogli(d: &Path, v: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    raccogli(&p, v);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    v.push(p);
                }
            }
        }
        let radice = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut file = Vec::new();
        raccogli(&radice, &mut file);
        file.sort();
        file.into_iter()
            .filter(|f| f.file_name().is_some_and(|n| n != "test_ui.rs"))
            .map(|f| (f.strip_prefix(&radice).unwrap().display().to_string(), senza_test(&std::fs::read_to_string(&f).unwrap())))
            .collect()
    }

    /// `mod test` in testa a una riga (non `mod test_ui`).
    fn apre_mod_test(riga: &str) -> bool {
        ["mod test", "pub mod test", "pub(crate) mod test"]
            .iter()
            .any(|inizio| riga.strip_prefix(inizio).is_some_and(|resto| resto.starts_with([' ', '{', ';'])))
    }

    fn senza_test(testo: &str) -> String {
        let mut fuori = String::new();
        let mut righe = testo.lines().peekable();
        while let Some(r) = righe.next() {
            if apre_mod_test(r) {
                break;
            }
            if r.trim() == "#[cfg(test)]" {
                if righe.peek().is_some_and(|prossima| apre_mod_test(prossima)) {
                    break;
                }
                // L'elemento marcato: fino alla graffa che chiude (o al `;` di una riga sola).
                let mut profondita = 0i32;
                let mut aperto = false;
                for r in righe.by_ref() {
                    if !aperto && r.trim_start().starts_with("#[") {
                        continue;
                    }
                    for c in r.chars() {
                        match c {
                            '{' => {
                                profondita += 1;
                                aperto = true;
                            }
                            '}' => profondita -= 1,
                            _ => {}
                        }
                    }
                    if (aperto && profondita <= 0) || (!aperto && r.trim_end().ends_with(';')) {
                        break;
                    }
                }
                continue;
            }
            fuori.push_str(r);
            fuori.push('\n');
        }
        fuori
    }

    /// H1-3: `RispostaUtente::Testo` nasce in un solo punto, dentro `claude_invia_risposta`, e
    /// questa ha un solo chiamante, il callback `rispondi` della casella (Task 6).
    #[test]
    fn unico_produttore_del_testo() {
        let sorgente = sorgente_di_produzione();
        assert!(sorgente.iter().any(|(f, _)| f.ends_with("con_claude.rs")), "letti: {}", sorgente.len());
        assert!(sorgente.iter().all(|(f, _)| !f.ends_with("test_ui.rs")));
        let ago = concat!("RispostaUtente::", "Testo(");
        let dove: Vec<&str> = sorgente.iter().flat_map(|(f, s)| s.matches(ago).map(move |_| f.as_str())).collect();
        assert_eq!(dove.len(), 1, "{dove:?}");
        let (_, con_claude) = sorgente.iter().find(|(f, _)| f.ends_with("con_claude.rs")).unwrap();
        let definizione = concat!("fn claude_invia_", "risposta(");
        let inizio = con_claude.find(definizione).expect("la definizione");
        let corpo = &con_claude[inizio..];
        let corpo = &corpo[..corpo.find("\n    }\n").expect("la fine della funzione")];
        assert!(corpo.contains(ago), "il testo nasce dentro claude_invia_risposta");
        let chiamata = concat!("claude_invia_", "risposta(");
        let chiamate: usize = sorgente.iter().map(|(_, s)| s.matches(chiamata).count() - s.matches(definizione).count()).sum();
        assert_eq!(chiamate, 1, "un solo chiamante: il callback `rispondi` della casella (ponte.rs)");
        let chi: Vec<&str> =
            sorgente.iter().filter(|(_, s)| s.matches(chiamata).count() > s.matches(definizione).count()).map(|(f, _)| f.as_str()).collect();
        assert_eq!(chi, ["ponte.rs"], "il chiamante sta in ponte.rs");
        // Il controllo esclude davvero i test: questo modulo ne contiene.
        assert!(!con_claude.contains(concat!("fn unico_produttore_", "del_testo")));
    }

    /// H1-2: isola non apre mai il tubo come cliente (solo l'aiutante lanciato da Claude Code
    /// scrive a Claude). `ricerca::Destinazione` non è quella del tubo: gli aghi su `Destinazione`
    /// sono quelli che la indicano davvero (il percorso, il campo `server_atteso`, gli `use`).
    #[test]
    fn isola_non_apre_il_tubo_come_cliente() {
        let sorgente = sorgente_di_produzione();
        for (file, s) in &sorgente {
            for ago in [
                concat!("tubo::", "collega"),
                concat!("tubo::", "Destinazione"),
                concat!("tubo::", "Canale"),
                concat!("use claude_hook::tubo::{", "Canale"),
                concat!("Canale", "::"),
                concat!("server_", "atteso"),
                concat!("claude_hook::", "aiutante"),
                concat!("barra::", "esegui"),
                // m10 (revisione finale H1): con un import a glob `collega(` e `Destinazione {`
                // passerebbero senza prefisso.
                concat!("tubo::", "*"),
                concat!("claude_hook::", "*"),
            ] {
                assert!(!s.contains(ago), "{file} contiene {ago}");
            }
            // Negli `use` di `claude_hook` non entrano i nomi del cliente, né un glob.
            for gruppo in s.split("use claude_hook::").skip(1) {
                let gruppo = gruppo.split(';').next().unwrap_or_default();
                assert!(!gruppo.contains('*'), "{file}: import a glob da claude_hook: {gruppo}");
                for nome in ["Destinazione", "Canale", "collega"] {
                    assert!(!gruppo.split(|c: char| !c.is_alphanumeric() && c != '_').any(|p| p == nome), "{file}: {gruppo}");
                }
            }
        }
    }

    /// D19: con l'attesa la voce «Claude ha finito» ha «Rispondi» prima di «Apri il terminale»,
    /// senza solo il terminale; «Rispondi» apre il pannello sulla casella come
    /// `DallaPillola::Risposta`.
    #[test]
    fn rispondi_nella_coda() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let (g, coda) = gestore_di_prova(true);
        p.claude_evento(ev("s0", TipoEvento::PermissionRequest), 1, Instant::now());
        al_lavoro(&p, "s1", 2);
        let a = stop(&p, &g, &coda, "s1", 10).unwrap();
        let fatto = claude::id_voci("s1")[2].clone();
        let pulsanti = |p: &Ponte| p.attese.borrow().voce(&fatto).map(|v| v.pulsanti.clone());
        let terminale = Pulsante::new(PULSANTE_TERMINALE, "Apri il terminale");
        assert_eq!(pulsanti(&p), Some(vec![Pulsante::new(PULSANTE_RISPONDI, "Rispondi"), terminale.clone()]));
        // Senza attesa (il segnale spento) solo il terminale.
        let (spento, coda_spento) = gestore_di_prova(false);
        al_lavoro(&p, "s2", 3);
        assert!(stop(&p, &spento, &coda_spento, "s2", 11).is_none());
        let fatto_s2 = claude::id_voci("s2")[2].clone();
        assert_eq!(p.attese.borrow().voce(&fatto_s2).map(|v| v.pulsanti.clone()), Some(vec![terminale.clone()]));
        // Pannello chiuso: il prossimo si apre come per `DallaPillola::Risposta`.
        p.azione(&fatto, PULSANTE_RISPONDI);
        assert_eq!(p.vista_richiesta.get(), Some("agenti"));
        assert_eq!(p.sessione_richiesta.borrow().as_deref(), Some(impronta("s1").as_str()));
        let dimentica = |p: &Ponte| {
            p.vista_richiesta.set(None);
            p.sessione_richiesta.borrow_mut().take();
        };
        dimentica(&p);
        p.chiedi_risposta(&impronta("s1"));
        assert_eq!((p.vista_richiesta.get(), p.sessione_richiesta.borrow().clone()), (Some("agenti"), Some(impronta("s1"))));
        dimentica(&p);
        // Pannello aperto (sulla Coda): passa alla pagina Agenti con la riga della sessione scelta.
        let pannello = con_pannello(&p);
        pannello.set_vista("coda".into());
        p.vista_cambiata(&pannello);
        p.azione(&fatto, PULSANTE_RISPONDI);
        assert_eq!(pannello.get_vista(), "agenti");
        let fuoco = pannello.get_elenco_fuoco();
        assert!(fuoco > 0, "non la prima riga (chi aspetta un permesso)");
        assert_eq!(p.elenco_righe.row_data(fuoco as usize).map(|r| r.id.to_string()), Some(impronta("s1")));
        // Attesa chiusa: solo il terminale.
        g.attesa_finita(a.id);
        esegui(&p, &coda);
        assert_eq!(pulsanti(&p), Some(vec![terminale]));
    }

    /// D19: il clic sulla pillola che mostra il fatto di una sessione con l'attesa apre la casella;
    /// senza attesa la pagina Agenti come prima. Narrator lo dice.
    #[test]
    fn clic_sulla_pillola_apre_la_casella() {
        use crate::arbitro::Mostra;
        use crate::ponte::DallaPillola;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        al_lavoro(&p, "s1", 1);
        let a = stop(&p, &g, &coda, "s1", 10).unwrap();
        assert!(matches!(p.mostrato.borrow().as_ref().map(|v| v.mostra.clone()), Some(Mostra::Fatto { .. })));
        assert_eq!(p.apertura_dalla_pillola(pillola.get_attivita_visibile()), DallaPillola::Risposta(impronta("s1")));
        assert_eq!(pillola.get_nome_attivita(), "Claude ha finito, progetto-a. Invio per rispondere.");
        g.attesa_finita(a.id);
        esegui(&p, &coda);
        assert_eq!(p.apertura_dalla_pillola(pillola.get_attivita_visibile()), DallaPillola::Vista("agenti"));
        assert_eq!(pillola.get_nome_attivita(), "progetto-a, ha finito");
    }

    /// Review Focus 5: uscendo da isola (o chiudendo il tubo) ogni attesa riceve `Annulla` o il
    /// suo canale cade; nessuna resta.
    #[test]
    fn uscita_di_isola_chiude_le_attese() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (g, coda) = gestore_di_prova(true);
        let a1 = stop(&p, &g, &coda, "s1", 10).unwrap();
        let a2 = stop(&p, &g, &coda, "s2", 11).unwrap();
        p.claude_ferma_tubo();
        for a in [&a1, &a2] {
            assert!(matches!(a.risposta.try_recv(), Ok(RispostaUtente::Annulla) | Err(TryRecvError::Disconnected)));
        }
        assert!(p.claude_attese.borrow().is_empty());
        assert!(p.claude_casella_di(&impronta("s1")).is_none() && p.claude_casella_di(&impronta("s2")).is_none());
        assert_eq!(p.claude_invia_risposta(&impronta("s1"), a1.id, "ciao", Instant::now()), EsitoRisposta::NonServePiu);
    }

    // -----------------------------------------------------------------------------------------
    // H1, Task 6: la casella nella pagina Agenti e la riga in Impostazioni.

    /// Ruling del controllore (H1-17, D18): spegnere «Rispondi a Claude dall'isola» salva
    /// `claude.rispondi`, spegne il segnale e annulla le attese aperte (come `claude_ferma_tubo`);
    /// `settings.json` resta identico byte per byte. Riacceso, il segnale torna e si risponde di
    /// nuovo.
    #[test]
    fn spegnere_rispondi_annulla_le_attese() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let d = tempfile::tempdir().unwrap();
        let cx = contesto_di_prova(&d);
        std::fs::write(&cx.file, "{}").unwrap();
        p.prepara_collegamento(&cx).unwrap();
        assert!(matches!(p.conferma_collegamento(&cx), Ok(collegamento::Esito::Scritto)));
        let scritto = std::fs::read(&cx.file).unwrap();
        let (g, coda) = gestore_con(p.claude_rispondi.clone());
        al_lavoro(&p, "s1", 1);
        let a = stop(&p, &g, &coda, "s1", 10).expect("attesa aperta");
        p.cambia_rispondi_in(&cx, false);
        assert!(!p.casa().config().claude.rispondi, "salvato");
        assert!(!p.claude_rispondi.load(Ordering::SeqCst), "il segnale spento");
        assert_eq!(a.risposta.try_recv(), Ok(RispostaUtente::Annulla), "l'attesa aperta annullata");
        assert!(p.claude_attese.borrow().is_empty() && p.claude_casella_di(&impronta("s1")).is_none());
        assert_eq!(std::fs::read(&cx.file).unwrap(), scritto, "settings.json non si tocca");
        al_lavoro(&p, "s2", 20);
        assert!(stop(&p, &g, &coda, "s2", 21).is_none(), "spento: nessuna attesa nuova");
        p.cambia_rispondi_in(&cx, true);
        assert!(p.casa().config().claude.rispondi && p.claude_rispondi.load(Ordering::SeqCst), "riacceso");
        assert!(stop(&p, &g, &coda, "s2", 22).is_some(), "riacceso si risponde (la prova può fallire)");
        assert_eq!(std::fs::read(&cx.file).unwrap(), scritto);
    }

    /// D15 e il callback `rispondi` (P15): la casella si scrive solo a pagina Agenti aperta, per la
    /// riga scelta; Invio dal pannello porta il testo all'attesa, che si chiude («Inviata. Claude
    /// riparte.», testo svuotato). Un numero d'attesa illeggibile vale «non serve più» e nulla parte.
    #[test]
    fn casella_dal_pannello() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let pannello = con_pannello(&p);
        let (g, coda) = gestore_di_prova(true);
        al_lavoro(&p, "s1", 1);
        let a = stop(&p, &g, &coda, "s1", 10).unwrap();
        assert!(!pannello.get_agenti_risposta().presente, "a pagina chiusa non si scrive");
        pannello.set_vista("agenti".into());
        p.vista_cambiata(&pannello);
        let r = pannello.get_agenti_risposta();
        assert_eq!((r.presente, r.impronta.to_string(), r.id.to_string()), (true, impronta("s1"), a.id.to_string()));
        assert_eq!(r.nome, "Rispondi a Claude, progetto-a");
        // Illeggibile: nulla parte, e con l'attesa ancora aperta la casella resta com'era (nessuna
        // nota «non serve più»: l'attesa giusta c'è ancora e si può rispondere).
        pannello.set_risposta_testo("ciao".into());
        pannello.invoke_rispondi(impronta("s1").into(), "x7".into(), "ciao".into());
        assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty), "nessun byte");
        assert!(p.claude_aspetta_risposta(&impronta("s1")), "l'attesa resta");
        let r = pannello.get_agenti_risposta();
        assert_eq!((r.id.to_string(), r.nota.as_str(), r.inviata), (a.id.to_string(), "", false), "la casella aperta, senza nota");
        // Troppo lungo per Rust (caratteri dopo la pulizia; Slint conta i grafemi, qui la metà): nulla
        // parte, l'attesa resta e la casella lo dice finché il testo è quello.
        let lungo = "👍🏽".repeat(2600);
        pannello.set_risposta_testo(lungo.as_str().into());
        pannello.invoke_rispondi(impronta("s1").into(), a.id.to_string().into(), lungo.as_str().into());
        assert_eq!(a.risposta.try_recv(), Err(TryRecvError::Empty), "nessun byte");
        assert!(p.claude_aspetta_risposta(&impronta("s1")));
        assert_eq!(pannello.get_risposta_respinta(), lungo.as_str());
        pannello.set_risposta_testo("ciao".into());
        // Giusto: parte, la casella diventa la nota e il testo si svuota.
        pannello.invoke_rispondi(impronta("s1").into(), a.id.to_string().into(), "ciao".into());
        assert_eq!(a.risposta.try_recv(), Ok(RispostaUtente::Testo("ciao".into())));
        let r = pannello.get_agenti_risposta();
        assert_eq!((r.id.as_str(), r.nota.as_str(), r.inviata), ("", "Inviata. Claude riparte.", true));
        assert_eq!(pannello.get_risposta_testo(), "", "il testo si svuota con l'attesa chiusa");
        // Un secondo Invio vecchio: non serve più, nessun byte.
        pannello.invoke_rispondi(impronta("s1").into(), a.id.to_string().into(), "ancora".into());
        assert_eq!(pannello.get_agenti_risposta().nota, "Inviata. Claude riparte.");
        // Un'attesa nuova di un'altra sessione, scelta in Slint: Rust riscrive la sua casella.
        let b = stop(&p, &g, &coda, "s2", 20).unwrap();
        let riga_b = p.elenco_righe.iter().position(|r| r.id == impronta("s2")).unwrap();
        pannello.set_elenco_fuoco(riga_b as i32);
        pannello.invoke_agenti_riga_scelta(impronta("s2").into());
        let r = pannello.get_agenti_risposta();
        assert_eq!((r.impronta.to_string(), r.id.to_string()), (impronta("s2"), b.id.to_string()));
    }

    /// D19 + spec §2.4: dalla pillola (o da «Rispondi» della Coda) il pannello si apre sulla riga
    /// della sessione col fuoco nella casella; dalla ricerca la riga è scelta ma il fuoco no.
    #[test]
    fn dalla_pillola_il_fuoco_nella_casella() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let (g, coda) = gestore_di_prova(true);
        al_lavoro(&p, "s0", 1);
        al_lavoro(&p, "s1", 2);
        let _a = stop(&p, &g, &coda, "s1", 10).unwrap();
        p.chiedi_risposta(&impronta("s1"));
        let pannello = crate::Pannello::new().unwrap();
        p.riempi(&pannello);
        p.pannello_aperto(&pannello);
        let fuoco = pannello.get_elenco_fuoco();
        assert_eq!(p.elenco_righe.row_data(fuoco as usize).map(|r| r.id.to_string()), Some(impronta("s1")));
        assert_eq!(pannello.get_elenco_lato(), 2, "il fuoco nella casella (il lato 2 di Agenti)");
        // Dalla ricerca: la riga sì, il fuoco resta sulla riga. Una sessione più urgente (errore)
        // sta prima, così la riga scelta non è la prima per caso (m8).
        p.claude_evento(ev("s9", TipoEvento::StopFailure), 30, Instant::now());
        p.pannello_chiuso();
        p.chiedi_vista("agenti");
        let pannello = crate::Pannello::new().unwrap();
        p.riempi(&pannello);
        p.pannello_aperto(&pannello);
        assert_ne!(p.elenco_righe.row_data(0).map(|r| r.id.to_string()), Some(impronta("s1")), "s1 non è la prima riga");
        p.chiedi_sessione(&impronta("s1"));
        let fuoco = pannello.get_elenco_fuoco();
        assert!(fuoco > 0, "la riga di s1, non la prima");
        assert_eq!(p.elenco_righe.row_data(fuoco as usize).map(|r| r.id.to_string()), Some(impronta("s1")), "la riga scelta");
        assert_eq!(pannello.get_elenco_lato(), 0);
    }
}
