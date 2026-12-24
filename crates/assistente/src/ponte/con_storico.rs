//! Lo storico dei lavori di Claude nel ponte (H1, Task 8; spec §2.6): gli eventi del tubo fanno
//! cominciare e finire i lavori (`storico::Lavori`, solo in memoria), un lavoro finito si scrive in
//! `<dati locali>\storico-claude.json` su un thread di lavoro, in fila (D22), e la vista Storico è
//! il secondo modo della pagina Agenti (D23).
//!
//! **Il file non resta in memoria**: si legge all'apertura della vista (`storico_apri`) e a ogni
//! scrittura (`scrivi_lavoro`). A vista aperta resta la sua copia (`Vista`), da cui vengono le
//! righe, la ricerca e «Copia richiesta»: l'indice di una riga vale per la copia che l'utente vede,
//! anche se nel frattempo uno `Stop` ha scritto un lavoro nuovo nel file. Chiusa la vista
//! (`storico_chiudi`), copia e righe si buttano.
//!
//! Senza cartella (`storico_usa`/`con_storico` mai chiamati: ogni test che non la mette) nulla si
//! legge e nulla si scrive, come il guardiano senza velo.
//!
//! Privacy (§1.5, H1-9): richiesta, progetto, nomi di file, testo cercato e percorsi non vanno mai
//! in `diagnosi.log`, `eprintln!` o in un `Debug`; nessun errore di questo modulo nomina il file.

use super::{aggiorna_modello, scrivi_se_cambia, Ponte};
use crate::moduli::pagina_agenti;
use crate::sistema::appunti::Appunti;
use crate::storico::{self, Esito, Lavori, Lavoro, Letto, Storico, MASSIMO_BYTE};
use crate::{RigaModuloUi, StatoPaginaUi, TipoStatoPaginaUi};
use claude_hook::evento::{DatiEvento, EventoHook, TipoEvento};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

/// Il file dello storico, nella cartella dei dati locali.
pub const FILE_STORICO: &str = "storico-claude.json";

/// La nota sotto il campo Cerca quando nessun lavoro ha quel testo (il testo non si ripete).
pub const NESSUN_RISULTATO: &str = "Nessun lavoro con queste parole.";

/// D22: ogni lettura → aggiunta → scrittura (e «Cancella») passa da qui, uno alla volta.
static STORICO_IN_SCRITTURA: Mutex<()> = Mutex::new(());

/// SG3: la generazione di ogni cartella dello storico. «Cancella» la porta avanti sotto
/// `STORICO_IN_SCRITTURA`; una scrittura accodata prima (generazione vecchia) si scarta, così non
/// ricrea il file appena cancellato. Per cartella: i test girano insieme su cartelle diverse.
/// Il lucchetto si tiene solo per leggere o cambiare un numero.
static GENERAZIONI: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

fn generazione(cartella: &Path) -> u64 {
    GENERAZIONI.lock().unwrap_or_else(|e| e.into_inner()).get(cartella).copied().unwrap_or(0)
}

/// Il messaggio delle Impostazioni quando «Cancella lo storico» non riesce a togliere i file.
pub const CANCELLAZIONE_NON_RIUSCITA: &str = "Lo storico non si è potuto cancellare. Riprova.";

/// Ciò che la vista aperta mostra: la copia letta all'apertura.
enum Vista {
    /// Lo storico (anche vuoto: nessun file, o un file illeggibile che la prossima scrittura
    /// metterà da parte).
    Lavori(Storico),
    /// «Lo storico è spento.»
    Spento,
    /// `formato` più nuovo (D22): non si legge e non si tocca.
    Futuro,
    /// Il file c'è ma non si è potuto leggere (permessi, disco): non si tocca.
    Illeggibile,
}

/// Lo stato dello storico nel ponte.
pub(crate) struct StatoStorico {
    /// La cartella dei dati locali: la mette `main.rs` (o un test). `None`: nulla si legge né scrive.
    cartella: RefCell<Option<PathBuf>>,
    /// Gli appunti per «Copia richiesta» (veri in produzione, finti nei test).
    appunti: RefCell<Option<Box<dyn Appunti>>>,
    /// I lavori in corso, uno per sessione.
    lavori: RefCell<Lavori>,
    /// «Storico delle attività» acceso (D25).
    acceso: Cell<bool>,
    /// La vista aperta (`None` = modo «sessioni» della pagina Agenti).
    vista: RefCell<Option<Vista>>,
    /// Il testo cercato, solo a vista aperta (mai nei log, mai salvato).
    cerca: RefCell<String>,
    /// I permessi già in attesa quando la vista si è aperta: uno nuovo chiude la vista (§1.6).
    permessi_noti: RefCell<Vec<String>>,
    /// Le scritture partite, per aspettarle nei test (in produzione il thread va da sé).
    #[cfg(test)]
    scritture: RefCell<Vec<std::thread::JoinHandle<()>>>,
}

impl StatoStorico {
    /// Acceso o spento come dice la configurazione (`claude.storico`).
    pub(crate) fn nuovo(acceso: bool) -> StatoStorico {
        StatoStorico {
            cartella: RefCell::new(None),
            appunti: RefCell::new(None),
            lavori: RefCell::new(Lavori::default()),
            acceso: Cell::new(acceso),
            vista: RefCell::new(None),
            cerca: RefCell::new(String::new()),
            permessi_noti: RefCell::new(Vec::new()),
            #[cfg(test)]
            scritture: RefCell::new(Vec::new()),
        }
    }
}

/// Il nome del file messo da parte (H1-11): `storico-claude.json.rotto`.
fn file_rotto(file: &Path) -> PathBuf {
    let mut nome = file.as_os_str().to_owned();
    nome.push(".rotto");
    PathBuf::from(nome)
}

/// Il temporaneo della scrittura atomica: `storico-claude.json.tmp`.
fn file_temporaneo(file: &Path) -> PathBuf {
    file.with_extension("json.tmp")
}

/// «Cancella lo storico» con la fila già presa (`_fila`, la guardia di `STORICO_IN_SCRITTURA`):
/// la generazione della cartella va avanti (le scritture accodate prima si scartano, SG3), poi
/// via il file, il `.rotto` e il temporaneo. Un file che non si toglie si svuota almeno (riserva,
/// SG2), ma l'esito resta «non riuscita»: vero solo se alla fine nessuno dei tre c'è più.
fn cancella_in_fila(_fila: &MutexGuard<'_, ()>, cartella: &Path) -> bool {
    *GENERAZIONI.lock().unwrap_or_else(|e| e.into_inner()).entry(cartella.to_path_buf()).or_insert(0) += 1;
    let file = cartella.join(FILE_STORICO);
    let tutti = [file_rotto(&file), file_temporaneo(&file), file];
    for f in &tutti {
        match std::fs::remove_file(f) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                let _ = std::fs::OpenOptions::new().write(true).truncate(true).open(f);
            }
        }
    }
    let rimasti = tutti.iter().filter(|f| std::fs::symlink_metadata(f).is_ok()).count();
    if rimasti > 0 {
        eprintln!("storico: cancellazione non riuscita");
    }
    rimasti == 0
}

/// Il file letto con il tetto di `MASSIMO_BYTE` (si leggono al più `MASSIMO_BYTE + 1` byte: uno
/// in più dice «troppo grande»). Nessun file = vuoto; un errore di lettura = `None` (non è vuoto:
/// una scrittura sopra cancellerebbe lavori che ci sono).
fn leggi_file(file: &Path) -> Option<Letto> {
    let aperto = match std::fs::File::open(file) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Letto::Vuoto),
        Err(_) => return None,
    };
    let mut byte = Vec::new();
    aperto.take(MASSIMO_BYTE as u64 + 1).read_to_end(&mut byte).ok()?;
    Some(storico::leggi(&byte))
}

/// Leggi → aggiungi → scrivi atomico (temporaneo + rinomina), sotto `STORICO_IN_SCRITTURA`. Un
/// file rotto si rinomina `.rotto` (sovrascrivendo quello di prima; se la rinomina non riesce, una
/// copia; se nemmeno quella, non si scrive) e si riparte; uno di una versione più nuova o
/// illeggibile non si tocca.
/// `generata`: la generazione della cartella quando il lavoro è stato accodato; se nel frattempo
/// lo storico è stato cancellato (generazione nuova) il lavoro si scarta (SG3).
fn scrivi_in_fila(cartella: &Path, l: Lavoro, generata: u64) {
    let _fila = STORICO_IN_SCRITTURA.lock().unwrap_or_else(|e| e.into_inner());
    if generazione(cartella) != generata {
        return;
    }
    let file = cartella.join(FILE_STORICO);
    let mut s = match leggi_file(&file) {
        Some(Letto::Vuoto) => Storico::default(),
        Some(Letto::Pieno(s)) => s,
        Some(Letto::Rotto) => {
            // Rinomina impedita (file aperto da un altro programma, permessi): almeno una copia,
            // come la configurazione; se nemmeno quella riesce non si scrive, perché la scrittura
            // cancellerebbe la prova di H1-11 (revisione finale H1, m4).
            let rotto = file_rotto(&file);
            if std::fs::rename(&file, &rotto).is_err() && std::fs::copy(&file, &rotto).is_err() {
                return;
            }
            Storico::default()
        }
        Some(Letto::Futuro) | None => return,
    };
    storico::aggiungi(&mut s, l);
    let Ok(json) = serde_json::to_vec_pretty(&s) else { return };
    if std::fs::create_dir_all(cartella).is_err() {
        return;
    }
    let temporaneo = file_temporaneo(&file);
    if std::fs::write(&temporaneo, json).is_err() || std::fs::rename(&temporaneo, &file).is_err() {
        let _ = std::fs::remove_file(&temporaneo);
    }
}

/// Il lavoro di scrittura che `scrivi_lavoro_con` affida a chi avvia il thread.
type Scrittura = Box<dyn FnOnce() + Send + 'static>;

/// Un lavoro finito, scritto su un thread di lavoro (D22): due `Stop` insieme si mettono in fila
/// e nessuno si perde. Se il thread non nasce si scrive qui e non c'è nulla da aspettare (`None`).
pub(crate) fn scrivi_lavoro(cartella: &Path, l: Lavoro) -> Option<std::thread::JoinHandle<()>> {
    scrivi_lavoro_con(cartella, l, |f| std::thread::Builder::new().name("storico".into()).spawn(f))
}

/// `scrivi_lavoro` con chi avvia il thread passato (i test lo fanno fallire). Revisione finale H1,
/// m3: se il thread non nasce si scrive sul thread corrente e non se ne crea un altro (con le
/// risorse finite anche `thread::spawn` andrebbe in panico, sul thread dell'interfaccia).
fn scrivi_lavoro_con(
    cartella: &Path,
    l: Lavoro,
    avvia: impl FnOnce(Scrittura) -> std::io::Result<std::thread::JoinHandle<()>>,
) -> Option<std::thread::JoinHandle<()>> {
    // La generazione si prende ora, all'accodamento, non quando il thread avrà il lucchetto.
    let generata = generazione(cartella);
    let (c, copia) = (cartella.to_path_buf(), l.clone());
    match avvia(Box::new(move || scrivi_in_fila(&c, copia, generata))) {
        Ok(h) => Some(h),
        Err(_) => {
            scrivi_in_fila(cartella, l, generata);
            None
        }
    }
}

impl Ponte {
    /// La cartella e gli appunti dello storico (in produzione, da `main.rs`).
    #[cfg(windows)]
    pub fn storico_usa(&self, cartella: PathBuf, appunti: Box<dyn Appunti>) {
        self.storico_imposta(cartella, appunti);
    }

    /// Come `storico_usa`, per i test: una cartella temporanea e gli appunti finti.
    #[cfg(test)]
    pub(crate) fn con_storico(&self, cartella: PathBuf, appunti: Box<dyn Appunti>) {
        self.storico_imposta(cartella, appunti);
    }

    fn storico_imposta(&self, cartella: PathBuf, appunti: Box<dyn Appunti>) {
        *self.storico.cartella.borrow_mut() = Some(cartella);
        *self.storico.appunti.borrow_mut() = Some(appunti);
    }

    /// Le scritture partite finora sono finite (solo nei test: niente attese a tempo).
    #[cfg(test)]
    pub(crate) fn aspetta_scritture(&self) {
        let scritture: Vec<_> = self.storico.scritture.borrow_mut().drain(..).collect();
        for h in scritture {
            h.join().expect("il thread dello storico");
        }
    }

    /// Un evento della sessione, dopo `claude_evento` (P4): `UserPromptSubmit` fa cominciare un
    /// lavoro (con la richiesta), `PreToolUse` con un file lo aggiunge, `Stop`/`StopFailure` lo
    /// finiscono e lo scrivono, `SessionEnd` lo butta. Spento, o senza cartella, nulla.
    pub(super) fn storico_evento(&self, e: &EventoHook, d: &DatiEvento, ora: Instant) {
        if !self.storico.acceso.get() || self.storico.cartella.borrow().is_none() {
            return;
        }
        match e.tipo {
            TipoEvento::UserPromptSubmit => {
                self.storico.lavori.borrow_mut().inizia(&e.sessione, d.richiesta.as_deref().unwrap_or(""), ora);
            }
            TipoEvento::PreToolUse => {
                if let Some(f) = &d.file {
                    self.storico.lavori.borrow_mut().file(&e.sessione, f);
                }
            }
            TipoEvento::Stop | TipoEvento::StopFailure => {
                let Some(esito) = Esito::da_evento(e.tipo, d.domanda) else { return };
                let progetto = self.storico_progetto(e);
                let fine = chrono::Local::now().fixed_offset();
                let finito = self.storico.lavori.borrow_mut().finisci(&e.sessione, esito, &progetto, ora, fine);
                if let Some(l) = finito {
                    self.storico_scrivi(l);
                }
            }
            TipoEvento::SessionEnd => self.storico.lavori.borrow_mut().togli(&e.sessione),
            TipoEvento::PermissionRequest | TipoEvento::Notification => {}
        }
    }

    /// Il progetto del lavoro: il nome visto della sessione (titolo se c'è, altrimenti cartella).
    fn storico_progetto(&self, e: &EventoHook) -> String {
        let sessioni = self.claude_sessioni.borrow();
        match sessioni.elenco().iter().find(|s| s.id == e.sessione) {
            Some(s) => crate::claude::nome_visto(&s.titolo, &s.cartella),
            None => crate::claude::nome_visto("", &e.cartella),
        }
    }

    fn storico_scrivi(&self, l: Lavoro) {
        let Some(cartella) = self.storico.cartella.borrow().clone() else { return };
        let scrittura = scrivi_lavoro(&cartella, l);
        #[cfg(test)]
        self.storico.scritture.borrow_mut().extend(scrittura);
        #[cfg(not(test))]
        drop(scrittura);
    }

    /// Una risposta dall'isola partita (dalla casella di Agenti): comincia un lavoro con la
    /// richiesta «Risposta dall'isola: » + il testo.
    pub(super) fn storico_risposta(&self, sessione: &str, testo: &str, ora: Instant) {
        if !self.storico.acceso.get() || self.storico.cartella.borrow().is_none() {
            return;
        }
        let richiesta = format!("Risposta dall'isola: {testo}");
        self.storico.lavori.borrow_mut().inizia(sessione, &richiesta, ora);
    }

    /// La vista Storico è aperta (modo «storico» della pagina Agenti).
    pub(super) fn storico_aperto(&self) -> bool {
        self.storico.vista.borrow().is_some()
    }

    /// «Storico» nella testata di Agenti: si legge il file (una volta) e la vista si apre.
    pub fn storico_apri(&self) {
        let vista = if !self.storico.acceso.get() {
            Vista::Spento
        } else {
            let file = self.storico.cartella.borrow().as_ref().map(|c| c.join(FILE_STORICO));
            match file.map(|f| leggi_file(&f)) {
                None | Some(Some(Letto::Vuoto | Letto::Rotto)) => Vista::Lavori(Storico::default()),
                Some(Some(Letto::Pieno(s))) => Vista::Lavori(s),
                Some(Some(Letto::Futuro)) => Vista::Futuro,
                Some(None) => Vista::Illeggibile,
            }
        };
        *self.storico.vista.borrow_mut() = Some(vista);
        self.storico.cerca.borrow_mut().clear();
        *self.storico.permessi_noti.borrow_mut() = self.permessi_della_pagina().into_values().map(|(voce, _, _)| voce).collect();
        if let Some(p) = self.pannello.borrow().upgrade() {
            p.set_storico_cerca("".into());
            p.set_elenco_fuoco(0);
            p.set_elenco_lato(0);
        }
        self.storico_scrivi_vista();
    }

    /// «Sessioni»: copia, ricerca e righe si buttano e la pagina torna alle sessioni.
    pub fn storico_chiudi(&self) {
        if !self.storico_aperto() {
            return;
        }
        self.storico_torna_alle_sessioni();
        self.aggiorna_vista_claude();
    }

    /// La vista si chiude: copia, ricerca, permessi noti e righe via, il modo «sessioni».
    fn storico_torna_alle_sessioni(&self) {
        self.storico.vista.borrow_mut().take();
        self.storico_dimentica();
        self.elenco_righe.set_vec(Vec::new());
        if let Some(p) = self.pannello.borrow().upgrade() {
            p.set_agenti_modo("sessioni".into());
            p.set_storico_cerca("".into());
            p.set_storico_cerca_nota("".into());
            p.set_elenco_fuoco(0);
            p.set_elenco_lato(0);
        }
    }

    /// Ciò che vale solo a vista aperta: il testo cercato e i permessi noti.
    fn storico_dimentica(&self) {
        self.storico.cerca.borrow_mut().clear();
        self.storico.permessi_noti.borrow_mut().clear();
    }

    /// La pagina Agenti si chiude (altra vista, pannello chiuso): la vista Storico con lei, senza
    /// riscrivere nulla.
    pub(super) fn storico_chiudi_senza_scrivere(&self) {
        if self.storico.vista.borrow_mut().take().is_some() {
            self.storico_dimentica();
            // R2: le righe dei lavori non restano nel modello a riposo.
            self.elenco_righe.set_vec(Vec::new());
        }
    }

    /// Il campo Cerca è cambiato: il filtro gira sulla copia in memoria (D23), mai nei log.
    pub fn storico_cerca(&self, testo: &str) {
        if !self.storico_aperto() {
            return;
        }
        *self.storico.cerca.borrow_mut() = testo.to_owned();
        self.storico_scrivi_vista();
    }

    /// «Copia richiesta» della riga `riga` (il suo indice nella copia della vista aperta, mai una
    /// rilettura del file): la richiesta intera del lavoro negli appunti.
    pub fn storico_copia(&self, riga: &str) {
        let Ok(indice) = riga.parse::<usize>() else { return };
        let richiesta = match self.storico.vista.borrow().as_ref() {
            Some(Vista::Lavori(s)) => s.lavori.get(indice).map(|l| l.richiesta.clone()),
            _ => None,
        };
        let Some(richiesta) = richiesta.filter(|r| !r.is_empty()) else { return };
        if let Some(a) = self.storico.appunti.borrow().as_ref() {
            if !a.copia(&richiesta) {
                eprintln!("storico: copia negli appunti non riuscita");
            }
        }
    }

    /// «Cancella lo storico» confermato (H1-10): il file (e il `.rotto`) tolti, in fila con le
    /// scritture; la vista aperta mostra lo stato vuoto.
    ///
    /// Anche i lavori in corso si buttano e le scritture accodate prima si scartano (SG3). Esito
    /// (SG2): vero solo se i file non ci sono più; allora la vista aperta è vuota, altrimenti la si
    /// rilegge (mai un «vuoto» che non è vero) e le Impostazioni lo dicono.
    pub fn storico_cancella(&self) -> bool {
        self.storico.lavori.borrow_mut().svuota();
        let riuscita = match self.storico.cartella.borrow().as_ref() {
            Some(cartella) => {
                let fila = STORICO_IN_SCRITTURA.lock().unwrap_or_else(|e| e.into_inner());
                cancella_in_fila(&fila, cartella)
            }
            None => true,
        };
        if self.storico_aperto() && self.storico.acceso.get() {
            if riuscita {
                *self.storico.vista.borrow_mut() = Some(Vista::Lavori(Storico::default()));
                self.storico_scrivi_vista();
            } else {
                self.storico_apri();
            }
        }
        riuscita
    }

    /// «Storico delle attività» acceso o spento (D25): salvato; spento, i lavori in corso si
    /// buttano e il file resta com'è. La vista aperta lo dice subito.
    pub(crate) fn storico_acceso(&self, si: bool) {
        self.storico.acceso.set(si);
        if self.casa.con_config(|c| c.claude.storico) != si {
            self.casa.aggiorna_config(|c| c.claude.storico = si);
        }
        if !si {
            self.storico.lavori.borrow_mut().svuota();
        }
        if self.storico_aperto() {
            self.storico_apri();
        }
    }

    /// Con la vista Storico aperta, `aggiorna_vista_claude` chiede se deve lasciarla (§1.6): sì se
    /// la pillola o la ricerca chiedono una riga (un permesso, una sessione, la casella) o se è
    /// arrivato un permesso nuovo (non in attesa all'apertura della vista). Allora la pagina torna
    /// alle sessioni ed entra nel permesso, come dalla pillola. `false`: la vista resta (i permessi
    /// noti si aggiornano: uno risolto e poi tornato non conta come nuovo due volte).
    pub(super) fn storico_cede(&self) -> bool {
        let chiesto =
            self.permesso_richiesto.borrow().is_some() || self.sessione_richiesta.borrow().is_some() || self.claude_casella_chiesta.get();
        let voci: Vec<String> = self.permessi_della_pagina().into_values().map(|(voce, _, _)| voce).collect();
        let nuovo = {
            let noti = self.storico.permessi_noti.borrow();
            voci.iter().find(|v| !noti.contains(v)).cloned()
        };
        if !chiesto && nuovo.is_none() {
            *self.storico.permessi_noti.borrow_mut() = voci;
            return false;
        }
        self.storico_torna_alle_sessioni();
        if !chiesto {
            *self.permesso_richiesto.borrow_mut() = nuovo;
        }
        true
    }

    /// Le righe, la sintesi, lo stato e la nota della vista aperta, solo se la pagina Agenti è
    /// aperta. La riga scelta resta su un lavoro (mai su un'intestazione di giorno).
    fn storico_scrivi_vista(&self) {
        if !self.vista_claude.get() {
            return;
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return };
        let oggi = chrono::Local::now().date_naive();
        let (righe, titolo, stato, nota): (Vec<RigaModuloUi>, String, StatoPaginaUi, &str) = {
            let vista = self.storico.vista.borrow();
            match vista.as_ref() {
                None => return,
                Some(Vista::Lavori(s)) => {
                    let righe = storico::righe(s, &self.storico.cerca.borrow(), oggi);
                    let titolo = storico::sintesi(&storico::numeri(s, oggi));
                    let (stato, nota) = if s.lavori.is_empty() {
                        (pagina_agenti::storico_vuoto(), "")
                    } else {
                        let nota = if righe.is_empty() { NESSUN_RISULTATO } else { "" };
                        (StatoPaginaUi { tipo: TipoStatoPaginaUi::Pieno, ..Default::default() }, nota)
                    };
                    (righe, titolo, stato, nota)
                }
                Some(Vista::Spento) => (Vec::new(), String::new(), pagina_agenti::storico_spento(), ""),
                Some(Vista::Futuro) => (Vec::new(), String::new(), pagina_agenti::storico_futuro(), ""),
                Some(Vista::Illeggibile) => (Vec::new(), String::new(), pagina_agenti::storico_illeggibile(), ""),
            }
        };
        let fuoco = p.get_elenco_fuoco().max(0) as usize;
        let su_lavoro = |i: usize| righe.get(i).is_some_and(|r| r.parola.as_str() != "giorno");
        let nuovo_fuoco = if su_lavoro(fuoco) { fuoco } else { (0..righe.len()).find(|&i| su_lavoro(i)).unwrap_or(0) };
        let sintesi = pagina_agenti::con_storico(pagina_agenti::sintesi_storico(&titolo), true, true);
        scrivi_se_cambia(p.get_agenti_modo(), "storico".into(), |v| p.set_agenti_modo(v));
        scrivi_se_cambia(p.get_elenco_modulo(), "agenti".into(), |v| p.set_elenco_modulo(v));
        scrivi_se_cambia(p.get_nome_elenco(), "Lavori finiti".into(), |v| p.set_nome_elenco(v));
        aggiorna_modello(&self.elenco_righe, righe);
        scrivi_se_cambia(p.get_elenco_fuoco(), nuovo_fuoco as i32, |v| p.set_elenco_fuoco(v));
        scrivi_se_cambia(p.get_elenco_sintesi(), sintesi, |v| p.set_elenco_sintesi(v));
        scrivi_se_cambia(p.get_elenco_stato(), stato, |v| p.set_elenco_stato(v));
        scrivi_se_cambia(p.get_storico_cerca_nota(), nota.into(), |v| p.set_storico_cerca_nota(v));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::ponte::test::ponte_di_prova;
    use crate::sistema::appunti::finti::AppuntiFinti;
    use slint::Model;
    use std::rc::Rc;
    use std::time::Duration;

    fn ev(sessione: &str, tipo: TipoEvento) -> EventoHook {
        EventoHook {
            sessione: sessione.into(),
            tipo,
            cartella: "my-shop".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        }
    }

    fn richiesta(r: &str) -> DatiEvento {
        DatiEvento { richiesta: Some(r.into()), ..Default::default() }
    }

    fn file(f: &str) -> DatiEvento {
        DatiEvento { file: Some(f.into()), ..Default::default() }
    }

    /// Un ponte di prova con lo storico in `d` e gli appunti finti.
    fn con_storico(d: &Path) -> (crate::ponte::test::Spegni, Rc<Ponte>, crate::Pillola, tempfile::TempDir, AppuntiFinti) {
        let (s, p, pl, c) = ponte_di_prova();
        let appunti = AppuntiFinti::default();
        p.con_storico(d.to_path_buf(), Box::new(appunti.clone()));
        (s, p, pl, c, appunti)
    }

    /// Un evento come lo consegna il gestore: prima lo stato della sessione, poi lo storico.
    fn manda(p: &Ponte, e: EventoHook, d: DatiEvento, ora: Instant) {
        let copia = e.clone();
        p.claude_evento(e, 1, ora);
        p.storico_evento(&copia, &d, ora);
    }

    fn letto(d: &Path) -> Storico {
        match storico::leggi(&std::fs::read(d.join(FILE_STORICO)).expect("il file")) {
            Letto::Pieno(s) => s,
            altro => panic!("{altro:?}"),
        }
    }

    /// Un lavoro intero finito in `d`: prompt, un file, `Stop`.
    fn un_lavoro(p: &Ponte, sessione: &str, r: &str, ora: Instant) {
        manda(p, ev(sessione, TipoEvento::UserPromptSubmit), richiesta(r), ora);
        manda(p, ev(sessione, TipoEvento::Stop), DatiEvento::default(), ora + Duration::from_secs(5));
        p.aspetta_scritture();
    }

    /// Spec §2.6: dal prompt allo `Stop` un lavoro col progetto (nome visto), l'esito, i file senza
    /// doppioni e la durata; nel file né il `session_id` né la cartella completa.
    #[test]
    fn lavoro_dal_prompt_allo_stop() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let t0 = Instant::now();
        let sessione = "sessione-segreta-0123";
        manda(&p, ev(sessione, TipoEvento::UserPromptSubmit), richiesta("Aggiungi la paginazione"), t0);
        manda(&p, ev(sessione, TipoEvento::PreToolUse), file("a.rs"), t0 + Duration::from_secs(10));
        manda(&p, ev(sessione, TipoEvento::PreToolUse), file("a.rs"), t0 + Duration::from_secs(20));
        manda(&p, ev(sessione, TipoEvento::PreToolUse), file("b.rs"), t0 + Duration::from_secs(30));
        assert!(!d.path().join(FILE_STORICO).exists(), "nulla prima dello Stop");
        manda(&p, ev(sessione, TipoEvento::Stop), DatiEvento::default(), t0 + Duration::from_secs(252));
        p.aspetta_scritture();
        let s = letto(d.path());
        assert_eq!((s.totale, s.lavori.len(), s.formato), (1, 1, storico::FORMATO));
        let l = &s.lavori[0];
        let atteso = crate::claude::nome_visto("", "my-shop");
        assert_eq!((l.progetto.as_str(), l.esito, l.durata_s), (atteso.as_str(), Esito::Fatto, 252));
        assert_eq!(l.file, ["a.rs", "b.rs"]);
        assert_eq!(l.richiesta, "Aggiungi la paginazione");
        let testo = std::fs::read_to_string(d.path().join(FILE_STORICO)).unwrap();
        assert!(!testo.contains(sessione), "nessun session_id nel file");
        // Che nel file non entrino percorsi lo prova `nessun_percorso_dalla_strada_vera`: qui
        // l'evento ha già la sola cartella e l'asserzione non potrebbe fallire (m7).
    }

    /// Revisione finale H1, m7: dagli stdin veri degli hook (`cwd` e `file_path` interi, letti da
    /// `evento_con_dati_da_json` come fa l'aiutante) nel file non entra nessun percorso: solo il
    /// nome della cartella e quello del file.
    #[test]
    fn nessun_percorso_dalla_strada_vera() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let t0 = Instant::now();
        let cwd = r"C:\\Users\\paolo\\Progetti\\my-shop";
        let stdin = [
            format!(r#"{{"session_id":"s-0123","hook_event_name":"UserPromptSubmit","cwd":"{cwd}","prompt":"Aggiungi la paginazione"}}"#),
            format!(
                r#"{{"session_id":"s-0123","hook_event_name":"PreToolUse","cwd":"{cwd}","tool_name":"Edit","tool_input":{{"file_path":"{cwd}\\src\\lista.rs","old_string":"a","new_string":"b"}}}}"#
            ),
            r#"{"session_id":"s-0123","hook_event_name":"Stop","cwd":"/home/paolo/Progetti/my-shop"}"#.to_owned(),
        ];
        for (i, j) in stdin.iter().enumerate() {
            let (e, dati) = claude_hook::evento::evento_con_dati_da_json(j.as_bytes()).expect("stdin valido");
            manda(&p, e, dati, t0 + Duration::from_secs(i as u64 * 10));
        }
        p.aspetta_scritture();
        let l = &letto(d.path()).lavori[0];
        assert_eq!((l.progetto.as_str(), l.file.as_slice()), ("my-shop", ["lista.rs".to_owned()].as_slice()));
        let testo = std::fs::read_to_string(d.path().join(FILE_STORICO)).unwrap();
        for pezzo in ["Users", "paolo", "Progetti", "home", "\\", "src"] {
            assert!(!testo.contains(pezzo), "nessun percorso nel file: {pezzo}");
        }
    }

    /// Un `Stop` senza prompt visto (isola avviata a metà) non scrive nulla (D25); `SessionEnd` butta
    /// il lavoro in corso.
    #[test]
    fn stop_senza_prompt_e_fine_sessione() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let t0 = Instant::now();
        manda(&p, ev("s1", TipoEvento::Stop), DatiEvento::default(), t0);
        manda(&p, ev("s2", TipoEvento::UserPromptSubmit), richiesta("x"), t0);
        manda(&p, ev("s2", TipoEvento::SessionEnd), DatiEvento::default(), t0);
        manda(&p, ev("s2", TipoEvento::Stop), DatiEvento::default(), t0);
        p.aspetta_scritture();
        assert!(!d.path().join(FILE_STORICO).exists());
        // StopFailure e la domanda danno gli esiti.
        manda(&p, ev("s3", TipoEvento::UserPromptSubmit), richiesta("x"), t0);
        manda(&p, ev("s3", TipoEvento::StopFailure), DatiEvento::default(), t0);
        manda(&p, ev("s4", TipoEvento::UserPromptSubmit), richiesta("y"), t0);
        manda(&p, ev("s4", TipoEvento::Stop), DatiEvento { domanda: true, ..Default::default() }, t0);
        p.aspetta_scritture();
        let mut esiti: Vec<Esito> = letto(d.path()).lavori.iter().map(|l| l.esito).collect();
        esiti.sort_by_key(|e| format!("{e:?}"));
        assert_eq!(esiti, [Esito::Domanda, Esito::Errore]);
    }

    /// Spec §2.6: una risposta partita dalla casella apre un lavoro con «Risposta dall'isola: ».
    #[test]
    fn risposta_dall_isola_apre_un_lavoro() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let rx = p.attesa_di_prova("s1", 7, 1);
        let impronta = crate::claude::id_sessione("s1");
        let esito = p.claude_invia_risposta(&impronta, 7, "ciao", Instant::now());
        assert_eq!(esito, crate::ponte::con_claude::EsitoRisposta::Inviata);
        assert_eq!(rx.try_recv(), Ok(claude_hook::RispostaUtente::Testo("ciao".into())));
        manda(&p, ev("s1", TipoEvento::Stop), DatiEvento::default(), Instant::now());
        p.aspetta_scritture();
        let s = letto(d.path());
        assert_eq!(s.lavori.len(), 1);
        assert_eq!(s.lavori[0].richiesta, "Risposta dall'isola: ciao");
    }

    /// D22 (Review Focus 4): due `Stop` nello stesso istante → due lavori; 20 scritture su thread
    /// insieme → 20 lavori, `totale` 20, nessun temporaneo rimasto.
    #[test]
    fn due_lavori_insieme_nessuno_perso() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let t0 = Instant::now();
        manda(&p, ev("s1", TipoEvento::UserPromptSubmit), richiesta("uno"), t0);
        manda(&p, ev("s2", TipoEvento::UserPromptSubmit), richiesta("due"), t0);
        let t1 = t0 + Duration::from_secs(3);
        manda(&p, ev("s1", TipoEvento::Stop), DatiEvento::default(), t1);
        manda(&p, ev("s2", TipoEvento::Stop), DatiEvento::default(), t1);
        p.aspetta_scritture();
        assert_eq!(letto(d.path()).lavori.len(), 2);
        // Venti scritture partite insieme, su una cartella nuova.
        let d2 = tempfile::tempdir().unwrap();
        let mut lavori = Lavori::default();
        let fine = chrono::Local::now().fixed_offset();
        let thread: Vec<_> = (0..20)
            .map(|i| {
                let s = format!("s{i}");
                lavori.inizia(&s, &format!("lavoro {i}"), t0);
                let l = lavori.finisci(&s, Esito::Fatto, "p", t1, fine).unwrap();
                scrivi_lavoro(d2.path(), l).expect("il thread nasce")
            })
            .collect();
        for t in thread {
            t.join().unwrap();
        }
        let s = letto(d2.path());
        assert_eq!((s.lavori.len(), s.totale), (20, 20));
        let mut richieste: Vec<String> = s.lavori.iter().map(|l| l.richiesta.clone()).collect();
        richieste.sort();
        richieste.dedup();
        assert_eq!(richieste.len(), 20, "nessun lavoro perso o doppio");
        let resti: Vec<_> = std::fs::read_dir(d2.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(resti, [std::ffi::OsString::from(FILE_STORICO)], "nessun .tmp rimasto");
    }

    /// Revisione finale H1, m3: se il thread `storico` non nasce il lavoro si scrive sul thread
    /// corrente, senza crearne un altro (niente da aspettare: `None`) e senza panico.
    #[test]
    fn senza_thread_si_scrive_qui() {
        let d = tempfile::tempdir().unwrap();
        let t0 = Instant::now();
        let mut lavori = Lavori::default();
        lavori.inizia("s1", "senza thread", t0);
        let l = lavori.finisci("s1", Esito::Fatto, "p", t0, chrono::Local::now().fixed_offset()).unwrap();
        let mut chiamate = 0;
        let h = scrivi_lavoro_con(d.path(), l, |_| {
            chiamate += 1;
            Err(std::io::Error::other("nessun thread"))
        });
        assert!(h.is_none(), "nessun thread finto da aspettare");
        assert_eq!(chiamate, 1);
        let s = letto(d.path());
        assert_eq!((s.lavori.len(), s.lavori[0].richiesta.as_str()), (1, "senza thread"), "scritto qui");
    }

    /// D25: spento con un lavoro in corso, lo `Stop` non scrive e il file resta identico.
    #[test]
    fn storico_spento_non_scrive() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let t0 = Instant::now();
        un_lavoro(&p, "s0", "prima", t0);
        let prima = std::fs::read(d.path().join(FILE_STORICO)).unwrap();
        manda(&p, ev("s1", TipoEvento::UserPromptSubmit), richiesta("in corso"), t0);
        p.storico_acceso(false);
        assert!(!p.casa().config().claude.storico, "salvato spento");
        manda(&p, ev("s1", TipoEvento::Stop), DatiEvento::default(), t0);
        // Spento, anche un lavoro nuovo intero non scrive.
        un_lavoro(&p, "s2", "spento", t0);
        assert_eq!(std::fs::read(d.path().join(FILE_STORICO)).unwrap(), prima, "il file identico");
        // Riacceso, il lavoro buttato non torna: il prossimo Stop di s1 non scrive.
        p.storico_acceso(true);
        manda(&p, ev("s1", TipoEvento::Stop), DatiEvento::default(), t0);
        p.aspetta_scritture();
        assert_eq!(std::fs::read(d.path().join(FILE_STORICO)).unwrap(), prima);
    }

    /// Il pannello di un ponte di prova aperto sulla pagina Agenti (la vista scrive solo lì).
    fn pannello_agenti(p: &Rc<Ponte>) -> crate::Pannello {
        let pannello = crate::Pannello::new().unwrap();
        p.riempi(&pannello);
        p.pannello_aperto(&pannello);
        pannello.set_vista("agenti".into());
        p.vista_cambiata(&pannello);
        pannello
    }

    fn righe(p: &crate::Pannello) -> Vec<RigaModuloUi> {
        p.get_elenco_righe().iter().collect()
    }

    /// H1-10: «Cancella lo storico» toglie il file; la vista aperta mostra lo stato vuoto.
    #[test]
    fn cancella_lo_storico() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        un_lavoro(&p, "s1", "da cancellare", Instant::now());
        let pannello = pannello_agenti(&p);
        p.storico_apri();
        assert_eq!(pannello.get_agenti_modo(), "storico");
        assert_eq!(righe(&pannello).len(), 2, "il giorno e il lavoro");
        p.storico_cancella();
        assert!(!d.path().join(FILE_STORICO).exists(), "file tolto");
        assert!(righe(&pannello).is_empty());
        assert_eq!(pannello.get_elenco_stato().frase, "Nessun lavoro finito, per ora.");
        // Riaperta, ancora vuota.
        p.storico_chiudi();
        p.storico_apri();
        assert_eq!(pannello.get_elenco_stato().frase, "Nessun lavoro finito, per ora.");
    }

    /// H1-11: un file non JSON si rinomina `.rotto` e il lavoro dopo scrive un file nuovo; un file
    /// di formato 2 non si tocca, non si rinomina e non si scrive.
    #[test]
    fn file_rotto_rinominato() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let file = d.path().join(FILE_STORICO);
        std::fs::write(&file, b"{ non json").unwrap();
        un_lavoro(&p, "s1", "dopo il rotto", Instant::now());
        assert_eq!(std::fs::read(d.path().join("storico-claude.json.rotto")).unwrap(), b"{ non json");
        assert_eq!(letto(d.path()).lavori.len(), 1, "un file nuovo");
        // Formato 2: identico, nessun .rotto nuovo, nessuna scrittura.
        let d2 = tempfile::tempdir().unwrap();
        let (_s2, p2, _pl2, _c2, _a2) = con_storico(d2.path());
        let futuro = br#"{"formato": 2, "totale": 9, "lavori": []}"#;
        std::fs::write(d2.path().join(FILE_STORICO), futuro).unwrap();
        un_lavoro(&p2, "s1", "non scritto", Instant::now());
        assert_eq!(std::fs::read(d2.path().join(FILE_STORICO)).unwrap(), futuro);
        assert!(!d2.path().join("storico-claude.json.rotto").exists());
        let pannello = pannello_agenti(&p2);
        p2.storico_apri();
        assert_eq!(pannello.get_elenco_stato().frase, "Lo storico è di una versione più nuova di isola.");
    }

    /// Revisione finale H1, m4: se il file rotto non si può né rinominare né copiare in `.rotto`
    /// (qui `.rotto` è una cartella) la scrittura non lo sovrascrive: la prova di H1-11 resta.
    #[test]
    fn file_rotto_non_si_perde_se_non_si_mette_da_parte() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let file = d.path().join(FILE_STORICO);
        std::fs::write(&file, b"{ non json").unwrap();
        std::fs::create_dir(d.path().join("storico-claude.json.rotto")).unwrap();
        un_lavoro(&p, "s1", "non scritto", Instant::now());
        assert_eq!(std::fs::read(&file).unwrap(), b"{ non json", "il file rotto resta com'era");
    }

    /// Revisione finale H1, m4: rinomina impedita (file aperto da un altro programma senza
    /// condivisione per la cancellazione), copia possibile: come la configurazione, il `.rotto` è
    /// almeno una copia.
    #[cfg(windows)]
    #[test]
    fn file_rotto_copiato_se_non_si_rinomina() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let file = d.path().join(FILE_STORICO);
        std::fs::write(&file, b"{ non json").unwrap();
        let aperto = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&file).unwrap();
        un_lavoro(&p, "s1", "dopo il rotto", Instant::now());
        drop(aperto);
        assert_eq!(std::fs::read(d.path().join("storico-claude.json.rotto")).unwrap(), b"{ non json", "la copia");
    }

    /// D24: «Copia richiesta» copia esattamente la richiesta della riga scelta (dalla copia della
    /// vista), senza le « » del dettaglio.
    #[test]
    fn copia_richiesta_usa_gli_appunti() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, appunti) = con_storico(d.path());
        let t0 = Instant::now();
        un_lavoro(&p, "s1", "la prima richiesta", t0);
        un_lavoro(&p, "s2", "la seconda richiesta", t0);
        let pannello = pannello_agenti(&p);
        p.storico_apri();
        let r = righe(&pannello);
        let riga = r.iter().find(|r| r.sotto.contains("la prima")).expect("la riga").clone();
        assert_eq!(riga.azione_id.as_str(), storico::COPIA);
        p.azione_pagina("agenti", &riga.azione_id, &riga.id);
        assert_eq!(*appunti.copiati.borrow(), ["la prima richiesta"]);
        // Una riga che non c'è o non è un numero non copia nulla.
        p.storico_copia("99");
        p.storico_copia("giorno");
        assert_eq!(appunti.copiati.borrow().len(), 1);
    }

    /// Decisione del controllore: vista aperta, arriva uno `Stop` che scrive un lavoro nuovo in
    /// testa al file; «Copia» della riga scelta copia comunque la richiesta che l'utente vede.
    #[test]
    fn copia_dalla_vista_aperta_dopo_uno_stop() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, appunti) = con_storico(d.path());
        let t0 = Instant::now();
        un_lavoro(&p, "s1", "vecchia A", t0);
        un_lavoro(&p, "s2", "vecchia B", t0);
        let pannello = pannello_agenti(&p);
        p.storico_apri();
        let scelta = righe(&pannello).into_iter().find(|r| r.sotto.contains("vecchia B")).expect("la riga");
        // Uno Stop scrive un lavoro nuovo in testa al file (l'indice 0 nel file ora è lui).
        un_lavoro(&p, "s3", "nuova C", t0);
        assert_eq!(letto(d.path()).lavori[0].richiesta, "nuova C");
        p.storico_copia(&scelta.id);
        assert_eq!(*appunti.copiati.borrow(), ["vecchia B"]);
    }

    /// H1-9: il testo cercato e la richiesta non finiscono in `diagnosi.log`.
    #[test]
    fn ricerca_mai_nei_log() {
        use casa_core::config::ConfigStore;
        use casa_core::diagnosi::Diagnosi;
        use casa_core::segreti::{MemoriaSegreti, Segreti};
        crate::test_ui::piattaforma_di_prova();
        let cartella = tempfile::tempdir().unwrap();
        let segreti: std::sync::Arc<dyn Segreti> = std::sync::Arc::new(MemoriaSegreti::new());
        let store = std::sync::Arc::new(ConfigStore::apri(cartella.path()));
        let diagnosi = std::sync::Arc::new(Diagnosi::new(true));
        let casa = Rc::new(casa_core::servizio::CasaService::avvia_con_diagnosi(store, segreti.clone(), std::sync::Arc::new(|_| {}), diagnosi.clone()));
        let pillola = crate::Pillola::new().unwrap();
        let cervello = Rc::new(RefCell::new(crate::umore::Cervello::new(Instant::now())));
        let p = super::super::collega(casa, segreti, &pillola, cervello, None, None);
        let _spegni = crate::ponte::test::Spegni;
        p.con_storico(cartella.path().to_path_buf(), Box::new(AppuntiFinti::default()));
        let pannello = pannello_agenti(&p);
        un_lavoro(&p, "s0", "una prima", Instant::now());
        p.storico_apri();
        p.storico_cerca("zzcercata");
        pannello.invoke_cerca_storico("zzcercata".into());
        un_lavoro(&p, "s1", "zzrichiesta", Instant::now());
        let log = cartella.path().join(crate::diagnosi::FILE);
        crate::diagnosi::scrivi(&log, &diagnosi.riga(&[]), crate::diagnosi::TETTO).unwrap();
        let testo = std::fs::read_to_string(&log).unwrap();
        assert!(!testo.trim().is_empty(), "il registro scritto: {testo}");
        assert!(testo.contains("claude_eventi"), "con i contatori: {testo}");
        assert!(!testo.contains("zzcercata") && !testo.contains("zzrichiesta"), "{testo}");
        // Nemmeno nei Debug di ciò che lo storico tiene.
        let lavori = format!("{:?}", p.storico.lavori.borrow());
        assert!(!lavori.contains("zz"), "{lavori}");
    }

    /// Le righe si tengono solo a vista aperta: dopo `storico_chiudi` il modello non ne ha più.
    #[test]
    fn vista_svuotata_alla_chiusura() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        un_lavoro(&p, "s1", "uno", Instant::now());
        let pannello = pannello_agenti(&p);
        p.storico_apri();
        assert!(!righe(&pannello).is_empty());
        assert!(p.storico_aperto());
        p.storico_chiudi();
        assert!(!p.storico_aperto());
        assert!(righe(&pannello).iter().all(|r| r.parola.as_str() != "giorno" && r.azione_id.as_str() != storico::COPIA), "nessuna riga dello storico");
        assert!(righe(&pannello).is_empty(), "nessuna sessione: modello vuoto");
        assert_eq!(pannello.get_agenti_modo(), "sessioni");
        // La pagina che si chiude chiude anche la vista.
        p.storico_apri();
        pannello.set_vista("panoramica".into());
        p.vista_cambiata(&pannello);
        assert!(!p.storico_aperto());
    }

    /// R2: chiudendo la pagina (altra vista) o il pannello con la vista Storico aperta, righe e
    /// copia in memoria se ne vanno anche senza riscrivere le sessioni.
    #[test]
    fn chiusura_senza_scrivere_svuota_le_righe() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        un_lavoro(&p, "s1", "uno", Instant::now());
        let pannello = pannello_agenti(&p);
        // Altra vista.
        p.storico_apri();
        assert!(p.elenco_righe.row_count() > 0);
        pannello.set_vista("panoramica".into());
        p.vista_cambiata(&pannello);
        assert!(!p.storico_aperto());
        assert_eq!(p.elenco_righe.row_count(), 0, "nessuna riga dei lavori a riposo");
        assert!(p.storico.cerca.borrow().is_empty());
        // Pannello chiuso.
        pannello.set_vista("agenti".into());
        p.vista_cambiata(&pannello);
        p.storico_apri();
        assert!(p.elenco_righe.row_count() > 0);
        p.pannello_chiuso();
        assert!(!p.storico_aperto());
        assert_eq!(p.elenco_righe.row_count(), 0);
    }

    /// SG1: titolo della sessione (il progetto) e nomi dei file passano da `oscura` prima del disco.
    #[test]
    fn segreti_oscurati_nel_progetto_e_nei_file() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let chiave = format!("sk-ant-api03-{}", "a1B2".repeat(8));
        let gh = format!("ghp_{}", "Ab12".repeat(9));
        let t0 = Instant::now();
        manda(&p, ev("s1", TipoEvento::UserPromptSubmit), richiesta("fai"), t0);
        p.claude_sessioni.borrow_mut().imposta_titolo("s1", Some(&format!("prova {chiave}")));
        manda(&p, ev("s1", TipoEvento::PreToolUse), file(&format!("{gh}.txt")), t0);
        manda(&p, ev("s1", TipoEvento::Stop), DatiEvento::default(), t0);
        p.aspetta_scritture();
        let testo = std::fs::read_to_string(d.path().join(FILE_STORICO)).unwrap();
        assert!(!testo.contains(&chiave) && !testo.contains(&gh), "{testo}");
        let l = &letto(d.path()).lavori[0];
        assert_eq!(l.progetto, format!("prova {}", storico::NASCOSTO));
        assert_eq!(l.file, [format!("{}.txt", storico::NASCOSTO)]);
    }

    /// SG2: se i file non si tolgono (qui il «file» è una cartella) l'esito è falso e la vista non
    /// finge lo stato vuoto: la si rilegge.
    #[test]
    fn cancellazione_non_riuscita_non_mostra_il_vuoto() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        std::fs::create_dir(d.path().join(FILE_STORICO)).unwrap();
        std::fs::write(d.path().join(FILE_STORICO).join("dentro"), b"x").unwrap();
        let pannello = pannello_agenti(&p);
        p.storico_apri();
        assert!(!p.storico_cancella(), "non riuscita");
        assert!(d.path().join(FILE_STORICO).exists());
        assert_ne!(pannello.get_elenco_stato().frase, "Nessun lavoro finito, per ora.");
        assert_eq!(pannello.get_elenco_stato().frase, "Lo storico non si può leggere, per ora.");
        // Tolto l'ostacolo, riesce.
        std::fs::remove_dir_all(d.path().join(FILE_STORICO)).unwrap();
        assert!(p.storico_cancella());
        assert_eq!(pannello.get_elenco_stato().frase, "Nessun lavoro finito, per ora.");
    }

    /// SG3: una scrittura accodata prima della cancellazione non ricrea il file; «Cancella» toglie
    /// anche il temporaneo e butta i lavori in corso.
    #[test]
    fn scrittura_accodata_prima_della_cancellazione_scartata() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        let t0 = Instant::now();
        un_lavoro(&p, "s0", "prima", t0);
        let file = d.path().join(FILE_STORICO);
        assert!(file.exists());
        // Una scrittura in fila, ferma sul lucchetto preso qui; poi la cancellazione, con la fila.
        let mut lavori = Lavori::default();
        lavori.inizia("s9", "accodata", t0);
        let l = lavori.finisci("s9", Esito::Fatto, "p", t0, chrono::Local::now().fixed_offset()).unwrap();
        let fila = STORICO_IN_SCRITTURA.lock().unwrap();
        let accodata = scrivi_lavoro(d.path(), l).expect("il thread nasce");
        assert!(cancella_in_fila(&fila, d.path()));
        drop(fila);
        accodata.join().unwrap();
        assert!(!file.exists(), "la scrittura di prima non ricrea il file");
        // Il temporaneo se ne va; il lavoro in corso pure: il suo Stop non scrive.
        std::fs::write(file_temporaneo(&file), b"{}").unwrap();
        manda(&p, ev("s1", TipoEvento::UserPromptSubmit), richiesta("in corso"), t0);
        assert!(p.storico_cancella());
        assert!(!file_temporaneo(&file).exists());
        manda(&p, ev("s1", TipoEvento::Stop), DatiEvento::default(), t0);
        p.aspetta_scritture();
        assert!(!file.exists(), "il lavoro in corso è stato buttato");
        // Dopo la cancellazione le scritture nuove tornano a scrivere.
        un_lavoro(&p, "s2", "dopo", t0);
        assert_eq!(letto(d.path()).lavori.len(), 1);
    }

    /// §1.6: con la vista Storico aperta, un permesso nuovo la chiude e la pagina torna alle
    /// sessioni, sulla riga del permesso; un evento che non porta permessi la lascia aperta.
    #[test]
    fn permesso_nuovo_chiude_lo_storico() {
        let d = tempfile::tempdir().unwrap();
        let (_s, p, _pl, _c, _a) = con_storico(d.path());
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        un_lavoro(&p, "s1", "uno", Instant::now());
        let pannello = pannello_agenti(&p);
        p.storico_apri();
        manda(&p, ev("s9", TipoEvento::PreToolUse), DatiEvento::default(), Instant::now());
        assert!(p.storico_aperto(), "un evento senza permesso non la chiude");
        let _rx = p.permesso_di_prova(1, "s2", 10);
        assert!(!p.storico_aperto(), "il permesso passa");
        assert_eq!(pannello.get_agenti_modo(), "sessioni");
        let scelta = righe(&pannello).get(pannello.get_elenco_fuoco() as usize).map(|r| r.voce.to_string());
        assert!(scelta.is_some_and(|v| !v.is_empty()), "la riga del permesso scelta");
    }
}
