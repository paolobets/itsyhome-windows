//! I due processi dell'agente disco, avviati da isola: il motore, che legge, e quello delle azioni ([`azioni`](super::azioni)).
//! Sono questo stesso programma con un altro primo argomento, e parlano una riga JSON per volta su stdin e stdout.
//!
//! - **Uno solo per volta**, qualunque sia: lo tiene [`Turno`]. Finché non è uscito davvero non ne parte un altro.
//! - **Il motore si può terminare**, dalla sua maniglia, se non esce entro il limite: non scrive niente di chi usa il PC, e
//!   il suo indice regge un'uscita a metà. **Quello delle azioni mai**: può avere un file in mano. Si chiude il suo stdin, e
//!   si aspetta.
//! - Di ciò che dicono non si scrive mai niente nei registri di diagnosi: porta nomi e percorsi.
//!
//! Per ogni processo due thread: uno scrive le righe allo stdin, così chi comanda non si blocca su una pipe piena; l'altro
//! legge lo stdout senza sosta e poi raccoglie il processo. Le novità arrivano su quest'ultimo.
//!
//! Pagine ufficiali, lette il 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/…):
//! - `CREATE_NO_WINDOW` (procthread/process-creation-flags): 0x08000000, «is a console application that is being run without
//!   a console window»; «ignored if the application is not a console application». Serve alle versioni di sviluppo.
//! - `TerminateProcess` (api/processthreadsapi/nf-processthreadsapi-terminateprocess), che è `Child::kill`: «is asynchronous;
//!   it initiates termination and returns immediately». Dopo si aspetta ancora.
//! - `GetSystemMetrics` (api/winuser/nf-winuser-getsystemmetrics), `SM_SHUTTINGDOWN`: «Nonzero if the current session is
//!   shutting down; otherwise, 0».

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use disco::indice::Blocco;
use disco::motore::ARGOMENTO;
use disco::perimetro::{risolto, Perimetro};
use disco_protocollo::{evento_da_riga, riga_da_comando, Codice, Comando, Esito, Evento, Quale, Richiesta, RIGA_MASSIMA, VERSIONE};

use super::config::{protezioni, Letta};
use super::{richiesta, CartellaNota, Sistema};

/// Quanto si lascia a un motore che deve uscire, prima di terminarlo: da solo ci mette meno di due secondi.
pub const PAZIENZA: Duration = Duration::from_secs(5);
/// Quanto può restare un motore che non serve più, prima di terminarlo.
pub const GUARDIA: Duration = Duration::from_secs(30);
/// Lo stesso per uno che ha già dato l'esito: intanto riscrive l'indice, e su un disco lento può volerci di più.
pub const PULIZIA: Duration = Duration::from_secs(3 * 60);
/// Una riga più lunga non è un esito vero, che pesa alcuni MB: è un processo guasto, e riempirebbe la memoria.
pub const RIGA_DEL_FIGLIO: usize = 64 << 20;
/// Ogni quanto si guarda se un processo che ha già chiuso lo stdout è uscito.
const FRA_DUE_SGUARDI: Duration = Duration::from_millis(20);

/// I limiti di un giro: nelle prove sono altri.
#[derive(Clone, Copy)]
pub struct Modi {
    /// Per uscire dopo aver chiuso lo stdout.
    pub pazienza: Duration,
    /// Per uscire dopo l'`Esito`: intanto riscrive l'indice.
    pub dopo_esito: Duration,
    /// Per uscire quando il [`Giro`] si lascia cadere.
    pub dopo_drop: Duration,
    /// Byte di una riga dello stdout.
    pub riga: usize,
    /// Se Windows sta chiudendo la sessione.
    pub sessione_si_chiude: fn() -> bool,
}

impl Default for Modi {
    fn default() -> Self {
        Self { pazienza: PAZIENZA, dopo_esito: PULIZIA, dopo_drop: GUARDIA, riga: RIGA_DEL_FIGLIO, sessione_si_chiude }
    }
}

fn sessione_si_chiude() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: nessun puntatore.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

/// Chi avvia un processo: nelle prove è finto.
pub trait Avviatore: Send + Sync {
    /// `argomento` è il primo.
    fn avvia(&self, argomento: &str) -> io::Result<Box<dyn Figlio>>;
}

/// Un processo avviato.
pub trait Figlio: Send {
    /// Una volta sola. Lasciandolo cadere si chiude.
    fn stdin(&mut self) -> Option<Box<dyn Write + Send>>;
    /// Una volta sola.
    fn stdout(&mut self) -> Option<Box<dyn Read + Send>>;
    /// Se è uscito, senza aspettare.
    fn uscito(&mut self) -> io::Result<bool>;
    /// Lo termina. Solo per il motore.
    fn termina(&mut self);
}

/// Avvia questo stesso programma.
pub struct QuestoProgramma;

impl Avviatore for QuestoProgramma {
    fn avvia(&self, argomento: &str) -> io::Result<Box<dyn Figlio>> {
        Ok(Box::new(comando(&std::env::current_exe()?, argomento).spawn()?))
    }
}

/// L'argomento per primo e da solo: altrimenti partirebbe un'altra isola.
pub(crate) fn comando(programma: &Path, argomento: &str) -> Command {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let mut c = Command::new(programma);
    c.arg(argomento).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
    c
}

impl Figlio for Child {
    fn stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        self.stdin.take().map(|s| Box::new(s) as _)
    }

    fn stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        self.stdout.take().map(|s| Box::new(s) as _)
    }

    fn uscito(&mut self) -> io::Result<bool> {
        self.try_wait().map(|stato| stato.is_some())
    }

    fn termina(&mut self) {
        // Se non riesce è già uscito.
        let _ = self.kill();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chi {
    Motore,
    Azioni,
}

/// Perché un processo non è partito.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonParte {
    /// Ce n'è già uno: questo.
    Occupato(Chi),
    /// isola si sta chiudendo, o sta per aggiornarsi.
    Chiuso,
    /// Nessuna delle cartelle da guardare si trova.
    NessunaCartella,
    /// Ciò che si chiede non sta in una riga: troppe cartelle, o troppi file insieme.
    TroppoLunga,
    NonAvviato,
}

/// Un panico altrove non deve bloccare la chiusura.
pub(super) fn blocca<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Un processo in corso, visto da chi lo comanda e da chi lo segue.
pub(super) struct Vivo {
    chi: Chi,
    figlio: Mutex<Box<dyn Figlio>>,
    /// Verso chi scrive lo stdin; toglierlo lo chiude, dopo ciò che è già in coda.
    invio: Mutex<Option<Sender<String>>>,
    /// Lo sta chiudendo isola: di com'è finito non si dice niente. Se no un giro chiuso a metà sembrerebbe finito male.
    muto: AtomicBool,
    /// Uscito, e chi lo seguiva ha finito con lui.
    finito: Mutex<bool>,
    cambiato: Condvar,
}

impl Vivo {
    /// `false` = lo stdin è già chiuso.
    pub fn manda(&self, riga: String) -> bool {
        blocca(&self.invio).as_ref().is_some_and(|i| i.send(riga).is_ok())
    }

    pub fn aperto(&self) -> bool {
        blocca(&self.invio).is_some()
    }

    pub fn chiudi_stdin(&self) {
        blocca(&self.invio).take();
    }

    /// Per chi lo segue: aspetta che esca. Oltre `limite` lo termina; `None` = si aspetta e basta.
    pub fn raccogli(&self, limite: Option<Duration>) {
        let da = Instant::now();
        // Un errore non dice che è uscito.
        while !matches!(blocca(&self.figlio).uscito(), Ok(true)) {
            if limite.is_some_and(|l| da.elapsed() >= l) {
                self.termina();
            }
            thread::sleep(FRA_DUE_SGUARDI);
        }
    }

    /// Da qui in poi il posto è libero.
    fn segna_finito(&self) {
        *blocca(&self.finito) = true;
        self.cambiato.notify_all();
    }

    fn finito(&self) -> bool {
        *blocca(&self.finito)
    }

    fn aspetta(&self, entro: Duration) -> bool {
        let finito = blocca(&self.finito);
        *self.cambiato.wait_timeout_while(finito, entro, |f| !*f).unwrap_or_else(PoisonError::into_inner).0
    }

    /// Il processo delle azioni non si termina mai.
    fn termina(&self) {
        if self.chi == Chi::Motore {
            blocca(&self.figlio).termina();
        }
    }

    /// Chiude lo stdin e aspetta. `true` = è uscito. Scaduto `entro` il motore si termina, e si aspetta al più altrettanto; con
    /// le azioni è `false`, e si può richiamare.
    fn chiudi(&self, entro: Duration) -> bool {
        self.muto.store(true, Ordering::SeqCst);
        self.chiudi_stdin();
        if self.aspetta(entro) {
            return true;
        }
        self.termina();
        self.chi == Chi::Motore && self.aspetta(entro)
    }
}

/// Tiene il posto di un processo finché non è uscito, comunque finisca il thread che lo segue: anche con un panico.
pub(super) struct FinoAllUscita {
    pub vivo: Arc<Vivo>,
    /// Quello di [`Vivo::raccogli`].
    pub limite: Option<Duration>,
}

impl Drop for FinoAllUscita {
    fn drop(&mut self) {
        self.vivo.chiudi_stdin();
        self.vivo.raccogli(self.limite);
        self.vivo.segna_finito();
    }
}

/// Il posto dell'unico processo in corso. Le copie sono lo stesso posto.
#[derive(Clone, Default)]
pub struct Turno(Arc<Mutex<Posto>>);

#[derive(Default)]
struct Posto {
    /// Chi lo segue lo tiene in vita finché non è uscito.
    chi: Weak<Vivo>,
    chiuso: bool,
}

impl Posto {
    fn in_corso(&self) -> Option<Arc<Vivo>> {
        self.chi.upgrade().filter(|v| !v.finito())
    }
}

impl Turno {
    #[cfg(test)]
    pub fn in_corso(&self) -> Option<Chi> {
        blocca(&self.0).in_corso().map(|v| v.chi)
    }

    /// Avvia un processo, se il posto è libero, e dà il suo stdout. Chi lo riceve lo mette subito in un
    /// [`FinoAllUscita`], e lo segue fino in fondo.
    pub(super) fn prendi(&self, chi: Chi, avviatore: &dyn Avviatore, argomento: &str) -> Result<(Arc<Vivo>, Box<dyn Read + Send>), NonParte> {
        let mut posto = blocca(&self.0);
        if posto.chiuso {
            return Err(NonParte::Chiuso);
        }
        if let Some(v) = posto.in_corso() {
            return Err(NonParte::Occupato(v.chi));
        }
        let mut figlio = avviatore.avvia(argomento).map_err(|_| NonParte::NonAvviato)?;
        // Se qualcosa manca lo stdin si chiude, e lui esce da solo.
        let (Some(stdin), Some(stdout)) = (figlio.stdin(), figlio.stdout()) else { return Err(NonParte::NonAvviato) };
        let (invio, righe) = mpsc::channel();
        filo("disco-scrittore", move || scrivi_tutto(stdin, righe))?;
        let vivo = Arc::new(Vivo { chi, figlio: Mutex::new(figlio), invio: Mutex::new(Some(invio)), muto: AtomicBool::new(false), finito: Mutex::new(false), cambiato: Condvar::new() });
        posto.chi = Arc::downgrade(&vivo);
        Ok((vivo, stdout))
    }

    /// Per l'uscita e l'aggiornamento: da qui in poi non parte più niente, e ciò che è in corso si chiude. `true` = non c'è più
    /// nessun processo. `false` = un'azione ha ancora un file in mano: si aspetta ancora, richiamandola. Dura al più il doppio
    /// di `entro`.
    pub fn chiudi(&self, entro: Duration) -> bool {
        let in_corso = {
            let mut posto = blocca(&self.0);
            posto.chiuso = true;
            posto.in_corso()
        };
        in_corso.is_none_or(|v| v.chiudi(entro))
    }
}

/// Quello di isola.
pub fn turno() -> Turno {
    static TURNO: OnceLock<Turno> = OnceLock::new();
    TURNO.get_or_init(Turno::default).clone()
}

pub(super) fn filo(nome: &str, corpo: impl FnOnce() + Send + 'static) -> Result<thread::JoinHandle<()>, NonParte> {
    thread::Builder::new().name(nome.into()).spawn(corpo).map_err(|_| NonParte::NonAvviato)
}

/// Una riga per messaggio; a canale chiuso, o se non legge più nessuno, chiude lo stdin.
fn scrivi_tutto(mut stdin: Box<dyn Write + Send>, righe: mpsc::Receiver<String>) {
    for mut riga in righe {
        riga.push('\n');
        if stdin.write_all(riga.as_bytes()).and_then(|()| stdin.flush()).is_err() {
            return;
        }
    }
}

/// La prossima riga dello stdout di un nostro processo. `None` = è finito. Una troncata, o più lunga di `tetto`, non vale.
pub(super) fn prossima<'a>(stdout: &mut impl BufRead, riga: &'a mut Vec<u8>, tetto: usize) -> Option<Result<&'a str, Codice>> {
    riga.clear();
    if stdout.by_ref().take(tetto as u64).read_until(b'\n', riga).ok()? == 0 {
        return None;
    }
    Some(std::str::from_utf8(riga).ok().filter(|r| r.ends_with('\n')).ok_or(Codice::RigaNonValida))
}

/// Ciò che si chiede al motore, dalla configurazione letta. Lo stesso perimetro vale per le azioni.
#[derive(Clone)]
pub struct Preparata {
    /// Anche il perimetro di [`Azioni`](super::azioni::Azioni).
    pub richiesta: Richiesta,
    /// Quali cartelle da guardare non si trovano, come posto in `guarda` della configurazione: si saltano, e lo si dice.
    pub saltate: Vec<usize>,
    /// Per ogni radice della richiesta, il suo posto in `guarda`.
    radici: Vec<usize>,
    protette: super::config::Protezioni,
}

/// Prepara un giro, o il perimetro di un'azione. `dati` è la cartella di [`cartella_dati`](super::cartella_dati). La
/// configurazione va riletta subito prima: le cartelle valgono dove portavano allora. Interroga i dischi: fuori dal thread
/// dell'interfaccia.
pub fn prepara(letta: &Letta, dati: &Path, s: &dyn Sistema) -> Preparata {
    let config = letta.config();
    let (mut radici, mut trovate, mut saltate) = (Vec::new(), Vec::new(), Vec::new());
    for (posto, dove) in letta.guarda().into_iter().enumerate() {
        match dove {
            Some(p) => {
                radici.push(p.to_owned());
                trovate.push(posto);
            }
            None => saltate.push(posto),
        }
    }
    let protette = protezioni(config, Some(letta));
    let mut r = Richiesta {
        escluse: protette.escluse.percorsi.clone(),
        cloud: protette.cloud.percorsi.clone(),
        // È stata creata da isola, e risolta: è un testo.
        dati: dati.to_string_lossy().into_owned(),
        minimo_byte: u64::from(config.soglie.doppioni_kb) * 1024,
        ..richiesta(radici)
    };
    // Gli scaricati si elencano solo se la loro cartella è fra quelle da guardare: se no il motore rifiuterebbe tutto.
    let l = s.luoghi();
    let scaricati = s.nota(CartellaNota::Download).and_then(|p| risolto((l.risolvi)(&p).ok()?)).and_then(|(p, _)| p.to_str().map(str::to_owned));
    if let Some(p) = scaricati {
        r.scaricati = vec![p];
        let di_sistema = l.sistema.as_deref().unwrap_or_default();
        if Perimetro::nuovo(&r, di_sistema, l.fissa, l.risolvi, &*l.esiste, l.file_system).is_err_and(|e| matches!(e.quale, Some(Quale::Scaricati(_)))) {
            r.scaricati.clear();
        }
    }
    Preparata { richiesta: r, saltate, radici: trovate, protette }
}

impl Preparata {
    /// La cartella che ha fatto rifiutare, col suo posto nella configurazione invece che nella richiesta.
    fn nella_configurazione(&self, quale: Quale) -> Option<Quale> {
        let posto = |p: Option<usize>| p.and_then(|p| u32::try_from(p).ok());
        match quale {
            Quale::Radice(i) => posto(self.radici.get(i as usize).copied()).map(Quale::Radice),
            Quale::Esclusa(i) => posto(self.protette.escluse.voce(i as usize)).map(Quale::Esclusa),
            Quale::Cloud(i) => posto(self.protette.cloud.voce(i as usize)).map(Quale::Cloud),
            Quale::Scaricati(_) | Quale::Sistema => Some(quale),
        }
    }
}

/// Ciò che succede in un giro. Dopo una che non è un avanzamento non arriva altro, e il motore è già uscito.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NovitaGiro {
    Avanzamento { file: u64, byte: u64 },
    Esito(Esito),
    /// `quale` è il posto nella configurazione (`guarda`, `escluse`, `cloud`), non nella richiesta.
    Rifiutato { codice: Codice, quale: Option<Quale> },
    /// Il motore si è fermato senza un esito, è di un'altra versione, o non si capisce che cosa dice.
    Interrotto,
    /// Lo stesso, mentre Windows chiude la sessione: può averlo chiuso lui, e non è un giro finito male.
    SessioneChiusa,
}

/// I comandi dati prima che il giro cominci si mandano subito dopo: il motore da solo li ignorerebbe.
#[derive(Default)]
struct Comandi {
    avviato: bool,
    in_pausa: bool,
    ferma: bool,
}

/// Un giro del motore. Lasciandolo cadere il motore si ferma, e non arriva più nessuna novità.
pub struct Giro {
    vivo: Arc<Vivo>,
    comandi: Arc<Mutex<Comandi>>,
    dopo_drop: Duration,
}

impl Giro {
    /// Comincia un giro, se nessun processo delle azioni lavora: per saperlo può metterci un secondo. `al_novita` gira su un
    /// thread suo. Se il motore deve uscire e non lo fa entro i limiti di `modi` si termina.
    pub fn avvia(turno: &Turno, avviatore: &dyn Avviatore, p: Preparata, modi: Modi, al_novita: impl Fn(NovitaGiro) + Send + 'static) -> Result<Self, NonParte> {
        if p.richiesta.radici.is_empty() {
            return Err(NonParte::NessunaCartella);
        }
        let avvia = riga_da_comando(&Comando::Avvia(p.richiesta.clone()));
        if avvia.len() > RIGA_MASSIMA {
            return Err(NonParte::TroppoLunga);
        }
        // Uno rimasto da un'altra apertura di isola non sta in nessun turno.
        if Blocco::azioni_in_corso(Path::new(&p.richiesta.dati)) {
            return Err(NonParte::Occupato(Chi::Azioni));
        }
        let (vivo, stdout) = turno.prendi(Chi::Motore, avviatore, ARGOMENTO)?;
        let giro = Self { vivo: vivo.clone(), comandi: Arc::default(), dopo_drop: modi.dopo_drop };
        let (comandi, di_chi_segue) = (giro.comandi.clone(), vivo.clone());
        let segue = filo("disco-giro", move || {
            let vivo = di_chi_segue;
            let uscita = FinoAllUscita { vivo: vivo.clone(), limite: Some(modi.pazienza) };
            let dille = |n: NovitaGiro| {
                if !vivo.muto.load(Ordering::SeqCst) {
                    al_novita(n);
                }
            };
            let mut stdout = BufReader::new(stdout);
            let fine = ascolta(&mut stdout, &vivo, &comandi, avvia, &p, modi.riga, &dille);
            // Chiesto subito: finché lo si raccoglie la sessione può cambiare.
            let fine = if fine == NovitaGiro::Interrotto && (modi.sessione_si_chiude)() { NovitaGiro::SessioneChiusa } else { fine };
            if matches!(fine, NovitaGiro::Esito(_)) {
                // Sta riscrivendo l'indice: se gli si chiudesse lo stdin lo lascerebbe a metà. Esce da solo, ma non per sempre.
                sorveglia(&vivo, modi.dopo_esito);
                svuota(&mut stdout);
            }
            drop(stdout);
            drop(uscita);
            dille(fine);
        });
        if let Err(e) = segue {
            // Non lo segue nessuno.
            vivo.termina();
            return Err(e);
        }
        Ok(giro)
    }

    /// Il file che si sta leggendo si chiude.
    pub fn pausa(&self) {
        self.sospendi(true);
    }

    pub fn riprendi(&self) {
        self.sospendi(false);
    }

    fn sospendi(&self, si: bool) {
        let mut c = blocca(&self.comandi);
        c.in_pausa = si;
        if c.avviato {
            self.vivo.manda(riga_da_comando(if si { &Comando::Pausa } else { &Comando::Riprendi }));
        }
    }

    /// L'esito arriva lo stesso, con ciò che si è trovato finora.
    pub fn ferma(&self) {
        let mut c = blocca(&self.comandi);
        c.ferma = true;
        if c.avviato {
            self.vivo.manda(riga_da_comando(&Comando::Ferma));
        }
    }

    /// Chiude il motore e aspetta che esca. `true` = non c'è più. Se non esce entro il limite si termina. Dopo non arriva più
    /// nessuna novità.
    pub fn chiudi(self, entro: Duration) -> bool {
        self.vivo.chiudi(entro)
    }
}

impl Drop for Giro {
    fn drop(&mut self) {
        self.vivo.muto.store(true, Ordering::SeqCst);
        self.vivo.chiudi_stdin();
        sorveglia(&self.vivo, self.dopo_drop);
    }
}

/// Se il motore non esce entro il limite, lo termina. Non aspetta.
fn sorveglia(vivo: &Arc<Vivo>, entro: Duration) {
    if vivo.finito() {
        return;
    }
    let vivo = vivo.clone();
    // Se il thread non parte resta l'uscita di isola, che lo chiude.
    let _ = filo("disco-guardia", move || {
        if !vivo.aspetta(entro) {
            vivo.termina();
        }
    });
}

/// Fa cominciare il giro e lo ascolta fino alla sua ultima novità.
fn ascolta(stdout: &mut impl BufRead, vivo: &Vivo, comandi: &Mutex<Comandi>, avvia: String, p: &Preparata, tetto: usize, dille: &dyn Fn(NovitaGiro)) -> NovitaGiro {
    // Un esito può pesare alcuni MB: la sua riga si butta uscendo da qui.
    let mut riga = Vec::new();
    // Dopo un aggiornamento il programma sul disco può essere un altro.
    let Some(Ok(Evento::Pronto { versione: VERSIONE })) = prossima(stdout, &mut riga, tetto).map(|r| r.and_then(evento_da_riga)) else { return NovitaGiro::Interrotto };
    {
        let mut c = blocca(comandi);
        vivo.manda(avvia);
        for (_, comando) in [(c.in_pausa, Comando::Pausa), (c.ferma, Comando::Ferma)].into_iter().filter(|(dato, _)| *dato) {
            vivo.manda(riga_da_comando(&comando));
        }
        c.avviato = true;
    }
    loop {
        match prossima(stdout, &mut riga, tetto).map(|r| r.and_then(evento_da_riga)) {
            Some(Ok(Evento::Avanzamento { file, byte })) => dille(NovitaGiro::Avanzamento { file, byte }),
            Some(Ok(Evento::Esito(e))) => return NovitaGiro::Esito(e),
            Some(Ok(Evento::Errore { codice, quale })) => return NovitaGiro::Rifiutato { codice, quale: quale.and_then(|q| p.nella_configurazione(q)) },
            Some(Ok(Evento::Pronto { .. }) | Err(_)) | None => return NovitaGiro::Interrotto,
        }
    }
}

/// Legge fino alla fine, senza tenere niente.
fn svuota(stdout: &mut impl BufRead) {
    while let Ok(pezzo) = stdout.fill_buf() {
        let quanti = pezzo.len();
        if quanti == 0 {
            return;
        }
        stdout.consume(quanti);
    }
}

#[cfg(test)]
pub mod prove {
    //! Processi finti: la prova fa la parte del processo, una riga per volta, senza attese fisse.

    use super::super::config::{leggi_con, salva_con, ConfigDisco, Lettura};
    use super::super::prove::Banco;
    use super::*;
    use std::collections::VecDeque;
    use std::sync::mpsc::Receiver;

    /// Largo: scatta solo se una prova si è bloccata.
    pub const LARGO: Duration = Duration::from_secs(60);

    /// Lo stdin di un processo finto: a ogni riga intera la passa alla prova.
    struct Entra(Sender<String>, Vec<u8>);

    impl Write for Entra {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.1.extend_from_slice(b);
            while let Some(fine) = self.1.iter().position(|b| *b == b'\n') {
                let riga: Vec<u8> = self.1.drain(..=fine).collect();
                self.0.send(String::from_utf8(riga).unwrap().trim_end().to_owned()).map_err(|_| io::ErrorKind::BrokenPipe)?;
            }
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Il suo stdout: finisce quando la prova smette di dire.
    struct Esce(Receiver<Vec<u8>>, VecDeque<u8>);

    impl Read for Esce {
        fn read(&mut self, dove: &mut [u8]) -> io::Result<usize> {
            if self.1.is_empty() {
                self.1 = self.0.recv().unwrap_or_default().into();
            }
            self.1.read(dove)
        }
    }

    #[derive(Default)]
    struct Stato {
        uscito: AtomicBool,
        terminato: AtomicBool,
        dice: Mutex<Option<Sender<Vec<u8>>>>,
    }

    impl Stato {
        fn esce(&self) {
            self.uscito.store(true, Ordering::SeqCst);
            blocca(&self.dice).take();
        }
    }

    struct Finto(Arc<Stato>, Option<Entra>, Option<Esce>);

    impl Figlio for Finto {
        fn stdin(&mut self) -> Option<Box<dyn Write + Send>> {
            self.1.take().map(|e| Box::new(e) as _)
        }
        fn stdout(&mut self) -> Option<Box<dyn Read + Send>> {
            self.2.take().map(|e| Box::new(e) as _)
        }
        fn uscito(&mut self) -> io::Result<bool> {
            Ok(self.0.uscito.load(Ordering::SeqCst))
        }
        fn termina(&mut self) {
            self.0.terminato.store(true, Ordering::SeqCst);
            self.0.esce();
        }
    }

    /// Il processo, dalla parte della prova.
    pub struct Parte {
        stato: Arc<Stato>,
        riceve: Receiver<String>,
    }

    impl Parte {
        pub fn dice(&self, riga: &str) {
            self.dice_grezzo(format!("{riga}\n").into_bytes());
        }

        pub fn dice_grezzo(&self, byte: Vec<u8>) {
            // Se non legge più nessuno non importa.
            let _ = blocca(&self.stato.dice).as_ref().expect("è già uscito").send(byte);
        }

        /// La prossima riga ricevuta; `None` = lo stdin si è chiuso.
        pub fn riceve(&self) -> Option<String> {
            match self.riceve.recv_timeout(LARGO) {
                Ok(r) => Some(r),
                Err(mpsc::RecvTimeoutError::Disconnected) => None,
                Err(e) => panic!("{e}"),
            }
        }

        /// Se lo stdin è ancora aperto e non è arrivato altro.
        pub fn in_ascolto(&self) -> bool {
            matches!(self.riceve.try_recv(), Err(mpsc::TryRecvError::Empty))
        }

        /// Chiude lo stdout ma resta vivo.
        pub fn tace(&self) {
            blocca(&self.stato.dice).take();
        }

        pub fn esce(&self) {
            self.stato.esce();
        }

        pub fn terminato(&self) -> bool {
            self.stato.terminato.load(Ordering::SeqCst)
        }
    }

    /// Se la prova finisce prima, chi seguiva il processo non resta ad aspettare.
    impl Drop for Parte {
        fn drop(&mut self) {
            self.esce();
        }
    }

    /// Avvia, uno per volta, i processi preparati. Uno in più non parte.
    #[derive(Default)]
    pub struct Finti {
        pronti: Mutex<VecDeque<Finto>>,
        pub argomenti: Mutex<Vec<String>>,
    }

    impl Finti {
        pub fn nuovo(&self) -> Parte {
            let (dice, esce) = mpsc::channel();
            let (entra, riceve) = mpsc::channel();
            let stato = Arc::new(Stato { dice: Mutex::new(Some(dice)), ..Stato::default() });
            blocca(&self.pronti).push_back(Finto(stato.clone(), Some(Entra(entra, Vec::new())), Some(Esce(esce, VecDeque::new()))));
            Parte { stato, riceve }
        }
    }

    impl Avviatore for Finti {
        fn avvia(&self, argomento: &str) -> io::Result<Box<dyn Figlio>> {
            blocca(&self.argomenti).push(argomento.to_owned());
            Ok(Box::new(blocca(&self.pronti).pop_front().ok_or(io::ErrorKind::NotFound)?))
        }
    }

    /// Un eseguibile d'esempio, come lo cerca `disco/tests/processo.rs`.
    pub fn esempio(nome: &str) -> std::path::PathBuf {
        let prova = std::env::current_exe().unwrap();
        let trovato = prova.ancestors().skip(1).map(|c| c.join("examples").join(format!("{nome}.exe"))).find(|p| p.is_file());
        trovato.unwrap_or_else(|| panic!("manca l'esempio `{nome}`: lo costruisce `cargo test --workspace`"))
    }

    /// Le cartelle di OneDrive vere non c'entrano.
    pub fn senza_onedrive(c: &mut Command) -> io::Result<Child> {
        for nome in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
            c.env_remove(nome);
        }
        c.spawn()
    }

    /// Una configurazione vera, salvata e riletta: guarda `prima` e `seconda`.
    pub fn letta(b: &Banco, cambia: impl FnOnce(&mut ConfigDisco)) -> Letta {
        let mut c = ConfigDisco { guarda: vec![b.cartella("prima"), b.cartella("seconda")], ..ConfigDisco::di_serie(b) };
        cambia(&mut c);
        salva_con(&b.dati(), &c, b).unwrap();
        let Lettura::Pronta(l) = leggi_con(&b.dati(), true, b) else { panic!("{:?}", leggi_con(&b.dati(), true, b)) };
        l
    }

    /// Le novità, nell'ordine in cui arrivano.
    pub struct Novita<T>(Receiver<T>);

    impl<T: Send + 'static> Novita<T> {
        pub fn nuove() -> (impl Fn(T) + Send + 'static, Self) {
            let (manda, arrivi) = mpsc::channel();
            (move |n| drop(manda.send(n)), Self(arrivi))
        }

        pub fn prossima(&self) -> T {
            self.0.recv_timeout(LARGO).expect("nessuna novità")
        }

        /// Aspetta che chi le manda abbia finito, e dà quelle rimaste.
        pub fn resto(self) -> Vec<T> {
            let mut resto = Vec::new();
            loop {
                match self.0.recv_timeout(LARGO) {
                    Ok(n) => resto.push(n),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return resto,
                    Err(e) => panic!("{e}"),
                }
            }
        }

        /// Se per un poco non ne arriva nessuna. Chi fa bene passa a ogni velocità; il tempo serve a vedere chi fa male.
        pub fn tace(&self) -> bool {
            matches!(self.0.recv_timeout(Duration::from_millis(500)), Err(mpsc::RecvTimeoutError::Timeout))
        }

        /// Quelle già arrivate.
        pub fn finora(&self) -> Vec<T> {
            self.0.try_iter().collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::ConfigDisco;
    use super::super::prove::Banco;
    use super::prove::{esempio, letta, senza_onedrive, Finti, Novita, Parte, LARGO};
    use super::*;
    use disco_protocollo::{comando_da_riga, riga_da_evento, Gruppo, Nuvola, VoceFile};
    use std::fs;

    const PRONTO: Evento = Evento::Pronto { versione: VERSIONE };

    /// Chi deve uscire si termina subito; gli altri limiti scattano solo se una prova si è bloccata.
    const MODI: Modi = Modi { pazienza: Duration::ZERO, dopo_esito: LARGO, dopo_drop: LARGO, riga: RIGA_DEL_FIGLIO, sessione_si_chiude: || false };

    fn preparata() -> Preparata {
        let b = Banco::nuovo();
        prepara(&letta(&b, |_| ()), &b.dati(), &b)
    }

    struct Prova {
        turno: Turno,
        finti: Finti,
    }

    impl Prova {
        fn nuova() -> Self {
            Self { turno: Turno::default(), finti: Finti::default() }
        }

        fn avvia(&self, p: Preparata) -> (Result<Giro, NonParte>, Novita<NovitaGiro>) {
            self.avvia_con(p, MODI)
        }

        fn avvia_con(&self, p: Preparata, modi: Modi) -> (Result<Giro, NonParte>, Novita<NovitaGiro>) {
            let (al_novita, novita) = Novita::nuove();
            (Giro::avvia(&self.turno, &self.finti, p, modi, al_novita), novita)
        }

        /// Un giro cominciato: il motore ha già ricevuto la richiesta.
        fn cominciato(&self) -> (Giro, Parte, Novita<NovitaGiro>) {
            self.cominciato_con(MODI)
        }

        fn cominciato_con(&self, modi: Modi) -> (Giro, Parte, Novita<NovitaGiro>) {
            let m = self.finti.nuovo();
            let (giro, novita) = self.avvia_con(preparata(), modi);
            m.dice(&riga_da_evento(&PRONTO));
            assert!(matches!(comando_da_riga(&m.riceve().unwrap()), Ok(Comando::Avvia(_))));
            (giro.unwrap(), m, novita)
        }
    }

    fn comando(m: &Parte) -> Option<Comando> {
        m.riceve().map(|r| comando_da_riga(&r).unwrap())
    }

    /// Più di tre megabyte in una riga sola.
    fn grande() -> Esito {
        let voce = |n: usize| VoceFile { percorso: format!(r"C:\inventata\{}\{n}", "lunga".repeat(40)), byte: 7, modificato: 1, nuvola: Nuvola::No, impronta: Some("a".repeat(64)) };
        let gruppo = Gruppo { file: (0..100).map(voce).collect(), byte_recuperabili: 693 };
        Esito { completo: true, doppioni: vec![gruppo; 100], ..Esito::default() }
    }

    #[test]
    fn argomento_per_primo_e_da_solo() {
        let c = super::comando(Path::new(r"C:\inventata\isola.exe"), ARGOMENTO);
        assert_eq!((c.get_program().to_str(), c.get_args().collect::<Vec<_>>()), (Some(r"C:\inventata\isola.exe"), vec![std::ffi::OsStr::new("--motore-disco")]));
        let p = Prova::nuova();
        let (_giro, _m, _novita) = p.cominciato();
        assert_eq!(*blocca(&p.finti.argomenti), ["--motore-disco"]);
    }

    /// O26. Non gli si chiede niente.
    #[test]
    fn versione_diversa_interrotto() {
        for primo in [riga_da_evento(&Evento::Pronto { versione: VERSIONE + 1 }), riga_da_evento(&Evento::Avanzamento { file: 1, byte: 1 }), "?".into(), String::new()] {
            let p = Prova::nuova();
            let m = p.finti.nuovo();
            let (giro, novita) = p.avvia(preparata());
            m.dice(&primo);
            assert_eq!(m.riceve(), None, "si chiude senza chiedere niente: {primo}");
            m.esce();
            assert_eq!(novita.resto(), [NovitaGiro::Interrotto]);
            assert_eq!(p.turno.in_corso(), None);
            drop(giro);
        }
    }

    #[test]
    fn morte_a_meta() {
        for ultime in [&b""[..], b"{\"tipo\":\"esito\",\"compl", b"non e' una riga\n", b"\xff\xfe\n"] {
            let p = Prova::nuova();
            let (_giro, m, novita) = p.cominciato();
            m.dice(&riga_da_evento(&Evento::Avanzamento { file: 3, byte: 9 }));
            m.dice_grezzo(ultime.to_vec());
            m.esce();
            assert_eq!(novita.resto(), [NovitaGiro::Avanzamento { file: 3, byte: 9 }, NovitaGiro::Interrotto]);
        }
    }

    /// O24 e O27: una riga può superare il limite dei comandi, e finché il motore non è uscito lo stdin resta aperto e l'esito
    /// aspetta.
    #[test]
    fn esito_da_3_mb_dopo_l_uscita() {
        let p = Prova::nuova();
        let (_giro, m, novita) = p.cominciato();
        let (esito, riga) = (grande(), riga_da_evento(&Evento::Esito(grande())));
        assert!(riga.len() > 3 * 1024 * 1024 && riga.len() > RIGA_MASSIMA);
        m.dice(&riga);
        // Ciò che dice dopo non conta, ma si legge: se no resterebbe bloccato.
        m.dice(&riga);
        assert!(m.in_ascolto() && p.turno.in_corso() == Some(Chi::Motore) && novita.finora().is_empty());
        m.esce();
        assert!(novita.resto() == [NovitaGiro::Esito(esito)]);
        assert!(!m.terminato() && p.turno.in_corso().is_none());
    }

    /// Un motore che ha smesso di parlare e non esce non tiene il posto per sempre.
    #[test]
    fn chi_non_esce_si_termina() {
        let p = Prova::nuova();
        let (_giro, m, novita) = p.cominciato();
        m.tace();
        assert_eq!(novita.resto(), [NovitaGiro::Interrotto]);
        assert!(m.terminato());
    }

    /// m3: dopo l'esito, o quando il giro non serve più, il motore ha un tempo per uscire; poi si termina, e il posto è libero.
    #[test]
    fn chi_resta_dopo_l_esito_si_termina() {
        let p = Prova::nuova();
        let (_giro, m, novita) = p.cominciato_con(Modi { dopo_esito: Duration::ZERO, ..MODI });
        m.dice(&riga_da_evento(&Evento::Esito(Esito::default())));
        assert_eq!(novita.resto(), [NovitaGiro::Esito(Esito::default())], "l'esito letto arriva");
        assert!(m.terminato() && p.turno.in_corso().is_none());
        // Lasciato cadere, e lui non se ne accorge.
        let (giro, m, novita) = p.cominciato_con(Modi { dopo_drop: Duration::ZERO, ..MODI });
        drop(giro);
        assert_eq!(novita.resto(), []);
        assert!(m.terminato() && p.turno.in_corso().is_none());
    }

    /// R41: dopo l'esito il motore riscrive l'indice, e su un disco lento può volerci più di mezzo minuto.
    #[test]
    fn tempo_per_finire_la_pulizia() {
        let m = Modi::default();
        assert_eq!((m.dopo_esito, m.dopo_drop), (Duration::from_secs(180), Duration::from_secs(30)));
    }

    /// m2: un processo guasto che scrive senza andare a capo non riempie la memoria.
    #[test]
    fn riga_senza_fine() {
        let p = Prova::nuova();
        let (_giro, m, novita) = p.cominciato_con(Modi { riga: 1000, ..MODI });
        m.dice_grezzo(vec![b'x'; 1001]);
        assert_eq!(novita.resto(), [NovitaGiro::Interrotto]);
        // Una lunga quanto il limite va bene.
        let mut riga = Vec::new();
        let giusta = [vec![b'x'; 999], b"\n?".to_vec()].concat();
        assert_eq!(prossima(&mut &giusta[..], &mut riga, 1000), Some(Ok(std::str::from_utf8(&giusta[..1000]).unwrap())));
        assert_eq!(prossima(&mut &giusta[..], &mut riga, 999), Some(Err(Codice::RigaNonValida)));
    }

    /// m5: spegnendo il PC Windows può chiudere il motore prima di isola.
    #[test]
    fn interrotto_da_windows_non_e_finito_male() {
        let p = Prova::nuova();
        let (_giro, m, novita) = p.cominciato_con(Modi { sessione_si_chiude: || true, ..MODI });
        m.esce();
        assert_eq!(novita.resto(), [NovitaGiro::SessioneChiusa]);
        assert!(!(Modi::default().sessione_si_chiude)());
    }

    /// m1: se chi ascolta va in panico, il posto resta del motore finché non è uscito.
    #[test]
    fn panico_non_libera_il_posto() {
        let p = Prova::nuova();
        let m = p.finti.nuovo();
        let giro = Giro::avvia(&p.turno, &p.finti, preparata(), Modi { pazienza: LARGO, ..MODI }, |_| panic!("panico inventato")).unwrap();
        m.dice(&riga_da_evento(&PRONTO));
        m.riceve();
        m.dice(&riga_da_evento(&Evento::Avanzamento { file: 1, byte: 1 }));
        assert_eq!(m.riceve(), None, "lo stdin si chiude");
        drop(giro);
        assert_eq!(p.turno.in_corso(), Some(Chi::Motore));
        m.esce();
        assert!(p.turno.chiudi(LARGO) && !m.terminato());
    }

    /// I3: un processo delle azioni rimasto da un'altra apertura di isola non sta in nessun turno.
    #[test]
    fn niente_giro_col_blocco_delle_azioni() {
        let b = Banco::nuovo();
        let preparata = || prepara(&letta(&b, |_| ()), &b.dati(), &b);
        let p = Prova::nuova();
        let blocco = Blocco::delle_azioni(&b.dati()).unwrap();
        assert_eq!(p.avvia(preparata()).0.err(), Some(NonParte::Occupato(Chi::Azioni)));
        assert!(blocca(&p.finti.argomenti).is_empty());
        drop(blocco);
        let _m = p.finti.nuovo();
        assert!(p.avvia(preparata()).0.is_ok());
    }

    #[test]
    fn comandi_al_motore() {
        let p = Prova::nuova();
        let (giro, m, _novita) = p.cominciato();
        giro.pausa();
        giro.riprendi();
        giro.ferma();
        assert_eq!([comando(&m), comando(&m), comando(&m)], [Some(Comando::Pausa), Some(Comando::Riprendi), Some(Comando::Ferma)]);
    }

    /// Il motore ignora una pausa arrivata prima di cominciare: si rimanda dopo la richiesta.
    #[test]
    fn comandi_dati_prima_di_cominciare() {
        for (ripresa, atteso) in [(false, vec![Comando::Pausa, Comando::Ferma]), (true, vec![Comando::Ferma])] {
            let p = Prova::nuova();
            let m = p.finti.nuovo();
            let giro = p.avvia(preparata()).0.unwrap();
            giro.pausa();
            if ripresa {
                giro.riprendi();
            }
            giro.ferma();
            assert!(m.in_ascolto());
            m.dice(&riga_da_evento(&PRONTO));
            assert!(matches!(comando(&m), Some(Comando::Avvia(_))));
            for c in atteso {
                assert_eq!(comando(&m), Some(c));
            }
        }
    }

    #[test]
    fn chiudi_entro_il_limite() {
        // Uno che esce da solo quando lo stdin si chiude, ma prima dice ancora qualcosa.
        let p = Prova::nuova();
        let (giro, m, novita) = p.cominciato();
        let motore = thread::spawn(move || {
            assert_eq!(m.riceve(), None);
            m.dice(&riga_da_evento(&Evento::Esito(Esito::default())));
            m.esce();
            m
        });
        assert!(giro.chiudi(LARGO));
        assert!(!motore.join().unwrap().terminato());
        assert_eq!((novita.resto(), p.turno.in_corso()), (vec![], None), "nessuna novità dopo la chiusura");
        // Uno che non esce.
        let (giro, m, novita) = p.cominciato();
        assert!(!giro.vivo.aspetta(Duration::ZERO));
        // Il primo limite è già scaduto e lo termina; poi si aspetta solo che chi lo segue se ne accorga.
        assert!(giro.vivo.chiudi(Duration::ZERO) || giro.chiudi(LARGO));
        assert!(m.terminato());
        assert_eq!((novita.resto(), p.turno.in_corso()), (vec![], None));
    }

    /// Anche se la chiusura arriva quando il motore ha già smesso di parlare e si aspetta solo che esca.
    #[test]
    fn chiuso_mentre_esce_non_dice_niente() {
        let p = Prova::nuova();
        let (_giro, m, novita) = p.cominciato_con(Modi { pazienza: LARGO, ..MODI });
        m.tace();
        assert_eq!(m.riceve(), None);
        assert!(p.turno.chiudi(Duration::ZERO) || p.turno.chiudi(LARGO));
        assert_eq!(novita.resto(), []);
    }

    #[test]
    fn lasciato_cadere_si_ferma() {
        let p = Prova::nuova();
        let (giro, m, novita) = p.cominciato();
        drop(giro);
        assert_eq!(m.riceve(), None);
        // Finché non è uscito il posto è suo.
        assert_eq!(p.avvia(preparata()).0.err(), Some(NonParte::Occupato(Chi::Motore)));
        m.esce();
        assert_eq!(novita.resto(), []);
        assert_eq!(p.turno.in_corso(), None);
    }

    #[test]
    fn uno_solo_per_volta() {
        let p = Prova::nuova();
        assert_eq!(p.avvia(preparata()).0.err(), Some(NonParte::NonAvviato));
        assert_eq!(p.turno.in_corso(), None, "chi non è partito non tiene il posto");
        let (azioni, _stdout) = {
            let _m = p.finti.nuovo();
            p.turno.prendi(Chi::Azioni, &p.finti, "x").unwrap()
        };
        assert_eq!(p.avvia(preparata()).0.err(), Some(NonParte::Occupato(Chi::Azioni)));
        azioni.segna_finito();
        let (_giro, _m, _novita) = p.cominciato();
        assert_eq!(p.turno.prendi(Chi::Azioni, &p.finti, "x").err(), Some(NonParte::Occupato(Chi::Motore)));
        assert_eq!(blocca(&p.finti.argomenti).len(), 3, "gli altri non sono nemmeno partiti");
    }

    /// O28: prima di un aggiornamento si chiude tutto; un'azione si aspetta quanto serve, e non si termina mai.
    #[test]
    fn il_turno_chiude_tutto_ma_non_termina_le_azioni() {
        let p = Prova::nuova();
        let (_giro, m, novita) = p.cominciato();
        assert!(p.turno.chiudi(Duration::ZERO) || p.turno.chiudi(LARGO));
        assert!(m.terminato());
        assert_eq!(novita.resto(), [], "l'ha chiuso isola: non è un giro finito male");
        assert_eq!(p.avvia(preparata()).0.err(), Some(NonParte::Chiuso));

        let p = Prova::nuova();
        let a = p.finti.nuovo();
        let (vivo, _stdout) = p.turno.prendi(Chi::Azioni, &p.finti, "x").unwrap();
        for _ in 0..3 {
            assert!(!p.turno.chiudi(Duration::from_millis(1)), "ha ancora un file in mano");
        }
        assert_eq!(a.riceve(), None);
        assert!(!a.terminato());
        a.esce();
        vivo.raccogli(None);
        vivo.segna_finito();
        assert!(p.turno.chiudi(Duration::ZERO) && !a.terminato());
    }

    #[test]
    fn senza_cartelle_non_si_parte() {
        let b = Banco::nuovo();
        let p = Prova::nuova();
        let nessuna = prepara(&letta(&b, |c| c.guarda = vec![b.percorso("staccata")]), &b.dati(), &b);
        assert_eq!(nessuna.saltate, [0]);
        assert_eq!(p.avvia(nessuna).0.err(), Some(NonParte::NessunaCartella));
        let mut troppe = preparata();
        troppe.richiesta.escluse = vec!["x".repeat(1024); 1024];
        assert_eq!(p.avvia(troppe).0.err(), Some(NonParte::TroppoLunga));
        assert!(blocca(&p.finti.argomenti).is_empty());
    }

    /// Solo da ciò che si è letto e confermato (R33), e chi non si trova si salta.
    #[test]
    fn richiesta_dalla_configurazione() {
        let mut b = Banco::nuovo();
        b.note.insert("Download", b.cartella("terza").into());
        let l = letta(&b, |c| {
            c.guarda = vec![b.percorso("staccata"), b.cartella("prima"), b.cartella("terza")];
            c.escluse = vec![b.cartella("prima/privata")];
            c.cloud = vec![b.cartella("prima/nuvola")];
            c.soglie.doppioni_kb = 3;
        });
        let p = prepara(&l, &b.dati(), &b);
        assert_eq!(p.saltate, [0]);
        let attesa = Richiesta {
            escluse: vec![b.percorso("prima/privata")],
            cloud: vec![b.percorso("prima/nuvola")],
            dati: b.percorso("dati"),
            minimo_byte: 3 * 1024,
            scaricati: vec![b.percorso("terza")],
            ..richiesta(vec![b.percorso("prima"), b.percorso("terza")])
        };
        assert!(p.richiesta == attesa, "{:?}", p.richiesta);
    }

    /// Download fuori dalle cartelle guardate, escluso o dentro un repository farebbe rifiutare tutto il giro.
    #[test]
    fn scaricati_solo_se_si_leggono() {
        let con = |dove: &str, cambia: &dyn Fn(&Banco, &mut ConfigDisco)| {
            let mut b = Banco::nuovo();
            b.note.insert("Download", b.cartella(dove).into());
            prepara(&letta(&b, |c| cambia(&b, c)), &b.dati(), &b).richiesta.scaricati.len()
        };
        assert_eq!(con("prima", &|_, _| ()), 1);
        assert_eq!(con("prima/dentro", &|_, _| ()), 1);
        assert_eq!(con("altrove", &|_, _| ()), 0);
        assert_eq!(con("prima/dentro", &|b, c| c.escluse = vec![b.percorso("prima/dentro")]), 0);
        assert_eq!(con("prima/dentro", &|b, _| drop(b.cartella("prima/dentro/.git"))), 0);
    }

    /// Il motore dice il posto nella richiesta; chi legge vuole quello nella configurazione.
    #[test]
    fn rifiuto_col_posto_nella_configurazione() {
        let b = Banco::nuovo();
        let l = letta(&b, |c| {
            c.guarda = vec![b.percorso("staccata"), b.cartella("prima")];
            c.escluse = vec![b.cartella("una"), b.cartella("due")];
            c.cloud = vec![b.cartella("nuvola")];
        });
        for (quale, atteso) in [
            (Some(Quale::Radice(0)), Some(Quale::Radice(1))),
            (Some(Quale::Radice(9)), None),
            (Some(Quale::Esclusa(1)), Some(Quale::Esclusa(1))),
            (Some(Quale::Esclusa(9)), None),
            (Some(Quale::Cloud(0)), Some(Quale::Cloud(0))),
            (Some(Quale::Sistema), Some(Quale::Sistema)),
            (None, None),
        ] {
            let p = Prova::nuova();
            let m = p.finti.nuovo();
            let (_giro, novita) = p.avvia(prepara(&l, &b.dati(), &b));
            m.dice(&riga_da_evento(&PRONTO));
            m.dice(&riga_da_evento(&Evento::Errore { codice: Codice::RadiceRifiutata, quale }));
            m.esce();
            assert_eq!(novita.resto(), [NovitaGiro::Rifiutato { codice: Codice::RadiceRifiutata, quale: atteso }]);
        }
    }

    /// L'esempio `motore` di `disco`: senza cartelle di sistema da evitare, perché quelle temporanee stanno in `AppData`.
    struct Esempio;

    impl Avviatore for Esempio {
        fn avvia(&self, argomento: &str) -> io::Result<Box<dyn Figlio>> {
            assert_eq!(argomento, ARGOMENTO);
            Ok(Box::new(senza_onedrive(&mut super::comando(&esempio("motore"), "--prova"))?))
        }
    }

    #[test]
    fn giro_vero() {
        let b = Banco::nuovo();
        let l = letta(&b, |c| {
            c.escluse = vec![b.cartella("prima/privata")];
            c.soglie.doppioni_kb = 1;
        });
        for nome in ["prima/a", "seconda/b", "prima/privata/c"] {
            let file = b.percorso(nome);
            fs::write(&file, [7; 2000]).unwrap();
            fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(72 * 3600)).unwrap();
        }
        let turno = Turno::default();
        let avvia = |p: Preparata| {
            let (al_novita, novita) = Novita::nuove();
            (Giro::avvia(&turno, &Esempio, p, Modi { pazienza: LARGO, ..MODI }, al_novita).unwrap(), novita)
        };
        let (_giro, novita) = avvia(prepara(&l, &b.dati(), &b));
        let mut resto = novita.resto();
        let Some(NovitaGiro::Esito(e)) = resto.pop() else { panic!("{resto:?}") };
        assert!(e.completo && resto.iter().all(|n| matches!(n, NovitaGiro::Avanzamento { .. })));
        let mut trovati: Vec<_> = e.doppioni.iter().flat_map(|g| &g.file).map(|f| f.percorso.clone()).collect();
        trovati.sort();
        assert!(trovati == [b.percorso("prima/a"), b.percorso("seconda/b")], "{e:?}");
        // È uscito da solo dopo aver chiuso l'indice.
        assert!(b.dati().join("disco-indice.jsonl").is_file());

        // Un'esclusa che non c'è più: rifiuta, e si sa quale.
        fs::remove_dir_all(b.percorso("prima/privata")).unwrap();
        let (_giro, novita) = avvia(prepara(&l, &b.dati(), &b));
        assert_eq!(novita.resto(), [NovitaGiro::Rifiutato { codice: Codice::RadiceRifiutata, quale: Some(Quale::Esclusa(0)) }]);

        // Chiuso a metà: esce da solo, e non dice niente.
        let (giro, novita) = avvia(prepara(&letta(&b, |_| ()), &b.dati(), &b));
        giro.pausa();
        assert!(giro.chiudi(LARGO));
        assert!(novita.resto().iter().all(|n| matches!(n, NovitaGiro::Avanzamento { .. })));
        assert_eq!(turno.in_corso(), None);
    }
}
