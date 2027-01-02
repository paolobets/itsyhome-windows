//! Il processo: legge un ordine da stdin, lo esegue, riferisce su stdout ed esce.
//!
//! In uscita: 0 = ordine finito, stdin chiuso, o conferma o shell scadute (allora manca `Finito`); 2 = ordine non valido;
//! 1 = guasto interno, o nessuno legge più lo stdout.
//! Un file confermato si finisce sempre: uscire a metà lascerebbe il registro senza risposta. La conferma si aspetta al più
//! [`ATTESA`]: poi il file resta com'è, lo si dice e si esce senza passare al successivo. Anche la shell che cestina ha un tempo
//! massimo, perché può fermarsi a chiedere (`cestino::ATTESA_SHELL`): poi, o prima se intanto il file è stato scambiato, si esce
//! allo stesso modo, ma solo col file ripreso in mano. Se non si riesce a riprenderlo si continua ad aspettarla.
//!
//! **Uscire con la shell ancora ferma.** `ExitProcess`, che è ciò che fa `std::process::exit`, può bloccarsi: «if you
//! do not know the state of all threads in your process, it is better to call TerminateProcess than ExitProcess»
//! (https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-exitprocess, e accanto
//! nf-processthreadsapi-terminateprocess, lette il 2/1/2027).
//! Quindi dopo quella scadenza il processo termina sé stesso, e con lui la finestra: ricevuta e stdout sono già scritti.
//!
//! Finché lavora tiene un suo file di blocco nella cartella dei dati di isola: se isola si chiude e si riapre, sa che c'è
//! ancora. Lì scrive anche la ricevuta degli esiti, prima di dirli. Se una delle due non si può scrivere rifiuta tutto.

use std::io::{self, BufRead, Write};
#[cfg(windows)]
use std::path::Path;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
#[cfg(any(windows, test))]
use std::time::Instant;

#[cfg(windows)]
use disco::indice::Blocco;
use disco::motore::prossima;
#[cfg(windows)]
use disco::perimetro::{componenti, risolto};
#[cfg(windows)]
use disco::sistema::{percorso_risolto, unita_fissa};
use disco_protocollo::azioni::{incarico_da_riga, riga_da_evento_azione, risposta_da_riga, EventoAzione, Incarico, Motivo, Ordine, Risposta};
use disco_protocollo::VERSIONE;

#[cfg(windows)]
use crate::ricevuta::Esiti;

const FINITO: i32 = 0;
const GUASTO: i32 = 1;
const RIFIUTATO: i32 = 2;

/// Tutto ciò che si scrive su stderr per un errore interno: il messaggio di Rust può contenere un percorso.
const PANICO: &str = "azioni disco: errore interno";

/// Quanto si aspetta la conferma di un file, tenuto aperto: di norma arriva in pochi millisecondi. Se isola è viva ma non
/// risponde, il file non può restare bloccato.
const ATTESA: Duration = Duration::from_secs(60);
/// Quanto può metterci una riga a passare dallo stdout, quando ci si sta fermando.
#[cfg(windows)]
const PIENO: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });

/// Esegue un ordine e dà il codice d'uscita. Va chiamata una volta sola, dal thread principale di un processo che non fa
/// altro. Chi chiama esca subito dopo: chi legge lo stdin è ancora lì.
pub fn esegui(ingresso: impl BufRead + Send + 'static, uscita: impl Write) -> i32 {
    panico_senza_messaggio();
    fino_all_uscita(ingresso, uscita, lavoro)
}

/// Come [`esegui`], ma senza cartelle di sistema da evitare e senza guardare sopra `base`: ogni cartella temporanea sta in
/// `AppData`. Solo per `examples/azioni.rs`: una prova di `disco` controlla che non la usi nessun altro.
#[cfg(windows)]
#[doc(hidden)]
pub fn esegui_in_prova(ingresso: impl BufRead + Send + 'static, uscita: impl Write, base: std::path::PathBuf) -> i32 {
    panico_senza_messaggio();
    fino_all_uscita(ingresso, uscita, |i, canale| {
        da_solo(i, canale, |canale| crate::azioni::esegui(&i.ordine, &crate::controlli::Ambiente::di_prova(base), canale))
    })
}

/// Dà il codice d'uscita; se la shell può essere ancora ferma non torna, ed esce da qui.
pub(crate) fn fino_all_uscita(ingresso: impl BufRead + Send + 'static, uscita: impl Write, lavoro: impl FnOnce(&Incarico, &mut Canale<'_>) -> bool) -> i32 {
    let (codice, smesso) = giro(ingresso, uscita, ATTESA, lavoro);
    if smesso {
        termina(codice);
    }
    codice
}

/// Finisce questo processo senza passare dalle librerie, che potrebbero aspettare un thread fermo.
#[cfg(windows)]
fn termina(codice: i32) {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: nessun puntatore; la maniglia è quella di questo processo. Se non riesce, chi chiama esce come sempre.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), codice as u32) };
}

/// Fuori da Windows la shell non c'è.
#[cfg(not(windows))]
fn termina(_: i32) {}

fn panico_senza_messaggio() {
    // Non `eprintln!`: se lo stderr è chiuso andrebbe in panico anche lui.
    std::panic::set_hook(Box::new(|_| drop(writeln!(io::stderr(), "{PANICO}"))));
}

#[cfg(windows)]
fn lavoro(i: &Incarico, canale: &mut Canale<'_>) -> bool {
    da_solo(i, canale, |canale| crate::azioni::esegui(&i.ordine, &crate::controlli::Ambiente::vero(), canale))
}

/// Fa `lavora` tenendo il blocco, e con la ricevuta aperta; se manca uno dei due rifiuta tutto, senza toccare niente.
#[cfg(windows)]
pub(crate) fn da_solo(i: &Incarico, canale: &mut Canale<'_>, lavora: impl FnOnce(&mut Canale<'_>) -> bool) -> bool {
    let dati = match &i.ordine {
        Ordine::Cestina { lotto, .. } | Ordine::Sposta { lotto, .. } => &lotto.perimetro.dati,
        Ordine::Rimetti { perimetro, .. } => &perimetro.dati,
    };
    let dati = Path::new(dati);
    let aperti = blocco(dati).and_then(|b| Some((b, Esiti::apri(dati, i.id).ok()?)));
    let Some((_blocco, mut esiti)) = aperti else {
        return canale.avanti() && canale.rifiuta_da(0, quanti(&i.ordine), Motivo::NonRiuscito);
    };
    // Se non si scrive si va avanti: il file si è già mosso, e lo si dice almeno a isola.
    canale.annota(move |e| drop(esiti.scrivi(e)));
    lavora(canale)
}

/// Il blocco, se la cartella è su un'unità fissa e scritta per dove porta davvero, come la vuole il motore. `None` anche se ce
/// l'ha un altro processo.
#[cfg(windows)]
fn blocco(dati: &Path) -> Option<Blocco> {
    // Prima l'unità: chiedere di una cartella in rete sveglierebbe chi sta in rete.
    componenti(dati)?;
    if !dati.ancestors().last().is_some_and(unita_fissa) {
        return None;
    }
    let (vera, _) = risolto(percorso_risolto(dati).ok()?)?;
    if vera == dati { Blocco::delle_azioni(dati).ok() } else { None }
}

/// Fuori da Windows non si tocca niente.
#[cfg(not(windows))]
fn lavoro(i: &Incarico, canale: &mut Canale<'_>) -> bool {
    canale.avanti() && canale.rifiuta_da(0, quanti(&i.ordine), Motivo::NonRiuscito)
}

/// Quante voci ha l'ordine.
fn quanti(ordine: &Ordine) -> usize {
    match ordine {
        Ordine::Cestina { lotto, .. } | Ordine::Sposta { lotto, .. } => lotto.file.len(),
        Ordine::Rimetti { voci, .. } => voci.len(),
    }
}

/// Dove si scrive un esito prima di dirlo.
type Annota = Box<dyn FnMut(&EventoAzione)>;

/// Lo stdout, e se si può cominciare un altro file.
pub(crate) struct Canale<'a> {
    dove: &'a mut dyn Write,
    /// Le conferme arrivate, dallo stdin.
    #[cfg_attr(not(windows), allow(dead_code))]
    conferme: mpsc::Receiver<u32>,
    /// Riceve ogni esito prima dello stdout, anche se non legge più nessuno.
    ricevuta: Option<Annota>,
    /// Lo stdin si è chiuso: isola non c'è più.
    chiuso: Arc<AtomicBool>,
    /// Non legge più nessuno.
    rotto: bool,
    /// La shell non ha risposto, o non ancora: dopo questo file si esce, e può essere ancora ferma.
    smesso: bool,
    /// La persona ha detto di no alla finestra di Windows.
    #[cfg(windows)]
    no: bool,
    /// A chi sorveglia lo stdout: `true` = si comincia a scrivere una riga, `false` = scritta.
    #[cfg(windows)]
    guardia: Option<mpsc::Sender<bool>>,
    /// Il tempo massimo per una conferma.
    #[cfg_attr(not(windows), allow(dead_code))]
    attesa: Duration,
}

/// Com'è finita l'attesa di una conferma.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attesa {
    /// Il file si può toccare.
    Confermata,
    /// isola c'è, ma non ha risposto in tempo. Una conferma in ritardo non vale più.
    Scaduta,
    /// isola non c'è più, o non legge.
    Chiusa,
}

impl<'a> Canale<'a> {
    pub fn nuovo(dove: &'a mut dyn Write, chiuso: Arc<AtomicBool>, conferme: mpsc::Receiver<u32>, attesa: Duration) -> Self {
        Self { dove, conferme, ricevuta: None, chiuso, rotto: false, smesso: false, #[cfg(windows)] no: false, #[cfg(windows)] guardia: None, attesa }
    }

    #[cfg(windows)]
    pub fn annota(&mut self, ricevuta: impl FnMut(&EventoAzione) + 'static) {
        self.ricevuta = Some(Box::new(ricevuta));
    }

    /// Una riga intera, scritta in una volta e svuotata. `false` = non legge nessuno.
    pub fn scrivi(&mut self, e: &EventoAzione) -> bool {
        if let (EventoAzione::Fatto { .. } | EventoAzione::Rifiutato { .. }, Some(ricevuta)) = (e, &mut self.ricevuta) {
            ricevuta(e);
        }
        if !self.rotto {
            let mut riga = riga_da_evento_azione(e);
            riga.push('\n');
            #[cfg(windows)]
            self.sorveglia(true);
            self.rotto = self.dove.write_all(riga.as_bytes()).and_then(|()| self.dove.flush()).is_err();
            #[cfg(windows)]
            self.sorveglia(false);
        }
        !self.rotto
    }

    /// Quando ci si ferma, con uno stdout pieno che nessuno legge non si uscirebbe più: se una riga non passa entro [`PIENO`] il
    /// processo termina sé stesso. Gli esiti di prima sono già nella ricevuta, e anche quello di quella riga.
    #[cfg(windows)]
    fn sorveglia(&mut self, si_scrive: bool) {
        if !self.smesso && !self.no {
            return;
        }
        let guardia = self.guardia.get_or_insert_with(|| {
            let (manda, arrivi) = mpsc::channel();
            let guarda = move || {
                while let Ok(si_scrive) = arrivi.recv() {
                    if si_scrive && arrivi.recv_timeout(PIENO) == Err(mpsc::RecvTimeoutError::Timeout) {
                        termina(GUASTO);
                    }
                }
            };
            // Se non parte si scrive lo stesso.
            let _ = std::thread::Builder::new().name("stdout".into()).spawn(guarda);
            manda
        });
        let _ = guardia.send(si_scrive);
    }

    /// Il file si è mosso ed è in `ora_in`: prima di rileggerlo lo si scrive nella ricevuta. Se intanto si spegne tutto, dov'è si
    /// sa lo stesso.
    #[cfg(windows)]
    pub fn mosso(&mut self, indice: usize, ora_in: &Path) {
        if let Some(ricevuta) = &mut self.ricevuta {
            ricevuta(&EventoAzione::Mosso { indice: indice as u32, ora_in: ora_in.to_string_lossy().into_owned() });
        }
    }

    /// Dopo il file in corso non se ne toccano altri, e non si dice `Finito`.
    #[cfg(windows)]
    pub fn smetti(&mut self) {
        self.smesso = true;
    }

    /// La shell ha finito: si può andare avanti, salvo che la risposta sia stata un «No».
    #[cfg(windows)]
    pub fn ha_risposto(&mut self, no: bool) {
        (self.smesso, self.no) = (false, no);
    }

    #[cfg(windows)]
    pub fn smesso(&self) -> bool {
        self.smesso
    }

    #[cfg(windows)]
    pub fn detto_di_no(&self) -> bool {
        self.no
    }

    pub fn avanti(&self) -> bool {
        !self.rotto && !self.chiuso.load(Ordering::SeqCst)
    }

    /// Dice che si comincia e aspetta la conferma, al più `attesa`: isola la manda dopo averlo scritto nel registro. Il file si
    /// tocca solo con [`Attesa::Confermata`].
    #[cfg(any(windows, test))]
    pub fn comincio(&mut self, indice: usize, impronta: &str) -> Attesa {
        let indice = indice as u32;
        // Una arrivata prima di `Comincio` non dice niente del registro.
        while self.conferme.try_recv().is_ok() {}
        if !self.avanti() || !self.scrivi(&EventoAzione::Comincio { indice, impronta: Some(impronta.to_owned()) }) {
            return Attesa::Chiusa;
        }
        let fino = Instant::now() + self.attesa;
        loop {
            match self.conferme.recv_timeout(fino.saturating_duration_since(Instant::now())) {
                Ok(i) if i == indice => return Attesa::Confermata,
                // Quella di un'altra voce non allunga l'attesa.
                Ok(_) if Instant::now() < fino => {}
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => return Attesa::Scaduta,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Attesa::Chiusa,
            }
        }
    }

    /// Rifiuta le voci da una in poi. `false` = non legge nessuno, ma nella ricevuta ci sono tutte.
    pub fn rifiuta_da(&mut self, da: usize, quante: usize, motivo: Motivo) -> bool {
        for indice in da..quante {
            self.scrivi(&EventoAzione::Rifiutato { indice: indice as u32, motivo, ora_in: None, impronta: None, byte: None, perso: false });
        }
        !self.rotto
    }
}

/// Il codice d'uscita di [`giro`].
#[cfg(test)]
fn esegui_con(ingresso: impl BufRead + Send + 'static, uscita: impl Write, attesa: Duration, lavoro: impl FnOnce(&Incarico, &mut Canale<'_>) -> bool) -> i32 {
    giro(ingresso, uscita, attesa, lavoro).0
}

/// `lavoro` esegue l'ordine e dice se è arrivato in fondo. Dà il codice d'uscita, e se la shell può essere ancora ferma.
fn giro(ingresso: impl BufRead + Send + 'static, mut uscita: impl Write, attesa: Duration, lavoro: impl FnOnce(&Incarico, &mut Canale<'_>) -> bool) -> (i32, bool) {
    let chiuso = Arc::new(AtomicBool::new(false));
    let (conferma, conferme) = mpsc::channel();
    let mut canale = Canale::nuovo(&mut uscita, chiuso.clone(), conferme, attesa);
    if !canale.scrivi(&EventoAzione::Pronto { versione: VERSIONE }) {
        return (GUASTO, false);
    }
    let (manda, arrivi) = mpsc::channel();
    std::thread::spawn(move || ascolta(ingresso, &manda, &conferma, &chiuso));
    let ordine = match arrivi.recv() {
        Ok(Some(ordine)) => ordine,
        Ok(None) => return (RIFIUTATO, false),
        // Chiuso prima di un ordine.
        Err(_) => return (FINITO, false),
    };
    match catch_unwind(AssertUnwindSafe(|| lavoro(&ordine, &mut canale))) {
        // Anche con un panico la shell può essere rimasta ferma.
        Err(_) => return (GUASTO, canale.smesso),
        Ok(true) => _ = canale.scrivi(&EventoAzione::Finito),
        Ok(false) => {}
    }
    (if canale.rotto { GUASTO } else { FINITO }, canale.smesso)
}

/// Alza la bandierina comunque finisca, anche con un panico.
struct Chiusura<'a>(&'a AtomicBool);

impl Drop for Chiusura<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Manda l'ordine, `None` se non è valido, e poi le conferme finché lo stdin non si chiude. Tutto il resto, anche un secondo
/// ordine, si ignora.
fn ascolta(mut ingresso: impl BufRead, manda: &mpsc::Sender<Option<Incarico>>, conferma: &mpsc::Sender<u32>, chiuso: &AtomicBool) {
    let _chiuso = Chiusura(chiuso);
    let mut riga = Vec::new();
    let Some(letta) = prossima(&mut ingresso, &mut riga) else { return };
    let ordine = letta.and_then(incarico_da_riga).ok();
    if manda.send(ordine).is_err() {
        return;
    }
    while let Some(letta) = prossima(&mut ingresso, &mut riga) {
        if let Ok(Risposta::Conferma { indice }) = letta.and_then(risposta_da_riga) {
            let _ = conferma.send(indice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disco_protocollo::azioni::{evento_azione_da_riga, riga_da_incarico, riga_da_risposta, DaRimettere, Risposta};
    #[cfg(windows)]
    use disco_protocollo::azioni::{ricevuta_da_riga, Ricevuta, RICEVUTA};
    #[cfg(windows)]
    use disco_protocollo::Codice;
    use disco_protocollo::Richiesta;
    use std::io::{BufReader, Read};
    #[cfg(windows)]
    use std::path::PathBuf;

    /// Uno stdin che resta aperto finché c'è chi manda. Dà un segno ogni volta che gli si chiede altro e non ha più niente: dal
    /// secondo in poi, chi legge ha già consegnato tutte le righe di prima.
    struct Aperto(mpsc::Receiver<Vec<u8>>, Vec<u8>, mpsc::Sender<()>);

    impl Read for Aperto {
        fn read(&mut self, dove: &mut [u8]) -> io::Result<usize> {
            if self.1.is_empty() {
                // Quasi nessuna prova ascolta.
                let _ = self.2.send(());
                self.1 = self.0.recv().unwrap_or_default();
            }
            let n = self.1.len().min(dove.len());
            dove[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }

    fn aperto(testo: &str) -> (mpsc::Sender<Vec<u8>>, BufReader<Aperto>) {
        let (manda, ingresso, _) = aperto_coi_segni(testo);
        (manda, ingresso)
    }

    /// Come [`aperto`], coi segni di [`Aperto`].
    fn aperto_coi_segni(testo: &str) -> (mpsc::Sender<Vec<u8>>, BufReader<Aperto>, mpsc::Receiver<()>) {
        let ((manda, arrivi), (segna, segni)) = (mpsc::channel(), mpsc::channel());
        manda.send(testo.as_bytes().to_vec()).unwrap();
        (manda, BufReader::new(Aperto(arrivi, Vec::new(), segna)), segni)
    }

    fn due_voci() -> String {
        let voce = DaRimettere { ora_in: "segreto".into(), era_in: "segreto".into(), byte: 1, impronta: String::new(), nel_cestino: true };
        let perimetro = Richiesta { radici: vec![], escluse: vec![], dati: String::new(), minimo_byte: 0, cloud: vec![], parole_versione: vec![], ore_recente: 24, scaricati: vec![] };
        riga_da_incarico(&Incarico { id: 41, ordine: Ordine::Rimetti { voci: vec![voce; 2], perimetro } }) + "\n"
    }

    fn eventi(uscita: &[u8]) -> Vec<EventoAzione> {
        std::str::from_utf8(uscita).unwrap().lines().map(|r| evento_azione_da_riga(r).unwrap()).collect()
    }

    const PRONTO: EventoAzione = EventoAzione::Pronto { versione: VERSIONE };

    #[test]
    fn un_ordine_poi_esce() {
        let (_aperto, ingresso) = aperto(&(due_voci() + &due_voci()));
        let mut uscita = Vec::new();
        let codice = esegui_con(ingresso, &mut uscita, ATTESA, |i, c| c.rifiuta_da(0, quanti(&i.ordine), Motivo::NonRiuscito));
        let no = |indice| EventoAzione::Rifiutato { indice, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None, perso: false };
        assert_eq!((codice, eventi(&uscita)), (0, vec![PRONTO, no(0), no(1), EventoAzione::Finito]));
    }

    #[cfg(windows)]
    fn con_dati(dati: &Path) -> String {
        let Ok(Incarico { id, ordine: Ordine::Rimetti { voci, mut perimetro } }) = incarico_da_riga(due_voci().trim_end()) else { panic!() };
        perimetro.dati = dati.to_str().unwrap().to_owned();
        riga_da_incarico(&Incarico { id, ordine: Ordine::Rimetti { voci, perimetro } }) + "\n"
    }

    #[cfg(windows)]
    fn ricevuta(dati: &Path) -> Vec<Ricevuta> {
        let testo = std::fs::read_to_string(dati.join(RICEVUTA)).unwrap();
        testo.lines().filter_map(|r| ricevuta_da_riga(r).ok()).collect()
    }

    /// Ogni esito è già sul disco quando esce sullo stdout, e ci arriva anche se non legge più nessuno.
    #[cfg(windows)]
    #[test]
    fn ricevuta_prima_dello_stdout() {
        /// Uno stdout che a ogni esito guarda la ricevuta, o rotto dopo la prima riga.
        struct Guarda(PathBuf, bool, usize);
        impl Write for Guarda {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                match evento_azione_da_riga(std::str::from_utf8(b).unwrap()).unwrap() {
                    EventoAzione::Pronto { .. } | EventoAzione::Comincio { .. } | EventoAzione::Finito => {}
                    EventoAzione::Mosso { .. } => panic!("solo nella ricevuta"),
                    _ if self.1 => return Err(io::ErrorKind::BrokenPipe.into()),
                    e => {
                        self.2 += 1;
                        let scritte = ricevuta(&self.0);
                        assert_eq!((scritte.len(), scritte.last()), (self.2, Some(&Ricevuta { ordine: 41, evento: e })));
                    }
                }
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for rotto in [false, true] {
            let t = tempfile::tempdir().unwrap();
            let qui = risolto(percorso_risolto(t.path()).unwrap()).unwrap().0;
            // Una riga di prima rimasta a metà: la nuova non si attacca.
            std::fs::write(qui.join(RICEVUTA), "{\"ordine\":4").unwrap();
            let (_aperto, ingresso) = aperto(&con_dati(&qui));
            let fatto = EventoAzione::Fatto { indice: 0, ora_in: "là".into(), impronta: "f00d".into() };
            let codice = esegui_con(ingresso, Guarda(qui.clone(), rotto, 0), ATTESA, |i, c| {
                da_solo(i, c, |c| {
                    c.scrivi(&EventoAzione::Comincio { indice: 1, impronta: None });
                    c.scrivi(&fatto);
                    c.rifiuta_da(1, 2, Motivo::InUso)
                })
            });
            assert_eq!(codice, i32::from(rotto));
            let scritte: Vec<_> = ricevuta(&qui).into_iter().map(|r| r.evento).collect();
            let no = EventoAzione::Rifiutato { indice: 1, motivo: Motivo::InUso, ora_in: None, impronta: None, byte: None, perso: false };
            // Con lo stdout rotto ciò che è già successo si scrive lo stesso.
            assert_eq!(scritte, [fatto, no]);
        }
    }

    /// Dove non si può scrivere la ricevuta non si comincia; attraverso un collegamento nemmeno.
    #[cfg(windows)]
    #[test]
    fn senza_ricevuta_non_si_comincia() {
        for come in ["cartella", "collegamento fisico"] {
            let t = tempfile::tempdir().unwrap();
            let qui = risolto(percorso_risolto(t.path()).unwrap()).unwrap().0;
            if come == "cartella" {
                std::fs::create_dir(qui.join(RICEVUTA)).unwrap();
            } else {
                std::fs::write(qui.join("altro"), "di qualcuno").unwrap();
                std::fs::hard_link(qui.join("altro"), qui.join(RICEVUTA)).unwrap();
            }
            let (_aperto, ingresso) = aperto(&con_dati(&qui));
            let mut uscita = Vec::new();
            assert_eq!(esegui_con(ingresso, &mut uscita, ATTESA, |i, c| da_solo(i, c, |_| panic!("cominciato"))), 0);
            assert!(matches!(eventi(&uscita)[..], [_, EventoAzione::Rifiutato { indice: 0, .. }, EventoAzione::Rifiutato { indice: 1, .. }, EventoAzione::Finito]), "{come}");
            if come != "cartella" {
                assert_eq!(std::fs::read_to_string(qui.join("altro")).unwrap(), "di qualcuno");
            }
        }
    }

    /// Un altro processo delle azioni ancora vivo, o una cartella che non va: non si tocca niente.
    #[cfg(windows)]
    #[test]
    fn un_processo_per_volta() {
        let t = tempfile::tempdir().unwrap();
        let qui = risolto(percorso_risolto(t.path()).unwrap()).unwrap().0;
        let con = |dati: &Path| {
            let (_aperto, ingresso) = aperto(&con_dati(dati));
            let (mut uscita, mut lavorato) = (Vec::new(), false);
            let codice = esegui_con(ingresso, &mut uscita, ATTESA, |o, c| {
                da_solo(o, c, |_| {
                    assert_eq!(Blocco::delle_azioni(dati).err(), Some(Codice::MotoreGiaAperto), "intanto lo tiene lui");
                    lavorato = true;
                    true
                })
            });
            assert_eq!(codice, 0);
            (lavorato, eventi(&uscita))
        };
        let no = |indice| EventoAzione::Rifiutato { indice, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None, perso: false };
        let rifiutato = || (false, vec![PRONTO, no(0), no(1), EventoAzione::Finito]);
        assert_eq!(con(&qui), (true, vec![PRONTO, EventoAzione::Finito]));
        let altro = Blocco::delle_azioni(&qui).unwrap();
        assert_eq!(con(&qui), rifiutato());
        drop(altro);
        // Finito uno, ne può partire un altro.
        assert!(con(&qui).0);
        std::fs::create_dir(qui.join("vera")).unwrap();
        for storta in [PathBuf::new(), "relativa".into(), qui.join("manca"), qui.join("vera").join(".."), qui.join("VERA"), r"\\inventato\x".into()] {
            assert_eq!(con(&storta), rifiutato(), "{storta:?}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn altrove_ogni_ordine_non_riesce() {
        let (_aperto, ingresso) = aperto(&due_voci());
        let mut uscita = Vec::new();
        assert_eq!(esegui_con(ingresso, &mut uscita, ATTESA, lavoro), 0);
        let no = |indice| EventoAzione::Rifiutato { indice, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None, perso: false };
        assert_eq!(eventi(&uscita), [PRONTO, no(0), no(1), EventoAzione::Finito]);
    }

    #[test]
    fn ordine_non_valido_non_fa_niente() {
        for (riga, atteso) in [("?\n", 2), ("{\"tipo\":\"finito\"}\n", 2), ("", 0), (due_voci().trim_end(), 0)] {
            let mut uscita = Vec::new();
            let codice = esegui_con(io::Cursor::new(riga.to_owned()), &mut uscita, ATTESA, |_, _| panic!("niente da fare"));
            assert_eq!((codice, eventi(&uscita)), (atteso, vec![PRONTO]), "{riga}");
        }
    }

    #[test]
    fn stdin_chiuso_si_vede() {
        let (manda, ingresso) = aperto(&due_voci());
        let mut uscita = Vec::new();
        let codice = esegui_con(ingresso, &mut uscita, ATTESA, move |_, c| {
            assert!(c.avanti());
            drop(manda);
            while c.avanti() {
                std::thread::yield_now();
            }
            false
        });
        assert_eq!((codice, eventi(&uscita)), (0, vec![PRONTO]), "senza `Finito`");
    }

    /// Chi risponde a `Comincio` con queste righe, e poi chiude lo stdin se non basta.
    struct Risponde {
        scritto: Vec<u8>,
        manda: Option<mpsc::Sender<Vec<u8>>>,
        righe: Vec<String>,
        chiude: bool,
    }

    impl Write for Risponde {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.scritto.extend_from_slice(b);
            if String::from_utf8_lossy(b).contains("comincio") {
                for r in &self.righe {
                    self.manda.as_ref().unwrap().send(format!("{r}\n").into_bytes()).unwrap();
                }
                if self.chiude {
                    self.manda = None;
                }
            }
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Si va avanti solo con la conferma di quella voce, arrivata dopo il suo `Comincio`.
    #[test]
    fn dopo_comincio_aspetta_la_conferma() {
        let si = |indice| riga_da_risposta(&Risposta::Conferma { indice });
        let rumore = || vec!["?".to_owned(), due_voci().trim_end().to_owned(), si(0), String::new()];
        let con = |altra: Vec<String>| rumore().into_iter().chain(altra).collect::<Vec<_>>();
        for (subito, righe, chiude, atteso) in [
            (String::new(), vec![si(1)], false, true),
            (String::new(), con(vec![si(1)]), false, true),
            // Chiuso subito dopo la conferma: la conferma vale.
            (String::new(), vec![si(1)], true, true),
            (String::new(), vec![], true, false),
            (String::new(), rumore(), true, false),
            // Data in anticipo non dice che il registro è scritto.
            (si(1) + "\n", vec![], true, false),
        ] {
            let (manda, ingresso, segni) = aperto_coi_segni(&(due_voci() + &subito));
            let mut uscita = Risponde { scritto: vec![], manda: Some(manda), righe, chiude };
            let mut andato = None;
            let codice = esegui_con(ingresso, &mut uscita, ATTESA, |_, c| {
                // Al secondo segno la conferma in anticipo è già arrivata: a tempo, su un PC lento, arriverebbe dopo `Comincio`.
                for _ in 0..2 {
                    segni.recv_timeout(ATTESA).expect("nessuno legge lo stdin");
                }
                andato = Some(c.comincio(1, "f00d"));
                false
            });
            let comincio = EventoAzione::Comincio { indice: 1, impronta: Some("f00d".into()) };
            assert_eq!((codice, andato, eventi(&uscita.scritto)), (0, Some(if atteso { Attesa::Confermata } else { Attesa::Chiusa }), vec![PRONTO, comincio]), "{:?} {chiude}", uscita.righe);
        }
    }

    /// isola è viva, ma la conferma giusta non arriva: si smette da soli, e una in ritardo non conta.
    #[test]
    fn conferma_attesa_al_piu_un_tempo() {
        for righe in [vec![], vec![riga_da_risposta(&Risposta::Conferma { indice: 0 }); 3]] {
            let (manda, ingresso) = aperto(&due_voci());
            let mut uscita = Risponde { scritto: vec![], manda: Some(manda.clone()), righe, chiude: false };
            let da = Instant::now();
            // Se si aspettasse senza limite, la prova finirebbe così.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(5));
                let _ = manda.send(vec![]);
                drop(manda);
            });
            let mut andata = None;
            let codice = esegui_con(ingresso, &mut uscita, Duration::from_millis(100), |_, c| {
                andata = Some(c.comincio(1, "f00d"));
                false
            });
            assert_eq!((codice, andata), (0, Some(Attesa::Scaduta)));
            assert!((Duration::from_millis(100)..Duration::from_secs(4)).contains(&da.elapsed()));
        }
    }

    /// Scrive le prime righe, poi non legge più nessuno.
    struct Rotto(u32);

    impl Write for Rotto {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0 = self.0.checked_sub(1).ok_or(io::ErrorKind::BrokenPipe)?;
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn stdout_chiuso_si_ferma() {
        assert_eq!(esegui_con(io::empty(), Rotto(0), ATTESA, |_, _| panic!("niente da fare")), 1);
        let (_aperto, ingresso) = aperto(&due_voci());
        let codice = esegui_con(ingresso, Rotto(1), ATTESA, |_, c| {
            assert!(c.avanti() && !c.scrivi(&EventoAzione::Comincio { indice: 0, impronta: None }) && !c.avanti());
            false
        });
        assert_eq!(codice, 1);
    }

    /// In un processo a parte: ciò che un panico scrive vale per tutto il processo.
    #[test]
    fn panico_senza_percorsi() {
        const FIGLIO: &str = "AZIONI_PROVA_PANICO";
        struct Guasto;
        impl Read for Guasto {
            fn read(&mut self, _dove: &mut [u8]) -> io::Result<usize> {
                panic!(r"C:\segreto\nome.pdf")
            }
        }
        if std::env::var_os(FIGLIO).is_some() {
            assert_eq!(esegui(BufReader::new(Guasto), io::sink()), 0);
            let (_aperto, ingresso) = aperto(&due_voci());
            assert_eq!(esegui_con(ingresso, io::sink(), ATTESA, |_, _| panic!(r"C:\segreto\nome.pdf")), 1);
            return;
        }
        let esito = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "ciclo::tests::panico_senza_percorsi", "--nocapture"])
            .env(FIGLIO, "1")
            .output()
            .unwrap();
        let errori = String::from_utf8_lossy(&esito.stderr).into_owned();
        assert!(esito.status.success(), "{errori}");
        assert_eq!((errori.matches(PANICO).count(), errori.contains("segreto")), (2, false), "{errori}");
    }
}
