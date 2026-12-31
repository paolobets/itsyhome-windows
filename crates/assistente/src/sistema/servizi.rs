//! I servizi di sistema al lavoro sulla pillola, sul thread dell'interfaccia.
//!
//! Timer:
//! - uno solo fisso, ogni 5 s: schermo intero (con l'isteresi), pillola rimessa sopra e al suo
//!   posto (cambi di area di lavoro o di risoluzione senza eventi di finestra), inattività e, solo
//!   su Windows, l'elenco dei monitor nel menu (sottomenu «Schermo»: si ricostruisce solo se cambia);
//!   «Non disturbare» di Windows non passa da qui: lo segue il thread `non-disturbare` (F4,
//!   `non_disturbare::OsservaNonDisturbare`), che consegna solo i cambi;
//! - una sveglia singola quando un cambio di schermo intero aspetta conferma (3 s / 1,5 s);
//! - il sondaggio del mouse ogni 100 ms SOLO mentre la pillola è ritirata e visibile (la linea
//!   lascia passare i clic, quindi non riceve eventi del mouse).

#[cfg(windows)]
use super::menu::{comando, schermi_del_menu, voci_pannello, Comando, MenuIsola, Voce};
#[cfg(windows)]
use super::non_disturbare::OsservaNonDisturbare;
use super::non_disturbare::NonDisturbare;
use super::ritirata::{self, Ritirata, SONDAGGIO_MOUSE};
use super::scorciatoie::{self, Scorciatoia, Scorciatoie};
#[cfg(windows)]
use super::tray::{self, Tray};
use super::{inattivita, passi, pillola_visibile, schermo_intero, IsteresiSchermoIntero, Visibilita};
use crate::attenzione::Livello;
#[cfg(windows)]
use super::primo_piano::{self, GanciPrimoPiano};
#[cfg(windows)]
use crate::finestre::InfoMonitor;
use crate::finestre::{self, RettangoloFisico};
use crate::pannello::Apertura;
use crate::ponte::Ponte;
use crate::{pillola, Movimento, Pillola};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Ogni quanto il controllo di schermo intero, primo piano, posizione e inattività.
pub const PERIODO_CONTROLLO: Duration = Duration::from_secs(5);

pub struct Servizi {
    pillola: slint::Weak<Pillola>,
    apertura: Rc<Apertura>,
    ponte: Rc<Ponte>,
    isteresi: RefCell<IsteresiSchermoIntero>,
    ritirata: RefCell<Ritirata>,
    /// Come si vede adesso la pillola.
    mostrata: Cell<Visibilita>,
    /// C'era un bloccante in attesa all'ultima `applica`: quando arriva o sparisce, la
    /// visibilità si ricalcola subito (a schermo intero passa solo lui, D1).
    bloccante: Cell<bool>,
    /// «Non disturbare»: interruttore del menu (fino all'uscita, D2), schermo intero, Windows e
    /// Focus (G2.4).
    non_disturbare: Cell<NonDisturbare>,
    /// Il thread che segue «Non disturbare» di Windows (nasce al primo giro, muore in `spegni`).
    #[cfg(windows)]
    osserva_nd: RefCell<Option<OsservaNonDisturbare>>,
    controllo: slint::Timer,
    conferma: slint::Timer,
    mouse: slint::Timer,
    /// Zona sensibile della linea (pixel fisici), presa entrando nella ritirata e a ogni controllo.
    zona: Cell<Option<RettangoloFisico>>,
    /// Il menu dell'isola: quello nativo dell'icona nella barra e, per il «⋯» del pannello (che è
    /// Slint), l'elenco dei monitor da cui nascono le sue voci.
    #[cfg(windows)]
    menu: RefCell<Option<MenuIsola>>,
    /// L'icona nella barra, solo se l'utente l'ha accesa.
    #[cfg(windows)]
    tray: RefCell<Option<Tray>>,
    scorciatoie: RefCell<Option<Scorciatoie>>,
    /// Il gancio sul primo piano (nasce al primo giro, muore in `spegni`).
    #[cfg(windows)]
    gancio: RefCell<Option<GanciPrimoPiano>>,
}

thread_local! {
    static SERVIZI: RefCell<Option<Rc<Servizi>>> = const { RefCell::new(None) };
}

/// Il movimento ridotto chiesto dal sistema adesso (vedi `sistema::movimento`).
pub fn movimento_ridotto() -> bool {
    super::movimento::ridotto()
}

fn servizi() -> Option<Rc<Servizi>> {
    SERVIZI.with(|s| s.borrow().clone())
}

/// Avvia i servizi (dopo pillola, ponte e pannello). Menu, icona nella barra (se accesa) e
/// scorciatoie nascono al primo giro del ciclo eventi.
pub fn avvia(pillola: &Pillola, apertura: Rc<Apertura>, ponte: Rc<Ponte>) {
    // Il monitor preferito (anche fuori da Windows, dove non si sceglie ma la preferenza vale),
    // prima che qualunque finestra si posizioni.
    finestre::imposta_schermo_preferito(ponte.casa().config().schermo);
    let s = Rc::new(Servizi {
        pillola: pillola.as_weak(),
        apertura,
        ponte,
        isteresi: RefCell::new(IsteresiSchermoIntero::default()),
        ritirata: RefCell::new(Ritirata::default()),
        mostrata: Cell::new(Visibilita::Pillola),
        bloccante: Cell::new(false),
        non_disturbare: Cell::new(NonDisturbare::default()),
        #[cfg(windows)]
        osserva_nd: RefCell::new(None),
        controllo: slint::Timer::default(),
        conferma: slint::Timer::default(),
        mouse: slint::Timer::default(),
        zona: Cell::new(None),
        #[cfg(windows)]
        menu: RefCell::new(None),
        #[cfg(windows)]
        tray: RefCell::new(None),
        scorciatoie: RefCell::new(None),
        #[cfg(windows)]
        gancio: RefCell::new(None),
    });
    SERVIZI.with(|x| *x.borrow_mut() = Some(s.clone()));

    s.controllo.start(slint::TimerMode::Repeated, PERIODO_CONTROLLO, || {
        if let Some(s) = servizi() {
            s.controlla();
        }
    });
    slint::Timer::single_shot(Duration::ZERO, || {
        let Some(s) = servizi() else { return };
        #[cfg(windows)]
        match MenuIsola::crea(al_comando, s.ritirata.borrow().attiva(), s.non_disturbare.get().manuale()) {
            Ok(m) => *s.menu.borrow_mut() = Some(m),
            Err(e) => eprintln!("menu dell'isola non creato: {e}"),
        }
        mostra_icona(s.ponte.casa().config().mostra_icona_barra);
        // Lo schermo intero si coglie appena cambia la finestra in primo piano, non al giro dei 5 s.
        #[cfg(windows)]
        {
            *s.gancio.borrow_mut() = primo_piano::ascolta(primo_piano_cambiato, titolo_cambiato);
            *s.osserva_nd.borrow_mut() = Some(OsservaNonDisturbare::avvia(non_disturbare_di_windows));
            // G3.3 (N3 della revisione di G3.2): col gancio nuovo il guardiano ridice se segue i
            // titoli (detto prima, senza gancio, non è valso nulla) e guarda la finestra davanti.
            s.ponte.guardiano_risegui();
        }
        let (gestore, non_attive) = scorciatoie::registra(al_tasto);
        *s.scorciatoie.borrow_mut() = gestore;
        // Il giro di benvenuto ne dice lo stato. Fuori da Windows non si registrano.
        #[cfg(windows)]
        s.ponte.benvenuto_scorciatoie(non_attive.clone());
        for (sc, occupata) in non_attive {
            s.ponte.metti_voce(scorciatoie::voce_non_attiva(sc, occupata, Instant::now()), false);
        }
        s.controlla();
    });
}

/// A fine programma: via icona (sparisce subito, non al passaggio del mouse), menu e scorciatoie.
pub fn spegni() {
    if let Some(s) = SERVIZI.with(|x| x.borrow_mut().take()) {
        s.controllo.stop();
        s.conferma.stop();
        s.mouse.stop();
        #[cfg(windows)]
        {
            // Il gancio si toglie sul thread che lo ha messo (questo): `Drop` chiama UnhookWinEvent.
            s.gancio.borrow_mut().take();
            s.osserva_nd.borrow_mut().take();
            s.tray.borrow_mut().take();
            s.menu.borrow_mut().take();
        }
        s.scorciatoie.borrow_mut().take();
    }
}

/// L'icona nella barra accesa o spenta, subito (Impostazioni › Sistema e avvio). Fuori da
/// Windows non c'è.
pub fn mostra_icona(si: bool) {
    #[cfg(windows)]
    {
        let Some(s) = servizi() else { return };
        if si == s.tray.borrow().is_some() {
            return;
        }
        if !si {
            s.tray.borrow_mut().take();
            return;
        }
        let creata = match s.menu.borrow().as_ref() {
            Some(m) => tray::crea(m, apri),
            None => Err("menu dell'isola mancante".into()),
        };
        match creata {
            Ok(t) => *s.tray.borrow_mut() = Some(t),
            Err(e) => eprintln!("icona nella barra non creata: {e}"),
        }
    }
    #[cfg(not(windows))]
    let _ = si;
}

/// «⋯» in alto a destra del pannello (RC-58, Task 8): le voci del menu dell'isola senza «Apri»,
/// che il pannello disegna da sé (Slint, dentro la sua finestra: il pannello resta in primo piano
/// e non perde il fuoco). Sono le stesse del menu della tray (`voci_pannello`), lette a ogni
/// apertura del menu: la ritirata dice «Ritira» o «Mostra» secondo lo stato, i monitor sono
/// quelli di adesso (cambiati dall'ultimo giro da 5 s: il menu si rifà un attimo prima). Senza il
/// menu nativo (`MenuIsola::crea` fallito) le voci si calcolano qui dagli stessi monitor: il menu
/// del pannello è Slint e non ne dipende.
#[cfg(windows)]
pub fn voci_del_menu(finestra: &slint::Window) -> Vec<Voce> {
    let Some(s) = servizi() else { return Vec::new() };
    let monitor = finestre::elenco_monitor(finestra);
    let ritirata = s.ritirata.borrow().attiva();
    let non_disturbare = s.non_disturbare.get().manuale();
    if s.menu.borrow().is_none() {
        let schermi = monitor.map(|m| schermi_del_menu(&m, finestre::monitor_in_uso(&m))).unwrap_or_default();
        return voci_pannello(ritirata, &schermi, non_disturbare);
    }
    s.schermi_nel_menu(monitor);
    let menu = s.menu.borrow();
    menu.as_ref().map(|m| m.voci_pannello(ritirata, non_disturbare)).unwrap_or_default()
}

/// Una voce del menu del pannello scelta (`id`: quello che Slint ha ricevuto da `voci_del_menu`).
/// Si esegue al giro dopo, fuori dal callback del pannello: Impostazioni, Informazioni, la
/// ritirata ed Esci lo chiudono.
#[cfg(windows)]
pub fn comando_dal_pannello(id: &str) {
    let Some(c) = comando(id) else { return };
    slint::Timer::single_shot(Duration::ZERO, move || al_comando_dal_pannello(c));
}

/// Una voce del menu del pannello. La ritirata vale per la pillola: il pannello si chiude e la
/// pillola si ritira (o torna) subito, non alla chiusura come da icona o tasti. Le altre voci
/// fanno quello che fanno dal menu dell'icona nella barra.
#[cfg(windows)]
fn al_comando_dal_pannello(c: Comando) {
    match c {
        Comando::Ritirata => {
            let Some(s) = servizi() else { return };
            s.ritirata.borrow_mut().commuta();
            // La chiusura passa da `pannello_chiuso`, che applica la ritirata appena commutata.
            s.apertura.chiudi();
        }
        c => al_comando(c),
    }
}

/// Fuori da Windows non c'è né menu né icona nella barra: nessuno chiama questa funzione.
#[cfg(windows)]
fn al_comando(c: Comando) {
    match c {
        Comando::Apri => apri(),
        Comando::Impostazioni => {
            if let Some(s) = servizi() {
                let _ = s.ponte.chiedi_impostazioni();
            }
        }
        Comando::Informazioni => {
            use crate::finestra_impostazioni::{apri_alla_sezione, SEZIONE_INFORMAZIONI};
            apri_alla_sezione(SEZIONE_INFORMAZIONI, || servizi().is_some_and(|s| s.ponte.chiedi_impostazioni()));
        }
        Comando::Benvenuto => {
            if let Some(s) = servizi() {
                s.ponte.benvenuto_apri();
            }
        }
        Comando::Ritirata => commuta_ritirata(),
        Comando::Schermo(i) => scegli_schermo(i),
        Comando::NonDisturbare => commuta_non_disturbare(),
        Comando::Esci => {
            let _ = slint::quit_event_loop();
        }
    }
}

/// «Non disturbare» di Windows letto dal thread `non-disturbare` (chiamata da lì): passa al ciclo
/// eventi e da lì al ponte. `None` (non si sa) vale spento.
#[cfg(windows)]
fn non_disturbare_di_windows(letto: Option<bool>) {
    let _ = slint::invoke_from_event_loop(move || {
        let Some(s) = servizi() else { return };
        let mut nd = s.non_disturbare.get();
        nd.da_lettura_windows(letto);
        s.non_disturbare.set(nd);
        s.ponte.non_disturbare_solo_focus(nd.solo_focus());
        s.ponte.non_disturbare_manuale(nd.manuale());
        s.ponte.non_disturbare(nd.attivo());
    });
}

/// «Non disturbare» del menu (vassoio o «⋯»): inverte l'interruttore manuale, che vale fino
/// all'uscita (non si salva, D2). La spunta del menu nativo segue; quella del «⋯» si rilegge a
/// ogni apertura (`voci_del_menu`). Il pannello, se aperto, resta aperto.
#[cfg(windows)]
fn commuta_non_disturbare() {
    let Some(s) = servizi() else { return };
    let mut nd = s.non_disturbare.get();
    nd.imposta_manuale(!nd.manuale());
    s.non_disturbare.set(nd);
    if let Some(m) = s.menu.borrow().as_ref() {
        m.non_disturbare(nd.manuale());
    }
    s.ponte.non_disturbare_solo_focus(nd.solo_focus());
    s.ponte.non_disturbare_manuale(nd.manuale());
    s.ponte.non_disturbare(nd.attivo());
}

/// G2.4, D5: la fonte del Focus del Non disturbare interno di isola (mai quello di Windows),
/// accesa da una modalità con «Solo Claude ti disturba» e spenta da ogni sua uscita; le altre fonti
/// restano come sono. Stesso percorso dell'interruttore del menu. Senza servizi nulla.
pub fn focus_non_disturbare(acceso: bool) {
    let Some(s) = servizi() else { return };
    let mut nd = s.non_disturbare.get();
    nd.da_focus(acceso);
    s.non_disturbare.set(nd);
    s.ponte.non_disturbare_solo_focus(nd.solo_focus());
    s.ponte.non_disturbare_manuale(nd.manuale());
    s.ponte.non_disturbare(nd.attivo());
}

/// G2.4, D5: la ritirata del Gioco, per lo stesso percorso del menu da icona o tasti (linea in
/// alto; a pannello aperto vale da quando si chiude). Un bloccante, il mouse sulla linea o
/// «Mostra» la tolgono come la manuale (`Ritirata`). Senza servizi nulla.
pub fn focus_ritirata(acceso: bool) {
    let Some(s) = servizi() else { return };
    let cambiata = {
        let mut r = s.ritirata.borrow_mut();
        let prima = r.attiva();
        r.per_focus(acceso);
        prima != r.attiva()
    };
    if cambiata {
        s.applica();
    }
}

/// «Schermo» del menu: pillola e pannello (se aperto) vanno sul monitor `i` dell'elenco mostrato nel
/// menu. La scelta si salva (il nome del monitor non va nei log) e vale anche quando il monitor
/// manca: allora la pillola sta sul principale e torna appena il monitor ricompare (controllo da
/// 5 s). Un indice che non esiste più (monitor tolto fra la costruzione del menu e la scelta) non
/// fa nulla.
#[cfg(windows)]
fn scegli_schermo(i: usize) {
    let Some(s) = servizi() else { return };
    let Some(monitor) = s.monitor() else { return };
    let Some(scelto) = monitor.get(i) else { return };
    // Un menu costruito per un altro elenco (monitor aggiunto, tolto o spostato dall'ultimo giro):
    // `i` potrebbe indicare un altro schermo. Si rifà il menu e non si muove nulla.
    let schermi = schermi_del_menu(&monitor, finestre::monitor_in_uso(&monitor));
    if !s.menu.borrow().as_ref().is_some_and(|m| m.stesso_elenco(&schermi)) {
        s.schermi_nel_menu(Some(monitor));
        return;
    }
    // Il principale si salva come «nessuna scelta» (segue il principale di Windows); un nome
    // illeggibile (vuoto) non si può ritrovare e vale lo stesso.
    let nome = (!scelto.principale && !scelto.nome.is_empty()).then(|| scelto.nome.clone());
    s.ponte.casa().aggiorna_config(|c| c.schermo = nome.clone());
    finestre::imposta_schermo_preferito(nome);
    if let Some(p) = s.pillola.upgrade() {
        pillola::al_cambio_schermo(&p);
        s.zona.set(zona_della_linea(&p));
    }
    s.apertura.riposiziona();
    // Lo schermo intero conta sul monitor di adesso della pillola.
    s.controlla_schermo_intero();
    s.schermi_nel_menu(Some(monitor));
}

/// È cambiata la finestra in primo piano (gancio `EVENT_SYSTEM_FOREGROUND`): lo schermo intero si
/// ricontrolla subito. L'isteresi (3 s / 1,5 s) resta quella di sempre; il controllo da 5 s resta
/// per F11 in un browser, che non cambia la finestra in primo piano. G3.3 (C14): a guardiano
/// acceso, la finestra nuova va al guardiano del ponte, che la legge al giro dopo del ciclo eventi
/// (`guardiano_dal_gancio`: mai dentro la callback di sistema, N2).
#[cfg(windows)]
fn primo_piano_cambiato() {
    if let Some(s) = servizi() {
        s.controlla_schermo_intero();
        s.ponte.guardiano_dal_gancio(false);
    }
}

/// D15: è cambiato il titolo della finestra davanti (solo mentre il guardiano segue i titoli). Lo
/// schermo intero non c'entra; il guardiano raccoglie la raffica (N1).
#[cfg(windows)]
fn titolo_cambiato() {
    if let Some(s) = servizi() {
        s.ponte.guardiano_dal_gancio(true);
    }
}

fn al_tasto(sc: Scorciatoia) {
    match sc {
        Scorciatoia::Apri => apri(),
        Scorciatoia::Ritirata => commuta_ritirata(),
    }
}

/// Scorciatoia «apri», «Apri» del menu, clic sull'icona, seconda istanza: la pillola esce dalla ritirata, torna
/// visibile e sopra (salvataggio), e il pannello si apre (o, se aperto, torna davanti).
pub fn apri() {
    let Some(s) = servizi() else { return };
    s.ritirata.borrow_mut().esci();
    s.applica();
    if let Some(p) = s.pillola.upgrade() {
        finestre::metti_sopra(p.window());
    }
    s.apertura.apri();
}

/// «Ritira l'isola» / «Mostra l'isola» del menu, Ctrl+Alt+Maiusc+I.
pub fn commuta_ritirata() {
    let Some(s) = servizi() else { return };
    // Da icona o tasti il pannello resta com'è e la ritirata vale da quando si chiude (dal «⋯»
    // del pannello invece si chiude subito: `al_comando_dal_pannello`).
    s.ritirata.borrow_mut().commuta();
    s.applica();
}

/// Una voce nuova in attesa (dal ponte): un bloccante fa uscire dalla ritirata.
pub fn voce_arrivata(livello: Livello) {
    let Some(s) = servizi() else { return };
    let prima = s.ritirata.borrow().attiva();
    s.ritirata.borrow_mut().arriva(livello);
    if prima && !s.ritirata.borrow().attiva() {
        s.applica();
    }
}

/// Le voci in attesa (o gli avanzamenti) sono cambiate: un bloccante arrivato o deciso rifà la
/// visibilità (a schermo intero la pillola ricompare per lui e risparisce dopo, D1), e la linea
/// prende il colore del livello più urgente.
pub fn colora_linea() {
    let Some(s) = servizi() else { return };
    if s.ponte.bloccante_in_attesa() != s.bloccante.get() {
        s.applica();
    }
    if s.mostrata.get() == Visibilita::Linea {
        if let Some(p) = s.pillola.upgrade() {
            pillola::colora_linea(&p, s.ponte.riempimento_linea());
        }
    }
}

/// Il pannello si è aperto (e la pillola nascosta).
pub fn pannello_aperto() {
    if let Some(s) = servizi() {
        s.applica();
    }
}

/// Il pannello si sta chiudendo: pillola, linea o niente (schermo intero). Senza servizi (mai,
/// salvo errori di avvio) la pillola torna e basta.
pub fn pannello_chiuso(p: &Pillola, ponte: &Ponte) {
    match servizi() {
        Some(s) => s.applica(),
        None => {
            p.set_attiva(true);
            ponte.ridisegna_pillola();
            let _ = p.show();
        }
    }
}

impl Servizi {
    /// I monitor collegati: li dà la finestra della pillola o, se è nascosta (pannello aperto) e
    /// non li sa, quella del pannello. `None` se non si sa.
    #[cfg(windows)]
    fn monitor(&self) -> Option<Vec<InfoMonitor>> {
        let dalla_pillola = self.pillola.upgrade().and_then(|p| finestre::elenco_monitor(p.window()));
        dalla_pillola.or_else(|| self.apertura.con_finestra(finestre::elenco_monitor).flatten())
    }

    /// Il sottomenu «Schermo» dei due menu, rifatto solo se cambiano i monitor o la spunta (con
    /// `muda` il menu dell'icona nella barra non ha un evento «prima dell'apertura»: si tiene
    /// aggiornato qui, al giro dei 5 s e dopo una scelta). `monitor`: l'elenco di adesso, `None` =
    /// non si sa (non si tocca nulla).
    #[cfg(windows)]
    fn schermi_nel_menu(&self, monitor: Option<Vec<InfoMonitor>>) {
        let Some(monitor) = monitor else { return };
        let schermi = schermi_del_menu(&monitor, finestre::monitor_in_uso(&monitor));
        let ritirata = self.ritirata.borrow().attiva();
        let non_disturbare = self.non_disturbare.get().manuale();
        let esito = match self.menu.borrow_mut().as_mut() {
            Some(m) => m.schermi(schermi, ritirata, non_disturbare),
            None => return,
        };
        match esito {
            // Il menu è nuovo: l'icona nella barra, se c'è, prende quello.
            Ok(true) => {
                if let (Some(t), Some(m)) = (self.tray.borrow().as_ref(), self.menu.borrow().as_ref()) {
                    t.menu(m);
                }
            }
            Ok(false) => {}
            Err(e) => eprintln!("menu dell'isola non aggiornato: {e}"),
        }
    }

    /// Il giro dei 5 s.
    fn controlla(&self) {
        #[cfg(windows)]
        self.schermi_nel_menu(self.monitor());
        self.controlla_schermo_intero();
        if let Some(p) = self.pillola.upgrade() {
            // «Effetti di animazione» cambiato mentre l'app gira: lo prendono qui la pillola e,
            // se aperti, il pannello e le Impostazioni (che lo leggono anche quando nascono).
            let ridotto = movimento_ridotto();
            if p.global::<Movimento>().get_ridotto() != ridotto {
                p.global::<Movimento>().set_ridotto(ridotto);
            }
            self.apertura.movimento(ridotto);
            crate::finestra_impostazioni::movimento(ridotto);
            if self.mostrata.get() != Visibilita::Nascosta {
                finestre::metti_sopra(p.window());
                pillola::al_cambio_schermo(&p);
                self.zona.set(zona_della_linea(&p));
            }
        }
        // Il pannello aperto segue il monitor scelto come la pillola (scollegato o ricollegato a
        // pannello aperto): `sposta` e `scrivi_scala` agiscono solo se qualcosa cambia, e a pannello
        // chiuso non c'e' nulla da fare.
        #[cfg(windows)]
        self.apertura.riposiziona();
        if let Some(d) = inattivita::durata() {
            self.ponte.inattivo(d);
        }
        // D27: la fine del Focus anche se la sveglia singola non è scattata (risveglio dalla
        // sospensione); senza corsa non fa nulla.
        self.ponte.focus_controlla_fine();
        // Le letture da Google (H3, D11): senza un account collegato è un solo confronto.
        #[cfg(windows)]
        self.ponte.google_controlla(inattivita::durata());
        // Il controllo degli aggiornamenti (H4, D7): quasi sempre due confronti.
        #[cfg(windows)]
        self.ponte.aggiornamento_giro();
        // L'agente disco (I2): spento, o senza niente da fare, sono pochi confronti.
        #[cfg(windows)]
        {
            let schermo_intero = self.isteresi.borrow().nascosta();
            self.ponte.disco_giro(inattivita::durata(), Some(schermo_intero));
        }
    }

    fn controlla_schermo_intero(&self) {
        let Some(p) = self.pillola.upgrade() else { return };
        let attivo = schermo_intero::attivo(finestre::monitor_di(p.window()));
        let tra = self.isteresi.borrow_mut().osserva(attivo, Instant::now());
        match tra {
            Some(t) => self.conferma.start(slint::TimerMode::SingleShot, t, || {
                if let Some(s) = servizi() {
                    s.controlla_schermo_intero();
                }
            }),
            None => self.conferma.stop(),
        }
        self.applica();
    }

    /// Porta la pillola allo stato deciso da `pillola_visibile`. Il pannello aperto non si
    /// tocca: la pillola, allora, l'ha già nascosta `Apertura`. Lo schermo intero confermato
    /// dall'isteresi accende anche «Non disturbare», che passa al ponte.
    fn applica(&self) {
        let Some(p) = self.pillola.upgrade() else { return };
        let aperto = self.apertura.aperto();
        let schermo_intero = self.isteresi.borrow().nascosta();
        let bloccante = self.ponte.bloccante_in_attesa();
        self.bloccante.set(bloccante);
        let mut nd = self.non_disturbare.get();
        nd.da_schermo_intero(schermo_intero);
        self.non_disturbare.set(nd);
        self.ponte.non_disturbare_solo_focus(nd.solo_focus());
        self.ponte.non_disturbare_manuale(nd.manuale());
        self.ponte.non_disturbare(nd.attivo());
        let nuova = pillola_visibile(schermo_intero, aperto, self.ritirata.borrow().attiva(), bloccante);
        let prima = self.mostrata.replace(nuova);
        #[cfg(windows)]
        if let Some(m) = self.menu.borrow().as_ref() {
            m.ritirata(self.ritirata.borrow().attiva());
        }
        // I lati della pillola campionano solo mentre la pillola si vede.
        self.ponte.pillola_visibile(nuova == Visibilita::Pillola);
        let passi = passi(prima, nuova, aperto);
        if passi.ferma_sondaggio {
            self.mouse.stop();
        }
        match passi.linea {
            Some(true) => pillola::mostra_linea(&p, self.ponte.riempimento_linea()),
            Some(false) => pillola::togli_linea(&p),
            None => {}
        }
        if let Some(a) = passi.attiva {
            p.set_attiva(a);
        }
        if passi.ridisegna {
            self.ponte.ridisegna_pillola();
        }
        if passi.nascondi {
            let _ = p.hide();
        }
        if passi.mostra {
            let _ = p.show();
            // Scelto un altro schermo a pillola nascosta (pannello aperto dal «⋯»): al ritorno
            // la pillola va dove si è scelto, senza aspettare il giro dei 5 s.
            pillola::al_cambio_schermo(&p);
        }
        if passi.sopra {
            finestre::metti_sopra(p.window());
        }
        if passi.avvia_sondaggio {
            self.zona.set(zona_della_linea(&p));
            self.ritirata.borrow_mut().mouse(false, Instant::now());
            self.mouse.start(slint::TimerMode::Repeated, SONDAGGIO_MOUSE, || {
                if let Some(s) = servizi() {
                    s.sonda_mouse();
                }
            });
        }
    }

    /// Ritirata: il mouse sta sulla linea da 450 ms? Allora la pillola torna.
    fn sonda_mouse(&self) {
        let sopra = match (self.zona.get(), finestre::cursore()) {
            (Some(z), Some(c)) => ritirata::dentro(z, c),
            _ => false,
        };
        if self.ritirata.borrow_mut().mouse(sopra, Instant::now()) {
            self.applica();
        }
    }
}

fn zona_della_linea(p: &Pillola) -> Option<RettangoloFisico> {
    finestre::schermo_di(p.window()).map(|(area, scala)| ritirata::zona_linea(area, scala))
}
