//! Il guardiano nel ponte (G3, Task 3; spec Focus §8): la finestra davanti arriva dal gancio dei
//! servizi, il guardiano puro (`moduli::guardiano`) decide, e il ponte apre il velo, riduce a icona
//! («Torna indietro»), lascia stare («Apri comunque») e conta le fermate del giorno.
//!
//! **Due veli diversi** (C29). Nel ponte `velo_dal` e `dal_velo_inerte` sono il velo della
//! ricerca di F5 (il pannello inerte sotto la ricerca). Qui «velo» è la pausa gentile del
//! guardiano, a schermo intero, dietro il tratto `MostraVelo` (finto nei test, `VeloVero` di
//! `sistema::velo` in produzione). Per non confonderli i metodi del ponte si chiamano tutti
//! `guardiano_*`.
//!
//! Effetti fuori dai prestiti (come D26): la decisione si prende dentro il prestito del guardiano,
//! che si lascia prima di chiamare il velo, la riduzione, la configurazione o la pagina. Dal gancio
//! (N1, N2 della revisione di G3.2) si passa solo da un timer: i titoli a raffica si raccolgono in
//! una lettura ogni `RITARDO_TITOLI`, e la callback di sistema non tocca mai i `RefCell` del ponte.
//!
//! Titolo ed eseguibile della finestra restano in memoria (T10): su disco vanno solo i conteggi del
//! giorno (`ConfigFocus.oggi`).

use super::Ponte;
use crate::attenzione::{livello_massimo, Livello};
use crate::moduli::guardiano::{
    conta, parole, parole_da_salvare, permesso_nei_limiti, respiro_nei_limiti, Conteggio, Decisione, Finestra, Guardiano,
    CARATTERI_MAX, NON_RICHIEDERE, PAROLA_MIN, PAROLE_MAX, PERMESSI_MIN, RESPIRI, SITI,
};
use crate::sistema::primo_piano::{FinestraDavanti, RiduciFinestra};
use crate::{FinestraImpostazioni, SitoUi};
use casa_core::config::ConfigGuardiano;
use slint::{ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Chi mostra il velo del guardiano (vincolo a: nei test è un finto; il vero è
/// `sistema::velo::VeloVero`, collegato da `main.rs` con `guardiano_usa_velo`).
pub trait MostraVelo {
    /// Apre il velo per la voce `nome` (dalla lista, mai il titolo grezzo: T5) sul monitor di
    /// `finestra`; «Apri comunque» si abilita dopo `respiro` e vale per `permesso` (C21).
    /// `false`: il velo non è nato (fondo o card non creati); allora non c'è fermata da contare.
    fn apri(&self, nome: &str, finestra: &Finestra, respiro: Duration, permesso: Duration) -> bool;
    /// Il respiro è finito: «Apri comunque» si abilita.
    fn respiro_finito(&self);
    /// Chiude il velo; `contento` = gli occhi ^ ^ di «Torna indietro».
    fn chiudi(&self, contento: bool);
}

/// N1: i cambi di titolo si raccolgono così (un titolo animato non legge la finestra a ogni passo).
pub const RITARDO_TITOLI: Duration = Duration::from_millis(250);

/// La sveglia suona appena dopo la scadenza, mai un attimo prima (come `MARGINE_SVEGLIA`).
const MARGINE: Duration = Duration::from_millis(20);

/// Lo stato del guardiano nel ponte.
pub(crate) struct StatoGuardiano {
    guardiano: RefCell<Guardiano>,
    davanti: RefCell<Rc<dyn FinestraDavanti>>,
    riduci: RefCell<Rc<dyn RiduciFinestra>>,
    /// Il velo, collegato da `main.rs` (`guardiano_usa_velo`). Finché manca (e in ogni test che non
    /// mette il finto) il guardiano non ferma nulla e non conta fermate invisibili (D2 di G3.3).
    velo: RefCell<Option<Rc<dyn MostraVelo>>>,
    /// La sveglia singola: fine del respiro, poi `VELO_MASSIMO`; a velo chiuso, il ricontrollo
    /// dopo «Torna indietro».
    sveglia: slint::Timer,
    /// La lettura dal gancio (N1): `RITARDO_TITOLI` per un titolo, subito per il primo piano.
    dal_gancio: slint::Timer,
    /// «Apri comunque» è già stato abilitato sul velo aperto.
    respiro_detto: Cell<bool>,
    /// M1 della revisione finale: dopo «Torna indietro» il velo vero può avere ancora a schermo il
    /// congedo (occhi contenti), anche se il guardiano puro non ha più un velo aperto. Una chiusura
    /// senza scelta lo toglie (`chiudi(false)` è idempotente: se il congedo è già finito non fa nulla).
    congedo: Cell<bool>,
    /// L'ultimo `segui_titoli` detto (`None`: ancora nessuno).
    segue: Cell<Option<bool>>,
    /// C'era un permesso bloccante all'ultimo cambio delle voci.
    bloccante: Cell<bool>,
    /// D1: la finestra ridotta da «Torna indietro» e fino a quando non riapre il velo.
    ridotta: Cell<Option<(isize, Instant)>>,
    /// I siti di Impostazioni › Focus (G3.5): il modello sopravvive alla finestra e si riscrive
    /// solo nelle righe cambiate (il fuoco sull'interruttore appena commutato resta).
    siti_ui: Rc<VecModel<SitoUi>>,
    /// L'ultimo testo di «Parole tue» superava i 300 caratteri (salvato più corto): la nota resta.
    parole_tagliate: Cell<bool>,
}

impl StatoGuardiano {
    /// Dalla configurazione all'avvio, col Focus acceso o spento in MODULI (D22, C16).
    pub(crate) fn nuovo(c: &ConfigGuardiano, modulo: bool) -> StatoGuardiano {
        let mut guardiano = Guardiano::da_config(c);
        guardiano.imposta_modulo(modulo);
        let (davanti, riduci) = di_serie();
        StatoGuardiano {
            guardiano: RefCell::new(guardiano),
            davanti: RefCell::new(davanti),
            riduci: RefCell::new(riduci),
            velo: RefCell::new(None),
            sveglia: slint::Timer::default(),
            dal_gancio: slint::Timer::default(),
            respiro_detto: Cell::new(false),
            congedo: Cell::new(false),
            segue: Cell::new(None),
            bloccante: Cell::new(false),
            ridotta: Cell::new(None),
            siti_ui: Rc::new(VecModel::default()),
            parole_tagliate: Cell::new(false),
        }
    }
}

/// La finestra davanti e la riduzione vere (solo Windows: fuori dai test il modulo c'è solo lì).
#[cfg(not(test))]
fn di_serie() -> (Rc<dyn FinestraDavanti>, Rc<dyn RiduciFinestra>) {
    use crate::sistema::primo_piano::{DavantiVera, RiduciVera};
    (Rc::new(DavantiVera), Rc::new(RiduciVera))
}

/// Nei test i finti inerti (vincolo a): nessun test legge il desktop vero, nemmeno quelli del
/// Focus che non mettono i finti del guardiano.
#[cfg(test)]
fn di_serie() -> (Rc<dyn FinestraDavanti>, Rc<dyn RiduciFinestra>) {
    use crate::sistema::primo_piano::finti::{DavantiFinta, RiduciFinta};
    (Rc::new(DavantiFinta::default()), Rc::new(RiduciFinta::default()))
}

/// Impostazioni › Focus: i nove siti della lista, accesi secondo `scelti` (`None` = tutti).
fn siti_ui(scelti: Option<&[String]>) -> Vec<SitoUi> {
    let accesi: Vec<&str> = crate::moduli::focus::siti_accesi(scelti).map(|s| s.id).collect();
    SITI.iter().map(|s| SitoUi { id: s.id.into(), nome: s.nome.into(), acceso: accesi.contains(&s.id) }).collect()
}

/// Il sito `id` acceso o spento nella scelta `scelti` (`None` = tutti): la scelta nuova,
/// nell'ordine della lista; con tutti accesi torna `None` (giro 1, m1: un sito che la lista
/// guadagnerà in futuro arriva acceso a tutti). Un id che non è nella lista non cambia nulla (T11).
fn con_sito(scelti: Option<&[String]>, id: &str, acceso: bool) -> Option<Vec<String>> {
    let gia: Vec<&str> = crate::moduli::focus::siti_accesi(scelti).map(|s| s.id).collect();
    if !SITI.iter().any(|s| s.id == id) {
        return scelti.map(<[String]>::to_vec);
    }
    let nuovi: Vec<String> =
        SITI.iter().filter(|s| if s.id == id { acceso } else { gia.contains(&s.id) }).map(|s| s.id.to_owned()).collect();
    (nuovi.len() < SITI.len()).then_some(nuovi)
}

/// La nota sotto «Parole tue» quando qualche parola non vale (D21; Ruling 22: «caratteri», come
/// la spec §8.1) o quando l'ultimo testo scritto è stato `tagliato` a 300 caratteri; vuota se
/// valgono tutte.
fn nota_parole(testo: &str, tagliato: bool) -> String {
    if tagliato || parole(testo).1 { format!("Valgono le prime {PAROLE_MAX} parole di almeno {PAROLA_MIN} caratteri.") } else { String::new() }
}

/// N1: fra quanto leggere la finestra dopo un evento del gancio, `None` = non riarmare. Un titolo
/// aspetta `RITARDO_TITOLI`, ma con una lettura già in attesa non la sposta (una raffica senza fine
/// la rimanderebbe all'infinito); un cambio di primo piano legge al giro dopo, anche sopra una
/// lettura in attesa. Parte pura.
fn ritardo_dal_gancio(titolo: bool, in_attesa: bool) -> Option<Duration> {
    match (titolo, in_attesa) {
        (true, true) => None,
        (true, false) => Some(RITARDO_TITOLI),
        (false, _) => Some(Duration::ZERO),
    }
}

/// La sveglia del guardiano è suonata (sul thread dell'interfaccia, dal ciclo eventi).
fn alla_sveglia() {
    if let Some(p) = super::ponte() {
        p.guardiano_sveglia_alle(Instant::now());
    }
}

impl Ponte {
    /// Dal gancio dei servizi (N1, N2): `titolo` = un cambio di titolo (letto dopo
    /// `RITARDO_TITOLI`, senza riarmare: l'ultimo titolo della raffica si legge comunque), altrimenti
    /// un cambio di primo piano (letto al prossimo giro del ciclo eventi). Solo a guardiano acceso.
    pub fn guardiano_dal_gancio(&self, titolo: bool) {
        let g = &self.guardiano;
        // Dentro la callback di sistema: solo `try_borrow`, una `Cell` e il timer (N2).
        if !g.guardiano.try_borrow().is_ok_and(|x| x.acceso()) {
            return;
        }
        let Some(tra) = ritardo_dal_gancio(titolo, g.dal_gancio.running()) else { return };
        g.dal_gancio.start(slint::TimerMode::SingleShot, tra, || {
            if let Some(p) = super::ponte() {
                p.guardiano_davanti();
            }
        });
    }

    /// La finestra davanti: se il guardiano è acceso, nessun permesso aspetta e nessun velo è
    /// aperto, la legge e, se corrisponde, apre il velo e conta una fermata.
    pub fn guardiano_davanti(&self) {
        self.guardiano_davanti_alle(Instant::now());
    }

    pub(crate) fn guardiano_davanti_alle(&self, ora: Instant) {
        let g = &self.guardiano;
        g.dal_gancio.stop();
        // Spento o col velo già aperto (T1) non si legge nemmeno il titolo.
        if !g.guardiano.try_borrow().is_ok_and(|x| x.acceso() && !x.velo_aperto()) {
            return;
        }
        // Spec §3, §8.1: mai col permesso che aspetta.
        let bloccante = match self.attese.try_borrow() {
            Ok(a) => livello_massimo(&a) == Some(Livello::Bloccante),
            Err(_) => return,
        };
        if bloccante {
            return;
        }
        // Senza velo collegato non si ferma nulla (nessuna fermata invisibile contata).
        let Some(velo) = self.guardiano_velo() else { return };
        let davanti = g.davanti.borrow().clone();
        // `None` (nessuna finestra, esclusa o illeggibile) è un caso normale: nessun log (T10).
        let Some(f) = davanti.leggi() else { return };
        // D1: la finestra appena ridotta da «Torna indietro» non riapre il velo prima del ricontrollo.
        if let Some((hwnd, fino)) = g.ridotta.get() {
            if ora >= fino {
                g.ridotta.set(None);
            } else if f.hwnd == hwnd {
                return;
            }
        }
        let aperto = match g.guardiano.try_borrow_mut() {
            Ok(mut x) => match x.davanti(f, false, ora) {
                Decisione::Apri { voce, finestra } => Some((voce, finestra, x.respiro(), x.permesso())),
                Decisione::Niente => None,
            },
            Err(_) => return,
        };
        let Some((voce, finestra, respiro, permesso)) = aperto else { return };
        g.respiro_detto.set(false);
        // Il velo nuovo lascia il congedo di prima (`VeloVero::apri` comincia con `lascia`).
        g.congedo.set(false);
        if !velo.apri(&voce.nome, &finestra, respiro, permesso) {
            // Il velo non è nato: niente fermata contata, niente sveglia. Il guardiano lo annulla
            // ma tiene la richiesta (M2 della revisione finale): la stessa voce non si riprova
            // prima di `NON_RICHIEDERE`, non a ogni cambio di titolo o di primo piano.
            if let Ok(mut x) = g.guardiano.try_borrow_mut() {
                x.annulla_apertura();
            }
            g.sveglia.stop();
            velo.chiudi(false);
            return;
        }
        self.guardiano_arma_sveglia(ora);
        self.guardiano_conta(Conteggio::Fermata);
    }

    /// «Torna indietro»: riduce a icona la finestra del velo (D23 la ricontrolla in `riduci`; un
    /// rifiuto è un caso normale), chiude il velo contento e conta. Poi ricontrolla dopo
    /// `NON_RICHIEDERE`, anche senza un evento nuovo (nota di G3.1): una finestra che la riduzione
    /// non ha tolto (UIPI) o che torna subito davanti si ferma di nuovo.
    pub fn guardiano_indietro(&self) {
        self.guardiano_indietro_alle(Instant::now());
    }

    /// «Torna indietro» all'istante `ora`. D1 (Ruling 28): la finestra ridotta si scarta fino a
    /// `ora + NON_RICHIEDERE` (Windows la riattiva subito, prima che la riduzione asincrona arrivi);
    /// dopo, la guarda il ricontrollo.
    pub(crate) fn guardiano_indietro_alle(&self, ora: Instant) {
        let g = &self.guardiano;
        let Some(f) = g.guardiano.try_borrow_mut().ok().and_then(|mut x| x.indietro()) else { return };
        g.ridotta.set(Some((f.hwnd, ora + NON_RICHIEDERE)));
        let riduci = g.riduci.borrow().clone();
        // `false` (finestra cambiata, sparita, elevata) è un caso normale: nessun errore né log.
        riduci.riduci(&f);
        if let Some(velo) = self.guardiano_velo() {
            velo.chiudi(true);
            g.congedo.set(true);
        }
        g.sveglia.start(slint::TimerMode::SingleShot, NON_RICHIEDERE + MARGINE, alla_sveglia);
        self.guardiano_conta(Conteggio::Indietro);
    }

    /// «Apri comunque»: vale solo dopo che il respiro è finito (la sveglia l'ha abilitato).
    pub fn guardiano_comunque(&self) {
        self.guardiano_comunque_alle(Instant::now());
    }

    /// «Apri comunque» all'istante `ora`: prima che la sveglia abbia abilitato il pulsante (T8) o
    /// prima della fine del respiro non fa nulla e il velo resta aperto.
    pub(crate) fn guardiano_comunque_alle(&self, ora: Instant) {
        let g = &self.guardiano;
        if !g.respiro_detto.get() {
            return;
        }
        if !g.guardiano.try_borrow_mut().is_ok_and(|mut x| x.comunque(ora)) {
            return;
        }
        g.sveglia.stop();
        if let Some(velo) = self.guardiano_velo() {
            velo.chiudi(false);
        }
        self.guardiano_conta(Conteggio::Comunque);
    }

    /// Chiude il velo senza scelta e senza contare: permesso bloccante, `VELO_MASSIMO`, Focus o
    /// guardiano spento, uscita da isola. Toglie subito anche il congedo di «Torna indietro» ancora
    /// a schermo (M1 della revisione finale: mai sopra un permesso, nemmeno per 260 ms; all'uscita
    /// il timer del congedo non scatterebbe più). Senza velo né congedo nulla.
    pub(crate) fn guardiano_chiudi_senza_scelta(&self) {
        let g = &self.guardiano;
        let chiuso = g.guardiano.try_borrow_mut().is_ok_and(|mut x| {
            let aperto = x.velo_aperto();
            x.chiudi_senza_scelta();
            aperto
        });
        let congedo = g.congedo.replace(false);
        if !chiuso && !congedo {
            return;
        }
        // Solo col velo aperto: nel congedo la sveglia è il ricontrollo di «Torna indietro», che
        // resta (col permesso che aspetta non apre nulla).
        if chiuso {
            g.sveglia.stop();
        }
        if let Some(velo) = self.guardiano_velo() {
            velo.chiudi(false);
        }
    }

    /// `main.rs` collega il velo vero (`sistema::velo::VeloVero`); i test il finto.
    pub fn guardiano_usa_velo(&self, velo: Rc<dyn MostraVelo>) {
        *self.guardiano.velo.borrow_mut() = Some(velo);
    }

    /// Il velo collegato, fuori dal prestito (chi lo chiama può far girare i messaggi).
    fn guardiano_velo(&self) -> Option<Rc<dyn MostraVelo>> {
        self.guardiano.velo.borrow().clone()
    }

    /// Una modalità con «Blocca» è partita o finita (C5, attraverso `EffettiIsola`).
    pub(crate) fn guardiano_da_focus(&self, acceso: bool) {
        self.guardiano_cambia(true, |x| x.imposta_focus(acceso));
    }

    /// Il Focus acceso o spento in MODULI (D22, C16).
    pub(crate) fn guardiano_modulo(&self, attivo: bool) {
        self.guardiano_cambia(true, |x| x.imposta_modulo(attivo));
    }

    /// C23: le Impostazioni del guardiano cambiate (Impostazioni › Focus, G3.5). Liste e durate si aggiornano
    /// sul posto: il velo aperto resta, col suo respiro, anche se il guardiano si spegne.
    pub fn guardiano_config_cambiata(&self) {
        let c = self.casa.con_config(|c| c.focus.guardiano.clone());
        self.guardiano_cambia(false, |x| x.aggiorna_da_config(&c));
        // «Blocca…» della pagina dice i siti accesi.
        self.segui_pagina_focus();
    }

    /// Impostazioni › Focus (G3.5, D21): i dati di adesso e i comandi della sezione 7. La sezione
    /// si vede solo su Windows (`con-focus`); `focus-acceso` lo scrive `scrivi_interruttori`. Ogni
    /// comando salva `ConfigGuardiano` nei limiti (T11) e lo dice al guardiano
    /// (`guardiano_config_cambiata`: liste e durate sul posto, il velo aperto resta).
    pub(crate) fn collega_focus(&self, f: &FinestraImpostazioni) {
        f.set_con_focus(cfg!(windows));
        f.set_siti(ModelRc::from(self.guardiano.siti_ui.clone()));
        self.riempi_focus(f);
        f.on_cambia_guardiano_sempre(|si| {
            if let Some(p) = super::ponte() {
                p.cambia_guardiano(|g| g.sempre = si);
            }
        });
        f.on_cambia_sito(|id, si| {
            if let Some(p) = super::ponte() {
                p.cambia_guardiano(|g| g.siti = con_sito(g.siti.as_deref(), &id, si));
            }
        });
        f.on_cambia_parole(|testo| {
            if let Some(p) = super::ponte() {
                // Oltre i 300 caratteri si salva meno di quanto scritto: la nota lo dice anche se
                // ciò che resta vale tutto. Il flag cambia solo con un testo nuovo: uscendo dal
                // campo torna il testo già accorciato (uguale a quello salvato), e la nota resta
                // (giro 1, I2).
                let da_salvare = parole_da_salvare(&testo);
                let tagliato = testo.chars().count() > CARATTERI_MAX;
                if tagliato || p.casa.con_config(|c| c.focus.guardiano.parole != da_salvare) {
                    p.guardiano.parole_tagliate.set(tagliato);
                }
                p.cambia_guardiano(|g| g.parole = da_salvare);
            }
        });
        f.on_cambia_respiro(|s| {
            let Some(p) = super::ponte() else { return };
            // Un valore che non è fra quelli ammessi non arriva dai comandi: si ignora.
            match u32::try_from(s) {
                Ok(s) if RESPIRI.contains(&s) => p.cambia_guardiano(|g| g.respiro = s),
                _ => p.riempi_focus_aperta(),
            }
        });
        f.on_cambia_permesso(|m| {
            let Some(p) = super::ponte() else { return };
            match u32::try_from(m) {
                Ok(m) if PERMESSI_MIN.contains(&m) => p.cambia_guardiano(|g| g.permesso_min = m),
                _ => p.riempi_focus_aperta(),
            }
        });
    }

    /// Cambia le scelte del guardiano con `f` dalle Impostazioni: salvate (solo se diverse), al
    /// guardiano (C23) e di nuovo nella sezione, come valgono.
    fn cambia_guardiano(&self, f: impl FnOnce(&mut ConfigGuardiano)) {
        let mut nuova = self.casa.con_config(|c| c.focus.guardiano.clone());
        f(&mut nuova);
        if self.casa.con_config(|c| c.focus.guardiano != nuova) {
            self.casa.aggiorna_config(|c| c.focus.guardiano = nuova);
            self.guardiano_config_cambiata();
        }
        self.riempi_focus_aperta();
    }

    /// La sezione Focus della finestra delle Impostazioni aperta, se c'è.
    fn riempi_focus_aperta(&self) {
        if let Some(f) = self.finestra.borrow().upgrade() {
            self.riempi_focus(&f);
        }
    }

    /// Scrive la sezione Focus dalla configurazione, coi valori come il guardiano li usa (respiro e
    /// minuti nei limiti, siti noti): solo ciò che è cambiato.
    fn riempi_focus(&self, f: &FinestraImpostazioni) {
        let g = self.casa.con_config(|c| c.focus.guardiano.clone());
        if f.get_guardiano_sempre() != g.sempre {
            f.set_guardiano_sempre(g.sempre);
        }
        super::aggiorna_modello(&self.guardiano.siti_ui, siti_ui(g.siti.as_deref()));
        if f.get_parole().as_str() != g.parole {
            f.set_parole(g.parole.as_str().into());
        }
        let nota = nota_parole(&g.parole, self.guardiano.parole_tagliate.get());
        if f.get_parole_nota().as_str() != nota {
            f.set_parole_nota(nota.into());
        }
        let respiro = respiro_nei_limiti(g.respiro) as i32;
        if f.get_respiro() != respiro {
            f.set_respiro(respiro);
        }
        let permesso = permesso_nei_limiti(g.permesso_min) as i32;
        if f.get_permesso_min() != permesso {
            f.set_permesso_min(permesso);
        }
    }

    /// Solo nei test: la finestra delle Impostazioni collegata come fa `collega_finestra` per la
    /// sezione Focus e per gli interruttori dei moduli (senza registro dell'avvio né Claude).
    #[cfg(test)]
    pub(crate) fn collega_focus_di_prova(&self, f: &crate::FinestraImpostazioni) {
        use slint::ComponentHandle;
        *self.finestra.borrow_mut() = f.as_weak();
        self.collega_focus(f);
        self.scrivi_interruttori();
    }

    /// Le voci in attesa sono cambiate: un bloccante chiude il velo; risolto l'ultimo, la finestra
    /// ancora davanti si ricontrolla (spec §8.1: «si aspetta che sia risolto»).
    pub(crate) fn guardiano_voci_cambiate(&self) {
        let bloccante = self.bloccante_in_attesa();
        let prima = self.guardiano.bloccante.replace(bloccante);
        if bloccante {
            self.guardiano_chiudi_senza_scelta();
        } else if prima {
            self.guardiano_davanti();
        }
    }

    /// N3: i servizi (ri)partiti hanno il gancio nuovo: il gancio dei titoli si ridice (prima, senza
    /// gancio, `segui_titoli` non ha fatto nulla; `Drop` del gancio l'ha spento) e la finestra
    /// davanti si guarda.
    pub fn guardiano_risegui(&self) {
        self.guardiano_segui(true);
        self.guardiano_davanti();
    }

    /// Cambia il guardiano con `f`. Se si spegne, con `chiudi` il velo aperto si chiude senza
    /// scelta (Focus fermato, Focus spento in MODULI: nota di G3.1); le Impostazioni (C23) lo
    /// lasciano. Il gancio dei titoli segue `acceso()` (C15) e, appena acceso, la finestra davanti
    /// si guarda subito (una scheda YouTube già davanti non aspetta un evento).
    fn guardiano_cambia(&self, chiudi: bool, f: impl FnOnce(&mut Guardiano)) {
        let Ok((prima, dopo)) = self.guardiano.guardiano.try_borrow_mut().map(|mut x| {
            let prima = x.acceso();
            f(&mut x);
            (prima, x.acceso())
        }) else {
            return;
        };
        // M1: anche se il guardiano era già spento (le Impostazioni hanno lasciato il velo, C23).
        // Senza velo non fa nulla.
        if chiudi && !dopo {
            self.guardiano_chiudi_senza_scelta();
        }
        if !dopo {
            self.guardiano.dal_gancio.stop();
        }
        self.guardiano_segui(false);
        if dopo && !prima {
            self.guardiano_davanti();
        }
    }

    /// C15: il gancio dei titoli segue `Guardiano::acceso()`; si dice solo quando cambia, o sempre
    /// con `forza` (servizi ripartiti, N3).
    fn guardiano_segui(&self, forza: bool) {
        let g = &self.guardiano;
        let Ok(acceso) = g.guardiano.try_borrow().map(|x| x.acceso()) else { return };
        if forza || g.segue.get() != Some(acceso) {
            g.segue.set(Some(acceso));
            let davanti = g.davanti.borrow().clone();
            davanti.segui_titoli(acceso);
        }
    }

    /// La sveglia singola alla prossima scadenza del velo aperto (fine del respiro, poi
    /// `VELO_MASSIMO`); senza velo ferma.
    fn guardiano_arma_sveglia(&self, ora: Instant) {
        let g = &self.guardiano;
        let tra = g.guardiano.try_borrow().ok().and_then(|x| x.scadenza(ora));
        match tra {
            Some(t) => g.sveglia.start(slint::TimerMode::SingleShot, t + MARGINE, alla_sveglia),
            None => g.sveglia.stop(),
        }
    }

    /// La sveglia singola all'istante `ora`. A velo chiuso è il ricontrollo dopo «Torna indietro».
    /// A velo aperto: dopo `VELO_MASSIMO` si chiude senza contare (D18, T1); a respiro finito
    /// «Apri comunque» si abilita (una volta), e la sveglia si riarma.
    pub(crate) fn guardiano_sveglia_alle(&self, ora: Instant) {
        let g = &self.guardiano;
        let Ok((aperto, finito, scaduto)) =
            g.guardiano.try_borrow().map(|x| (x.velo_aperto(), x.respiro_finito(ora), x.scadenza(ora) == Some(Duration::ZERO)))
        else {
            return;
        };
        if !aperto {
            self.guardiano_davanti_alle(ora);
            return;
        }
        if scaduto {
            self.guardiano_chiudi_senza_scelta();
            return;
        }
        if finito && !g.respiro_detto.replace(true) {
            if let Some(velo) = self.guardiano_velo() {
                velo.respiro_finito();
            }
        }
        self.guardiano_arma_sveglia(ora);
    }

    /// D20: conta nei conteggi del giorno (data locale dell'orologio del Focus) e la pagina segue.
    /// Sul disco vanno solo data e numeri (T10).
    fn guardiano_conta(&self, cosa: Conteggio) {
        let data = self.focus_data_di_oggi();
        self.casa.aggiorna_config(|c| conta(&mut c.focus.oggi, &data, cosa));
        self.segui_pagina_focus();
    }

    /// I finti della finestra davanti, della riduzione e del velo, su un solo registro di chiamate
    /// («segui_titoli true», «apri YouTube 5s 5min», «respiro_finito», «riduci 10», «chiudi
    /// contento», «chiudi»), che restituisce. `davanti`: la finestra che il finto legge.
    #[cfg(test)]
    pub(crate) fn con_guardiano(&self, davanti: Rc<RefCell<Option<Finestra>>>) -> Rc<RefCell<Vec<String>>> {
        let note = Rc::new(RefCell::new(Vec::new()));
        let finto = Rc::new(test::Finto { davanti, note: note.clone() });
        *self.guardiano.davanti.borrow_mut() = finto.clone();
        *self.guardiano.riduci.borrow_mut() = finto.clone();
        self.guardiano_usa_velo(finto);
        note
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::arbitro::Mostra;
    use crate::attenzione::voce_di_prova;
    use crate::moduli::focus::{Adesso, AVVIA, FERMA};
    use crate::ponte::con_focus::EffettiIsola;
    use crate::ponte::test::{ponte_di_prova, ponte_di_prova_con};
    use casa_core::config::{Config, ConfigFocus};
    use chrono::{NaiveDate, NaiveDateTime};

    /// Il finto unico: finestra davanti, riduzione e velo annotano sullo stesso registro.
    pub(super) struct Finto {
        pub(super) davanti: Rc<RefCell<Option<Finestra>>>,
        pub(super) note: Rc<RefCell<Vec<String>>>,
    }

    impl FinestraDavanti for Finto {
        fn leggi(&self) -> Option<Finestra> {
            self.davanti.borrow().clone()
        }
        fn segui_titoli(&self, acceso: bool) {
            self.note.borrow_mut().push(format!("segui_titoli {acceso}"));
        }
    }

    impl RiduciFinestra for Finto {
        fn riduci(&self, f: &Finestra) -> bool {
            self.note.borrow_mut().push(format!("riduci {}", f.hwnd));
            true
        }
    }

    impl MostraVelo for Finto {
        fn apri(&self, nome: &str, _finestra: &Finestra, respiro: Duration, permesso: Duration) -> bool {
            self.note.borrow_mut().push(format!("apri {nome} {}s {}min", respiro.as_secs(), permesso.as_secs() / 60));
            true
        }
        fn respiro_finito(&self) {
            self.note.borrow_mut().push("respiro_finito".into());
        }
        fn chiudi(&self, contento: bool) {
            self.note.borrow_mut().push(if contento { "chiudi contento".into() } else { "chiudi".into() });
        }
    }

    fn finestra(hwnd: isize, exe: &str, titolo: &str) -> Finestra {
        Finestra { hwnd, pid: 20, exe: exe.into(), titolo: titolo.into() }
    }

    fn youtube() -> Finestra {
        finestra(10, "chrome.exe", "YouTube - Google Chrome")
    }

    fn reddit() -> Finestra {
        finestra(11, "chrome.exe", "Reddit - Google Chrome")
    }

    fn note(n: &RefCell<Vec<String>>) -> Vec<String> {
        std::mem::take(&mut *n.borrow_mut())
    }

    fn secondi(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /// La configurazione con «Guardiano sempre acceso» (e il resto di serie).
    fn sempre() -> String {
        let mut focus = ConfigFocus::default();
        focus.guardiano.sempre = true;
        serde_json::to_string(&Config { focus, ..Config::default() }).unwrap()
    }

    /// Il ponte di prova (con ciò che deve vivere quanto lui), la finestra davanti del finto e il
    /// registro delle chiamate.
    type Prova = (crate::ponte::test::Spegni, Rc<Ponte>, crate::Pillola, tempfile::TempDir, Rc<RefCell<Option<Finestra>>>, Rc<RefCell<Vec<String>>>);

    /// Un ponte di prova col guardiano «sempre» acceso, i finti e `f` davanti.
    fn con_sempre(f: Option<Finestra>) -> Prova {
        let (s, p, pillola, d) = ponte_di_prova_con(Some(&sempre()));
        let davanti = Rc::new(RefCell::new(f));
        let n = p.con_guardiano(davanti.clone());
        (s, p, pillola, d, davanti, n)
    }

    /// I conteggi del giorno salvati: (fermate, indietro, comunque).
    fn conteggi(p: &Ponte) -> (u32, u32, u32) {
        p.casa.con_config(|c| (c.focus.oggi.fermate, c.focus.oggi.indietro, c.focus.oggi.comunque))
    }

    fn scarto_fisso(_: NaiveDateTime) -> i32 {
        60
    }

    /// Il 15/12/2026 alle 14:52 locali.
    fn adesso() -> Rc<Cell<Adesso>> {
        let locale = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(14, 52, 0).unwrap();
        Rc::new(Cell::new(Adesso { unix_ms: locale.and_utc().timestamp_millis() - 3_600_000, locale, scarto: scarto_fisso }))
    }

    /// Una fermata e «Torna indietro»: il velo dice YouTube, 5 s di respiro e 5 minuti di «Apri
    /// comunque» (C21); «Torna indietro» riduce la stessa finestra e chiude contento.
    #[test]
    fn fermata_e_torna_indietro() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        assert_eq!(note(&n), ["apri YouTube 5s 5min"]);
        assert_eq!(conteggi(&p), (1, 0, 0));
        assert!(p.guardiano.sveglia.running(), "la sveglia del respiro");
        p.guardiano_indietro();
        assert_eq!(note(&n), ["riduci 10", "chiudi contento"]);
        assert_eq!(conteggi(&p), (1, 1, 0));
        // Un secondo «Torna indietro» a velo chiuso non fa nulla.
        p.guardiano_indietro();
        assert!(note(&n).is_empty());
        assert_eq!(conteggi(&p), (1, 1, 0));
    }

    /// Nota di G3.1: dopo «Torna indietro» la finestra rimessa davanti entro 2,5 s (riduzione
    /// rifiutata da UIPI o ripristinata subito) si ricontrolla senza un evento nuovo.
    #[test]
    fn indietro_ricontrolla_dopo_due_secondi_e_mezzo() {
        let (_s, p, _pl, _d, davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        p.guardiano_indietro();
        note(&n);
        assert!(p.guardiano.sveglia.running(), "il ricontrollo è armato");
        assert!(p.guardiano.sveglia.interval() > NON_RICHIEDERE);
        // La finestra è ancora davanti al ricontrollo: velo di nuovo.
        p.guardiano_sveglia_alle(t + Duration::from_millis(2600));
        assert_eq!(note(&n), ["apri YouTube 5s 5min"]);
        assert_eq!(conteggi(&p), (2, 1, 0));
        // Ridotta davvero: al ricontrollo davanti c'è altro, nessun velo.
        p.guardiano_indietro();
        *davanti.borrow_mut() = Some(finestra(12, "notepad.exe", "Nota"));
        note(&n);
        p.guardiano_sveglia_alle(t + secondi(6));
        assert!(note(&n).is_empty());
    }

    /// «Apri comunque» prima della sveglia del respiro non fa nulla; dopo chiude il velo, conta e
    /// lascia stare YouTube per 5 minuti.
    #[test]
    fn apri_comunque_dopo_il_respiro() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        note(&n);
        // Il callback della card (G3.4) appena aperto il velo: ignorato.
        p.guardiano_comunque();
        p.guardiano_comunque_alle(t + secondi(1));
        assert!(note(&n).is_empty(), "prima del respiro: ignorato");
        p.guardiano_comunque_alle(t + secondi(6));
        assert!(note(&n).is_empty(), "senza la sveglia «Apri comunque» non è abilitato");
        p.guardiano_sveglia_alle(t + secondi(5));
        assert_eq!(note(&n), ["respiro_finito"]);
        p.guardiano_sveglia_alle(t + secondi(6));
        assert!(note(&n).is_empty(), "il respiro si dice una volta");
        p.guardiano_comunque_alle(t + secondi(6));
        assert_eq!(note(&n), ["chiudi"]);
        assert_eq!(conteggi(&p), (1, 0, 1));
        assert!(!p.guardiano.sveglia.running(), "nessuna sveglia a velo chiuso");
        p.guardiano_davanti_alle(t + secondi(6 + 4 * 60));
        assert!(note(&n).is_empty(), "YouTube lasciato stare per 5 minuti");
        p.guardiano_davanti_alle(t + secondi(6 + 5 * 60 + 1));
        assert_eq!(note(&n), ["apri YouTube 5s 5min"]);
    }

    /// Spec §3, §8.1: un permesso bloccante chiude il velo senza scelta e senza contare (C31), e la
    /// pillola mostra il permesso.
    #[test]
    fn permesso_chiude_il_velo() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        note(&n);
        let v = voce_di_prova(Livello::Bloccante, false, t);
        let id = v.id.clone();
        p.metti_voce(v, false);
        assert_eq!(note(&n), ["chiudi"]);
        assert_eq!(conteggi(&p), (1, 0, 0), "né «indietro» né «comunque»");
        assert!(matches!(p.mostrato.borrow().as_ref().map(|v| v.mostra.clone()), Some(Mostra::Bloccante { ref voce_id, .. }) if *voce_id == id));
        assert!(!p.guardiano.sveglia.running());
    }

    /// Con un permesso che aspetta il velo non si apre.
    #[test]
    fn velo_non_si_apre_col_permesso() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.metti_voce(voce_di_prova(Livello::Bloccante, false, Instant::now()), false);
        note(&n);
        p.guardiano_davanti_alle(Instant::now());
        p.guardiano_dal_gancio(false);
        assert!(note(&n).is_empty());
        assert_eq!(conteggi(&p), (0, 0, 0));
    }

    /// Spec §8.1 («si aspetta che sia risolto»): risolto il permesso con YouTube ancora davanti,
    /// il ponte lo ferma di nuovo; la stessa finestra che torna davanti più tardi pure.
    #[test]
    fn dopo_il_permesso_si_ferma_di_nuovo() {
        let (_s, p, _pl, _d, davanti, n) = con_sempre(Some(youtube()));
        let v = voce_di_prova(Livello::Bloccante, false, Instant::now());
        let id = v.id.clone();
        p.metti_voce(v, false);
        p.guardiano_davanti();
        assert!(note(&n).is_empty());
        p.togli_voce(&id);
        assert_eq!(note(&n), ["apri YouTube 5s 5min"]);
        p.guardiano_indietro();
        *davanti.borrow_mut() = None;
        note(&n);
        *davanti.borrow_mut() = Some(youtube());
        p.guardiano_davanti_alle(Instant::now() + secondi(3));
        assert_eq!(note(&n), ["apri YouTube 5s 5min"]);
    }

    /// Un permesso vero di Claude per la sessione `s` (con `claude_permesso`, come dal tubo).
    fn permesso_vero(p: &Ponte, id: u64, ora: Instant) -> String {
        use claude_hook::evento::{EventoHook, TipoEvento};
        let e = EventoHook {
            sessione: "s1".into(),
            tipo: TipoEvento::PermissionRequest,
            cartella: "progetto".into(),
            strumento: Some("Bash".into()),
            notifica: None,
            errore: None,
            riassunto: Some("ls".into()),
        };
        p.claude_permesso(id, e, None, id, ora);
        crate::claude::id_voce_permesso(id)
    }

    /// H2, Task 6, giro 1 (H2-1): la «Prova» del Permesso non copre un permesso vero, in nessuno dei
    /// due ordini. La pillola mostra il permesso vero, il guardiano resta fermo per lui e la
    /// Panoramica (la prima voce in attesa, `voce_in_griglia` e `modulo_della_voce_mostrata`) è lui.
    /// Prova poi vero: il vero toglie la prova. Vero poi prova: la prova resta, dietro.
    #[test]
    fn permesso_vero_dopo_la_prova_passa_sopra() {
        use crate::avvisi::TipoAvviso;
        let prova = "prova.permesso";
        let mostrato = |p: &Ponte| p.mostrato.borrow().as_ref().map(|v| v.mostra.clone());
        let prima = |p: &Ponte| p.attese.borrow().ordinate().first().map(|v| v.id.clone());
        let t = Instant::now();
        // La prova, poi il permesso vero.
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.prova_tipo(TipoAvviso::Permesso);
        p.prova_scatta_alle(t);
        assert!(p.attese.borrow().contiene(prova));
        let vero = permesso_vero(&p, 7, t + secondi(5));
        assert!(!p.attese.borrow().contiene(prova), "il permesso vero toglie la prova");
        assert_eq!(mostrato(&p), Some(Mostra::Bloccante { voce_id: vero.clone(), altri: 0 }), "la pillola");
        assert_eq!(prima(&p), Some(vero.clone()), "la Panoramica");
        p.guardiano_davanti_alle(t + secondi(6));
        assert!(note(&n).is_empty() && p.bloccante_in_attesa(), "il guardiano aspetta il permesso vero");
        drop((_s, p, _pl, _d, _davanti, n));
        // Il permesso vero, poi la prova (Review Focus 4): la prova resta, ma dietro.
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        let vero = permesso_vero(&p, 7, t);
        p.prova_tipo(TipoAvviso::Permesso);
        p.prova_scatta_alle(t + secondi(5));
        assert!(p.attese.borrow().contiene(prova));
        assert_eq!(mostrato(&p), Some(Mostra::Bloccante { voce_id: vero.clone(), altri: 1 }), "la pillola");
        assert_eq!(prima(&p), Some(vero.clone()), "la Panoramica");
        p.guardiano_davanti_alle(t + secondi(6));
        assert!(note(&n).is_empty() && p.bloccante_in_attesa());
        // Tolta la prova, resta il permesso vero.
        p.azione(prova, crate::attenzione::PULSANTE_ARCHIVIA);
        assert_eq!(mostrato(&p), Some(Mostra::Bloccante { voce_id: vero, altri: 0 }));
        assert!(note(&n).is_empty(), "il velo non si apre: il permesso vero aspetta ancora");
    }

    /// H2, Task 6, giro 1 (H2-1): la «Prova» di un tipo bloccante si toglie da sola dopo 30 s (l'ora
    /// la dà il chiamante, P6; in produzione una sveglia singola). A 29 s c'è ancora e il guardiano
    /// aspetta; a 30 s è sparita e il guardiano torna a guardare la finestra davanti.
    #[test]
    fn prova_bloccante_scade_dopo_30_s() {
        use crate::avvisi::TipoAvviso;
        let prova = "prova.permesso";
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.prova_tipo(TipoAvviso::Permesso);
        p.prova_scatta_alle(t);
        assert!(p.sveglia_prova_bloccante.running(), "la sveglia singola della scadenza");
        p.guardiano_davanti_alle(t);
        assert!(note(&n).is_empty(), "con la prova bloccante il guardiano aspetta");
        p.prova_bloccante_scade_alle(t + secondi(29));
        assert!(p.attese.borrow().contiene(prova), "a 29 s c'è ancora");
        assert!(note(&n).is_empty());
        p.prova_bloccante_scade_alle(t + secondi(30));
        assert!(!p.attese.borrow().contiene(prova), "a 30 s è sparita");
        assert!(!p.bloccante_in_attesa());
        assert_eq!(note(&n), ["apri YouTube 5s 5min"], "il guardiano torna attivo");
        assert!(!p.sveglia_prova_bloccante.running());
    }

    /// T1: con un velo aperto un'altra distrazione davanti non apre un secondo velo.
    #[test]
    fn mai_due_veli() {
        let (_s, p, _pl, _d, davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        note(&n);
        *davanti.borrow_mut() = Some(reddit());
        p.guardiano_davanti_alle(t + secondi(3));
        assert!(note(&n).is_empty());
        assert_eq!(conteggi(&p), (1, 0, 0));
    }

    /// D18, T1: senza scelta per 120 s il velo si chiude da solo, senza contare.
    #[test]
    fn velo_massimo_chiude() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        p.guardiano_sveglia_alle(t + secondi(5));
        assert_eq!(note(&n), ["apri YouTube 5s 5min", "respiro_finito"]);
        assert!(p.guardiano.sveglia.running(), "riarmata per VELO_MASSIMO");
        assert!(p.guardiano.sveglia.interval() >= secondi(115));
        p.guardiano_sveglia_alle(t + secondi(120));
        assert_eq!(note(&n), ["chiudi"]);
        assert_eq!(conteggi(&p), (1, 0, 0));
        assert!(!p.guardiano.sveglia.running());
    }

    /// C5, C15: la catena vera Focus → `EffettiIsola` → `guardiano_da_focus`. Lavoro avviato
    /// accende il gancio dei titoli e ferma YouTube; lo Stop chiude il velo senza scelta e spegne
    /// il gancio; dopo, nessun velo.
    #[test]
    fn blocca_del_focus_accende_e_spegne() {
        let (_s, p, _pl, _d) = ponte_di_prova();
        let davanti = Rc::new(RefCell::new(Some(youtube())));
        let n = p.con_guardiano(davanti);
        p.con_focus_con(adesso(), true, Box::new(EffettiIsola));
        assert!(note(&n).is_empty(), "Focus fermo: guardiano spento");
        p.azione_modulo("focus", AVVIA);
        assert_eq!(note(&n), ["segui_titoli true", "apri YouTube 5s 5min"]);
        p.azione_modulo("focus", FERMA);
        assert_eq!(note(&n), ["chiudi", "segui_titoli false"]);
        p.guardiano_davanti();
        p.guardiano_dal_gancio(true);
        assert!(note(&n).is_empty(), "nessun velo dopo lo Stop");
        assert!(!p.guardiano.dal_gancio.running());
    }

    /// D22, C16, nota di G3.1: il Focus spento in MODULI spegne il guardiano anche «sempre», chiude
    /// il velo aperto e il gancio dei titoli; riacceso, il guardiano torna a guardare.
    #[test]
    fn focus_spento_spegne_il_guardiano() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.guardiano_davanti_alle(Instant::now());
        note(&n);
        p.cambia_modulo_attivo("focus", false);
        assert_eq!(note(&n), ["chiudi", "segui_titoli false"]);
        p.guardiano_davanti();
        assert!(note(&n).is_empty(), "nessun velo a Focus spento");
        p.cambia_modulo_attivo("focus", true);
        assert_eq!(note(&n), ["segui_titoli true", "apri YouTube 5s 5min"]);
    }

    /// C23: «sempre» spento nelle Impostazioni senza Focus in corsa spegne il gancio dei titoli; il
    /// velo già aperto resta e «Apri comunque» si abilita al respiro con cui si è aperto.
    #[test]
    fn config_cambiata_segue_le_impostazioni() {
        let (_s, p, _pl, _d, davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        note(&n);
        p.casa.aggiorna_config(|c| {
            c.focus.guardiano.sempre = false;
            c.focus.guardiano.respiro = 10;
        });
        p.guardiano_config_cambiata();
        assert_eq!(note(&n), ["segui_titoli false"], "il velo resta aperto");
        p.guardiano_sveglia_alle(t + secondi(5));
        assert_eq!(note(&n), ["respiro_finito"]);
        p.guardiano_comunque_alle(t + secondi(5));
        assert_eq!(note(&n), ["chiudi"]);
        // Spento, il guardiano non guarda più.
        p.guardiano_davanti_alle(t + secondi(10 * 60));
        assert!(note(&n).is_empty());
        // Riacceso dalle Impostazioni, guarda subito col respiro nuovo (YouTube ha il suo «Apri
        // comunque»: davanti c'è Reddit).
        *davanti.borrow_mut() = Some(reddit());
        p.casa.aggiorna_config(|c| c.focus.guardiano.sempre = true);
        p.guardiano_config_cambiata();
        assert_eq!(note(&n), ["segui_titoli true", "apri Reddit 10s 5min"]);
    }

    /// M1 (revisione di G3.3): il velo rimasto aperto dopo che le Impostazioni hanno spento
    /// «sempre» si chiude quando si spegne il Focus in MODULI (il guardiano era già spento).
    #[test]
    fn modulo_spento_chiude_il_velo_rimasto() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.guardiano_davanti_alle(Instant::now());
        p.casa.aggiorna_config(|c| c.focus.guardiano.sempre = false);
        p.guardiano_config_cambiata();
        assert_eq!(note(&n), ["apri YouTube 5s 5min", "segui_titoli false"], "il velo resta (C23)");
        p.cambia_modulo_attivo("focus", false);
        assert_eq!(note(&n), ["chiudi"]);
        assert_eq!(conteggi(&p), (1, 0, 0), "senza contare");
    }

    /// D1 (revisione di G3.3, Ruling 28): dopo «Torna indietro» la stessa finestra che torna
    /// davanti (Windows la riattiva prima che la riduzione asincrona arrivi) non riapre il velo fino
    /// a `NON_RICHIEDERE` dall'«indietro»; il ricontrollo armato, dopo, sì (riduzione non riuscita).
    #[test]
    fn indietro_scarta_la_finestra_ridotta() {
        let (_s, p, _pl, _d, davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        p.guardiano_indietro_alle(t + secondi(1));
        note(&n);
        p.guardiano_davanti_alle(t + secondi(3));
        assert!(note(&n).is_empty(), "la finestra ridotta non riapre il velo");
        assert_eq!(conteggi(&p), (1, 1, 0), "nessuna fermata in più");
        // Un'altra distrazione nel frattempo si ferma.
        *davanti.borrow_mut() = Some(reddit());
        p.guardiano_davanti_alle(t + secondi(3));
        assert_eq!(note(&n), ["apri Reddit 5s 5min"]);
        p.guardiano_chiudi_senza_scelta();
        *davanti.borrow_mut() = Some(youtube());
        note(&n);
        // Il ricontrollo dopo 2,5 s dall'«indietro»: YouTube è ancora lì, velo.
        p.guardiano_sveglia_alle(t + secondi(1) + NON_RICHIEDERE + MARGINE);
        assert_eq!(note(&n), ["apri YouTube 5s 5min"]);
    }

    /// T10: dopo una fermata la configurazione (in memoria e sul disco) ha i conteggi e non il
    /// titolo né l'eseguibile della finestra.
    #[test]
    fn titoli_mai_salvati() {
        let segreto = finestra(10, r"C:\Programmi\Browser\chrome.exe", "Video segretissimo - YouTube - Google Chrome");
        let (_s, p, _pl, d, _davanti, _n) = con_sempre(Some(segreto));
        p.guardiano_davanti_alle(Instant::now());
        assert_eq!(conteggi(&p), (1, 0, 0));
        let json = p.casa.con_config(|c| serde_json::to_string(c).unwrap());
        for vietato in ["segretissimo", "chrome", "Programmi", "Google"] {
            assert!(!json.contains(vietato), "{vietato} nella configurazione");
        }
        let su_disco = std::fs::read_to_string(d.path().join("assistente.json")).expect("configurazione sul disco");
        assert!(su_disco.contains("fermate"));
        for vietato in ["segretissimo", "chrome", "Programmi", "Google"] {
            assert!(!su_disco.contains(vietato), "{vietato} sul disco");
        }
    }

    /// C20, D20: due fermate e un «Torna indietro» → il piede del dettaglio del Focus dice «Oggi: 2
    /// fermate · 1 volta indietro», e la nota non cambia. La riga segue i conteggi a pagina aperta.
    #[test]
    fn conteggi_nella_pagina() {
        let (_s, p, _pl, _d, _davanti, _n) = con_sempre(Some(youtube()));
        p.con_focus_con(adesso(), true, Box::new(EffettiIsola));
        let pn = crate::Pannello::new().unwrap();
        p.riempi(&pn);
        p.pannello_aperto(&pn);
        pn.set_vista("focus".into());
        p.vista_cambiata(&pn);
        let piede = |pn: &crate::Pannello| pn.get_focus_dettaglio().piede.to_string();
        assert_eq!(piede(&pn), "", "nessuna fermata: nessuna riga");
        let nota = pn.get_focus_dettaglio().nota.to_string();
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        assert_eq!(piede(&pn), "Oggi: 1 fermata · 0 volte indietro");
        p.guardiano_indietro();
        p.guardiano_davanti_alle(t + secondi(3));
        assert_eq!(piede(&pn), "Oggi: 2 fermate · 1 volta indietro");
        assert_eq!(pn.get_focus_dettaglio().nota.to_string(), nota);
        assert_eq!(p.casa.con_config(|c| c.focus.oggi.data.clone()), "2026-12-15", "la data del Focus");
    }

    /// N1, N2: dal gancio si legge solo da un timer. Un titolo arma `RITARDO_TITOLI` e una raffica
    /// non lo riarma; un cambio di primo piano legge al giro dopo; a guardiano spento nulla.
    #[test]
    fn dal_gancio_con_ritardo() {
        let (_s, p, _pl, _d) = ponte_di_prova();
        let davanti = Rc::new(RefCell::new(Some(youtube())));
        let n = p.con_guardiano(davanti.clone());
        p.guardiano_dal_gancio(true);
        p.guardiano_dal_gancio(false);
        assert!(!p.guardiano.dal_gancio.running(), "guardiano spento");
        assert!(note(&n).is_empty());
        p.guardiano_modulo(true);
        p.casa.aggiorna_config(|c| c.focus.guardiano.sempre = true);
        p.guardiano_config_cambiata();
        p.guardiano_indietro();
        note(&n);
        *davanti.borrow_mut() = Some(reddit());
        p.guardiano_dal_gancio(true);
        assert!(p.guardiano.dal_gancio.running());
        assert_eq!(p.guardiano.dal_gancio.interval(), RITARDO_TITOLI);
        assert!(note(&n).is_empty(), "nessuna lettura dentro la callback");
        p.guardiano_dal_gancio(false);
        assert_eq!(p.guardiano.dal_gancio.interval(), Duration::ZERO, "il primo piano non aspetta i titoli");
        // Il giro del timer: la lettura.
        p.guardiano_davanti();
        assert_eq!(note(&n), ["apri Reddit 5s 5min"]);
        assert!(!p.guardiano.dal_gancio.running());
    }

    /// N1: la raffica di titoli non riarma la lettura in attesa; il primo piano legge sempre al
    /// giro dopo.
    #[test]
    fn la_raffica_non_riarma() {
        assert_eq!(ritardo_dal_gancio(true, false), Some(RITARDO_TITOLI));
        assert_eq!(ritardo_dal_gancio(true, true), None, "una lettura aspetta già: non si sposta");
        assert_eq!(ritardo_dal_gancio(false, false), Some(Duration::ZERO));
        assert_eq!(ritardo_dal_gancio(false, true), Some(Duration::ZERO), "il primo piano non aspetta i titoli");
    }

    /// C20: fuori da Windows (il Focus senza guardiano) il piede del dettaglio resta vuoto anche
    /// con le fermate salvate.
    #[test]
    fn conteggi_fuori_da_windows() {
        let (_s, p, _pl, _d, _davanti, _n) = con_sempre(Some(youtube()));
        p.con_focus_con(adesso(), false, Box::new(EffettiIsola));
        p.guardiano_davanti_alle(Instant::now());
        assert_eq!(conteggi(&p), (1, 0, 0));
        let pn = crate::Pannello::new().unwrap();
        p.riempi(&pn);
        p.pannello_aperto(&pn);
        pn.set_vista("focus".into());
        p.vista_cambiata(&pn);
        assert_eq!(pn.get_focus_dettaglio().piede.to_string(), "");
    }

    /// N3: i servizi ripartiti ridicono il gancio dei titoli e guardano la finestra davanti.
    #[test]
    fn servizi_ripartiti_riseguono() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.guardiano_risegui();
        assert_eq!(note(&n), ["segui_titoli true", "apri YouTube 5s 5min"]);
        p.guardiano_risegui();
        assert_eq!(note(&n), ["segui_titoli true"], "velo già aperto: solo il gancio");
    }

    /// M1 della revisione finale di G3: dopo «Torna indietro» il velo vero tiene fondo e card per
    /// il congedo (260 ms di occhi contenti), mentre il guardiano puro non ha più un velo aperto.
    /// Una chiusura senza scelta in quel momento (permesso bloccante, uscita da isola, Focus
    /// spento) toglie subito anche il congedo: nel registro `chiudi` arriva dopo `chiudi contento`.
    /// Una volta sola: un secondo permesso non richiude.
    #[test]
    fn senza_scelta_toglie_il_congedo() {
        // Permesso bloccante.
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        p.guardiano_indietro_alle(t + secondi(1));
        assert_eq!(note(&n), ["apri YouTube 5s 5min", "riduci 10", "chiudi contento"]);
        p.metti_voce(voce_di_prova(Livello::Bloccante, false, t), false);
        assert_eq!(note(&n), ["chiudi"], "il congedo non resta sopra il permesso");
        assert!(p.guardiano.sveglia.running(), "il ricontrollo di «Torna indietro» resta armato");
        p.metti_voce(voce_di_prova(Livello::Bloccante, false, t), false);
        assert!(note(&n).is_empty(), "il congedo è già tolto");
        assert_eq!(conteggi(&p), (1, 1, 0), "senza contare");

        // Uscita da isola (la sequenza di `main.rs`).
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.guardiano_davanti_alle(t);
        p.guardiano_indietro_alle(t + secondi(1));
        note(&n);
        p.guardiano_chiudi_senza_scelta();
        p.focus_all_uscita();
        assert_eq!(note(&n), ["chiudi"]);

        // Focus spento in MODULI.
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.guardiano_davanti_alle(t);
        p.guardiano_indietro_alle(t + secondi(1));
        note(&n);
        p.cambia_modulo_attivo("focus", false);
        assert_eq!(note(&n), ["chiudi", "segui_titoli false"]);
    }

    /// All'uscita da isola il velo aperto si chiude senza scelta.
    #[test]
    fn uscita_chiude_il_velo() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.guardiano_davanti_alle(Instant::now());
        note(&n);
        p.focus_all_uscita();
        assert_eq!(note(&n), ["chiudi"]);
        assert_eq!(conteggi(&p), (1, 0, 0));
    }

    /// G3.4: la sequenza d'uscita di `main.rs` (`guardiano_chiudi_senza_scelta`, poi
    /// `focus_all_uscita`) chiude il velo **prima** di togliere gli effetti del Focus, e non conta
    /// nulla. Velo e effetti annotano sullo stesso registro.
    #[test]
    fn uscita_chiude_il_velo_prima() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.con_focus_con(adesso(), true, Box::new(crate::ponte::con_focus::test::Annota(n.clone())));
        p.azione_modulo("focus", AVVIA);
        p.guardiano_davanti_alle(Instant::now());
        assert!(note(&n).contains(&"apri YouTube 5s 5min".to_string()), "velo aperto col Focus in corsa");
        let prima = conteggi(&p);
        p.guardiano_chiudi_senza_scelta();
        p.focus_all_uscita();
        let registro = note(&n);
        let chiudi = registro.iter().position(|r| r == "chiudi").expect("il velo si chiude");
        let effetti: Vec<usize> = registro.iter().enumerate().filter(|(_, r)| r.ends_with(" false")).map(|(i, _)| i).collect();
        assert!(!effetti.is_empty(), "gli effetti si tolgono: {registro:?}");
        assert!(effetti.iter().all(|&i| i > chiudi), "il velo prima degli effetti: {registro:?}");
        assert_eq!(registro.iter().filter(|r| *r == "chiudi").count(), 1, "chiuso una volta sola: {registro:?}");
        assert_eq!(conteggi(&p), prima, "nessun conteggio all'uscita");
    }

    /// D2 di G3.3: senza velo collegato il guardiano non ferma nulla e non conta fermate invisibili.
    #[test]
    fn senza_velo_nessuna_fermata() {
        let (_s, p, _pl, _d) = ponte_di_prova_con(Some(&sempre()));
        let note = Rc::new(RefCell::new(Vec::new()));
        *p.guardiano.davanti.borrow_mut() = Rc::new(Finto { davanti: Rc::new(RefCell::new(Some(youtube()))), note });
        p.guardiano_davanti_alle(Instant::now());
        assert_eq!(conteggi(&p), (0, 0, 0));
        assert!(!p.guardiano.guardiano.borrow().velo_aperto());
    }

    /// Il velo che non nasce (fondo o card non creati).
    struct VeloRotto(Rc<RefCell<Vec<String>>>);

    impl MostraVelo for VeloRotto {
        fn apri(&self, _nome: &str, _finestra: &Finestra, _respiro: Duration, _permesso: Duration) -> bool {
            self.0.borrow_mut().push("apri fallito".into());
            false
        }
        fn respiro_finito(&self) {}
        fn chiudi(&self, _contento: bool) {
            self.0.borrow_mut().push("chiudi".into());
        }
    }

    /// m1 di G3.4: un velo che non nasce non conta una fermata e il guardiano non resta col velo
    /// «aperto» (né la sveglia armata) fino a `VELO_MASSIMO`. M2 della revisione finale: non si
    /// riprova a ogni evento (cambio di titolo, primo piano) ma solo dopo `NON_RICHIEDERE`.
    #[test]
    fn velo_che_non_nasce_non_conta() {
        let (_s, p, _pl, _d, _davanti, n) = con_sempre(Some(youtube()));
        p.guardiano_usa_velo(Rc::new(VeloRotto(n.clone())));
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        assert_eq!(note(&n), ["apri fallito", "chiudi"]);
        assert_eq!(conteggi(&p), (0, 0, 0), "nessuna fermata invisibile");
        assert!(!p.guardiano.guardiano.borrow().velo_aperto(), "il guardiano non resta col velo aperto");
        assert!(!p.guardiano.sveglia.running(), "nessuna sveglia per un velo che non c'è");
        p.guardiano_davanti_alle(t + secondi(1));
        assert!(note(&n).is_empty(), "entro 2,5 s non si riprova");
        p.guardiano_davanti_alle(t + NON_RICHIEDERE);
        assert_eq!(note(&n), ["apri fallito", "chiudi"], "dopo 2,5 s sì, una volta");
        assert_eq!(conteggi(&p), (0, 0, 0));
    }

    /// G3.5 (C23, nota di G3.1): i comandi di Impostazioni › Focus salvano nei limiti (T11) e
    /// arrivano al guardiano senza ricostruirlo: il velo aperto resta col suo respiro, «Apri
    /// comunque» di YouTube resta; la sezione mostra ciò che vale.
    #[test]
    fn impostazioni_focus_collegate() {
        use slint::Model;
        let (_s, p, _pl, _d, davanti, n) = con_sempre(Some(youtube()));
        let f = FinestraImpostazioni::new().expect("impostazioni");
        p.collega_focus_di_prova(&f);
        assert!(f.get_guardiano_sempre());
        assert_eq!(f.get_con_focus(), cfg!(windows));
        let accesi = |f: &FinestraImpostazioni| f.get_siti().iter().filter(|s| s.acceso).map(|s| s.id.to_string()).collect::<Vec<_>>();
        assert_eq!(accesi(&f).len(), 9, "di serie tutti");
        let t = Instant::now();
        p.guardiano_davanti_alle(t);
        assert_eq!(note(&n), ["apri YouTube 5s 5min"]);
        // Valori che i comandi non mandano: ignorati, nulla si salva.
        let prima = p.casa.con_config(|c| c.focus.guardiano.clone());
        f.invoke_cambia_respiro(7);
        f.invoke_cambia_permesso(-5);
        f.invoke_cambia_sito("myspace".into(), false);
        assert_eq!(p.casa.con_config(|c| c.focus.guardiano.clone()), prima);
        // Un sito spento, respiro e minuti nuovi.
        f.invoke_cambia_sito("reddit".into(), false);
        f.invoke_cambia_respiro(10);
        f.invoke_cambia_permesso(30);
        let g = p.casa.con_config(|c| c.focus.guardiano.clone());
        assert_eq!(g.siti.as_ref().map(Vec::len), Some(8));
        assert!(!g.siti.as_ref().is_some_and(|s| s.iter().any(|x| x == "reddit")));
        assert_eq!((g.respiro, g.permesso_min), (10, 30));
        assert!(!accesi(&f).contains(&"reddit".to_owned()), "la sezione mostra il sito spento");
        assert_eq!((f.get_respiro(), f.get_permesso_min()), (10, 30));
        assert!(p.guardiano.guardiano.borrow().velo_aperto(), "il velo aperto resta");
        // (Il primo cambio dice il gancio dei titoli ancora mai detto: acceso, come già era.)
        assert_eq!(note(&n), ["segui_titoli true"], "nessun velo chiuso o riaperto");
        // Il velo aperto finisce il respiro dei suoi 5 s, non dei 10 nuovi.
        p.guardiano_sveglia_alle(t + secondi(5));
        assert_eq!(note(&n), ["respiro_finito"]);
        p.guardiano_comunque_alle(t + secondi(5));
        note(&n);
        // Reddit spento non ferma più; YouTube ha il suo «Apri comunque».
        *davanti.borrow_mut() = Some(reddit());
        p.guardiano_davanti_alle(t + secondi(10));
        *davanti.borrow_mut() = Some(youtube());
        p.guardiano_davanti_alle(t + secondi(11));
        assert!(note(&n).is_empty());
        // «Sempre» spento dalla sezione: il guardiano smette di guardare.
        f.invoke_cambia_guardiano_sempre(false);
        assert_eq!(note(&n), ["segui_titoli false"]);
        assert!(!f.get_guardiano_sempre());
        // Riacceso il sito, tutti accesi tornano «tutti» (`None`, giro 1 m1): un sito che la lista
        // guadagnerà in futuro arriva acceso anche a chi ha toccato gli interruttori.
        f.invoke_cambia_sito("reddit".into(), true);
        assert_eq!(p.casa.con_config(|c| c.focus.guardiano.siti.clone()), None);
        assert_eq!(accesi(&f).len(), 9);
    }

    /// G3.5: le parti pure della sezione Focus.
    #[test]
    fn siti_e_nota_della_sezione() {
        let ids = |v: Option<Vec<String>>| v.unwrap_or_default();
        // `None` = tutti: spegnerne uno rende esplicita la lista degli altri otto, in ordine.
        let senza_x = ids(con_sito(None, "x", false));
        assert_eq!(senza_x.len(), 8);
        assert!(!senza_x.contains(&"x".to_owned()));
        assert_eq!(senza_x[0], "youtube");
        // Riaccenderlo li accende tutti: torna «tutti» (`None`, giro 1 m1); un id sconosciuto non
        // cambia nulla.
        assert_eq!(con_sito(Some(&senza_x), "x", true), None);
        let tutti: Vec<String> = SITI.iter().map(|s| s.id.to_owned()).collect();
        assert_eq!(con_sito(Some(&tutti), "tiktok", true), None);
        assert_eq!(con_sito(None, "myspace", false), None);
        assert_eq!(con_sito(Some(&[]), "myspace", true), Some(vec![]));
        // Id con maiuscole o sconosciuti nella configurazione (T11): si leggono come `siti_accesi`.
        let manomessi = vec!["YouTube".to_owned(), "boh".to_owned()];
        let ui = siti_ui(Some(&manomessi));
        assert_eq!(ui.len(), 9);
        assert_eq!(ui.iter().filter(|s| s.acceso).map(|s| s.id.as_str()).collect::<Vec<_>>(), ["youtube"]);
        assert_eq!(ids(con_sito(Some(&manomessi), "tiktok", true)), ["youtube", "tiktok"]);
        // La nota.
        assert_eq!(nota_parole("serie, film", false), "");
        assert_eq!(nota_parole("serie, x", false), "Valgono le prime 20 parole di almeno 2 caratteri.");
        assert_eq!(nota_parole("serie", true), "Valgono le prime 20 parole di almeno 2 caratteri.");
    }
}
