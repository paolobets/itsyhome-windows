//! Il ciclo del motore: riceve i comandi su stdin, visita le cartelle, riferisce su stdout ed esce.
//!
//! Tre thread. Chi chiama [`esegui`] coordina ed è il solo che scrive; uno legge i comandi, uno lavora. Così un
//! disco lento o un file grande non ritardano né le risposte né l'uscita: dopo `Ferma`, o con lo stdin chiuso,
//! chi lavora ha un tempo massimo per fermarsi e chiudere l'indice, poi si esce comunque. L'indice regge
//! un'uscita a metà: si riscrive a parte e si rinomina.
//!
//! In uscita: 0 = giro finito, fermato o non più voluto; 2 = comando non valido prima di cominciare, o richiesta
//! rifiutata; 1 = guasto interno, o nessuno legge più lo stdout.
//!
//! Il giro visita le cartelle due volte, per non tenere in memoria tutti i percorsi: la prima conta le
//! dimensioni e cerca le versioni, una cartella alla volta; la seconda raccoglie solo i file la cui dimensione si
//! ripete, che poi si confrontano. Un file comparso fra le due può non esserci: lo trova il giro dopo. Uno sparito o
//! cambiato invece si conta. «Nessun doppione» vale solo con `negati` e `cambiati` a zero, e solo per ciò che si guarda:
//! restano fuori i file recenti, solo nel cloud, coi nomi illeggibili o sotto il minimo, i repository e le cartelle vietate.
//! Fra le due visite si guardano gli scaricati, che la prima ha già raccolto.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use disco_protocollo::{comando_da_riga, riga_da_evento, Codice, Comando, Contatori, Esito, Evento, Gruppo, Richiesta, RIGA_MASSIMA, VERSIONE};

use crate::doppioni::{entro_i_tetti, gruppi};
use crate::impronte::{self, Lettura};
use crate::indice::{Blocco, Indice};
use crate::perimetro::{cartelle_di_sistema, Perimetro, Rifiuto};
use crate::scaricati::Raccolta;
use crate::scorri::{scorri_con, Attributi, AttributiVeri, Controllo, Fine, OneDrive, Recenti, Trovato};
use crate::sistema;
use crate::versioni::{versioni, Parole};

/// Il primo argomento di `assistente.exe` che avvia il motore al posto di isola.
pub const ARGOMENTO: &str = "--motore-disco";

/// Uno scaricato delle ultime 24 ore non si propone mai, anche se per la richiesta «recente» è meno.
const ORE_SCARICATI: u32 = 24;

const FINITO: i32 = 0;
const GUASTO: i32 = 1;
const RIFIUTATO: i32 = 2;

/// Al più un avanzamento ogni tanto così.
const PASSO: Duration = Duration::from_secs(1);
/// Quanto si aspetta chi lavora, dopo `Ferma` o con lo stdin chiuso.
const CHIUSURA: Duration = Duration::from_millis(1500);
/// Con lo stdin chiuso, dopo tanto il processo esce anche se chi coordina è bloccato a scrivere su uno stdout
/// che nessuno legge.
const USCITA_FORZATA: Duration = Duration::from_millis(1900);

/// Tutto ciò che si scrive su stderr per un errore interno: il messaggio di Rust può contenere un percorso.
const PANICO: &str = "motore disco: errore interno";

/// Fa un giro e dà il codice d'uscita. Va chiamata una volta sola, da un processo che non fa altro: abbassa la
/// priorità di tutto il processo, cambia ciò che un panico scrive, e se lo stdin si chiude può terminarlo da sé.
/// Chi chiama esca subito dopo: chi legge lo stdin è ancora lì, e forse anche chi lavora.
pub fn esegui(ingresso: impl BufRead + Send + 'static, uscita: impl Write) -> i32 {
    esegui_nel_processo(ingresso, uscita, Ambiente::vero())
}

/// Come [`esegui`], ma senza cartelle di sistema da evitare: ogni cartella temporanea su cui provarlo sta in
/// `AppData`. Solo per `examples/motore.rs`: una prova controlla che non la usi nessun altro.
#[doc(hidden)]
pub fn esegui_in_prova(ingresso: impl BufRead + Send + 'static, uscita: impl Write) -> i32 {
    esegui_nel_processo(ingresso, uscita, Ambiente { sistema: Vec::new(), ..Ambiente::vero() })
}

fn esegui_nel_processo(ingresso: impl BufRead + Send + 'static, uscita: impl Write, ambiente: Ambiente) -> i32 {
    // Non `eprintln!`: se lo stderr è chiuso andrebbe in panico anche lui.
    std::panic::set_hook(Box::new(|_| drop(writeln!(io::stderr(), "{PANICO}"))));
    esegui_con(ingresso, uscita, ambiente)
}

type Esiste = dyn Fn(&Path) -> io::Result<bool> + Send;

/// Ciò che il motore chiede al sistema: nelle prove è finto, o ristretto alla cartella temporanea.
struct Ambiente {
    /// Le cartelle da non leggere mai.
    sistema: Vec<PathBuf>,
    fissa: fn(&Path) -> bool,
    risolvi: fn(&Path) -> io::Result<PathBuf>,
    esiste: Box<Esiste>,
    file_system: fn(&Path) -> Option<String>,
    attributi: Box<dyn Attributi + Send>,
    onedrive: fn() -> OneDrive,
    adesso: fn() -> SystemTime,
    priorita: Box<dyn Fn() + Send>,
    passo: Duration,
    chiusura: Duration,
    uscita_forzata: Duration,
    /// Chiamata dopo `uscita_forzata` da che lo stdin si è chiuso.
    esci: fn(),
}

impl Ambiente {
    fn vero() -> Self {
        Self {
            sistema: cartelle_di_sistema(),
            fissa: sistema::unita_fissa,
            risolvi: sistema::percorso_risolto,
            esiste: Box::new(sistema::esiste),
            file_system: sistema::file_system,
            attributi: Box::new(AttributiVeri),
            onedrive: OneDrive::del_sistema,
            adesso: SystemTime::now,
            priorita: Box::new(sistema::priorita_bassa),
            passo: PASSO,
            chiusura: CHIUSURA,
            uscita_forzata: USCITA_FORZATA,
            esci: || std::process::exit(FINITO),
        }
    }
}

/// Ciò che arriva a chi coordina.
enum Arrivo {
    // Da chi legge lo stdin.
    Avvia(Richiesta),
    Pausa,
    Riprendi,
    Ferma,
    /// Un comando da non eseguire.
    Errore(Codice),
    Chiuso,
    // Da chi lavora.
    Rifiutata(Rifiuto),
    /// L'esito è pronto, in [`Giro::trovato`]. Qui non c'è: se il limite scade con questo in coda, esce lo stesso.
    Esito,
    /// Ha finito, indice compreso.
    Finito,
}

/// Manda l'ultimo messaggio di un thread comunque finisca, anche con un panico: chi coordina non resta ad aspettare.
struct AllaFine(Sender<Arrivo>, Option<Arrivo>);

impl Drop for AllaFine {
    fn drop(&mut self) {
        if let Some(ultimo) = self.1.take() {
            // Se non ascolta più nessuno non serve.
            let _ = self.0.send(ultimo);
        }
    }
}

/// Lo stdout. Ogni evento è una riga intera, scritta in una volta e poi svuotata.
struct Uscita<W> {
    dove: W,
    /// Non c'è più niente da dire: lo stdin si è chiuso.
    muta: bool,
    /// Non legge più nessuno.
    rotta: bool,
}

impl<W: Write> Uscita<W> {
    fn scrivi(&mut self, e: &Evento) {
        if self.muta || self.rotta {
            return;
        }
        let mut riga = riga_da_evento(e);
        riga.push('\n');
        self.rotta = self.dove.write_all(riga.as_bytes()).and_then(|()| self.dove.flush()).is_err();
    }

    /// Il codice con cui uscire, se non è andato storto altro.
    fn codice(&self) -> i32 {
        if self.rotta { GUASTO } else { FINITO }
    }
}

fn esegui_con(ingresso: impl BufRead + Send + 'static, uscita: impl Write, ambiente: Ambiente) -> i32 {
    let mut uscita = Uscita { dove: uscita, muta: false, rotta: false };
    uscita.scrivi(&Evento::Pronto { versione: VERSIONE });
    if uscita.rotta {
        return GUASTO;
    }
    let (manda, arrivi) = mpsc::channel();
    let (al_lettore, dopo, esci) = (manda.clone(), ambiente.uscita_forzata, ambiente.esci);
    thread::spawn(move || {
        let chiuso = AllaFine(al_lettore.clone(), Some(Arrivo::Chiuso));
        ascolta(ingresso, &al_lettore);
        drop(chiuso);
        thread::sleep(dopo);
        esci();
    });

    let richiesta = loop {
        match arrivi.recv() {
            Ok(Arrivo::Avvia(r)) => break r,
            Ok(Arrivo::Errore(codice)) => {
                uscita.scrivi(&Evento::Errore { codice, quale: None });
                return RIFIUTATO;
            }
            // Non c'è ancora niente da sospendere.
            Ok(Arrivo::Pausa | Arrivo::Riprendi) => {}
            _ => return FINITO,
        }
    };

    let (passo, chiusura) = (ambiente.passo, ambiente.chiusura);
    let giro = Arc::new(Giro::default());
    let di_chi_lavora = giro.clone();
    thread::spawn(move || {
        let _finito = AllaFine(manda.clone(), Some(Arrivo::Finito));
        lavora(&richiesta, &ambiente, &di_chi_lavora, &manda);
    });

    let mut prossimo = Instant::now() + passo;
    let (mut in_pausa, mut concluso) = (false, false);
    // Da quando ci si ferma: fin quando aspettare chi lavora.
    let mut limite = None;
    let ferma = |limite: &mut Option<Instant>| {
        giro.ferma();
        limite.get_or_insert_with(|| Instant::now() + chiusura);
    };
    loop {
        if uscita.rotta {
            ferma(&mut limite);
        }
        let scade = limite.or((!in_pausa && !concluso).then_some(prossimo));
        let arrivo = match scade.map(|q| q.saturating_duration_since(Instant::now())) {
            None => arrivi.recv().map_err(|_| RecvTimeoutError::Disconnected),
            // Prima di ciò che è in coda: chi manda comandi senza sosta non deve rimandare la scadenza.
            Some(Duration::ZERO) => Err(RecvTimeoutError::Timeout),
            Some(manca) => arrivi.recv_timeout(manca),
        };
        match arrivo {
            Err(RecvTimeoutError::Timeout) if limite.is_some() => {
                if !concluso {
                    uscita.scrivi(&Evento::Esito(giro.finora()));
                }
                return uscita.codice();
            }
            Err(RecvTimeoutError::Timeout) => {
                uscita.scrivi(&giro.avanzamento());
                prossimo = Instant::now() + passo;
            }
            Ok(Arrivo::Pausa) => {
                in_pausa = true;
                giro.pausa(true);
            }
            Ok(Arrivo::Riprendi) => {
                in_pausa = false;
                giro.pausa(false);
            }
            Ok(Arrivo::Ferma) => ferma(&mut limite),
            Ok(Arrivo::Chiuso) => {
                // Dopo `Ferma` l'esito è promesso, anche a chi intanto ha chiuso.
                uscita.muta = limite.is_none();
                ferma(&mut limite);
            }
            Ok(Arrivo::Avvia(_)) => uscita.scrivi(&Evento::Errore { codice: Codice::GiaInCorso, quale: None }),
            Ok(Arrivo::Errore(codice)) => uscita.scrivi(&Evento::Errore { codice, quale: None }),
            Ok(Arrivo::Rifiutata(Rifiuto { codice, quale })) => {
                uscita.scrivi(&Evento::Errore { codice, quale });
                return if uscita.muta { FINITO } else { RIFIUTATO };
            }
            Ok(Arrivo::Esito) => {
                uscita.scrivi(&Evento::Esito(giro.finora()));
                concluso = true;
            }
            Ok(Arrivo::Finito) if concluso || uscita.muta => return uscita.codice(),
            // Chi lavorava si è fermato per un panico.
            Ok(Arrivo::Finito) | Err(RecvTimeoutError::Disconnected) => return GUASTO,
        }
    }
}

/// Passa i comandi a chi coordina, finché lo stdin non si chiude.
fn ascolta(mut ingresso: impl BufRead, manda: &Sender<Arrivo>) {
    let (mut riga, mut avviato) = (Vec::new(), false);
    while let Some(letta) = prossima(&mut ingresso, &mut riga) {
        let arrivo = match letta.and_then(comando_da_riga) {
            // Una richiesta può pesare un mega: la seconda si butta qui, non si mette in coda.
            Ok(Comando::Avvia(_)) if avviato => Arrivo::Errore(Codice::GiaInCorso),
            Ok(Comando::Avvia(r)) => {
                avviato = true;
                Arrivo::Avvia(r)
            }
            Ok(Comando::Pausa) => Arrivo::Pausa,
            Ok(Comando::Riprendi) => Arrivo::Riprendi,
            Ok(Comando::Ferma) => Arrivo::Ferma,
            Err(codice) => Arrivo::Errore(codice),
        };
        if manda.send(arrivo).is_err() {
            return;
        }
    }
}

/// La prossima riga non vuota, senza la sua fine; `None` = lo stdin è finito o non si legge più. In `riga` non
/// si accumula mai più di [`RIGA_MASSIMA`] e la fine: di una riga più lunga il resto si scarta. Una riga senza
/// fine è stata troncata, e non vale.
pub fn prossima<'a>(ingresso: &mut impl BufRead, riga: &'a mut Vec<u8>) -> Option<Result<&'a str, Codice>> {
    loop {
        riga.clear();
        // Un posto in più, oltre a `\r\n`, non serve: `read_until` si ferma lì e la riga risulta senza fine.
        io::Read::take(&mut *ingresso, RIGA_MASSIMA as u64 + 2).read_until(b'\n', riga).ok()?;
        if riga.last() != Some(&b'\n') {
            if riga.len() < RIGA_MASSIMA + 2 {
                return None;
            }
            ingresso.skip_until(b'\n').ok()?;
            return Some(Err(Codice::RigaNonValida));
        }
        riga.pop();
        if riga.last() == Some(&b'\r') {
            riga.pop();
        }
        if !riga.is_empty() {
            break;
        }
    }
    if riga.len() > RIGA_MASSIMA {
        return Some(Err(Codice::RigaNonValida));
    }
    Some(std::str::from_utf8(riga).map_err(|_| Codice::RigaNonValida))
}

#[derive(Default)]
struct Segnali {
    in_pausa: bool,
    fermo: bool,
}

/// Il giro in corso, visto da chi coordina e da chi lavora.
#[derive(Default)]
struct Giro {
    segnali: Mutex<Segnali>,
    cambiati: Condvar,
    /// I due numeri di [`Evento::Avanzamento`].
    file: AtomicU64,
    byte: AtomicU64,
    /// Ciò che si è trovato finora: si aggiorna alla fine di ogni visita e dei confronti. Lo prende solo chi coordina.
    trovato: Mutex<Esito>,
}

/// Un panico di chi lavora non deve fermare chi coordina.
fn blocca<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Giro {
    fn pausa(&self, si: bool) {
        blocca(&self.segnali).in_pausa = si;
        self.cambiati.notify_all();
    }

    /// Vale anche in pausa, e non si torna indietro.
    fn ferma(&self) {
        blocca(&self.segnali).fermo = true;
        self.cambiati.notify_all();
    }

    fn visti(&self, file: &[Trovato]) {
        self.file.fetch_add(file.len() as u64, Ordering::Relaxed);
        self.letti(file.iter().fold(0, |somma, t| somma.saturating_add(t.byte)));
    }

    fn avanzamento(&self) -> Evento {
        Evento::Avanzamento { file: self.file.load(Ordering::Relaxed), byte: self.byte.load(Ordering::Relaxed) }
    }

    /// L'esito, o ciò che ce n'è: `completo` è vero solo se il giro è arrivato in fondo.
    fn finora(&self) -> Esito {
        std::mem::take(&mut *blocca(&self.trovato))
    }
}

impl Controllo for Giro {
    fn prosegui(&self) -> bool {
        let segnali = blocca(&self.segnali);
        let segnali = self.cambiati.wait_while(segnali, |s| s.in_pausa && !s.fermo).unwrap_or_else(PoisonError::into_inner);
        !segnali.fermo
    }

    fn subito(&self) -> Option<bool> {
        let segnali = blocca(&self.segnali);
        if segnali.fermo {
            return Some(false);
        }
        (!segnali.in_pausa).then_some(true)
    }

    fn letti(&self, byte: u64) {
        self.byte.fetch_add(byte, Ordering::Relaxed);
    }
}

/// Un giro intero: controlla la richiesta, cerca, manda l'esito e poi chiude l'indice, anche se è stato fermato.
fn lavora(r: &Richiesta, a: &Ambiente, giro: &Giro, manda: &Sender<Arrivo>) {
    (a.priorita)();
    // Prima le cartelle: per una richiesta rifiutata non si scrive niente.
    let aperti = Perimetro::nuovo(r, &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system).and_then(|p| {
        let dati = p.dati(&r.dati, a.fissa, a.risolvi, a.file_system)?;
        let blocco = Blocco::prendi(&dati)?;
        Ok((p, blocco, Indice::apri(&dati)?))
    });
    // Il blocco dura finché l'indice non è chiuso.
    let (perimetro, _blocco, mut indice) = match aperti {
        Ok(aperti) => aperti,
        Err(rifiuto) => {
            let _ = manda.send(Arrivo::Rifiutata(rifiuto));
            return;
        }
    };
    let completo = cerca(&perimetro, r, a, &mut indice, giro);
    let _ = manda.send(Arrivo::Esito);
    // Se non riesce resta l'indice di prima, buono.
    let _ = if completo { indice.chiudi_senza_spariti() } else { indice.chiudi() };
}

/// Cerca doppioni e versioni, e li lascia in `giro`. Se è fermato prima della fine, o se una radice non risponde
/// più, l'esito non è `completo`: lo dice anche a chi chiama. Delle cartelle guarda solo `p`, della richiesta il resto.
fn cerca(p: &Perimetro, r: &Richiesta, a: &Ambiente, indice: &mut Indice, giro: &Giro) -> bool {
    let visita = Visita {
        perimetro: p,
        attributi: &*a.attributi,
        onedrive: (a.onedrive)(),
        recenti: Recenti::nuovi((a.adesso)(), r.ore_recente),
        parole: Parole::da(&r.parole_versione),
        controllo: giro,
        giro,
        persa: Cell::new(false),
    };
    // I file vuoti sono tutti uguali, ma non c'è spazio da liberare.
    let minimo = r.minimo_byte.max(1);
    let Some(mut attesi) = visita.prima(minimo, indice) else { return false };
    if !visita.scaricati(&mut attesi) {
        return false;
    }
    let Some(candidati) = visita.seconda(attesi) else { return false };
    let mut letture = Contatori::default();
    let mut tagliati = 0;
    let (doppioni, finiti) = gruppi(candidati, indice, giro, &mut letture, &mut tagliati);
    let (doppioni, fuori) = entro_i_tetti(doppioni);
    let mut trovato = blocca(&giro.trovato);
    trovato.doppioni = doppioni;
    trovato.doppioni_fuori = tagliati + fuori;
    con_le_letture(&mut trovato.contatori, letture);
    trovato.completo = finiti && !visita.persa.get();
    trovato.completo
}

/// Leggendo un file si può scoprire solo che non si legge o che è cambiato.
fn con_le_letture(visita: &mut Contatori, letture: Contatori) {
    visita.negati += letture.negati;
    visita.cambiati += letture.cambiati;
}

/// Ciò che la seconda visita deve ritrovare.
struct Attesi {
    /// Dimensione e [`firma`] dei file la cui dimensione si ripete, in ordine. Sedici byte a file, finché dura la
    /// prima visita per tutti quelli dal minimo in su.
    file: Vec<(u64, u64)>,
    /// Quanti ne ha già contati la prima visita, letture escluse.
    negati: u64,
    /// Da guardare prima della seconda visita.
    scaricati: Raccolta,
}

impl Attesi {
    fn aspetta(&self, t: &Trovato) -> bool {
        self.file.binary_search(&(t.byte, firma(&t.percorso))).is_ok()
    }
}

/// Al posto del percorso, che in memoria peserebbe troppo. Se due file della stessa dimensione avessero la stessa
/// si sbaglierebbe solo un contatore.
fn firma(p: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    p.hash(&mut h);
    h.finish()
}

/// Lascia solo i file la cui dimensione si ripete. Sul posto: con milioni di file una copia peserebbe.
fn solo_ripetute(in_ordine: &mut Vec<(u64, u64)>) {
    let (mut tenuti, mut da) = (0, 0);
    while let Some(primo) = in_ordine.get(da) {
        let quanti = in_ordine[da..].partition_point(|f| f.0 == primo.0);
        if quanti > 1 {
            in_ordine.copy_within(da..da + quanti, tenuti);
            tenuti += quanti;
        }
        da += quanti;
    }
    in_ordine.truncate(tenuti);
    in_ordine.shrink_to_fit();
}

struct Visita<'a> {
    perimetro: &'a Perimetro,
    attributi: &'a dyn Attributi,
    onedrive: OneDrive,
    /// Lo stesso istante per le due visite: devono saltare gli stessi file recenti.
    recenti: Recenti,
    parole: Parole,
    /// Lo stesso `giro`, salvo nelle prove.
    controllo: &'a dyn Controllo,
    giro: &'a Giro,
    /// In una delle due visite una radice non si è potuta leggere: le altre si guardano lo stesso.
    persa: Cell<bool>,
}

impl Visita<'_> {
    /// `false` = fermata.
    fn percorri(&self, n: &mut Contatori, cartella: &mut dyn FnMut(&Path, Vec<Trovato>)) -> bool {
        let fine = scorri_con(self.perimetro, self.attributi, &self.onedrive, self.recenti, self.controllo, n, &mut |quale, file| {
            self.giro.visti(&file);
            cartella(quale, file);
        });
        if fine == Fine::RadicePersa {
            self.persa.set(true);
        }
        fine != Fine::Fermata
    }

    /// Cerca le versioni e gli scaricati, e dà i file, da `minimo` in su, la cui dimensione si ripete. `None` = fermata; versioni e
    /// contatori restano comunque in `giro`.
    fn prima(&self, minimo: u64, indice: &mut Indice) -> Option<Attesi> {
        let mut file_visti: Vec<(u64, u64)> = Vec::new();
        let mut raccolta = Trovate::default();
        let (mut scaricati, quasi_recenti) = (Raccolta::default(), self.recenti.almeno(ORE_SCARICATI));
        let (indice, letture, interrotta) = (RefCell::new(indice), RefCell::new(Contatori::default()), Cell::new(false));
        let impronta = |t: &Trovato| {
            if interrotta.get() {
                return None;
            }
            let letta = impronta(t, &mut indice.borrow_mut(), self.controllo);
            // Dal minimo in su il file è anche da confrontare coi doppioni (qui si chiede solo di file di
            // dimensione ripetuta): si riapre lì, e si conta lì, o alla seconda visita se non c'è più.
            let mut n = letture.borrow_mut();
            let da_contare = u64::from(t.byte < minimo);
            match letta {
                Lettura::Fatta(i) => return Some(i),
                Lettura::Cambiato => n.cambiati += da_contare,
                Lettura::Negata => n.negati += da_contare,
                Lettura::Interrotta => interrotta.set(true),
            }
            None
        };
        let mut n = Contatori::default();
        let finita = self.percorri(&mut n, &mut |cartella, file| {
            file_visti.extend(file.iter().filter(|t| t.byte >= minimo).map(|t| (t.byte, firma(&t.percorso))));
            indice.borrow_mut().visti(&file);
            let mut tagliati = 0;
            let trovate = versioni(&file, &self.parole, &impronta, &mut tagliati);
            // Fermati a metà, copie identiche sembrerebbero versioni.
            if !interrotta.get() {
                raccolta.fuori += tagliati;
                raccolta.aggiungi(trovate);
            }
            if self.perimetro.di_scaricati(cartella) {
                scaricati.aggiungi(file, &quasi_recenti);
            }
        });
        n.recenti += scaricati.recenti;
        let negati = n.negati;
        con_le_letture(&mut n, letture.take());
        *blocca(&self.giro.trovato) =
            Esito { versioni: raccolta.gruppi, versioni_fuori: raccolta.fuori, scaricati_fuori: scaricati.fuori, contatori: n, ..Default::default() };
        // Se ci si è fermati leggendo nell'ultima cartella, la visita non lo sa.
        if !finita || interrotta.get() {
            return None;
        }
        file_visti.sort_unstable();
        solo_ripetute(&mut file_visti);
        Some(Attesi { file: file_visti, negati, scaricati })
    }

    /// Guarda gli scaricati raccolti alla prima visita. `false` = fermata: in `giro` resta ciò che si è fatto. Uno sparito o
    /// cambiato si conta qui solo se non lo conterà la seconda visita, che lo aspetta.
    fn scaricati(&self, attesi: &mut Attesi) -> bool {
        let raccolti = std::mem::take(&mut attesi.scaricati);
        let (mut fatti, mut cambiati) = (Vec::new(), 0);
        let finiti = raccolti.guarda(self.controllo, &mut fatti, &mut |t| cambiati += u64::from(!attesi.aspetta(t)));
        let mut trovato = blocca(&self.giro.trovato);
        trovato.scaricati = fatti;
        trovato.contatori.cambiati += cambiati;
        finiti
    }

    /// I file da confrontare. `None` = fermata.
    ///
    /// Ai contatori della prima visita, che restano quelli, si aggiunge ciò che nel frattempo si è perso: le cartelle
    /// che non si leggono più in `negati`, i file attesi che non ci sono, o non sono più da confrontare, in
    /// `cambiati`. Uno nuovo si confronta, ma non ne compensa uno che manca.
    fn seconda(&self, attesi: Attesi) -> Option<Vec<Trovato>> {
        if attesi.file.is_empty() {
            return Some(Vec::new());
        }
        let (mut candidati, mut mancano, mut n) = (Vec::new(), attesi.file.len() as u64, Contatori::default());
        let finita = self.percorri(&mut n, &mut |_, file| {
            for t in file {
                let stessi = attesi.file.partition_point(|a| a.0 < t.byte);
                if attesi.file.get(stessi).is_some_and(|a| a.0 == t.byte) {
                    // Un file si incontra una volta sola.
                    mancano = mancano.saturating_sub(u64::from(attesi.aspetta(&t)));
                    candidati.push(t);
                }
            }
        });
        let mut trovato = blocca(&self.giro.trovato);
        trovato.contatori.negati += n.negati.saturating_sub(attesi.negati);
        if !finita {
            // Chi manca può essere solo non ancora visitato.
            return None;
        }
        trovato.contatori.cambiati += mancano;
        Some(candidati)
    }
}

/// Lo SHA-256 di tutto il file: dall'indice, se è ancora lui, o leggendolo.
fn impronta(t: &Trovato, indice: &mut Indice, c: &dyn Controllo) -> Lettura {
    if !c.prosegui() {
        return Lettura::Interrotta;
    }
    let aperto = match impronte::apri(t) {
        Ok(aperto) => aperto,
        Err(l) => return l,
    };
    if let Some(nota) = indice.cerca(t, aperto.1.cambio) {
        return Lettura::Fatta(nota);
    }
    match impronte::intero(aperto, t, c) {
        Ok((letta, stato)) => {
            // Un errore di scrittura costa solo una rilettura.
            let _ = indice.aggiungi(t, stato.cambio, letta);
            Lettura::Fatta(letta)
        }
        Err(l) => l,
    }
}

/// I gruppi trovati una cartella alla volta, sempre entro i tetti dell'esito: la memoria non cresce col disco.
#[derive(Default)]
struct Trovate {
    gruppi: Vec<Gruppo>,
    /// Quanti file sono rimasti fuori finora.
    fuori: u64,
}

impl Trovate {
    /// L'ordine dei tetti è totale: chi resta fuori adesso resterebbe fuori anche alla fine.
    fn aggiungi(&mut self, nuovi: Vec<Gruppo>) {
        if nuovi.is_empty() {
            return;
        }
        self.gruppi.extend(nuovi);
        let (gruppi, fuori) = entro_i_tetti(std::mem::take(&mut self.gruppi));
        self.gruppi = gruppi;
        self.fuori += fuori;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{BufReader, Read};
    use std::sync::mpsc::Receiver;

    use disco_protocollo::{evento_da_riga, riga_da_comando, Nuvola, Quale, FILE_PER_GRUPPO, GRUPPI_MASSIMI, ORE_RECENTE};

    use crate::prove::{crea, domande, esiste_sotto, ntfs, vera};
    use crate::sistema::Reparse;

    /// Quanto si aspetta prima di dire che non succederà: largo, per i PC carichi.
    const ATTESA: Duration = Duration::from_secs(60);
    /// Quanto si sta a guardare che non succeda niente.
    const NIENTE: Duration = Duration::from_millis(300);

    /// Lo stdin: finisce quando si butta chi manda.
    struct Ingresso(Receiver<Vec<u8>>, Vec<u8>);

    impl Read for Ingresso {
        fn read(&mut self, dove: &mut [u8]) -> io::Result<usize> {
            if self.1.is_empty() {
                self.1 = self.0.recv().unwrap_or_default();
            }
            let n = self.1.len().min(dove.len());
            dove[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }

    /// Lo stdout: a ogni `flush` dev'esserci una riga intera, una sola.
    struct Righe {
        manda: Sender<(Instant, Evento)>,
        riga: Vec<u8>,
        /// Se c'è, dopo un errore chi scrive resta fermo finché la prova non lo lascia andare.
        freno: Option<Receiver<()>>,
    }

    impl Write for Righe {
        fn write(&mut self, byte: &[u8]) -> io::Result<usize> {
            self.riga.extend(byte);
            Ok(byte.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            let riga = String::from_utf8(std::mem::take(&mut self.riga)).unwrap();
            assert_eq!(riga.find('\n'), Some(riga.len() - 1), "una riga intera");
            let evento = evento_da_riga(&riga).unwrap();
            let freno = self.freno.as_ref().filter(|_| matches!(evento, Evento::Errore { .. }));
            let _ = self.manda.send((Instant::now(), evento));
            let _ = freno.map(Receiver::recv);
            Ok(())
        }
    }

    /// Un motore che gira in un thread della prova.
    struct Motore {
        comandi: Option<Sender<Vec<u8>>>,
        eventi: Receiver<(Instant, Evento)>,
        codice: Receiver<i32>,
    }

    impl Motore {
        fn nuovo(ambiente: Ambiente) -> Self {
            Self::col_freno(ambiente, None)
        }

        fn col_freno(ambiente: Ambiente, freno: Option<Receiver<()>>) -> Self {
            let ((comandi, da_leggere), (scrive, eventi), (alla_fine, codice)) = (mpsc::channel(), mpsc::channel(), mpsc::channel());
            thread::spawn(move || {
                let ingresso = BufReader::new(Ingresso(da_leggere, Vec::new()));
                let _ = alla_fine.send(esegui_con(ingresso, Righe { manda: scrive, riga: Vec::new(), freno }, ambiente));
            });
            let m = Self { comandi: Some(comandi), eventi, codice };
            assert!(m.evento() == Evento::Pronto { versione: VERSIONE });
            m
        }

        fn riga(&self, riga: &str) {
            self.comandi.as_ref().unwrap().send(format!("{riga}\n").into_bytes()).unwrap();
        }

        fn comando(&self, c: &Comando) {
            self.riga(&riga_da_comando(c));
        }

        fn chiudi(&mut self) {
            self.comandi = None;
        }

        fn evento(&self) -> Evento {
            self.eventi.recv_timeout(ATTESA).expect("nessun evento").1
        }

        /// Il prossimo che non sia un avanzamento.
        fn risposta(&self) -> Evento {
            loop {
                match self.evento() {
                    Evento::Avanzamento { .. } => {}
                    altro => return altro,
                }
            }
        }

        fn errore(&self, atteso: Codice) {
            assert!(self.risposta() == Evento::Errore { codice: atteso, quale: None }, "{atteso:?}");
        }

        /// Aspetta che i comandi già mandati siano stati eseguiti: le risposte arrivano in ordine.
        fn eseguiti(&self) {
            self.riga("?");
            self.errore(Codice::RigaNonValida);
        }

        /// La richiesta non va bene per colpa di questa cartella.
        fn rifiuta(&self, quale: Quale) {
            assert!(self.risposta() == Evento::Errore { codice: Codice::RadiceRifiutata, quale: Some(quale) }, "{quale:?}");
        }

        fn esito(&self) -> Esito {
            match self.risposta() {
                Evento::Esito(e) => e,
                altro => panic!("{altro:?}"),
            }
        }

        /// Esce con questo codice, e senza dire altro che avanzamenti.
        fn esce(&self, atteso: i32) {
            assert_eq!(self.codice.recv_timeout(ATTESA), Ok(atteso));
            assert!(self.eventi.try_iter().all(|(_, e)| matches!(e, Evento::Avanzamento { .. })));
        }
    }

    /// Ferma chi lavora a ogni cartella, finché la prova non lo lascia andare.
    struct Cancello {
        arrivato: Sender<()>,
        avanti: Receiver<()>,
    }

    impl Attributi for Cancello {
        fn attributi(&self, m: &fs::Metadata) -> u32 {
            AttributiVeri.attributi(m)
        }

        fn reparse(&self, p: &Path) -> io::Result<Reparse> {
            let _ = self.arrivato.send(());
            let _ = self.avanti.recv();
            AttributiVeri.reparse(p)
        }

        fn sincronizzata(&self, _: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    /// L'altra parte del cancello: buttata, resta aperto.
    struct Chiave {
        arrivato: Receiver<()>,
        avanti: Sender<()>,
    }

    impl Chiave {
        fn aspetta(&self) {
            self.arrivato.recv_timeout(ATTESA).expect("non è mai arrivato alla cartella");
        }
    }

    struct Prova {
        _t: tempfile::TempDir,
        base: PathBuf,
    }

    impl Prova {
        fn nuova() -> Self {
            let t = tempfile::tempdir().unwrap();
            let base = vera(t.path());
            fs::create_dir(base.join("file")).unwrap();
            fs::create_dir(base.join("dati")).unwrap();
            Self { _t: t, base }
        }

        /// Con due file uguali e uno no.
        fn con_doppioni() -> Self {
            let p = Self::nuova();
            for (nome, byte) in [("a", 7), ("b", 7), ("altro", 8)] {
                p.crea(nome, &[byte; 1000]);
            }
            p
        }

        /// Un file in `file`, anche in una sua sottocartella (`sotto/a`), con una data vecchia.
        fn crea(&self, nome: &str, contenuto: &[u8]) -> PathBuf {
            let p = nome.split('/').fold(self.base.join("file"), |p, s| p.join(s));
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            crea(&p, contenuto);
            p
        }

        fn richiesta(&self, minimo_byte: u64) -> Richiesta {
            let testo = |c: &str| self.base.join(c).to_str().unwrap().to_owned();
            Richiesta { radici: vec![testo("file")], escluse: vec![], dati: testo("dati"), minimo_byte, cloud: vec![], parole_versione: vec![], ore_recente: ORE_RECENTE, scaricati: vec![] }
        }

        fn avvia(&self) -> Comando {
            Comando::Avvia(self.richiesta(0))
        }

        fn ambiente(&self) -> Ambiente {
            Ambiente {
                sistema: Vec::new(),
                fissa: sistema::unita_fissa,
                risolvi: sistema::percorso_risolto,
                esiste: Box::new(esiste_sotto(&self.base)),
                file_system: ntfs,
                attributi: Box::new(AttributiVeri),
                onedrive: OneDrive::nessuno,
                adesso: SystemTime::now,
                // Mai quella vera: vale per tutto il processo delle prove.
                priorita: Box::new(|| {}),
                passo: Duration::from_millis(5),
                chiusura: ATTESA,
                uscita_forzata: Duration::ZERO,
                esci: || {},
            }
        }

        fn ambiente_col_cancello(&self) -> (Ambiente, Chiave) {
            let ((arrivato, a), (avanti, b)) = (mpsc::channel(), mpsc::channel());
            (Ambiente { attributi: Box::new(Cancello { arrivato, avanti: b }), ..self.ambiente() }, Chiave { arrivato: a, avanti })
        }

        /// Un giro senza thread: fatto fino in fondo, e cosa ha trovato.
        fn cerca_con(&self, minimo: u64, giro: &Giro) -> Esito {
            self.cerca_in(self.ambiente(), minimo, giro)
        }

        fn cerca_in(&self, a: Ambiente, minimo: u64, giro: &Giro) -> Esito {
            let r = self.richiesta(minimo);
            let p = Perimetro::nuovo(&r, &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system).unwrap();
            let mut indice = Indice::apri(&self.base.join("dati")).unwrap();
            let completo = cerca(&p, &r, &a, &mut indice, giro);
            let e = giro.finora();
            assert_eq!(e.completo, completo);
            e
        }

        fn cerca(&self, minimo: u64) -> Esito {
            let e = self.cerca_con(minimo, &Giro::default());
            assert!(e.completo);
            e
        }

        /// Una riga da buttare nell'indice: chi lo chiude la toglie.
        fn sporca_indice(&self) {
            fs::write(self.indice(), "sporco\n").unwrap();
        }

        fn indice(&self) -> PathBuf {
            self.base.join("dati").join("disco-indice.jsonl")
        }

        fn indice_chiuso(&self) -> bool {
            !fs::read_to_string(self.indice()).unwrap().contains("sporco") && !self.base.join("dati").join("disco-indice.tmp").exists()
        }
    }

    /// Nomi dei file, gruppo per gruppo.
    fn nomi(g: &[Gruppo]) -> Vec<Vec<&str>> {
        g.iter().map(|g| g.file.iter().map(|f| f.percorso.rsplit(['\\', '/']).next().unwrap()).collect()).collect()
    }

    #[test]
    fn giro_completo() {
        let p = Prova::con_doppioni();
        p.sporca_indice();
        let m = Motore::nuovo(p.ambiente());
        m.comando(&p.avvia());
        let e = m.esito();
        assert!(e.completo);
        assert_eq!(nomi(&e.doppioni), [["a", "b"]]);
        assert_eq!((e.versioni.len(), e.doppioni_fuori + e.versioni_fuori), (0, 0));
        assert!(e.doppioni[0].file.iter().all(|f| f.impronta.as_ref().is_some_and(|i| i.len() == 64)));
        assert_eq!(e.contatori, Contatori { file: 3, cartelle: 1, ..Default::default() });
        // Esce da solo, con lo stdin ancora aperto.
        m.esce(0);
        assert!(p.indice_chiuso());
        assert_eq!(fs::read_to_string(p.indice()).unwrap().lines().count(), 3);
    }

    #[test]
    fn priorita_solo_quando_si_lavora() {
        let p = Prova::con_doppioni();
        let (abbassa, abbassata) = mpsc::channel();
        let m = Motore::nuovo(Ambiente { priorita: Box::new(move || abbassa.send(()).unwrap()), ..p.ambiente() });
        assert!(abbassata.recv_timeout(Duration::from_millis(50)).is_err());
        m.comando(&p.avvia());
        m.esito();
        m.esce(0);
        assert_eq!(abbassata.iter().count(), 1);
    }

    #[test]
    fn pausa_e_ripresa() {
        let p = Prova::con_doppioni();
        let (a, chiave) = p.ambiente_col_cancello();
        let m = Motore::nuovo(a);
        m.comando(&p.avvia());
        chiave.aspetta();
        assert!(matches!(m.evento(), Evento::Avanzamento { .. }), "senza pausa ci sono");
        m.comando(&Comando::Pausa);
        m.eseguiti();
        drop(chiave);
        assert!(m.eventi.recv_timeout(NIENTE).is_err(), "in pausa né avanzamenti né esito");
        // In pausa si risponde lo stesso.
        m.comando(&p.avvia());
        assert!(m.evento() == Evento::Errore { codice: Codice::GiaInCorso, quale: None });
        assert!(m.eventi.recv_timeout(NIENTE).is_err(), "rispondere non fa ripartire il giro");
        m.comando(&Comando::Riprendi);
        assert!(m.esito().completo);
        m.esce(0);
    }

    #[test]
    fn ferma() {
        for in_pausa in [false, true] {
            let p = Prova::con_doppioni();
            p.sporca_indice();
            let (a, chiave) = p.ambiente_col_cancello();
            let m = Motore::nuovo(a);
            m.comando(&p.avvia());
            chiave.aspetta();
            if in_pausa {
                m.comando(&Comando::Pausa);
                m.eseguiti();
                drop(chiave);
                m.comando(&Comando::Ferma);
            } else {
                m.comando(&Comando::Ferma);
                m.eseguiti();
                drop(chiave);
            }
            let e = m.esito();
            assert!(!e.completo && e.doppioni.is_empty());
            m.esce(0);
            assert!(p.indice_chiuso(), "in pausa: {in_pausa}");
        }
    }

    /// Fra le due visite: ciò che si è trovato nella prima c'è.
    #[test]
    fn ferma_a_meta() {
        let p = Prova::con_doppioni();
        p.crea("nota.txt", b"1");
        p.crea("nota v2.txt", b"22");
        let (a, chiave) = p.ambiente_col_cancello();
        let m = Motore::nuovo(a);
        m.comando(&p.avvia());
        chiave.aspetta();
        chiave.avanti.send(()).unwrap();
        chiave.aspetta();
        m.comando(&Comando::Ferma);
        m.eseguiti();
        drop(chiave);
        let e = m.esito();
        assert!(!e.completo && e.doppioni.is_empty());
        assert_eq!(e.versioni.len(), 1);
        assert_eq!(e.contatori, Contatori { file: 5, cartelle: 1, ..Default::default() }, "ciò che non si è visitato non manca");
        m.esce(0);
    }

    /// Chi chiede di fermarsi e chiude subito lo stdin aspetta comunque l'esito.
    #[test]
    fn ferma_e_poi_stdin_chiuso() {
        let p = Prova::con_doppioni();
        let (a, chiave) = p.ambiente_col_cancello();
        let mut m = Motore::nuovo(a);
        m.comando(&p.avvia());
        chiave.aspetta();
        m.comando(&Comando::Ferma);
        m.chiudi();
        assert!(m.eventi.recv_timeout(NIENTE).map_or(true, |(_, e)| matches!(e, Evento::Avanzamento { .. })));
        drop(chiave);
        assert!(!m.esito().completo);
        m.esce(0);
    }

    /// Il limite scade mentre l'esito è già in coda, perché chi coordina era fermo a scrivere: esce quello vero.
    #[test]
    fn ferma_con_l_esito_in_coda() {
        // Il caso si presenta solo se l'errore si scrive prima che scada il limite: di norma al primo colpo, su un PC carico
        // con più tempo.
        let limiti = [50, 200, 1000, 5000].map(Duration::from_millis);
        assert!(limiti.into_iter().any(esito_in_coda), "il limite è sempre scaduto prima dell'errore: non si è provato niente");
    }

    /// `false` = il limite è scaduto prima che chi coordina si fermasse a scrivere: il caso non si è presentato.
    fn esito_in_coda(chiusura: Duration) -> bool {
        let p = Prova::con_doppioni();
        p.sporca_indice();
        p.crea("nota.txt", b"1");
        p.crea("nota v2.txt", b"22");
        let (a, chiave) = p.ambiente_col_cancello();
        let (lascia, freno) = mpsc::channel();
        let m = Motore::col_freno(Ambiente { chiusura, ..a }, Some(freno));
        m.comando(&p.avvia());
        // Alla seconda visita: la prima ha già trovato qualcosa.
        chiave.aspetta();
        chiave.avanti.send(()).unwrap();
        chiave.aspetta();
        // In una volta sola: fra l'uno e l'altro non passa il tempo di questa prova.
        m.riga(&format!("{}\n?", riga_da_comando(&Comando::Ferma)));
        let primo = m.risposta();
        drop(chiave);
        if primo != (Evento::Errore { codice: Codice::RigaNonValida, quale: None }) {
            assert!(matches!(primo, Evento::Esito(_)), "{primo:?}");
            m.esce(0);
            return false;
        }
        let da = Instant::now();
        // L'indice si chiude dopo aver mandato l'esito.
        while !p.indice_chiuso() {
            assert!(da.elapsed() < ATTESA);
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(2 * chiusura);
        lascia.send(()).unwrap();
        let e = m.esito();
        assert_eq!((e.completo, e.versioni.len(), e.contatori.file), (false, 1, 5));
        m.esce(0);
        true
    }

    /// Chi lavora è bloccato dal disco: l'esito arriva lo stesso, con ciò che c'è, e si esce.
    #[test]
    fn ferma_col_disco_bloccato() {
        let p = Prova::con_doppioni();
        let (a, chiave) = p.ambiente_col_cancello();
        let m = Motore::nuovo(Ambiente { chiusura: Duration::from_millis(50), ..a });
        m.comando(&p.avvia());
        chiave.aspetta();
        m.comando(&Comando::Ferma);
        assert!(m.esito() == Esito::default());
        m.esce(0);
    }

    #[test]
    fn prima_di_avvia() {
        let p = Prova::con_doppioni();
        let m = Motore::nuovo(p.ambiente());
        m.comando(&Comando::Ferma);
        m.esce(0);

        let mut m = Motore::nuovo(p.ambiente());
        m.chiudi();
        m.esce(0);

        // Non vogliono dire niente: il giro parte, e non in pausa.
        let m = Motore::nuovo(p.ambiente());
        for c in [Comando::Riprendi, Comando::Pausa, p.avvia()] {
            m.riga("");
            m.comando(&c);
        }
        assert!(m.esito().completo);
        m.esce(0);
    }

    #[test]
    fn stdin_chiuso_durante_il_giro() {
        static CHIUSO: AtomicU64 = AtomicU64::new(0);
        for in_pausa in [false, true] {
            let p = Prova::con_doppioni();
            p.sporca_indice();
            let (a, chiave) = p.ambiente_col_cancello();
            let mut m = Motore::nuovo(Ambiente { esci: || CHIUSO.store(1, Ordering::SeqCst), ..a });
            m.comando(&p.avvia());
            chiave.aspetta();
            if in_pausa {
                m.comando(&Comando::Pausa);
                m.eseguiti();
                drop(chiave);
                m.chiudi();
            } else {
                m.chiudi();
                // `esci` si chiama dopo aver messo in coda la chiusura: l'esito può arrivare solo dopo di lei.
                let da = Instant::now();
                while CHIUSO.load(Ordering::SeqCst) == 0 {
                    assert!(da.elapsed() < ATTESA);
                    thread::sleep(Duration::from_millis(1));
                }
                drop(chiave);
            }
            m.esce(0);
            assert!(p.indice_chiuso(), "in pausa: {in_pausa}");
        }
    }

    /// Coi tempi veri, e chi lavora che non torna più.
    #[test]
    fn stdin_chiuso_col_disco_bloccato() {
        const { assert!(CHIUSURA.as_millis() < USCITA_FORZATA.as_millis() && USCITA_FORZATA.as_millis() < 2000) };
        let p = Prova::con_doppioni();
        let (a, chiave) = p.ambiente_col_cancello();
        let mut m = Motore::nuovo(Ambiente { chiusura: CHIUSURA, ..a });
        m.comando(&p.avvia());
        chiave.aspetta();
        let da = Instant::now();
        m.chiudi();
        m.esce(0);
        // Due secondi, più il ritardo di un PC carico.
        assert!(da.elapsed() < Duration::from_secs(15));
    }

    /// Chi coordina può essere bloccato a scrivere: a uscire pensa chi leggeva.
    #[test]
    fn stdin_chiuso_e_stdout_bloccato() {
        /// Fa passare `Pronto`, poi si blocca.
        struct Bloccato(bool, Receiver<()>);
        impl Write for Bloccato {
            fn write(&mut self, byte: &[u8]) -> io::Result<usize> {
                if self.0 {
                    let _ = self.1.recv();
                }
                Ok(byte.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.0 = true;
                Ok(())
            }
        }
        static USCITO: AtomicU64 = AtomicU64::new(0);
        let p = Prova::con_doppioni();
        let (sblocca, bloccato) = mpsc::channel();
        let ambiente = Ambiente { esci: || USCITO.store(1, Ordering::SeqCst), ..p.ambiente() };
        let ingresso = io::Cursor::new(riga_da_comando(&p.avvia()).into_bytes().into_iter().chain(*b"\n").collect::<Vec<u8>>());
        let motore = thread::spawn(move || esegui_con(ingresso, Bloccato(false, bloccato), ambiente));
        let da = Instant::now();
        while USCITO.load(Ordering::SeqCst) == 0 {
            assert!(da.elapsed() < ATTESA);
            thread::sleep(Duration::from_millis(5));
        }
        drop(sblocca);
        motore.join().unwrap();
    }

    #[test]
    fn secondo_avvia() {
        let p = Prova::con_doppioni();
        let (a, chiave) = p.ambiente_col_cancello();
        let m = Motore::nuovo(a);
        m.comando(&p.avvia());
        chiave.aspetta();
        for _ in 0..2 {
            m.comando(&p.avvia());
            m.errore(Codice::GiaInCorso);
        }
        drop(chiave);
        assert!(m.esito().completo);
        m.esce(0);
    }

    #[test]
    fn riga_non_valida() {
        let p = Prova::con_doppioni();
        let m = Motore::nuovo(p.ambiente());
        m.riga("ciao");
        m.errore(Codice::RigaNonValida);
        m.esce(2);

        // A giro iniziato si continua.
        let (a, chiave) = p.ambiente_col_cancello();
        let m = Motore::nuovo(a);
        m.comando(&p.avvia());
        chiave.aspetta();
        for riga in ["ciao", r#"{"tipo":"boh"}"#] {
            m.riga(riga);
            m.errore(Codice::RigaNonValida);
        }
        drop(chiave);
        assert!(m.esito().completo);
        m.esce(0);
    }

    /// Tutte le righe di un ingresso, com'è andata ognuna.
    fn lette(ingresso: impl Read) -> Vec<Result<String, Codice>> {
        let (mut ingresso, mut riga, mut tutte) = (BufReader::new(ingresso), Vec::new(), Vec::new());
        while let Some(letta) = prossima(&mut ingresso, &mut riga).map(|r| r.map(str::to_owned)) {
            tutte.push(letta);
            assert!(riga.capacity() <= 4 * RIGA_MASSIMA);
        }
        tutte
    }

    #[test]
    fn righe_col_tetto() {
        const NO: Result<String, Codice> = Err(Codice::RigaNonValida);
        let si = |s: &str| Ok(s.to_owned());
        assert_eq!(lette(&b"a\r\n\n\r\nb\n\xff\xfe\nc\ntroncata"[..]), [si("a"), si("b"), NO, si("c")]);
        assert_eq!(lette(&b""[..]), []);
        for fine in ["\n", "\r\n"] {
            for (lunga, vale) in [(RIGA_MASSIMA, true), (RIGA_MASSIMA + 1, false), (RIGA_MASSIMA + 2, false), (RIGA_MASSIMA + 3, false), (3 * RIGA_MASSIMA, false)] {
                let riga = "x".repeat(lunga);
                let attesa = if vale { Ok(riga.clone()) } else { NO };
                assert!(lette(format!("{riga}{fine}dopo\n").as_bytes()) == [attesa, si("dopo")], "{lunga} {fine:?}");
            }
        }
        // Smisurata e senza fine: si scarta man mano, non si accumula.
        let smisurata = io::repeat(b'x').take(64 << 20);
        assert_eq!(lette(smisurata), [NO]);
        assert_eq!(lette(io::repeat(b'x').take(64 << 20).chain(&b"\ndopo\n"[..])), [NO, si("dopo")]);
    }

    #[test]
    fn radice_rifiutata() {
        let p = Prova::con_doppioni();
        let m = Motore::nuovo(p.ambiente());
        m.comando(&Comando::Avvia(Richiesta { radici: vec![p.base.join("manca").to_str().unwrap().into()], ..p.richiesta(0) }));
        m.rifiuta(Quale::Radice(0));
        m.esce(2);
        assert!(!p.indice().exists(), "per una richiesta rifiutata non si scrive niente");

        // L'elenco di sistema dell'ambiente arriva fino al perimetro.
        let m = Motore::nuovo(Ambiente { sistema: vec![p.base.clone()], ..p.ambiente() });
        m.comando(&p.avvia());
        m.rifiuta(Quale::Radice(0));
        m.esce(2);
    }

    #[test]
    fn dati_non_scrivibili() {
        let p = Prova::con_doppioni();
        let m = Motore::nuovo(p.ambiente());
        m.comando(&Comando::Avvia(Richiesta { dati: p.base.join("manca").to_str().unwrap().into(), ..p.richiesta(0) }));
        m.errore(Codice::DatiNonScrivibili);
        m.esce(2);
    }

    /// Si vuole sapere quale esclusa non c'è più, non solo che ce n'è una.
    #[test]
    fn errore_dice_quale_cartella() {
        let p = Prova::con_doppioni();
        p.crea("sotto/c", b"1");
        let testo = |c: &str| p.base.join("file").join(c).to_str().unwrap().to_owned();
        for (r, quale) in [
            (Richiesta { escluse: vec![testo("sotto"), testo("manca")], ..p.richiesta(0) }, Quale::Esclusa(1)),
            (Richiesta { cloud: vec![testo("manca")], ..p.richiesta(0) }, Quale::Cloud(0)),
        ] {
            let m = Motore::nuovo(p.ambiente());
            m.comando(&Comando::Avvia(r));
            m.rifiuta(quale);
            m.esce(2);
        }
        let m = Motore::nuovo(Ambiente { file_system: |_| Some("FAT32".into()), ..p.ambiente() });
        m.comando(&p.avvia());
        m.rifiuta(Quale::Radice(0));
        m.esce(2);
        assert_eq!(fs::read_dir(p.base.join("dati")).unwrap().count(), 0, "non si è scritto niente");
    }

    /// `dati` dentro ciò che si legge, dietro una giunzione, o con un indice che è anche un file di qualcun altro.
    #[test]
    fn dati_come_le_radici() {
        let p = Prova::con_doppioni();
        let porta = p.base.join("porta");
        crate::prove::collega(&porta, &p.base.join("dati"));
        let rifiutata = |dati: &Path| {
            let m = Motore::nuovo(p.ambiente());
            m.comando(&Comando::Avvia(Richiesta { dati: dati.to_str().unwrap().into(), ..p.richiesta(0) }));
            m.errore(Codice::DatiNonScrivibili);
            m.esce(2);
        };
        for dati in [Path::new("dati"), Path::new(r"\\server\dati"), &p.base.join("file"), &porta] {
            rifiutata(dati);
        }
        crate::prove::scollega(&porta);
        assert_eq!(fs::read_dir(p.base.join("file")).unwrap().count(), 3);
        assert_eq!(fs::read_dir(p.base.join("dati")).unwrap().count(), 0);

        let altrui = p.base.join("altrui.txt");
        fs::write(&altrui, "riga di un altro\nsenza fine").unwrap();
        fs::hard_link(&altrui, p.indice()).unwrap();
        rifiutata(&p.base.join("dati"));
        assert_eq!(fs::read(&altrui).unwrap(), b"riga di un altro\nsenza fine");
        assert_eq!(fs::read(p.indice()).unwrap(), b"riga di un altro\nsenza fine");
    }

    #[test]
    fn un_motore_per_volta() {
        let p = Prova::con_doppioni();
        let (a, chiave) = p.ambiente_col_cancello();
        let primo = Motore::nuovo(a);
        primo.comando(&p.avvia());
        chiave.aspetta();
        let secondo = Motore::nuovo(p.ambiente());
        secondo.comando(&p.avvia());
        secondo.errore(Codice::MotoreGiaAperto);
        secondo.esce(2);
        // Il primo non se ne accorge, e quando ha finito la cartella è libera.
        drop(chiave);
        assert!(primo.esito().completo);
        primo.esce(0);
        let terzo = Motore::nuovo(p.ambiente());
        terzo.comando(&p.avvia());
        assert!(terzo.esito().completo);
        terzo.esce(0);
    }

    /// I percorsi scritti nell'indice, col solo nome, in ordine.
    fn nell_indice(p: &Prova) -> Vec<String> {
        let testo = fs::read_to_string(p.indice()).unwrap();
        let mut nomi: Vec<String> = testo
            .lines()
            .map(|r| serde_json::from_str::<serde_json::Value>(r).unwrap()["percorso"].as_str().unwrap().rsplit(['\\', '/']).next().unwrap().to_owned())
            .collect();
        nomi.sort();
        nomi
    }

    #[test]
    fn indice_dimentica_gli_spariti() {
        let p = Prova::con_doppioni();
        // Un file di un'altra radice, che la richiesta non ha più.
        let fuori = p.base.join("fuori");
        fs::create_dir(&fuori).unwrap();
        let mut indice = Indice::apri(&p.base.join("dati")).unwrap();
        indice.aggiungi(&crea(&fuori.join("lontano"), b"x"), Some(5), [1; 32]).unwrap();
        drop(indice);
        let giro = || {
            let m = Motore::nuovo(p.ambiente());
            m.comando(&p.avvia());
            assert!(m.esito().completo);
            m.esce(0);
        };
        // Fermato alla seconda visita: potrebbe non aver visto tutto, e non si toglie niente.
        let (a, chiave) = p.ambiente_col_cancello();
        let m = Motore::nuovo(a);
        m.comando(&p.avvia());
        chiave.aspetta();
        chiave.avanti.send(()).unwrap();
        chiave.aspetta();
        m.comando(&Comando::Ferma);
        m.eseguiti();
        drop(chiave);
        assert!(!m.esito().completo);
        m.esce(0);
        // La prima visita non legge niente: di suo il giro fermato non ha aggiunto nulla.
        assert_eq!(nell_indice(&p), ["lontano"]);

        giro();
        assert_eq!(nell_indice(&p), ["a", "altro", "b"], "solo ciò che si è visto");
        fs::remove_file(p.base.join("file").join("altro")).unwrap();
        giro();
        assert_eq!(nell_indice(&p), ["a", "b"]);
        // Chi c'è resta anche se in quel giro nessuno ne ha chiesto l'impronta: `b` non ha più un doppione.
        fs::remove_file(p.base.join("file").join("a")).unwrap();
        giro();
        assert_eq!(nell_indice(&p), ["b"]);
    }

    /// Un disco staccato a metà di una visita: le sue impronte servono ancora, e rileggere tutto costerebbe ore.
    #[test]
    fn radice_persa_l_indice_resta() {
        // Alla prima visita, e alla seconda: le cartelle sono tre per volta.
        for visita in [0, 1] {
            let p = Prova::con_doppioni();
            p.crea("sotto/c", &[9; 1000]);
            let altra = p.base.join("altra");
            fs::create_dir(&altra).unwrap();
            for nome in ["x", "y"] {
                crea(&altra.join(nome), &[5; 2000]);
            }
            let r = || {
                let mut r = p.richiesta(0);
                // L'ultima si visita per prima.
                r.radici.push(altra.to_str().unwrap().into());
                Comando::Avvia(r)
            };
            let m = Motore::nuovo(p.ambiente());
            m.comando(&r());
            assert!(m.esito().completo);
            m.esce(0);
            let tutti = ["a", "altro", "b", "c", "x", "y"];
            assert_eq!(nell_indice(&p), tutti);

            let (a, chiave) = p.ambiente_col_cancello();
            let m = Motore::nuovo(a);
            m.comando(&r());
            for _ in 0..3 * visita + 2 {
                chiave.aspetta();
                chiave.avanti.send(()).unwrap();
            }
            // Ferma davanti a `sotto`: la radice si è già letta.
            chiave.aspetta();
            fs::rename(p.base.join("file"), p.base.join("staccata")).unwrap();
            drop(chiave);
            let e = m.esito();
            assert!(!e.completo, "{visita}");
            assert_eq!(e.contatori.negati, 1);
            assert_eq!(nomi(&e.doppioni), [["x", "y"]], "le altre radici si guardano lo stesso");
            m.esce(0);
            assert_eq!(nell_indice(&p), tutti, "{visita}");
        }
    }

    /// Parole, ore e cartelle segnate a mano arrivano dalla richiesta fino all'esito.
    #[test]
    fn campi_nuovi_della_richiesta() {
        let p = Prova::con_doppioni();
        for (nome, contenuto) in [("Plan.txt", "1"), ("Plan entwurf.txt", "22"), ("Piano.txt", "1"), ("Piano bozza.txt", "22")] {
            p.crea(nome, contenuto.as_bytes());
        }
        let tre_ore_fa = SystemTime::now() - Duration::from_secs(3 * 3600);
        crate::prove::cambia_data(&p.crea("nuovo", b"333"), tre_ore_fa);
        let giro = |r: Richiesta| {
            // Senza chiave il cancello è aperto, e risponde che nessuna cartella è sincronizzata: quello vero può non saperlo.
            let m = Motore::nuovo(p.ambiente_col_cancello().0);
            m.comando(&Comando::Avvia(r));
            let e = m.esito();
            m.esce(0);
            e
        };
        let e = giro(p.richiesta(0));
        assert_eq!((nomi(&e.versioni), e.contatori.recenti), (vec![vec!["Piano bozza.txt", "Piano.txt"]], 1));
        assert!(e.doppioni[0].file.iter().all(|f| f.nuvola == Nuvola::No));
        let e = giro(Richiesta { parole_versione: vec!["entwurf".into()], ore_recente: 2, cloud: p.richiesta(0).radici, ..p.richiesta(0) });
        assert_eq!((nomi(&e.versioni), e.contatori.recenti), (vec![vec!["Plan entwurf.txt", "Plan.txt"]], 0));
        assert!(e.doppioni.iter().chain(&e.versioni).flat_map(|g| &g.file).all(|f| f.nuvola == Nuvola::Si));
    }

    /// Un giro con `file` anche come cartella degli scaricati.
    fn scaricati(p: &Prova, r: Richiesta) -> Esito {
        let m = Motore::nuovo(p.ambiente_col_cancello().0);
        m.comando(&Comando::Avvia(Richiesta { scaricati: r.radici.clone(), ..r }));
        let e = m.esito();
        assert!(e.completo);
        m.esce(0);
        e
    }

    fn nomi_scaricati(e: &Esito) -> Vec<&str> {
        e.scaricati.iter().map(|s| s.file.percorso.rsplit(['\\', '/']).next().unwrap()).collect()
    }

    /// Una cartella scompattata non è uno scaricato, e senza cartelle degli scaricati non ce n'è nessuno.
    #[test]
    fn sottocartelle_no() {
        let p = Prova::nuova();
        for (nome, byte) in [("a.zip", 10), ("b.zip", 30), ("scompattata/c.txt", 20), ("scompattata/sotto/d.txt", 20)] {
            p.crea(nome, &vec![7; byte]);
        }
        let e = scaricati(&p, p.richiesta(0));
        assert_eq!(nomi_scaricati(&e), ["b.zip", "a.zip"]);
        assert_eq!((e.scaricati_fuori, e.contatori.file), (0, 4));
        assert_eq!(p.cerca(0).scaricati.len(), 0);
        // Anche una sottocartella può essere quella giusta.
        let sotto = p.base.join("file").join("scompattata").to_str().unwrap().to_owned();
        let m = Motore::nuovo(p.ambiente());
        m.comando(&Comando::Avvia(Richiesta { scaricati: vec![sotto], ..p.richiesta(0) }));
        assert_eq!(nomi_scaricati(&m.esito()), ["c.txt"]);
        m.esce(0);
    }

    /// La soglia dei doppioni qui non vale, nemmeno per un file vuoto.
    #[test]
    fn file_da_100_byte_c_e() {
        let p = Prova::nuova();
        p.crea("piccolo", &[7; 100]);
        p.crea("vuoto", b"");
        let e = scaricati(&p, p.richiesta(disco_protocollo::MINIMO_BYTE));
        assert_eq!(nomi_scaricati(&e), ["piccolo", "vuoto"]);
        let f = &e.scaricati[0];
        assert_eq!((f.file.byte, f.file.modificato, f.file.nuvola, &f.file.impronta), (100, 1_700_000_000, Nuvola::No, &None));
    }

    /// I recenti si contano e non si elencano: mai quelli delle ultime 24 ore, qualunque cosa dica la richiesta.
    #[test]
    fn recenti_e_nuvola_segnati() {
        let p = Prova::nuova();
        for (nome, ore) in [("vecchio", 25), ("di oggi", 23), ("di adesso", 0)] {
            crate::prove::cambia_data(&p.crea(nome, nome.as_bytes()), SystemTime::now() - Duration::from_secs(ore * 3600));
        }
        for (ore_recente, attesi, file) in [(24, vec!["vecchio"], 1), (2, vec!["vecchio"], 2), (48, vec![], 0)] {
            let e = scaricati(&p, Richiesta { ore_recente, cloud: p.richiesta(0).radici, ..p.richiesta(0) });
            assert_eq!(nomi_scaricati(&e), attesi, "{ore_recente}");
            assert_eq!((e.contatori.file, e.contatori.recenti, e.scaricati_fuori), (file, 3 - attesi.len() as u64, 0), "{ore_recente}");
            assert!(e.scaricati.iter().all(|s| s.file.nuvola == Nuvola::Si));
        }
    }

    /// Il tetto e i più pesanti, fino all'esito.
    #[test]
    fn scaricati_oltre_il_tetto() {
        let p = Prova::nuova();
        for n in 0..=disco_protocollo::SCARICATI_MASSIMI {
            p.crea(&format!("{n:03}"), &vec![7; n + 1]);
        }
        let e = scaricati(&p, p.richiesta(disco_protocollo::MINIMO_BYTE));
        assert_eq!((e.scaricati.len(), e.scaricati_fuori), (disco_protocollo::SCARICATI_MASSIMI, 1));
        assert_eq!((nomi_scaricati(&e)[0], nomi_scaricati(&e)[499]), ("500", "001"));
    }

    /// Nascosti, di sistema e scaricamenti a metà non sono fra gli scaricati e non rubano posti, nemmeno i più pesanti. Sono
    /// file come gli altri per i doppioni e per i contatori.
    #[test]
    fn nascosti_e_a_meta_fuori() {
        let p = Prova::nuova();
        for n in 0..disco_protocollo::SCARICATI_MASSIMI {
            p.crea(&format!("{n:03}"), &vec![7; n + 1]);
        }
        let a_meta = ["a.crdownload", "B.CRDOWNLOAD", "c.part", "d.partial", "e.Download", "f.opdownload"];
        for nome in a_meta {
            p.crea(nome, &[7; 6000]);
        }
        #[cfg(windows)]
        for (nome, attributo) in [("nascosto", 0x2), ("di sistema", 0x4), ("tutti e due.exe", 0x6)] {
            crate::prove::con_attributi(&p.crea(nome, &[7; 6000]), attributo);
        }
        let fuori = a_meta.len() + if cfg!(windows) { 3 } else { 0 };
        let e = scaricati(&p, p.richiesta(5000));
        assert_eq!((e.scaricati.len(), e.scaricati_fuori), (disco_protocollo::SCARICATI_MASSIMI, 0));
        assert_eq!((nomi_scaricati(&e)[0], nomi_scaricati(&e)[499]), ("499", "000"));
        assert_eq!(e.doppioni.iter().map(|g| g.file.len()).collect::<Vec<_>>(), [fuori]);
        assert_eq!((e.contatori.file, e.contatori.recenti), ((disco_protocollo::SCARICATI_MASSIMI + fuori) as u64, 0));
    }

    /// Non sta fra le radici: non si legge in silenzio, e si dice quale.
    #[test]
    fn scaricati_fuori_dalle_radici() {
        let p = Prova::con_doppioni();
        let fuori = p.base.to_str().unwrap().to_owned();
        let m = Motore::nuovo(p.ambiente());
        m.comando(&Comando::Avvia(Richiesta { scaricati: vec![p.richiesta(0).radici[0].clone(), fuori], ..p.richiesta(0) }));
        m.rifiuta(Quale::Scaricati(1));
        m.esce(2);
        assert!(!p.indice().exists());
    }

    /// Uno scaricato sparito dopo la prima visita si conta una volta, anche se era da confrontare coi doppioni.
    #[test]
    fn scaricato_sparito_contato_una_volta() {
        for (minimo, resta) in [(0, 1), (5000, 1)] {
            let p = Prova::con_doppioni();
            let r = Richiesta { scaricati: p.richiesta(0).radici, ..p.richiesta(minimo) };
            let via = p.base.join("file").join("a");
            // La radice e tre file: `intanto` succede all'ultimo, quando i dati si sono già presi.
            let attributi = FraLeVisite { mancano: Cell::new(4), intanto: move || fs::remove_file(&via).unwrap(), illeggibile: None, sempre: false };
            let a = Ambiente { attributi: Box::new(attributi), ..p.ambiente() };
            let perimetro = Perimetro::nuovo(&r, &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system).unwrap();
            let giro = Giro::default();
            assert!(cerca(&perimetro, &r, &a, &mut Indice::apri(&p.base.join("dati")).unwrap(), &giro));
            let e = giro.finora();
            assert_eq!(nomi_scaricati(&e), ["altro", "b"], "{minimo}");
            assert_eq!((e.contatori.cambiati, e.contatori.negati), (resta, 0), "{minimo}");
        }
    }

    /// Fermati mentre si guardano gli scaricati: resta ciò che si è fatto, e il giro non è completo.
    #[test]
    fn fermato_fra_gli_scaricati() {
        let p = Prova::con_doppioni();
        let r = Richiesta { scaricati: p.richiesta(0).radici, ..p.richiesta(5000) };
        let a = p.ambiente();
        let perimetro = Perimetro::nuovo(&r, &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system).unwrap();
        // La visita chiede per la cartella e per i tre file, poi si chiede per ogni scaricato.
        let (giro, c) = (Giro::default(), domande(|n| n < 7));
        let visita = Visita { perimetro: &perimetro, attributi: &AttributiVeri, onedrive: OneDrive::nessuno(), recenti: Recenti::nuovi(SystemTime::now(), ORE_RECENTE), parole: Parole::da(&[]), controllo: &c, giro: &giro, persa: Cell::new(false) };
        let mut attesi = visita.prima(5000, &mut Indice::apri(&p.base.join("dati")).unwrap()).unwrap();
        assert!(!visita.scaricati(&mut attesi));
        assert_eq!(nomi_scaricati(&giro.finora()), ["a", "altro"]);
    }

    /// Chi usa il motore vero passa l'elenco vero, e i tempi del protocollo.
    #[test]
    fn ambiente_vero() {
        let a = Ambiente::vero();
        assert_eq!(a.sistema, cartelle_di_sistema());
        assert_eq!(a.sistema.is_empty(), cfg!(not(windows)));
        assert_eq!((a.passo, a.chiusura, a.uscita_forzata), (Duration::from_secs(1), CHIUSURA, USCITA_FORZATA));
    }

    /// Isola è morta senza chiudere lo stdin: il giro si ferma lo stesso.
    #[test]
    fn stdout_rotto() {
        struct Rotto(u32);
        impl Write for Rotto {
            fn write(&mut self, byte: &[u8]) -> io::Result<usize> {
                if self.0 == 0 {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                Ok(byte.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.0 -= 1;
                Ok(())
            }
        }
        for eventi_buoni in [0, 1] {
            let p = Prova::con_doppioni();
            p.sporca_indice();
            // La chiave resta qui: chi lavora non finirebbe mai da solo.
            let (a, chiave) = p.ambiente_col_cancello();
            let (comandi, da_leggere) = mpsc::channel();
            comandi.send(format!("{}\n", riga_da_comando(&p.avvia())).into_bytes()).unwrap();
            let a = Ambiente { chiusura: Duration::from_millis(50), ..a };
            assert_eq!(esegui_con(BufReader::new(Ingresso(da_leggere, Vec::new())), Rotto(eventi_buoni), a), 1);
            drop((chiave, comandi));
        }
    }

    /// Un errore interno di chi lavora non lascia il processo ad aspettare.
    #[test]
    fn panico_di_chi_lavora() {
        struct Panico;
        impl Attributi for Panico {
            fn attributi(&self, _m: &fs::Metadata) -> u32 {
                0
            }
            fn reparse(&self, _p: &Path) -> io::Result<Reparse> {
                panic!("voluto dalla prova")
            }

            fn sincronizzata(&self, _: &Path) -> io::Result<bool> {
                Ok(false)
            }
        }
        let p = Prova::con_doppioni();
        let m = Motore::nuovo(Ambiente { attributi: Box::new(Panico), ..p.ambiente() });
        m.comando(&p.avvia());
        m.esce(1);
    }

    /// Fra due avanzamenti passa almeno il tempo stabilito, e i numeri non tornano mai indietro: nemmeno alla
    /// seconda visita, che ripassa dagli stessi file.
    #[test]
    fn avanzamenti_radi_e_crescenti() {
        let p = Prova::con_doppioni();
        p.crea("sotto/c", &[1; 500]);
        let (a, chiave) = p.ambiente_col_cancello();
        let passo = Duration::from_millis(20);
        let m = Motore::nuovo(Ambiente { passo, ..a });
        m.comando(&p.avvia());
        let mut visti = Vec::new();
        // Due visite di due cartelle: a ognuna prima o poi arrivano i numeri di quelle già fatte.
        for attesi in [(0, 0), (3, 3000), (4, 3500), (7, 6500)] {
            chiave.aspetta();
            loop {
                let (quando, e) = m.eventi.recv_timeout(ATTESA).unwrap();
                let Evento::Avanzamento { file, byte } = e else { panic!("{e:?}") };
                visti.push((quando, file, byte));
                if (file, byte) == attesi {
                    break;
                }
                assert!((file, byte) < attesi, "{file} {byte}");
            }
            chiave.avanti.send(()).unwrap();
        }
        assert!(visti.windows(2).all(|v| v[1].0 - v[0].0 >= passo), "troppo fitti");
        assert!(visti.windows(2).all(|v| v[0].1 <= v[1].1 && v[0].2 <= v[1].2));
        assert!(m.esito().completo);
        m.esce(0);
    }

    /// Ogni file vale una volta per visita, più i byte che si leggono davvero.
    #[test]
    fn cosa_conta_l_avanzamento() {
        let p = Prova::nuova();
        for nome in ["a", "b"] {
            p.crea(nome, &[7; 300 * 1024]);
        }
        p.crea("c", &[7; 10]);
        let giro = Giro::default();
        assert!(p.cerca_con(0, &giro).completo);
        let k = 1024;
        // Due visite, le parziali da 128 KB, e i due file per intero.
        assert!(giro.avanzamento() == Evento::Avanzamento { file: 6, byte: 2 * (600 * k + 10) + 2 * 128 * k + 600 * k });

        // Senza niente da confrontare la seconda visita non si fa: i file vuoti non contano, nemmeno col minimo a zero.
        let p = Prova::nuova();
        for (nome, byte) in [("a", 0), ("b", 0), ("c", 1)] {
            p.crea(nome, &vec![7; byte]);
        }
        let giro = Giro::default();
        assert!(p.cerca_con(0, &giro).completo);
        assert!(giro.avanzamento() == Evento::Avanzamento { file: 3, byte: 1 });
    }

    /// Si visita due volte, ma si conta una sola.
    #[test]
    fn contatori_senza_raddoppi() {
        let p = Prova::con_doppioni();
        p.crea("sotto/c", &[7; 1000]);
        fs::write(p.base.join("file").join("recente"), "x").unwrap();
        let e = p.cerca(0);
        assert_eq!(nomi(&e.doppioni), [["a", "b", "c"]]);
        assert_eq!(e.contatori, Contatori { file: 4, cartelle: 2, recenti: 1, ..Default::default() });
    }

    /// Fa qualcosa quando la prima visita ha preso i dati dell'ultima voce: lo vede solo ciò che viene dopo. Da lì
    /// in poi le cartelle `illeggibile` non si aprono; con `sempre`, da subito.
    struct FraLeVisite<F> {
        /// La radice e ogni voce chiedono gli attributi una volta.
        mancano: Cell<usize>,
        intanto: F,
        illeggibile: Option<&'static str>,
        sempre: bool,
    }

    impl<F: Fn()> Attributi for FraLeVisite<F> {
        fn attributi(&self, m: &fs::Metadata) -> u32 {
            if self.mancano.get() == 1 {
                (self.intanto)();
            }
            self.mancano.set(self.mancano.get().saturating_sub(1));
            AttributiVeri.attributi(m)
        }

        fn reparse(&self, p: &Path) -> io::Result<Reparse> {
            if (self.sempre || self.mancano.get() == 0) && self.illeggibile.is_some_and(|c| p.ends_with(c)) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            AttributiVeri.reparse(p)
        }

        fn sincronizzata(&self, _: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    /// Un giro su `a` e `b`, uguali, `sotto/c` e `sotto/d`, uguali, e `solo`; `intanto` succede fra le due visite.
    fn giro_con(intanto: impl Fn(&Path) + Send + 'static, illeggibile: Option<&'static str>, sempre: bool) -> (Vec<Vec<String>>, Contatori) {
        // La radice, cinque file e una cartella.
        giro_dopo(7, intanto, illeggibile, sempre)
    }

    fn giro_dopo(mancano: usize, intanto: impl Fn(&Path) + Send + 'static, illeggibile: Option<&'static str>, sempre: bool) -> (Vec<Vec<String>>, Contatori) {
        let p = Prova::nuova();
        for (nome, byte) in [("a", 1000), ("b", 1000), ("sotto/c", 500), ("sotto/d", 500), ("solo", 3)] {
            p.crea(nome, &vec![7; byte]);
        }
        let radice = p.base.join("file");
        let attributi = FraLeVisite { mancano: Cell::new(mancano), intanto: move || intanto(&radice), illeggibile, sempre };
        let e = p.cerca_in(Ambiente { attributi: Box::new(attributi), ..p.ambiente() }, 0, &Giro::default());
        // Solo una radice persa toglie il «completo»: una cartella illeggibile si conta e basta.
        assert_eq!(e.completo, p.base.join("file").exists());
        (nomi(&e.doppioni).into_iter().map(|g| g.into_iter().map(str::to_owned).collect()).collect(), e.contatori)
    }

    const TUTTI: Contatori = Contatori { file: 5, cartelle: 2, solo_cloud: 0, negati: 0, recenti: 0, cambiati: 0, nomi_illeggibili: 0 };

    #[test]
    fn niente_cambia_fra_le_visite() {
        let (doppioni, n) = giro_con(|_| {}, None, false);
        assert_eq!((doppioni, n), (vec![vec!["a".into(), "b".into()], vec!["c".into(), "d".into()]], TUTTI));
    }

    #[test]
    fn cartella_illeggibile_solo_alla_seconda_visita() {
        let (doppioni, n) = giro_con(|_| {}, Some("sotto"), false);
        assert_eq!((doppioni, n), (vec![vec!["a".into(), "b".into()]], Contatori { negati: 1, cambiati: 2, ..TUTTI }));
    }

    /// Già contata alla prima: una volta basta, e i suoi file non li aspetta nessuno.
    #[test]
    fn cartella_illeggibile_a_tutte_e_due() {
        let (doppioni, n) = giro_con(|_| {}, Some("sotto"), true);
        assert_eq!((doppioni, n), (vec![vec!["a".into(), "b".into()]], Contatori { file: 3, cartelle: 1, negati: 1, ..TUTTI }));
    }

    /// Un file che la prima visita non ha letto non copre una cartella persa alla seconda.
    #[cfg(windows)]
    #[test]
    fn negati_delle_letture_a_parte() {
        let p = Prova::nuova();
        p.crea("nota.txt", &[7; 10]);
        let chiuso = p.crea("nota v2.txt", &[7; 10]);
        let _scrive = fs::File::options().append(true).open(chiuso).unwrap();
        for nome in ["sotto/c", "sotto/d"] {
            p.crea(nome, &[7; 500]);
        }
        let attributi = FraLeVisite { mancano: Cell::new(6), intanto: || {}, illeggibile: Some("sotto"), sempre: false };
        let e = p.cerca_in(Ambiente { attributi: Box::new(attributi), ..p.ambiente() }, 100, &Giro::default());
        assert_eq!(e.contatori, Contatori { file: 4, cartelle: 2, negati: 2, cambiati: 2, ..Default::default() });
    }

    /// Il disco staccato: «nessun doppione» non deve sembrare vero.
    #[test]
    fn radice_sparita_fra_le_visite() {
        // Appena comincia la seconda: prima, su Windows, la tiene ferma chi la sta elencando.
        let stacca = |radice: &Path| fs::rename(radice, radice.with_file_name("staccata")).unwrap();
        let (doppioni, n) = giro_dopo(8, stacca, None, false);
        assert_eq!((doppioni, n), (vec![], Contatori { negati: 1, cambiati: 4, ..TUTTI }));
    }

    #[test]
    fn file_sparito_o_cambiato_fra_le_visite() {
        let resta = || vec![vec!["c".to_owned(), "d".to_owned()]];
        let uno = Contatori { cambiati: 1, ..TUTTI };
        assert_eq!(giro_con(|r| fs::remove_file(r.join("a")).unwrap(), None, false), (resta(), uno), "sparito");
        assert_eq!(giro_con(|r| drop(crea(&r.join("a"), &[7; 1001])), None, false), (resta(), uno), "altra dimensione");
        assert_eq!(giro_con(|r| fs::write(r.join("a"), [7; 1000]).unwrap(), None, false), (resta(), uno), "riscritto adesso: è recente");
        assert_eq!(giro_con(|r| fs::remove_file(r.join("solo")).unwrap(), None, false).1, TUTTI, "non era da confrontare");
    }

    /// Un file nuovo si confronta, se la dimensione è una di quelle, ma non prende il posto di uno che manca.
    #[test]
    fn file_nuovo_non_ne_compensa_uno_sparito() {
        let sparisce_e_compare = |r: &Path| {
            fs::remove_file(r.join("a")).unwrap();
            crea(&r.join("nuovo"), &[7; 1000]);
        };
        let (doppioni, n) = giro_con(sparisce_e_compare, None, false);
        assert_eq!((doppioni, n), (vec![vec!["b".into(), "nuovo".into()], vec!["c".into(), "d".into()]], Contatori { cambiati: 1, ..TUTTI }));
        let (_, n) = giro_con(|r| drop(crea(&r.join("nuovo"), &[7; 1000])), None, false);
        assert_eq!(n, TUTTI, "uno in più non manca");
    }

    /// Fermato quando la seconda visita ha appena finito: i confronti non cominciano, e il giro non è completo.
    #[test]
    fn fermato_prima_dei_confronti() {
        let p = Prova::nuova();
        for nome in ["a", "b"] {
            p.crea(nome, &[7; 1000]);
        }
        let giro = Arc::new(Giro::default());
        let suo = giro.clone();
        // La radice e i due file, due volte.
        let attributi = FraLeVisite { mancano: Cell::new(6), intanto: move || suo.ferma(), illeggibile: None, sempre: false };
        let e = p.cerca_in(Ambiente { attributi: Box::new(attributi), ..p.ambiente() }, 0, &giro);
        assert!(giro.avanzamento() == Evento::Avanzamento { file: 4, byte: 4000 }, "tutte e due le visite, nessuna lettura");
        assert_eq!((e.completo, e.doppioni.len(), e.contatori), (false, 0, Contatori { file: 2, cartelle: 1, ..Default::default() }));
    }

    /// Per le versioni non si è letto, e si conta coi doppioni: ma alla seconda visita non c'è più.
    #[test]
    fn sparito_mentre_si_cercano_le_versioni() {
        let p = Prova::nuova();
        p.crea("nota.txt", &[7; 1000]);
        let via = p.crea("nota v2.txt", &[7; 1000]);
        let attributi = FraLeVisite { mancano: Cell::new(3), intanto: move || fs::remove_file(&via).unwrap(), illeggibile: None, sempre: false };
        let e = p.cerca_in(Ambiente { attributi: Box::new(attributi), ..p.ambiente() }, 0, &Giro::default());
        assert_eq!(e.contatori, Contatori { file: 2, cartelle: 1, cambiati: 1, ..Default::default() });
    }

    /// Un file che non si legge si conta una volta, anche se lo si prova ad aprire sia per le versioni sia per i
    /// doppioni; sotto il minimo lo si prova solo per le versioni, e si conta lo stesso.
    #[cfg(windows)]
    #[test]
    fn negati_contati_una_volta() {
        for minimo in [0, 5000] {
            let p = Prova::nuova();
            p.crea("nota.txt", &[7; 1000]);
            let chiuso = p.crea("nota v2.txt", &[7; 1000]);
            let _scrive = fs::File::options().append(true).open(chiuso).unwrap();
            let e = p.cerca(minimo);
            assert_eq!(e.contatori, Contatori { file: 2, cartelle: 1, negati: 1, ..Default::default() }, "{minimo}");
            // Se sono identici non si sa: si segnalano come versioni.
            assert_eq!((e.versioni.len(), e.doppioni.len()), (1, 0));
        }
    }

    #[test]
    fn minimo_solo_per_i_doppioni() {
        let p = Prova::nuova();
        for (nome, byte) in [("a", 99), ("b", 99), ("c", 100), ("d", 100), ("vuoto", 0), ("vuoto 2", 0)] {
            p.crea(nome, &vec![7; byte]);
        }
        p.crea("nota.txt", b"1");
        p.crea("nota v2.txt", b"22");
        assert_eq!(nomi(&p.cerca(100).doppioni), [["c", "d"]]);
        assert_eq!(nomi(&p.cerca(101).doppioni), Vec::<Vec<&str>>::new());
        let e = p.cerca(0);
        assert_eq!(nomi(&e.doppioni), [["c", "d"], ["a", "b"]], "mai i vuoti");
        for minimo in [0, 100, u64::MAX] {
            assert_eq!(p.cerca(minimo).versioni.len(), 1, "{minimo}");
        }
    }

    /// In memoria restano solo i file da confrontare.
    #[test]
    fn seconda_visita_solo_dimensioni_ripetute() {
        let p = Prova::nuova();
        for (nome, byte) in [("a", 10), ("sotto/b", 10), ("c", 11), ("d", 5), ("e", 5), ("v", 0), ("w", 0)] {
            p.crea(nome, &vec![7; byte]);
        }
        let (a, giro) = (p.ambiente(), Giro::default());
        let perimetro = Perimetro::nuovo(&p.richiesta(0), &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system).unwrap();
        let visita = Visita { perimetro: &perimetro, attributi: &AttributiVeri, onedrive: OneDrive::nessuno(), recenti: Recenti::nuovi(SystemTime::now(), ORE_RECENTE), parole: Parole::da(&[]), controllo: &giro, giro: &giro, persa: Cell::new(false) };
        let mut indice = Indice::apri(&p.base.join("dati")).unwrap();
        for (minimo, attese) in [(1, vec![5, 10]), (6, vec![10]), (11, vec![])] {
            let attesi = visita.prima(minimo, &mut indice).unwrap();
            assert_eq!(attesi.file.iter().map(|f| f.0).collect::<Vec<_>>(), attese.iter().flat_map(|b| [*b, *b]).collect::<Vec<_>>(), "{minimo}");
            let mut candidati: Vec<u64> = visita.seconda(attesi).unwrap().iter().map(|t| t.byte).collect();
            candidati.sort_unstable();
            assert_eq!(candidati, attese.iter().flat_map(|b| [*b, *b]).collect::<Vec<_>>());
        }
    }

    /// Il motore toglie `\\?\` ai percorsi e lascia che lo rimetta la libreria standard: visita, confronto e versioni
    /// devono reggere anche oltre i 260 caratteri di Windows.
    #[test]
    fn percorsi_lunghissimi() {
        const GRANDE: usize = 200 * 1024;
        let p = Prova::nuova();
        // Si creano nella forma che non ha limiti.
        let lunga = (0..4).fold(sistema::percorso_risolto(&p.base.join("file")).unwrap(), |c, n| c.join(format!("{n}{}", "x".repeat(99))));
        fs::create_dir_all(&lunga).unwrap();
        for (nome, contenuto) in [("a", vec![7; GRANDE]), ("b", vec![7; GRANDE]), ("nota.txt", vec![1; 10]), ("nota v2.txt", vec![2; 20])] {
            crea(&lunga.join(nome), &contenuto);
        }
        let scritta = crate::perimetro::risolto(lunga).unwrap().0;
        assert!(scritta.as_os_str().len() > 400 && !scritta.to_str().unwrap().starts_with(r"\\?\"));
        // La seconda volta con le impronte dall'indice.
        for _ in 0..2 {
            let e = p.cerca(0);
            assert_eq!(e.contatori, Contatori { file: 4, cartelle: 5, ..Default::default() });
            assert_eq!((nomi(&e.doppioni), nomi(&e.versioni)), (vec![vec!["a", "b"]], vec![vec!["nota v2.txt", "nota.txt"]]));
            assert_eq!(Path::new(&e.doppioni[0].file[0].percorso), scritta.join("a"));
        }
        // Anche scelta come radice, o esclusa.
        let testo = scritta.to_str().unwrap().to_owned();
        let a = p.ambiente();
        let perimetro = |r: Richiesta| Perimetro::nuovo(&r, &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system);
        assert!(perimetro(Richiesta { radici: vec![testo.clone()], ..p.richiesta(0) }).is_ok());
        assert!(perimetro(Richiesta { escluse: vec![testo], ..p.richiesta(0) }).is_ok());
    }

    /// Le copie tutte identiche sono doppioni, non versioni. L'impronta viene dal contenuto, e poi dall'indice.
    #[test]
    fn copie_identiche_non_sono_versioni() {
        let p = Prova::nuova();
        for (nome, byte) in [("lista.txt", 7), ("lista (1).txt", 7), ("nota.txt", 1), ("nota v2.txt", 2)] {
            p.crea(nome, &[byte; 1000]);
        }
        for giro in 0..2 {
            // Sotto il minimo non sono nemmeno doppioni.
            for (minimo, doppioni) in [(5000, 0), (0, 1)] {
                let e = p.cerca(minimo);
                assert_eq!(nomi(&e.versioni), [["nota v2.txt", "nota.txt"]], "{giro} {minimo}");
                assert_eq!(e.doppioni.len(), doppioni);
            }
        }
        // Col contenuto già nell'indice non si rilegge: restano solo le due visite, e qui basta la prima.
        let giro = Giro::default();
        p.cerca_con(5000, &giro);
        assert!(giro.avanzamento() == Evento::Avanzamento { file: 4, byte: 4000 });
    }

    /// Fermati mentre si leggono, due copie identiche non diventano versioni, e la visita non risulta finita:
    /// nemmeno se succede nell'ultima cartella.
    #[test]
    fn fermati_leggendo_per_le_versioni() {
        let p = Prova::nuova();
        for nome in ["lista.txt", "lista (1).txt"] {
            p.crea(nome, &[7; 1000]);
        }
        let (a, giro) = (p.ambiente(), Giro::default());
        let perimetro = Perimetro::nuovo(&p.richiesta(0), &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system).unwrap();
        let mut fermate = 0;
        for quante in 0.. {
            let _ = fs::remove_file(p.indice());
            let mut indice = Indice::apri(&p.base.join("dati")).unwrap();
            let c = domande(|n| n <= quante);
            let visita = Visita { perimetro: &perimetro, attributi: &AttributiVeri, onedrive: OneDrive::nessuno(), recenti: Recenti::nuovi(SystemTime::now(), ORE_RECENTE), parole: Parole::da(&[]), controllo: &c, giro: &giro, persa: Cell::new(false) };
            let finita = visita.prima(5000, &mut indice).is_some();
            assert!(giro.finora().versioni.is_empty(), "{quante}");
            assert_eq!(finita, c.0.get() <= quante, "{quante}");
            if finita {
                break;
            }
            fermate += 1;
        }
        // La cartella, i suoi due file, e per ognuno la domanda prima di aprirlo e quella prima del blocco.
        assert_eq!(fermate, 7);
    }

    /// Se le versioni di una cartella si buttano perché ci si è fermati, non contano nemmeno i loro file oltre il tetto.
    #[test]
    fn fermati_non_contano_i_tagliati() {
        let p = Prova::nuova();
        for n in 0..FILE_PER_GRUPPO + 3 {
            p.crea(&format!("a v{n}.txt"), &vec![1; n + 1]);
        }
        for nome in ["b.txt", "b (1).txt"] {
            p.crea(nome, &[7; 4000]);
        }
        let mut indice = Indice::apri(&p.base.join("dati")).unwrap();
        let (a, giro) = (p.ambiente(), Giro::default());
        let perimetro = Perimetro::nuovo(&p.richiesta(0), &a.sistema, a.fissa, a.risolvi, &*a.esiste, a.file_system).unwrap();
        // Dopo la cartella e i suoi file, la prima domanda è per leggere `b`: le `a` sono già tagliate.
        let c = domande(|n| n as usize <= 1 + FILE_PER_GRUPPO + 3 + 2);
        let visita = Visita { perimetro: &perimetro, attributi: &AttributiVeri, onedrive: OneDrive::nessuno(), recenti: Recenti::nuovi(SystemTime::now(), ORE_RECENTE), parole: Parole::da(&[]), controllo: &c, giro: &giro, persa: Cell::new(false) };
        assert!(visita.prima(5000, &mut indice).is_none());
        let e = giro.finora();
        assert_eq!((e.versioni.len(), e.versioni_fuori, e.contatori.file), (0, 0, FILE_PER_GRUPPO as u64 + 5));
    }

    /// I tetti dell'esito, e quanti file restano fuori fra i doppioni e fra le versioni.
    #[test]
    fn esito_entro_i_tetti() {
        let p = Prova::nuova();
        for n in 0..FILE_PER_GRUPPO + 2 {
            p.crea(&format!("uguali/{n}"), &[7; 2000]);
        }
        for n in 0..FILE_PER_GRUPPO + 3 {
            p.crea(&format!("diversi/nota v{n}.txt"), &vec![1; n + 1]);
        }
        for n in 0..FILE_PER_GRUPPO + 1 {
            p.crea(&format!("altri/nota v{n}.txt"), &vec![1; n + 1]);
        }
        let e = p.cerca(1000);
        assert_eq!(e.doppioni.iter().chain(&e.versioni).map(|g| g.file.len()).collect::<Vec<_>>(), [FILE_PER_GRUPPO; 3]);
        assert_eq!((e.doppioni_fuori, e.versioni_fuori), (2, 3 + 1));
    }

    /// Un gruppo tagliato e uno rimasto fuori intero: si sommano, ognuno una volta.
    #[test]
    fn doppioni_oltre_tutti_e_due_i_tetti() {
        let p = Prova::nuova();
        for lungo in 1..=GRUPPI_MASSIMI {
            for nome in ["a", "b"] {
                p.crea(&format!("{lungo} {nome}"), &vec![7; lungo]);
            }
        }
        for n in 0..FILE_PER_GRUPPO + 3 {
            p.crea(&format!("uguali {n}"), &[7; 1000]);
        }
        let e = p.cerca(0);
        assert_eq!((e.doppioni.len(), e.versioni.len(), e.doppioni_fuori, e.versioni_fuori), (GRUPPI_MASSIMI, 0, 3 + 2, 0));
    }

    /// Man mano o tutti insieme è lo stesso, e in mezzo la memoria non cresce.
    #[test]
    fn raccolta_come_tutti_insieme() {
        let gruppo = |n: u64, quanti: usize| Gruppo {
            file: (0..quanti).map(|f| disco_protocollo::VoceFile { percorso: format!("{n:04} {f:03}"), byte: 1, modificato: 0, nuvola: Nuvola::No, impronta: None }).collect(),
            byte_recuperabili: n / 2,
        };
        // I più leggeri per primi: ogni cartella ne manda fuori di già accettati, anche oltre il tetto dei file.
        let tutti: Vec<Gruppo> = (0..3 * GRUPPI_MASSIMI as u64).map(|n| gruppo(n, if n % 100 == 0 { FILE_PER_GRUPPO + 50 } else { 2 })).collect();
        for quanti in [1, 7, 499, 1500] {
            let mut r = Trovate::default();
            for cartella in tutti.chunks(quanti) {
                r.aggiungi(cartella.to_vec());
                r.aggiungi(Vec::new());
                assert!(r.gruppi.len() <= GRUPPI_MASSIMI && r.gruppi.iter().all(|g| g.file.len() <= FILE_PER_GRUPPO));
            }
            assert!((r.gruppi, r.fuori) == entro_i_tetti(tutti.clone()), "{quanti}");
        }
    }

    /// `subito` non aspetta mai; `prosegui` sì, e si sveglia da solo.
    #[test]
    fn segnali() {
        let g = Arc::new(Giro::default());
        assert_eq!((g.subito(), g.prosegui()), (Some(true), true));
        for riparte in [true, false] {
            g.pausa(true);
            assert_eq!(g.subito(), None, "in pausa, e non aspetta");
            let (risponde, risposta) = mpsc::channel();
            let suo = g.clone();
            thread::spawn(move || risponde.send(suo.prosegui()));
            assert!(risposta.recv_timeout(NIENTE).is_err(), "aspetta");
            if riparte {
                g.pausa(false);
            } else {
                g.ferma();
            }
            assert_eq!(risposta.recv_timeout(ATTESA), Ok(riparte));
            assert_eq!(g.subito(), Some(riparte), "anche se è ancora in pausa");
        }
        g.pausa(false);
        assert_eq!((g.subito(), g.prosegui()), (Some(false), false), "fermo per sempre");
    }
}
